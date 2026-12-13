//! Job 触发、派发与结果提交。进程生命周期由锁外工作线程管理。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::config::{
    HealthConfig, HealthKind, LoadedConfig, NightPolicy, TaskConfig, TaskKind, TriggerKind,
    revision_of,
};
use crate::health::ServiceSuccess;
use crate::ipc_error::IpcError;
use crate::job::context::ReceiptStatus;
use crate::job::execute::{ActionPhase, ActionRequest, ActionResult};
use crate::job::state::{
    NextAction, Outcome, Phase, RunClose, RunEvent, RunMode, RunRecord, TriggerSource,
    WaitingReason, advance, run_sequence,
};
use crate::night::DayMode;
use crate::notifications::NotificationKind;
use crate::restart::RestartStatus;
use crate::runtime::{StartReason, TaskSpec, TaskStatus, next_instance_id};
use crate::schedule::{Schedule, format_local_rfc3339, to_epoch_millis};
use crate::snapshot::{AllowedActions, RunView, TaskSnapshot, job_display_status};
use crate::state_store::{NeedsHumanState, PersistedState, Timestamp, path_in};

use super::{Engine, SchedulerWork, instance_matches};

pub(crate) struct ActionJob {
    pub request: ActionRequest,
    pub cancelled: Arc<AtomicBool>,
}

pub(super) struct JobPlan {
    task: TaskConfig,
    data_dir: PathBuf,
    config_path: PathBuf,
    config_revision: String,
    cancelled: Arc<AtomicBool>,
    stop_reason: Option<&'static str>,
    execution_window_end: Option<Timestamp>,
}

impl JobPlan {
    fn new(loaded: &LoadedConfig, task: &TaskConfig) -> Self {
        Self {
            task: task.clone(),
            data_dir: loaded.data_dir.clone(),
            config_path: loaded.config_path.clone(),
            config_revision: loaded.revision.clone(),
            cancelled: Arc::new(AtomicBool::new(false)),
            stop_reason: None,
            execution_window_end: None,
        }
    }

    fn stop(&mut self, reason: &'static str) {
        self.stop_reason.get_or_insert(reason);
        self.cancelled.store(true, Ordering::Release);
    }

    fn in_window(&self, at: Timestamp) -> bool {
        !self.task.schedule.enabled || self.window_end(at).is_some()
    }

    fn execution_window_open(&self, at: Timestamp) -> bool {
        self.execution_window_end.is_none_or(|end| at < end) && self.in_window(at)
    }

    fn window_end(&self, at: Timestamp) -> Option<chrono::NaiveDateTime> {
        if !self.task.schedule.enabled {
            return None;
        }
        let local = at.datetime().with_timezone(&chrono::Local).naive_local();
        Schedule {
            windows: self.task.schedule.windows.clone(),
        }
        .active(local)
        .map(|window| window.end)
    }

    fn request(&self, run: &RunRecord, at: Timestamp) -> ActionRequest {
        let mut spec =
            TaskSpec::from_config_with_paths(&self.task, &self.data_dir, &self.config_path);
        if let Some(dir) = &run.log_dir {
            spec.logs.dir.clone_from(dir);
        }
        spec.instance.heartbeat = None;
        if matches!(run.trigger, TriggerSource::WindowEnter { .. }) {
            spec.instance.start_reason = StartReason::ScheduleStart;
        }
        if self.task.schedule.enabled {
            spec.instance.window_end = self.window_end(at).and_then(format_local_rfc3339);
        }
        let instance_id = next_instance_id(&run.task_id);
        let env = spec.instance_environment(&spec.instance, &instance_id);
        let action_phase = match run.phase {
            Phase::Prechecking => ActionPhase::Precheck,
            Phase::Executing => ActionPhase::Step,
            Phase::Verifying => ActionPhase::Verify,
            _ => unreachable!("只有活动阶段可以派发动作"),
        };
        ActionRequest {
            task_id: run.task_id.clone(),
            run_id: run.run_id.clone(),
            attempt: run.attempt,
            instance_id,
            parent_run_id: run.parent_run_id.clone(),
            trigger: matches!(run.trigger, TriggerSource::AfterServiceSuccess { .. })
                .then(|| run.trigger.clone()),
            action_phase,
            action: run.current_action.clone().expect("活动阶段必须有动作"),
            mode: run.mode,
            program: spec.program,
            args: spec.args,
            working_dir: spec.working_dir,
            env,
            logs: spec.logs,
            watch: spec.watch,
            timeout: Duration::from_millis(
                self.task.job.as_ref().expect("有效 job").phase_timeout_ms,
            ),
            context_dir: spec
                .instance
                .data_dir
                .expect("已解析数据目录")
                .join("runs")
                .join(&run.run_id)
                .join(run.attempt.to_string()),
        }
    }
}

fn execution_key(task: &TaskConfig) -> String {
    // 审查 R10：应包含所有会影响动作进程的字段（停止/端口/代理/日志），
    // 否则等待中的运行在改了这些之后会沿用旧触发、与显示不一致。
    // 这些子结构没有 `Serialize`（配置层刻意保持纯值类型），这里手工拼出
    // 稳定字符串：字段顺序固定、只取语义相关项。
    let mut build = String::new();
    build.push_str(if task.enabled { "1" } else { "0" });
    build.push('\u{1}');
    build.push_str(&task.command);
    build.push('\u{1}');
    build.push_str(&task.args.join("\u{2}"));
    build.push('\u{1}');
    build.push_str(&task.working_dir.to_string_lossy());
    build.push('\u{1}');
    for (key, value) in &task.env {
        build.push_str(key);
        build.push('=');
        build.push_str(value);
        build.push('\u{2}');
    }
    build.push('\u{1}');
    build.push_str(task.env_proxy.as_str());
    build.push('\u{1}');
    for port in &task.ports {
        build.push_str(&port.to_string());
        build.push(',');
    }
    build.push('\u{1}');
    if let Some(job) = &task.job {
        build.push_str(&job.precheck);
        build.push('\u{2}');
        build.push_str(&job.steps.join("\u{2}"));
        build.push('\u{2}');
        build.push_str(&job.verify);
        build.push('\u{2}');
        build.push_str(&job.phase_timeout_ms.to_string());
    }
    build.push('\u{1}');
    build.push_str(task.stop.method.as_str());
    build.push(',');
    build.push_str(&task.stop.grace_ms.to_string());
    build.push(',');
    build.push_str(&task.stop.timeout_ms.to_string());
    build.push('\u{1}');
    build.push_str(&task.logs.dir.to_string_lossy());
    build.push(',');
    build.push_str(task.logs.rotation.as_str());
    build.push('\u{1}');
    revision_of(build.as_bytes())
}

fn readiness_max_age(health: &HealthConfig) -> Option<Duration> {
    match health.kind {
        HealthKind::Heartbeat => health.max_age_ms.map(Duration::from_millis),
        HealthKind::Http => Some(Duration::from_millis(
            health.interval_ms + health.timeout_ms,
        )),
        HealthKind::Process => None,
    }
}

fn local_timestamp(local: chrono::NaiveDateTime) -> Option<Timestamp> {
    to_epoch_millis(local)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(Timestamp::new)
}

fn job_window_key(task: &TaskConfig, at: Timestamp) -> Option<String> {
    if !task.schedule.enabled {
        return None;
    }
    Schedule {
        windows: task.schedule.windows.clone(),
    }
    .window_key(at.datetime().with_timezone(&chrono::Local).naive_local())
}

