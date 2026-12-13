use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;

use crate::config::NightPolicy;
use crate::job::state::{Phase, RunMode};
use crate::night::{DayMode, NightWindow};
use crate::notifications::{NotificationKind, NotificationLevel, RaisedNotification};
use crate::runtime::{TaskRuntime, TaskStatus};
use crate::schedule::to_epoch_millis;
use crate::snapshot::NightView;
use crate::state_store::Timestamp;

use super::{Engine, SCHEDULER_TICK};

#[derive(Default)]
pub(super) struct NightNotifications {
    pending: HashMap<NaiveDateTime, (usize, NotificationLevel)>,
    reported: HashSet<NaiveDateTime>,
    deliveries: Vec<(RaisedNotification, bool)>,
}

impl NightNotifications {
    pub(super) fn defer(&mut self, window: NaiveDateTime, item: RaisedNotification) {
        tracing::info!(
            event = "notification.deferred",
            kind = item.kind,
            task = item.task_id.as_deref(),
            count = item.count,
            %window,
            "夜间延后系统通知"
        );
        if !self.reported.contains(&window) {
            let (count, level) = self.pending.entry(window).or_insert((0, item.level));
            *count += item.count;
            *level = (*level).max(item.level);
        }
        self.deliveries.push((item, false));
    }

    fn finish(&mut self, enabled: bool, at: i64) {
        let pending = std::mem::take(&mut self.pending);
        if !enabled || pending.is_empty() {
            return;
        }
        let count = pending.values().map(|(count, _)| count).sum();
        let kind = NotificationKind::NightDigest;
        let level = pending
            .values()
            .map(|(_, level)| *level)
            .max()
            .unwrap_or(kind.level());
        self.reported.extend(pending.into_keys());
        self.deliveries.push((
            RaisedNotification {
                kind: kind.as_str(),
                level,
                title: kind.title().to_owned(),
                message: format!("夜间有 {count} 件任务告警，详情见任务页。"),
                task_id: None,
                task_name: None,
                count,
                at,
            },
            true,
        ));
    }
}

impl Engine {
    pub(super) fn update_day_mode(
        &mut self,
        local: NaiveDateTime,
        at: Timestamp,
        now: Instant,
    ) -> bool {
        let window = self
            .loaded
            .as_ref()
            .map(|loaded| NightWindow::from(&loaded.config.night));
        let active_start = window
            .as_ref()
            .and_then(|window| window.active_start(local));
        let mode = if active_start.is_some() {
            DayMode::Night
        } else {
            DayMode::Normal
        };
        let next = window
            .as_ref()
            .and_then(|window| window.next_boundary(local));
        let changed = mode != self.day_mode || next != self.night_next_boundary;
        self.day_mode_computed_for = Some(local);
        self.day_mode_computed_at = Some((now, at));
        self.night_next_boundary = next;
        self.night_window_start = active_start;
        if mode != self.day_mode {
            tracing::info!(
                event = "night.changed",
                previous = self.day_mode.as_str(),
                mode = mode.as_str(),
                next_switch_at = next.and_then(to_epoch_millis),
                "昼夜模式切换"
            );
            self.day_mode = mode;
            self.next_deferred_job_start_at = None;
            if mode == DayMode::Normal {
                let enabled = self.notifications_enabled();
                self.night_notifications
                    .finish(enabled, at.datetime().timestamp_millis());
            }
            self.sync_service_modes();
        }
        changed
    }

    pub(super) fn sync_service_modes(&self) {
        for (id, runtime) in &self.runtimes {
            self.set_service_mode(id, runtime);
        }
    }

    /// 收集需要写回服务上下文的运行时，交给调度线程在 Engine 锁外执行。
    ///
    /// 写失败保留 dirty，下一轮继续重试（审查 R07）；锁内只做一次轻量扫描。
    pub(crate) fn pending_service_contexts(&self) -> Vec<(String, std::sync::Arc<TaskRuntime>)> {
        self.runtimes
            .iter()
            .filter(|(_, runtime)| runtime.service_context_pending())
            .map(|(id, runtime)| (id.clone(), std::sync::Arc::clone(runtime)))
            .collect()
    }