fn job_config_stop_reason(loaded: &LoadedConfig, run: &RunRecord) -> Option<&'static str> {
    match loaded.config.task(&run.task_id) {
        None | Some(TaskConfig { enabled: false, .. }) => Some("cancelled(config_removed)"),
        Some(task)
            if task.kind != TaskKind::Job
                || task.job.is_none()
                || !loaded.is_task_valid(&task.id)
                || (run.phase == Phase::Queued
                    && (!matches_service_trigger(&run.trigger, task)
                        || (run.attempt == 1
                            && matches!(run.trigger, TriggerSource::AfterSuccess { .. })
                            && task.trigger.kind != TriggerKind::AfterSuccess)
                        || run
                            .execution_key
                            .as_ref()
                            .is_some_and(|key| *key != execution_key(task)))) =>
        {
            Some(if run.phase == Phase::Queued {
                "skipped(config_changed)"
            } else {
                "cancelled(config_changed)"
            })
        }
        _ => None,
    }
}

fn matches_service_trigger(trigger: &TriggerSource, task: &TaskConfig) -> bool {
    if let TriggerSource::AfterServiceSuccess {
        task_id, receipt, ..
    } = trigger
    {
        task.trigger.kind == TriggerKind::AfterServiceSuccess
            && task.trigger.task.as_deref() == Some(task_id)
            && task.trigger.event.as_deref() == Some(&receipt.event)
    } else {
        task.trigger.kind != TriggerKind::AfterServiceSuccess
    }
}

fn service_trigger(source: &str, receipt: &ServiceSuccess, task: &TaskConfig) -> TriggerSource {
    let mut deadline_at = receipt.expires_at;
    let mut window_key = None;
    let mut start_at = None;
    if task.schedule.enabled {
        let plan = Schedule {
            windows: task.schedule.windows.clone(),
        };
        let occurred = receipt
            .at
            .datetime()
            .with_timezone(&chrono::Local)
            .naive_local();
        // 固定选择服务事件发生时所在或之后的第一个窗口，重报或恢复不能改投下一个窗口。
        let window = plan.active(occurred).or_else(|| {
            plan.next_start(occurred)
                .and_then(|start| plan.active(start))
        });
        if let Some((window, start, end)) = window
            .and_then(|window| {
                Some((
                    window,
                    local_timestamp(window.start)?,
                    local_timestamp(window.end)?,
                ))
            })
            .filter(|(_, start, _)| *start < deadline_at)
        {
            window_key = Some(window.start.format("%Y-%m-%dT%H:%M").to_string());
            start_at = Some(start);
            deadline_at = deadline_at.min(end);
        } else {
            start_at = Some(deadline_at);
        }
    }
    TriggerSource::AfterServiceSuccess {
        task_id: source.to_owned(),
        receipt: receipt.clone(),
        window_key,
        start_at,
        deadline_at,
    }
}

fn queue_deadline(created_at: Timestamp, window_end: Option<Timestamp>) -> Timestamp {
    let next_day = created_at
        .datetime()
        .checked_add_signed(chrono::TimeDelta::hours(24))
        .unwrap_or(chrono::DateTime::<chrono::Utc>::MAX_UTC);
    let limit = Timestamp::new(next_day);
    window_end.map_or(limit, |end| end.min(limit))
}

#[derive(Debug, PartialEq, Eq)]
enum QueueDecision {
    Start(RunMode),
    Wait(WaitingReason, Option<Timestamp>),
    Expire,
}

struct QueueConditions {
    at: Timestamp,
    in_window: bool,
    ready: bool,
    slot: bool,
    day_mode: DayMode,
    night_end: Option<Timestamp>,
    stagger_until: Option<Timestamp>,
}

fn decide_queue(
    run: &RunRecord,
    policy: NightPolicy,
    conditions: QueueConditions,
) -> QueueDecision {
    use QueueDecision::{Expire, Start, Wait};
    use WaitingReason::{NightDeferred, WaitingReady, WaitingSlot, WaitingWindow};

    if run
        .deadline_at
        .is_some_and(|deadline| conditions.at >= deadline)
    {
        Expire
    } else if !conditions.in_window {
        Wait(WaitingWindow, None)
    } else if conditions.day_mode == DayMode::Night
        && policy == NightPolicy::Defer
        && !run.defer_override
    {
        Wait(NightDeferred, conditions.night_end)
    } else if !conditions.ready {
        Wait(WaitingReady, None)
    } else if !conditions.slot {
        Wait(WaitingSlot, None)
    } else if let Some(resume_at) = conditions
        .stagger_until
        .filter(|until| conditions.at < *until)
    {
        Wait(WaitingSlot, Some(resume_at))
    } else if conditions.day_mode == DayMode::Night && policy == NightPolicy::Defer {
        Start(RunMode::NightLight)
    } else {
        Start(RunMode::Normal)
    }
}

impl Engine {
    /// 测试/内部便捷入口：不带操作 ID 的手动运行。
    #[cfg(test)]
    pub(crate) fn run_task_manual(&mut self, task_id: &str) -> Result<RunRecord, IpcError> {
        self.run_task_manual_at(task_id, Timestamp::now())
    }

    /// 测试入口：在指定时刻做一次手动运行（不带操作 ID）。
    #[cfg(test)]
    pub(crate) fn run_task_manual_at(
        &mut self,
        task_id: &str,
        at: Timestamp,
    ) -> Result<RunRecord, IpcError> {
        self.run_task_manual_op_at(task_id, None, at)
    }

    /// 手动运行一次；`operation_id` 用于双击/IPC 重发的幂等去重（审查 R02）。
    ///
    /// 同一个 `operation_id` 在去重保留期内只创建一次运行：第二次调用返回已存在
    /// 的那次运行，不再排队。调用方（前端）每次真实点击生成新 id，重发沿用旧 id。
    pub(crate) fn run_task_manual_with_op(
        &mut self,
        task_id: &str,
        operation_id: Option<&str>,
    ) -> Result<RunRecord, IpcError> {
        self.run_task_manual_op_at(task_id, operation_id, Timestamp::now())
    }

    fn run_task_manual_op_at(
        &mut self,
        task_id: &str,
        operation_id: Option<&str>,
        at: Timestamp,
    ) -> Result<RunRecord, IpcError> {
        if let Some(task) = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.config.task(task_id))
            && task.trigger.kind == TriggerKind::AfterServiceSuccess
        {
            if let Some(run) = self.runs.values().find(|run| {
                run.task_id == task_id
                    && matches_service_trigger(&run.trigger, task)
                    && run.deadline_at.is_some_and(|deadline| at < deadline)
            }) {
                self.wake();
                return Ok(run.clone());
            }
            return Err(IpcError::with_task(
                "waiting_success",
                "请等待配置的上游业务成功回执",
                Some(task_id.to_owned()),
            ));
        }
        if let Some(op) = operation_id {
            let key = operation_key(task_id, op);
            // 活动运行：直接复用（含等待中/执行中）。
            if let Some(existing) = self
                .runs
                .values()
                .find(|run| run.operation_key.as_deref() == Some(key.as_str()))
            {
                tracing::info!(
                    event = "run.dedup",
                    task = %task_id,
                    run = %existing.run_id,
                    operation = %op,
                    "重复的运行请求复用已有运行"
                );
                return Ok(existing.clone());
            }
            // 已结束的运行：IPC 重发/双击不能生成第二次业务执行（审查 R02）。
            // 返回那次已关闭的运行（attempt 为最后一次），前端据此显示结果。
            if let Some(closed) = self
                .state
                .recent_runs
                .iter()
                .filter(|run| run.operation_key.as_deref() == Some(key.as_str()))
                .max_by_key(|run| run.attempt)
            {
                tracing::info!(
                    event = "run.dedup",
                    task = %task_id,
                    run = %closed.run_id,
                    operation = %op,
                    "重复的运行请求命中已结束运行，不再重新执行"
                );
                return Ok(closed.to_run_record());
            }
        }
        let plan = self.prepare_job(task_id)?;
        let sequence = self
            .run_seq
            .checked_add(1)
            .ok_or_else(|| IpcError::new("invalid_state", "运行编号已用尽"))?;
        let mut run = RunRecord::manual(format!("r{sequence}"), task_id.to_owned(), at);
        if let Some(op) = operation_id {
            run.operation_key = Some(operation_key(task_id, op));
        }
        self.initialize_queue(&mut run, &plan, at);
        self.commit_run_with(&run, |state| {
            if let Some(op) = operation_id {
                // 去重键随运行一起原子落盘；`prune_history` 按保留期淘汰。
                state.run_dedup.insert(operation_key(task_id, op), at);
            }
        })?;
        self.wake();
        Ok(run)
    }

    pub(crate) fn run_task_now(&mut self, run_id: &str) -> Result<RunRecord, IpcError> {
        let mut run = self
            .runs
            .get(run_id)
            .filter(|run| run.phase == Phase::Queued && !run.dispatched)
            .cloned()
            .ok_or_else(|| IpcError::new("invalid_run", format!("运行 {run_id} 当前不在等待中")))?;
        if self.job_recovery_pending {
            return Err(IpcError::new("state_save", "请等待运行状态恢复"));
        }
        if !run.defer_override && run.waiting_reason == Some(WaitingReason::NightDeferred) {
            run.defer_override = true;
            run.waiting_reason = Some(WaitingReason::Queued);
            run.resume_at = None;
            self.commit_run(&run)?;
            self.wake();
        }
        Ok(run)
    }

    pub(crate) fn retry_run(&mut self, run_id: &str) -> Result<RunRecord, IpcError> {
        let previous = self
            .state
            .recent_runs
            .iter()
            .filter(|run| run.run_id == run_id)
            .max_by_key(|run| run.attempt)
            .ok_or_else(|| IpcError::new("invalid_run", format!("找不到运行 {run_id}")))?;
        let plan = self.prepare_job(&previous.task_id)?;
        let at = Timestamp::now();
        if !matches_service_trigger(&previous.trigger, &plan.task)
            || matches!(&previous.trigger, TriggerSource::AfterServiceSuccess { deadline_at, window_key, .. }
                if at >= *deadline_at || job_window_key(&plan.task, at).as_ref() != window_key.as_ref())
        {
            return Err(IpcError::with_task(
                "waiting_success",
                "此运行的业务回执已过期或编排已更新",
                Some(previous.task_id.clone()),
            ));
        }
        if !plan.in_window(at) {
            return Err(IpcError::with_task(
                "outside_window",
                "请在任务运行时段内重试",
                Some(previous.task_id.clone()),
            ));
        }
        let mut run = previous
            .to_run_record()
            .retry_queued(at)
            .map_err(|_| IpcError::new("invalid_state", "只有失败或中断的运行可以重试"))?;
        self.initialize_queue(&mut run, &plan, at);
        // 审查 R09：人工处理标志留到前置检查通过后再解除（见 `submit_action_result`）。
        self.commit_run(&run)?;
        self.wake();
        Ok(run)
    }

    fn initialize_queue(&self, run: &mut RunRecord, plan: &JobPlan, at: Timestamp) {
        run.log_dir = Some(job_log_dir(&plan.task, &run.run_id, run.attempt));
        run.execution_key = Some(execution_key(&plan.task));
        let in_window = if let TriggerSource::AfterServiceSuccess {
            start_at,
            deadline_at,
            window_key,
            ..
        } = &run.trigger
        {
            run.deadline_at = Some(*deadline_at);
            if at >= *deadline_at || start_at.is_some_and(|start| start >= *deadline_at) {
                close_run(run, Outcome::Skipped, "skipped(expired)", at);
                return;
            }
            start_at.is_none_or(|start| at >= start)
                && job_window_key(&plan.task, at).as_ref() == window_key.as_ref()
        } else if !plan.in_window(at) {
            close_run(run, Outcome::Skipped, "skipped(window_closed)", at);
            return;
        } else {
            run.deadline_at = Some(queue_deadline(
                at,
                plan.window_end(at).and_then(local_timestamp),
            ));
            true
        };
        if let QueueDecision::Wait(reason, resume_at) = decide_queue(
            run,
            plan.task.night_policy,
            QueueConditions {
                at,
                in_window,
                ready: self.ready_ok(&run.task_id, Instant::now()),
                slot: self.day_mode == DayMode::Normal || self.active_job_count() == 0,
                day_mode: self.day_mode,
                night_end: self.night_next_boundary.and_then(local_timestamp),
                stagger_until: None,
            },
        ) {
            if reason == WaitingReason::NightDeferred {
                // 审查 R11：入队时就把延期身份写成 sticky 标志，日间错峰只读它。
                run.night_deferred = true;
            }
            run.waiting_reason = Some(reason);
            run.resume_at = resume_at.or_else(|| service_window_start(run, at));
        }
    }

    fn active_job_count(&self) -> usize {
        self.runs
            .values()
            .filter(|run| run.phase != Phase::Queued)
            .count()
    }

    pub(super) fn ready_ok(&self, task_id: &str, now: Instant) -> bool {
        let Some(loaded) = &self.loaded else {
            return true;
        };
        let Some(service) = loaded.relations.requires.get(task_id) else {
            return true;
        };
        let signal = self
            .supervisors
            .get(service)
            .and_then(|supervisor| supervisor.ready_probe.as_ref())
            .and_then(|probe| probe.workflow_ready);
        self.service_ready(service, now)
            && if loaded
                .config
                .task(task_id)
                .is_some_and(|task| task.kind == TaskKind::Service)
            {
                signal == Some(true)
            } else {
                signal != Some(false)
            }
    }

    pub(super) fn service_ready(&self, task_id: &str, now: Instant) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        let Some(task) = loaded.config.task(task_id) else {
            return false;
        };
        let Some(supervisor) = self.supervisors.get(task_id) else {
            return false;
        };
        if !task.enabled
            || !loaded.is_task_valid(task_id)
            || task.kind != TaskKind::Service
            || self.power.is_suspended()
            || self.power_wiring.is_suspended()
            || supervisor.machine.status() != RestartStatus::Running
            || supervisor.machine.needs_human().is_some()
            || self
                .state
                .task(task_id)
                .is_some_and(|state| state.needs_human.active)
            || supervisor.pending_stop.is_some()
            || supervisor.stop_cause.is_some()
        {
            return false;
        }
        readiness_max_age(&task.health).is_some_and(|max_age| {
            supervisor.ready_probe.as_ref().is_some_and(|probe| {
                probe.is_fresh(
                    supervisor.instance_id.as_deref(),
                    self.power_stamp(),
                    now,
                    max_age,
                )
            })
        }) && self.runtimes.get(task_id).is_some_and(|runtime| {
            let instance = runtime.snapshot();
            instance.status == TaskStatus::Running
                && instance.pid.is_some()
                && instance_matches(
                    supervisor.instance_id.as_deref(),
                    instance.instance_id.as_deref(),
                )
        })
    }

    pub(crate) fn cancel_run(&mut self, run_id: &str) -> Result<RunRecord, IpcError> {
        let mut run =
            self.runs.get(run_id).cloned().ok_or_else(|| {
                IpcError::new("invalid_run", format!("运行 {run_id} 当前不可取消"))
            })?;
        if self.job_recovery_pending {
            return Err(IpcError::new("state_save", "请等待运行状态恢复"));
        }
        self.cancel_requested.insert(run_id.to_owned());
        if let Some(plan) = self.run_plans.get(&run.run_id) {
            plan.cancelled.store(true, Ordering::Release);
        }
        if run.dispatched {
            // 审查 R15：取消意图必须**先落盘**。否则“已受理取消 → 进程退出前崩溃”
            // 恢复后只能显示 interrupted，用户会误以为取消没生效。
            run.cancel_requested = true;
            self.commit_run(&run)?;
        } else {
            close_run(
                &mut run,
                Outcome::Cancelled,
                "cancelled(user)",
                Timestamp::now(),
            );
            self.commit_run(&run)?;
        }
        self.wake();
        Ok(run)
    }

    fn prepare_job(&self, task_id: &str) -> Result<JobPlan, IpcError> {
        let error = |stage, message| IpcError::with_task(stage, message, Some(task_id.to_owned()));
        if self.shutdown_started() {
            return Err(error("invalid_state", "应用正在退出"));
        }
        let loaded = self
            .loaded
            .as_ref()
            .ok_or_else(|| error("config", "配置尚未成功加载"))?;
        let task = loaded
            .config
            .task(task_id)
            .ok_or_else(|| self.unknown_task_error(task_id))?;
        if task.kind != TaskKind::Job
            || task.job.is_none()
            || !loaded.is_task_valid(task_id)
            || !task.enabled
        {
            return Err(error("invalid_task", "只有有效且启用的一次性任务可以运行"));
        }
        if self.job_recovery_pending || !self.job_store_matches(loaded) {
            return Err(error("state_save", "请等待任务状态目录切换或恢复"));
        }
        if self.task_has_job(task_id)
            || self.gate.is_in_flight(task_id)
            || self
                .runtimes
                .get(task_id)
                .is_some_and(|runtime| runtime.status() != TaskStatus::Stopped)
        {
            return Err(error("invalid_state", "任务已有运行正在处理"));
        }
        Ok(JobPlan::new(loaded, task))
    }

    pub(super) fn task_has_job(&self, task_id: &str) -> bool {
        self.runs.values().any(|run| run.task_id == task_id)
    }

    fn save_job_state(&self, state: &PersistedState) -> Result<(), IpcError> {
        if let Some(store) = &self.state_store {
            // 交给后台写线程并等确认：磁盘 I/O 不占 Engine 锁（审查 R01）。
            self.state_writer
                .save_blocking(store.clone(), state.clone())
                .map(|_| ())
                .map_err(|message| IpcError::new("state_save", message))?;
        } else if !cfg!(test) {
            return Err(IpcError::new("state_save", "任务状态目录不可用"));
        }
        Ok(())
    }

    fn commit_run(&mut self, run: &RunRecord) -> Result<(), IpcError> {
        self.commit_run_with(run, |_| {})
    }

    fn commit_run_with(
        &mut self,
        run: &RunRecord,
        update: impl FnOnce(&mut PersistedState),
    ) -> Result<(), IpcError> {
        let mut state = self.state.clone();
        state.run_seq = self
            .run_seq
            .max(run_sequence(&run.run_id).unwrap_or_default());
        state.record_run(run);
        update(&mut state);
        self.commit_job_state(state, std::slice::from_ref(run))
    }

    fn commit_job_state(
        &mut self,
        state: PersistedState,
        runs: &[RunRecord],
    ) -> Result<(), IpcError> {
        self.save_job_state(&state)?;
        self.run_seq = state.run_seq;
        self.state = state;
        for run in runs {
            self.publish_run(run);
        }
        Ok(())
    }

    fn publish_run(&mut self, run: &RunRecord) {
        self.job_save_errors.remove(&run.run_id);
        let newly_queued = !self.runs.contains_key(&run.run_id);
        if run.phase == Phase::Closed {
            self.runs.remove(&run.run_id);
            self.run_plans.remove(&run.run_id);
            self.cancel_requested.remove(&run.run_id);
        } else {
            self.runs.insert(run.run_id.clone(), run.clone());
            if newly_queued
                && run.phase == Phase::Queued
                && let Some(loaded) = &self.loaded
                && let Some(task) = loaded.config.task(&run.task_id)
            {
                self.run_plans
                    .insert(run.run_id.clone(), JobPlan::new(loaded, task));
            }
        }
        if run.phase != Phase::Queued || newly_queued {
            log_run(run);
        }
    }

    fn stage_automatic_run(
        &self,
        state: &mut PersistedState,
        loaded: &LoadedConfig,
        task: &TaskConfig,
        trigger: TriggerSource,
        at: Timestamp,
    ) -> Result<RunRecord, IpcError> {
        let sequence = state
            .run_seq
            .checked_add(1)
            .ok_or_else(|| IpcError::new("state_save", "运行编号已用尽"))?;
        let mut run = RunRecord::queued(format!("r{sequence}"), task.id.clone(), trigger, at);
        if !task.enabled {
            close_run(&mut run, Outcome::Skipped, "skipped(disabled)", at);
        } else if !loaded.is_task_valid(&task.id) {
            close_run(&mut run, Outcome::Skipped, "skipped(invalid_task)", at);
        } else if !self.job_store_matches(loaded) {
            close_run(&mut run, Outcome::Skipped, "skipped(config_changed)", at);
        } else if let TriggerSource::WindowEnter { window_key } = &run.trigger
            && job_window_key(task, at).as_ref() != Some(window_key)
        {
            close_run(&mut run, Outcome::Skipped, "skipped(window_closed)", at);
        } else {
            self.initialize_queue(&mut run, &JobPlan::new(loaded, task), at);
            if run.phase == Phase::Queued && !self.job_auto_permitted(task, at) {
                close_run(
                    &mut run,
                    Outcome::Skipped,
                    "skipped(automatic_suppressed)",
                    at,
                );
            }
        }
        state.run_seq = sequence;
        state.record_run(&run);
        Ok(run)
    }

    fn stage_downstreams(
        &self,
        state: &mut PersistedState,
        parent: &RunRecord,
        at: Timestamp,
    ) -> Result<Vec<RunRecord>, IpcError> {
        // 审查 R03：没有有效配置时（显式 reload 遇到结构错误）不能静默丢弃父成功
        // 对应的下游。这里给出明确失败，让调用方保留父结果并重试，而不是当成
        // “没有下游”提交成功。
        let Some(loaded) = &self.loaded else {
            return Err(IpcError::new(
                "config",
                "配置当前不可用，无法派生上游成功后的一次性任务；请修复配置后重试",
            ));
        };
        let Some(ids) = loaded.relations.downstreams.get(&parent.task_id) else {
            return Ok(Vec::new());
        };
        // 审查 R03：运行中切换数据目录时，旧库里的父成功不能写进新库形成“假成功”。
        // 关系与入队使用父运行提交那一刻的有效配置（`JobPlan` 持有），状态库根
        // 必须与它一致；不一致就拒绝提交，保留父结果待人工处理。
        if !self.job_store_matches(loaded) {
            return Err(IpcError::new(
                "state_save",
                "运行状态目录正在切换，暂不能派生下游任务；请稍后重试",
            ));
        }
        let mut children = Vec::with_capacity(ids.len());
        for id in ids {
            let key = format!("{}:{id}", parent.run_id);
            if state.run_dedup.contains_key(&key) {
                continue;
            }
            let task = loaded.config.task(id).expect("关系索引引用配置中的任务");
            children.push(self.stage_automatic_run(
                state,
                loaded,
                task,
                TriggerSource::AfterSuccess {
                    parent_run_id: parent.run_id.clone(),
                },
                at,
            )?);
            state.run_dedup.insert(key, at);
        }
        Ok(children)
    }

    fn job_auto_permitted(&self, task: &TaskConfig, at: Timestamp) -> bool {
        self.auto_start_permitted(&task.id, false)
            && !self.state.task(&task.id).is_some_and(|state| {
                state.schedule_suppressed.is_some()
                    && state.schedule_suppressed == job_window_key(task, at)
            })
    }

    fn window_job_work(&mut self, at: Timestamp, work: &mut SchedulerWork) {
        let Some(loaded) = &self.loaded else { return };
        if !self.job_store_matches(loaded) {
            return;
        }
        // 已观察到的请求在保存失败后保留，重试时重新检查是否仍在原窗口。
        let mut requests = std::mem::take(&mut self.pending_window_triggers);
        for request in loaded
            .config
            .tasks
            .iter()
            .filter(|task| {
                task.kind == TaskKind::Job
                    && task.trigger.kind == TriggerKind::WindowEnter
                    && task.enabled
                    && loaded.is_task_valid(&task.id)
            })
            .filter_map(|task| {
                job_window_key(task, at).map(|window_key| (task.id.clone(), window_key))
            })
        {
            let (task_id, window_key) = &request;
            if !self
                .state
                .consumed_windows
                .contains_key(&format!("{task_id}:{window_key}"))
                && !requests.contains(&request)
            {
                requests.push(request);
            }
        }
        for (task_id, window_key) in requests {
            let key = format!("{task_id}:{window_key}");
            if self.state.consumed_windows.contains_key(&key) {
                continue;
            }
            let loaded = self.loaded.as_ref().expect("已检查配置");
            let Some(task) = loaded.config.task(&task_id).filter(|task| {
                task.kind == TaskKind::Job && task.trigger.kind == TriggerKind::WindowEnter
            }) else {
                self.job_save_errors.remove(&key);
                continue;
            };
            let mut state = self.state.clone();
            state.run_seq = self.run_seq;
            let result = self
                .stage_automatic_run(
                    &mut state,
                    loaded,
                    task,
                    TriggerSource::WindowEnter {
                        window_key: window_key.clone(),
                    },
                    at,
                )
                .and_then(|run| {
                    state.consumed_windows.insert(key.clone(), at);
                    self.commit_job_state(state, &[run])
                });
            match result {
                Ok(()) => {
                    self.job_save_errors.remove(&key);
                    work.changed = true;
                }
                Err(error) => {
                    self.pending_window_triggers.push((task_id, window_key));
                    if self.job_save_errors.insert(key) {
                        report_state_error(&error);
                        work.changed = true;
                    }
                }
            }
        }
    }

    fn job_store_matches(&self, loaded: &LoadedConfig) -> bool {
        self.state_store
            .as_ref()
            .is_none_or(|store| store.path() == path_in(&loaded.data_dir))
    }

    fn service_success_work(&mut self, at: Timestamp, work: &mut SchedulerWork) {
        let Some(loaded) = &self.loaded else { return };
        if loaded.relations.service_downstreams.is_empty() || !self.job_store_matches(loaded) {
            return;
        }
        let now = Instant::now();
        let mut state = None;
        let mut runs = Vec::new();
        for (source, children) in &loaded.relations.service_downstreams {
            let Some(receipt) = self
                .supervisors
                .get(source)
                .and_then(|supervisor| supervisor.ready_probe.as_ref())
                .and_then(|probe| probe.success.as_ref())
                .filter(|receipt| receipt.valid_at(at) && self.service_ready(source, now))
            else {
                continue;
            };
            for id in children {
                let task = loaded.config.task(id).expect("关系索引引用现有任务");
                if task.trigger.event.as_deref() != Some(&receipt.event)
                    || !loaded.is_task_valid(id)
                {
                    continue;
                }
                let key = format!(
                    "service_receipt:{source}:{}:{}:{id}",
                    receipt.event, receipt.id
                );
                let dedup = &state.as_ref().unwrap_or(&self.state).run_dedup;
                if dedup.contains_key(&key) {
                    continue;
                }
                let trigger = service_trigger(source, receipt, task);
                let window = match &trigger {
                    TriggerSource::AfterServiceSuccess { window_key, .. } => window_key
                        .as_ref()
                        .map(|window| format!("service_window:{id}:{window}")),
                    _ => unreachable!(),
                };
                if window
                    .as_ref()
                    .is_some_and(|window| dedup.contains_key(window))
                {
                    state
                        .get_or_insert_with(|| self.state.clone())
                        .run_dedup
                        .insert(key, at);
                    continue;
                }
                let state = state.get_or_insert_with(|| self.state.clone());
                let run = match self.stage_automatic_run(state, loaded, task, trigger, at) {
                    Ok(run) => run,
                    Err(error) => {
                        report_state_error(&error);
                        return;
                    }
                };
                state.run_dedup.insert(key, at);
                if let Some(window) = window {
                    state.run_dedup.insert(window, at);
                }
                runs.push(run);
            }
        }
        if let Some(state) = state {
            match self.commit_job_state(state, &runs) {
                Ok(()) => work.changed = true,
                Err(error) => report_state_error(&error),
            }
        }
    }

    pub(super) fn restore_jobs(&mut self, at: Timestamp) {
        for (task_id, window_key) in self.pending_window_triggers.drain(..) {
            self.job_save_errors
                .remove(&format!("{task_id}:{window_key}"));
        }
        self.runs = self.state.runs.clone().into_iter().collect();
        self.run_seq = self
            .runs
            .keys()
            .map(String::as_str)
            .chain(self.state.recent_runs.iter().map(|run| run.run_id.as_str()))
            .filter_map(run_sequence)
            .max()
            .unwrap_or_default()
            .max(self.state.run_seq)
            .max(self.run_seq);
        self.job_recovery_pending = true;
        self.recover_interrupted_jobs(at);
    }

    fn recover_interrupted_jobs(&mut self, at: Timestamp) -> bool {
        let interrupted: Vec<_> = self
            .runs
            .values()
            .filter(|run| run.phase != Phase::Queued || run.dispatched)
            .cloned()
            .map(|mut run| {
                // 非法的 queued + dispatched 组合按已派发处理。
                if run.phase == Phase::Closed && run.close.is_some() {
                    return run;
                }
                if matches!(run.phase, Phase::Queued | Phase::Closed) {
                    run.phase = Phase::Prechecking;
                }
                // 审查 R15：取消意图已落盘时按“已取消”恢复，而不是让人误以为
                // 取消没生效（用户已明确不需要这次工作）。
                if run.cancel_requested {
                    close_run(&mut run, Outcome::Cancelled, "cancelled(user)", at);
                } else {
                    close_run(&mut run, Outcome::Interrupted, "interrupted", at);
                }
                run
            })
            .collect();
        if interrupted.is_empty() {
            self.job_recovery_pending = false;
            return false;
        }
        let mut state = self.state.clone();
        state.run_seq = self.run_seq;
        for run in &interrupted {
            state.record_run(run);
        }
        if let Err(error) = self.save_job_state(&state) {
            report_state_error(&error);
            return false;
        }
        self.state = state;
        for run in interrupted {
            self.runs.remove(&run.run_id);
            log_run(&run);
        }
        self.job_recovery_pending = false;
        true
    }

    pub(super) fn stop_jobs_for_shutdown(&mut self) {
        for plan in self.run_plans.values_mut() {
            plan.stop("interrupted");
        }
    }

    pub(super) fn reconcile_jobs(&mut self) {
        let Some(loaded) = &self.loaded else { return };
        for (run_id, plan) in &mut self.run_plans {
            let run = &self.runs[run_id];
            if let Some(reason) = job_config_stop_reason(loaded, run) {
                plan.stop(reason);
            } else if run.phase == Phase::Queued {
                if loaded.data_dir != plan.data_dir {
                    plan.stop("skipped(config_changed)");
                } else if plan.stop_reason.is_none() {
                    *plan = JobPlan::new(
                        loaded,
                        loaded.config.task(&run.task_id).expect("已检查任务"),
                    );
                }
            }
        }
    }

    pub(super) fn job_work(&mut self, at: Timestamp, work: &mut SchedulerWork) {
        let now_ms = at.datetime().timestamp_millis();
        work.changed |= self.snapshot.tasks.iter().any(|task| {
            if task.kind != "job" || !task.schedule.enabled {
                return false;
            }
            let boundary = if task.schedule.in_window {
                task.schedule.next_end_at
            } else {
                task.schedule.next_start_at
            };
            boundary.is_some_and(|boundary| now_ms >= boundary)
        });
        if self.job_recovery_pending {
            work.changed |= self.recover_interrupted_jobs(at);
            if self.job_recovery_pending {
                return;
            }
        }
        let pending: Vec<_> = self.pending_action_results.values().cloned().collect();
        for (job, result, finished_at) in pending {
            work.changed |= self.submit_action_result(job, result, finished_at, at);
        }
        self.window_job_work(at, work);
        self.service_success_work(at, work);

        let mut runs: Vec<_> = self.runs.values().cloned().collect();
        runs.sort_by_key(|run| (run_sequence(&run.run_id), run.created_at));
        let mut active_tasks: std::collections::HashSet<_> = runs
            .iter()
            .filter(|run| run.phase != Phase::Queued)
            .map(|run| run.task_id.clone())
            .collect();
        let stagger = self
            .loaded
            .as_ref()
            .map_or(0, |loaded| loaded.config.supervisor.start_stagger_ms);
        let night_end = self.night_next_boundary.and_then(local_timestamp);
        let mono_now = Instant::now();
        for mut run in runs {
            let (ready, slot_available, auto_permitted) = if run.phase == Phase::Queued {
                (
                    self.ready_ok(&run.task_id, mono_now),
                    !self.gate.is_in_flight(&run.task_id)
                        && self
                            .runtimes
                            .get(&run.task_id)
                            .is_none_or(|runtime| runtime.status() == TaskStatus::Stopped),
                    run.attempt > 1
                        || matches!(run.trigger, TriggerSource::Manual)
                        || self
                            .loaded
                            .as_ref()
                            .and_then(|loaded| loaded.config.task(&run.task_id))
                            .is_some_and(|task| self.job_auto_permitted(task, at)),
                )
            } else {
                (true, true, true)
            };
            let id = &run.run_id;
            if !self.run_plans.contains_key(id) {
                let Some(loaded) = &self.loaded else { continue };
                let stop = job_config_stop_reason(loaded, &run).or_else(|| {
                    (!self.job_store_matches(loaded)).then_some("skipped(config_changed)")
                });
                if let Some(reason) = stop {
                    close_run(&mut run, stopped_outcome(reason), reason, at);
                    self.try_commit_job(&run, work);
                    continue;
                }
                let task = loaded.config.task(&run.task_id).expect("已检查任务");
                self.run_plans
                    .insert(id.clone(), JobPlan::new(loaded, task));
            }
            let plan = self.run_plans.get_mut(id).expect("已检查执行计划");
            if run.phase != Phase::Queued && !plan.execution_window_open(at) {
                plan.stop("cancelled(window_ended)");
            }
            if run.dispatched {
                continue;
            }
            if let Some(reason) = plan.stop_reason {
                let was_active = run.phase != Phase::Queued;
                close_run(&mut run, stopped_outcome(reason), reason, at);
                if self.try_commit_job(&run, work) && was_active {
                    active_tasks.remove(&run.task_id);
                }
                continue;
            }
            let mut resumed = false;
            let mut execution_window_end = plan.execution_window_end;
            if run.phase == Phase::Queued {
                if self.loaded.is_none() {
                    continue;
                }
                if !auto_permitted {
                    close_run(
                        &mut run,
                        Outcome::Skipped,
                        "skipped(automatic_suppressed)",
                        at,
                    );
                    self.try_commit_job(&run, work);
                    continue;
                }
                let previous = run.clone();
                if run.execution_key.is_none() {
                    run.execution_key = Some(execution_key(&plan.task));
                }
                let window_end = plan.window_end(at);
                let in_window = if let TriggerSource::AfterServiceSuccess {
                    start_at,
                    deadline_at,
                    window_key,
                    ..
                } = &run.trigger
                {
                    run.deadline_at = Some(*deadline_at);
                    start_at.is_none_or(|start| at >= start)
                        && job_window_key(&plan.task, at).as_ref() == window_key.as_ref()
                } else {
                    let current_deadline =
                        queue_deadline(run.created_at, window_end.and_then(local_timestamp));
                    let deadline = run.deadline_at.unwrap_or_else(|| {
                        queue_deadline(
                            run.created_at,
                            plan.window_end(run.created_at).and_then(local_timestamp),
                        )
                    });
                    run.deadline_at = Some(deadline.min(current_deadline));
                    !plan.task.schedule.enabled || window_end.is_some()
                };
                // 审查 R11：延期身份是 sticky 标志，只靠 `waiting_reason` 会在
                // “延期 → 等就绪/等名额”的中间状态里丢掉错峰身份。
                resumed = self.day_mode == DayMode::Normal
                    && !run.defer_override
                    && (run.night_deferred
                        || run.waiting_reason == Some(WaitingReason::NightDeferred)
                        || (run.waiting_reason == Some(WaitingReason::WaitingSlot)
                            && run.resume_at.is_some()));
                let stagger_until = self.next_deferred_job_start_at.filter(|_| resumed);
                let slot = slot_available
                    && !active_tasks.contains(&run.task_id)
                    && (self.day_mode == DayMode::Normal || active_tasks.is_empty());
                match decide_queue(
                    &run,
                    plan.task.night_policy,
                    QueueConditions {
                        at,
                        in_window,
                        ready,
                        slot,
                        day_mode: self.day_mode,
                        night_end,
                        stagger_until,
                    },
                ) {
                    QueueDecision::Expire => {
                        close_run(&mut run, Outcome::Skipped, "skipped(expired)", at);
                        self.try_commit_job(&run, work);
                        continue;
                    }
                    QueueDecision::Wait(reason, resume_at) => {
                        // 审查 R11：进入夜间延期时记 sticky 标志；日间错峰只读它，
                        // 不再依赖瞬时 `waiting_reason`。
                        if reason == WaitingReason::NightDeferred {
                            run.night_deferred = true;
                        }
                        run.waiting_reason = Some(reason);
                        run.resume_at = resume_at.or_else(|| service_window_start(&run, at));
                        if run != previous {
                            self.try_commit_job(&run, work);
                        }
                        continue;
                    }
                    QueueDecision::Start(mode) => run.mode = mode,
                }
                execution_window_end = window_end.and_then(local_timestamp);
                run.config_revision = Some(plan.config_revision.clone());
                let action = plan.task.job.as_ref().expect("有效 job").precheck.clone();
                advance(&mut run, RunEvent::BeginPrecheck { action, at }).expect("queued");
            }
            run.log_dir = Some(job_log_dir(&plan.task, &run.run_id, run.attempt));
            let request = plan.request(&run, at);
            let cancelled = Arc::clone(&plan.cancelled);
            run.dispatched = true;
            run.last_instance_id = Some(request.instance_id.clone());
            if self.try_commit_job(&run, work) {
                self.run_plans
                    .get_mut(&run.run_id)
                    .expect("已提交执行计划")
                    .execution_window_end = execution_window_end;
                active_tasks.insert(run.task_id.clone());
                if resumed {
                    self.next_deferred_job_start_at = Some(Timestamp::new(
                        at.datetime() + chrono::TimeDelta::milliseconds(stagger as i64),
                    ));
                }
                work.actions
                    .push(Arc::new(ActionJob { request, cancelled }));
            }
        }
    }

    fn try_commit_job(&mut self, run: &RunRecord, work: &mut SchedulerWork) -> bool {
        match self.commit_run(run) {
            Ok(()) => {
                work.changed = true;
                true
            }
            Err(error) => {
                if self.job_save_errors.insert(run.run_id.clone()) {
                    report_state_error(&error);
                    work.changed = true;
                }
                false
            }
        }
    }

    #[cfg(test)]
    fn apply_action_result(
        &mut self,
        job: Arc<ActionJob>,
        result: ActionResult,
        at: Timestamp,
    ) -> bool {
        self.submit_action_result(job, result, at, at)
    }

    pub(super) fn submit_action_result(
        &mut self,
        job: Arc<ActionJob>,
        result: ActionResult,
        at: Timestamp,
        committed_at: Timestamp,
    ) -> bool {
        let request = &job.request;
        let id = &request.run_id;
        let Some(mut run) = self
            .runs
            .get(id)
            .filter(|run| {
                run.dispatched
                    && run.attempt == request.attempt
                    && run.task_id == request.task_id
                    && run.last_instance_id.as_deref() == Some(&request.instance_id)
                    && run.current_action.as_deref() == Some(&request.action)
            })
            .cloned()
        else {
            return false;
        };
        let plan = self.run_plans.get(id).expect("派发动作有执行计划");
        let stop = if self.cancel_requested.contains(id) {
            Some("cancelled(user)")
        } else {
            plan.stop_reason
                .or_else(|| (!plan.execution_window_open(at)).then_some("cancelled(window_ended)"))
        };
        let event = if let Some(reason) = stop {
            let outcome = if reason == "interrupted" {
                Outcome::Interrupted
            } else {
                Outcome::Cancelled
            };
            let mut close = RunClose::new(outcome, reason, at);
            close.message = close_message(reason);
            close.exit_code = result.exit_code;
            if outcome == Outcome::Interrupted {
                close.failed_action.clone_from(&run.current_action);
            }
            RunEvent::Close(close)
        } else {
            action_event(&run, &result, plan.task.job.as_ref().expect("有效 job"), at)
        };
        let phase = run.phase;
        if let Err(error) = advance(&mut run, event) {
            tracing::warn!(run = %id, ?error, "动作结果与运行阶段不匹配");
            return false;
        }
        // 审查 R09：人工处理标志在**前置检查通过**后才解除（契约 §2），
        // 而不是重试入队时就清掉——否则等待就绪/名额期间用户会以为已处理完。
        let precheck_passed = phase == Phase::Prechecking
            && !run.dispatched
            && run.phase == Phase::Executing
            && result.phase_ok;
        run.action_results.push(crate::job::state::RunActionResult {
            phase,
            action: request.action.clone(),
            at,
            outcome: run
                .close
                .as_ref()
                .map_or(Outcome::Succeeded, |close| close.outcome),
            summary: run.close.as_ref().map_or_else(
                || {
                    result
                        .receipt
                        .as_ref()
                        .and_then(|receipt| receipt.summary.clone())
                },
                |close| close.message.clone(),
            ),
        });
        let mut state = self.state.clone();
        state.run_seq = self.run_seq;
        state.record_run(&run);
        if let Some(close) = &run.close
            && close.reason == "needs_human"
        {
            state.task_mut(&run.task_id).needs_human = NeedsHumanState {
                active: true,
                source: Some("job".into()),
                message: close.message.clone(),
                since: Some(at),
            };
        }
        // 审查 R09：前置检查通过才解除人工处理标志（与契约 §2 一致）。
        if precheck_passed {
            state.task_mut(&run.task_id).needs_human = NeedsHumanState::default();
        }
        // 只有匹配当前已派发动作的回执能到达这里；成功提交后该父 run 即移出活动表。
        let committed = (|| {
            let mut batch = vec![run.clone()];
            if run
                .close
                .as_ref()
                .is_some_and(|close| close.outcome == Outcome::Succeeded)
            {
                batch.extend(self.stage_downstreams(&mut state, &run, committed_at)?);
            }
            self.commit_job_state(state, &batch)
        })();
        if let Err(error) = committed {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.pending_action_results.entry(run.run_id.clone())
            {
                report_state_error(&error);
                entry.insert((job, result, at));
                return true;
            }
            return false;
        }
        self.pending_action_results.remove(&run.run_id);
        // 审查 R12：成功/跳过要清掉该任务的“运行失败”告警，否则下一次失败
        // 会因为节流一直被抑制，用户看不到新的告警。
        if run
            .close
            .as_ref()
            .is_some_and(|close| matches!(close.outcome, Outcome::Succeeded | Outcome::Skipped))
        {
            self.notifications
                .clear(&run.task_id, NotificationKind::JobFailed);
        }
        if let Some(close) = &run.close
            && close.outcome == Outcome::Failed
        {
            let kind = if close.reason == "needs_human" {
                NotificationKind::NeedsHuman
            } else {
                NotificationKind::JobFailed
            };
            let detail = close.message.as_deref().unwrap_or(&close.reason);
            self.raise_notification(
                &run.task_id,
                kind,
                format!(
                    "{}：{detail}。请打开任务页查看本次运行。",
                    self.task_name(&run.task_id)
                ),
            );
        }
        self.wake();
        true
    }

    pub(crate) fn job_log_directory(&self, task_id: &str) -> Option<PathBuf> {
        let task = self.loaded.as_ref()?.config.task(task_id)?;
        if task.kind != TaskKind::Job {
            return None;
        }
        let active = self
            .runs
            .values()
            .filter(|run| run.task_id == task_id)
            .min_by_key(|run| job_display_order(run));
        if let Some(run) = active {
            let task = self
                .run_plans
                .get(&run.run_id)
                .map_or(task, |plan| &plan.task);
            return Some(job_log_dir(task, &run.run_id, run.attempt));
        }
        let recent = self
            .state
            .recent_runs
            .iter()
            .find(|run| run.task_id == task_id)?;
        Some(job_log_dir(task, &recent.run_id, recent.attempt))
    }

    pub(super) fn project_jobs(&mut self) {
        let at = Timestamp::now();
        for task in self
            .snapshot
            .tasks
            .iter_mut()
            .filter(|task| task.kind == "job")
        {
            let active = self
                .runs
                .values()
                .filter(|run| run.task_id == task.id)
                .min_by_key(|run| job_display_order(run));
            let recent = self
                .state
                .recent_runs
                .iter()
                .find(|run| run.task_id == task.id);
            let last = recent.map(|run| run.to_run_record());
            let run = active.or(last.as_ref());
            task.run = run.map(|run| {
                let mut view = RunView::capture(run, task.supervisor.needs_human.active);
                if let Some(parent_id) = &run.parent_run_id {
                    view.trigger.task = self
                        .state
                        .recent_runs
                        .iter()
                        .find(|parent| parent.run_id == *parent_id)
                        .map(|parent| parent.task_id.clone());
                }
                view
            });
            task.last_close = last
                .as_ref()
                .and_then(|run| run.close.as_ref())
                .map(crate::snapshot::RunCloseView::capture);
            let mut can_retry = task.valid
                && task.enabled
                && !self.shutting_down
                && !self.job_recovery_pending
                && !self.gate.is_in_flight(&task.id)
                && self
                    .runtimes
                    .get(&task.id)
                    .is_none_or(|runtime| runtime.status() == TaskStatus::Stopped);
            if let Some(loaded) = &self.loaded {
                can_retry &= self
                    .state_store
                    .as_ref()
                    .is_none_or(|store| store.path() == path_in(&loaded.data_dir));
            }
            let waiting_window = task.schedule.enabled && !task.schedule.in_window;
            if let Some(loaded_task) = self
                .loaded
                .as_ref()
                .and_then(|loaded| loaded.config.task(&task.id))
            {
                can_retry &= last.as_ref().is_none_or(|run|
                    matches_service_trigger(&run.trigger, loaded_task)
                        && !matches!(&run.trigger, TriggerSource::AfterServiceSuccess { deadline_at, window_key, .. }
                            if at >= *deadline_at || job_window_key(loaded_task, at).as_ref() != window_key.as_ref())
                );
            }
            if let Some(view) = &mut task.run
                && let Some(run) = active
            {
                if self.pending_action_results.contains_key(&run.run_id)
                    || self.job_save_errors.contains(&run.run_id)
                    || self.job_recovery_pending
                {
                    view.status_message = Some("保存运行状态失败，正在重试".to_owned());
                } else if self.cancel_requested.contains(&run.run_id) {
                    view.status_message = Some("正在取消".to_owned());
                }
            }
            project_job_actions(
                task,
                active,
                can_retry,
                !self.job_recovery_pending,
                waiting_window,
                &self.cancel_requested,
            );
        }
    }
}