    /// 测试辅助：同步执行一次服务上下文写回（宿主层在锁外做同样的事）。
    #[cfg(test)]
    pub(crate) fn flush_service_contexts_for_test(&self) {
        for (_, runtime) in self.pending_service_contexts() {
            let _ = runtime.flush_service_context();
        }
    }

    pub(super) fn set_service_mode(&self, id: &str, runtime: &TaskRuntime) {
        let light = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.config.task(id))
            .is_some_and(|task| task.night_policy == NightPolicy::Light);
        runtime.set_service_mode(if light && self.day_mode == DayMode::Night {
            RunMode::NightLight
        } else {
            RunMode::Normal
        });
    }

    pub(super) fn project_night(&mut self) {
        let mut view = self
            .loaded
            .as_ref()
            .map_or_else(NightView::default, |loaded| {
                NightView::from_config(&loaded.config.night)
            });
        view.mode = self.day_mode.as_str().to_owned();
        view.next_switch_at = self.night_next_boundary.and_then(to_epoch_millis);
        view.waiting_jobs = self
            .runs
            .values()
            .filter(|run| run.phase == Phase::Queued)
            .count() as u32;
        self.snapshot.night = view;
    }

    fn notifications_enabled(&self) -> bool {
        self.loaded
            .as_ref()
            .is_none_or(|loaded| loaded.config.notifications.enabled)
    }

    pub(crate) fn drain_notifications(&mut self) -> Vec<(RaisedNotification, bool)> {
        let mut deliveries = std::mem::take(&mut self.night_notifications.deliveries);
        let regular = self.notifications.drain();
        if !self.notifications_enabled() {
            return Vec::new();
        }
        deliveries.extend(regular.into_iter().map(|item| (item, true)));
        deliveries
    }

    pub(crate) fn scheduler_idle_timeout(&self, now: Instant) -> Duration {
        if self.day_mode != DayMode::Night
            || !self.runs.is_empty()
            || !self.gate.in_flight().is_empty()
            || self
                .runtimes
                .values()
                .any(|runtime| runtime.status() != TaskStatus::Stopped)
            || self
                .supervisors
                .values()
                .any(|supervisor| supervisor.pending_start)
            || self.job_recovery_pending
        {
            return SCHEDULER_TICK;
        }

        let mut timeout = Duration::from_secs(1);
        for supervisor in self.supervisors.values() {
            for timer in [
                supervisor.auto_start_at,
                supervisor.next_health_at,
                supervisor.stop_retry_at,
                supervisor.machine.next_retry_at(),
                supervisor.readiness.and_then(|plan| plan.deadline),
            ]
            .into_iter()
            .flatten()
            {
                timeout = timeout.min(until_due(timer.saturating_duration_since(now)));
            }
            if supervisor.pending_stop.is_some() && supervisor.stop_retry_at.is_none() {
                return timeout.min(SCHEDULER_TICK);
            }
        }
        if let Some((sample, at)) = self.day_mode_computed_at {
            let wall_ms = at.datetime().timestamp_millis();
            let elapsed = now.saturating_duration_since(sample);
            let boundaries = self
                .snapshot
                .tasks
                .iter()
                .filter(|task| task.valid && task.schedule.enabled)
                .filter_map(|task| {
                    if task.schedule.in_window {
                        task.schedule.next_end_at
                    } else {
                        task.schedule.next_start_at
                    }
                });
            for boundary in self
                .night_next_boundary
                .and_then(to_epoch_millis)
                .into_iter()
                .chain(boundaries)
            {
                let millis = boundary.saturating_sub(wall_ms).max(0) as u64;
                timeout = timeout.min(until_due(
                    Duration::from_millis(millis).saturating_sub(elapsed),
                ));
            }
        }
        timeout
    }
}

fn until_due(remaining: Duration) -> Duration {
    if remaining.is_zero() {
        SCHEDULER_TICK
    } else {
        remaining
    }
}

#[cfg(test)]
mod tests;