fn project_job_actions(
    task: &mut TaskSnapshot,
    active: Option<&RunRecord>,
    can_start: bool,
    can_update_run: bool,
    waiting_window: bool,
    cancellations: &std::collections::HashSet<String>,
) {
    let outcome = task
        .run
        .as_ref()
        .and_then(|run| run.close.as_ref())
        .map(|close| close.outcome);
    task.display_status = job_display_status(
        task.valid,
        task.enabled,
        active.map(|run| run.phase),
        outcome,
    )
    .to_owned();
    task.allowed_actions = AllowedActions {
        run: active.is_none()
            && can_start
            && task.trigger.kind != TriggerKind::AfterServiceSuccess.as_str(),
        run_now: active.is_some_and(|run| {
            run.phase == Phase::Queued
                && run.waiting_reason == Some(WaitingReason::NightDeferred)
                && !run.defer_override
        }) && can_update_run,
        retry: active.is_none()
            && can_start
            && !waiting_window
            && outcome.is_some_and(Outcome::retryable),
        cancel: can_update_run && active.is_some_and(|run| !cancellations.contains(&run.run_id)),
        ..AllowedActions::default()
    };
}

fn service_window_start(run: &RunRecord, at: Timestamp) -> Option<Timestamp> {
    match &run.trigger {
        TriggerSource::AfterServiceSuccess { start_at, .. } => start_at.filter(|start| at < *start),
        _ => None,
    }
}

fn job_log_dir(task: &TaskConfig, run_id: &str, attempt: u32) -> PathBuf {
    task.logs
        .dir
        .join("runs")
        .join(run_id)
        .join(attempt.to_string())
}

/// 手动操作去重键：同一任务 + 同一操作 ID 只对应一次运行（审查 R02）。
///
/// 只允许 ASCII 字母/数字/`-`/`_`，长度 8..=64；其它输入返回 `None`，
/// 调用方据此退化成“不做操作去重”（不因为脏 ID 拒绝运行）。
fn operation_key(task_id: &str, operation_id: &str) -> String {
    format!("{task_id}:{operation_id}")
}

/// 校验操作 ID 是否可用于去重。
pub(crate) fn valid_operation_id(value: &str) -> bool {
    (8..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn job_display_order(run: &RunRecord) -> (bool, Option<u64>, Timestamp) {
    (
        run.phase == Phase::Queued,
        run_sequence(&run.run_id),
        run.created_at,
    )
}

fn stopped_outcome(reason: &str) -> Outcome {
    if reason.starts_with("skipped") {
        Outcome::Skipped
    } else {
        Outcome::Cancelled
    }
}

fn close_run(run: &mut RunRecord, outcome: Outcome, reason: &'static str, at: Timestamp) {
    let mut close = RunClose::new(outcome, reason, at);
    close.message = close_message(reason);
    if outcome == Outcome::Interrupted {
        close.failed_action.clone_from(&run.current_action);
    }
    advance(run, RunEvent::Close(close)).expect("关闭活动运行");
}

fn close_message(reason: &str) -> Option<String> {
    match reason {
        "skipped(window_closed)" => Some("当前不在任务运行时段，已跳过本次运行"),
        "skipped(expired)" => Some("已超过本次运行的最迟开始时间"),
        "skipped(config_changed)" => Some("任务执行定义已变更，已跳过本次运行"),
        "skipped(disabled)" => Some("任务已禁用，已跳过本次触发"),
        "skipped(invalid_task)" => Some("任务配置无效，已跳过本次触发"),
        "skipped(automatic_suppressed)" => Some("任务自动启动已被停止、暂停或抑制"),
        "cancelled(window_ended)" => Some("任务运行时段已结束，已取消本次运行"),
        "cancelled(config_removed)" => Some("任务已删除或禁用，已取消本次运行"),
        "cancelled(config_changed)" => Some("任务配置已失效，已取消本次运行"),
        _ => None,
    }
    .map(str::to_owned)
}

fn action_event(
    run: &RunRecord,
    result: &ActionResult,
    config: &crate::config::JobConfig,
    at: Timestamp,
) -> RunEvent {
    let close = |outcome, reason| {
        let mut close = RunClose::new(outcome, reason, at);
        close.exit_code = result.exit_code;
        if let Some(receipt) = &result.receipt {
            close.code.clone_from(&receipt.code);
            close.message.clone_from(&receipt.summary);
        }
        close
    };
    if result.phase_ok {
        match run.phase {
            Phase::Prechecking => RunEvent::PrecheckOk {
                first_step: config.steps[0].clone(),
            },
            Phase::Executing => {
                let next = config.steps.get(run.steps_done.len() + 1).map_or_else(
                    || NextAction::Verify(config.verify.clone()),
                    |step| NextAction::Step(step.clone()),
                );
                RunEvent::StepOk { next }
            }
            Phase::Verifying => RunEvent::Verified(close(Outcome::Succeeded, "succeeded")),
            _ => unreachable!("只有活动阶段可以收到动作结果"),
        }
    } else if result
        .receipt
        .as_ref()
        .is_some_and(|receipt| receipt.status == ReceiptStatus::Skip)
    {
        RunEvent::PrecheckSkip(close(Outcome::Skipped, "skipped"))
    } else {
        let stage = result
            .failure
            .as_ref()
            .map_or("unknown", |failure| failure.stage);
        let reason = if stage == "needs_human" {
            "needs_human"
        } else {
            "failed"
        };
        let mut close = close(Outcome::Failed, reason);
        close.failed_action.clone_from(&run.current_action);
        close.failure_stage = Some(stage.to_owned());
        if let Some(failure) = &result.failure {
            close.message = Some(failure.message.clone());
        }
        RunEvent::Close(close)
    }
}

fn report_state_error(error: &IpcError) {
    tracing::warn!(stage = "state_save", message = %error.message, "保存运行状态失败，暂停派发");
}

fn log_run(record: &RunRecord) {
    let task = &record.task_id;
    let run = &record.run_id;
    let attempt = record.attempt;
    let phase = record.phase.as_str();
    let trigger = record.trigger.as_str();
    let parent_run = record.parent_run_id.as_deref();
    let window = match &record.trigger {
        TriggerSource::WindowEnter { window_key } => Some(window_key.as_str()),
        TriggerSource::AfterServiceSuccess { window_key, .. } => window_key.as_deref(),
        _ => None,
    };
    let (source, success_event, receipt_id) = match &record.trigger {
        TriggerSource::AfterServiceSuccess {
            task_id, receipt, ..
        } => (
            Some(task_id.as_str()),
            Some(receipt.event.as_str()),
            Some(receipt.id.as_str()),
        ),
        _ => (None, None, None),
    };
    match record.phase {
        Phase::Queued => {
            tracing::info!(event = "run.queued", %task, %run, attempt, phase, reason = trigger, parent_run, window, source, success_event, receipt_id, "运行已入队")
        }
        Phase::Closed => {
            if let Some(close) = &record.close {
                tracing::info!(event = "run.closed", %task, %run, attempt, phase, reason = %close.reason, trigger, parent_run, window,
                    action = close.failed_action.as_deref(), instance = record.last_instance_id.as_deref(),
                    code = close.code.as_deref(), stage = close.failure_stage.as_deref(),
                    exit_code = close.exit_code, "运行已结束");
            }
        }
        _ => tracing::info!(event = "run.phase", %task, %run, attempt, phase,
            reason = if record.dispatched { "dispatched" } else { "advanced" },
            action = record.current_action.as_deref(), instance = record.dispatched.then_some(record.last_instance_id.as_deref()).flatten(),
            "运行阶段已提交"),
    }
}

#[cfg(test)]
mod tests;
