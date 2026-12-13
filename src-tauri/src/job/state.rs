//! 运行迁移由引擎串行提交。事件包含所需数据和结束时间。

use serde::{Deserialize, Serialize};

use crate::health::ServiceSuccess;
use crate::state_store::Timestamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Queued,
    Prechecking,
    Executing,
    Verifying,
    Closed,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Prechecking => "prechecking",
            Self::Executing => "executing",
            Self::Verifying => "verifying",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Succeeded,
    Failed,
    Skipped,
    Cancelled,
    Interrupted,
    Stopped,
}

impl Outcome {
    pub fn retryable(self) -> bool {
        matches!(self, Self::Failed | Self::Interrupted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    Normal,
    NightLight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitingReason {
    NightDeferred,
    WaitingSlot,
    WaitingReady,
    WaitingWindow,
    Queued,
}

impl RunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::NightLight => "night_light",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TriggerSource {
    Manual,
    WindowEnter {
        window_key: String,
    },
    AfterSuccess {
        parent_run_id: String,
    },
    AfterServiceSuccess {
        task_id: String,
        receipt: ServiceSuccess,
        window_key: Option<String>,
        start_at: Option<Timestamp>,
        deadline_at: Timestamp,
    },
}

impl TriggerSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::WindowEnter { .. } => "window_enter",
            Self::AfterSuccess { .. } => "after_success",
            Self::AfterServiceSuccess { .. } => "after_service_success",
        }
    }
}

pub(crate) fn run_sequence(id: &str) -> Option<u64> {
    let digits = id.strip_prefix('r')?;
    if digits.starts_with('0') || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

pub(crate) fn valid_run_identity(
    id: &str,
    attempt: u32,
    parent: Option<&str>,
    trigger: &TriggerSource,
) -> bool {
    run_sequence(id).is_some()
        && attempt > 0
        && match trigger {
            TriggerSource::AfterSuccess { parent_run_id } => {
                parent == Some(parent_run_id.as_str()) && run_sequence(parent_run_id).is_some()
            }
            TriggerSource::AfterServiceSuccess {
                task_id,
                receipt,
                deadline_at,
                start_at,
                ..
            } => {
                parent.is_none()
                    && !task_id.is_empty()
                    && receipt.valid_at(receipt.at)
                    && *deadline_at <= receipt.expires_at
                    && start_at.is_none_or(|start| start <= *deadline_at)
            }
            _ => parent.is_none(),
        }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunClose {
    pub outcome: Outcome,
    pub reason: String,
    pub message: Option<String>,
    pub failed_action: Option<String>,
    pub exit_code: Option<u32>,
    pub at: Timestamp,
    /// 脚本提供的业务原因码。
    #[serde(default)]
    pub code: Option<String>,
    /// 超时、退出码或回执错误等诊断分类。
    #[serde(default)]
    pub failure_stage: Option<String>,
}

impl RunClose {
    pub fn new(outcome: Outcome, reason: impl Into<String>, at: Timestamp) -> Self {
        Self {
            outcome,
            reason: reason.into(),
            message: None,
            failed_action: None,
            exit_code: None,
            at,
            code: None,
            failure_stage: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunActionResult {
    pub phase: Phase,
    pub action: String,
    pub at: Timestamp,
    pub outcome: Outcome,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    pub run_id: String,
    pub task_id: String,
    pub attempt: u32,
    pub parent_run_id: Option<String>,
    pub trigger: TriggerSource,
    pub phase: Phase,
    pub mode: RunMode,
    pub steps_done: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub action_results: Vec<RunActionResult>,
    pub current_action: Option<String>,
    pub last_instance_id: Option<String>,
    pub created_at: Timestamp,
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    pub deadline_at: Option<Timestamp>,
    #[serde(default)]
    pub waiting_reason: Option<WaitingReason>,
    #[serde(default)]
    pub resume_at: Option<Timestamp>,
    #[serde(default)]
    pub defer_override: bool,
    /// 已派发且结果尚未提交。
    pub dispatched: bool,
    pub close: Option<RunClose>,
    #[serde(default)]
    pub log_dir: Option<std::path::PathBuf>,
    /// 执行定义的摘要，用于跨重启校验等待中的运行。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_key: Option<String>,
    /// 开工时使用的配置版本。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_revision: Option<String>,
    /// 手动操作 ID（`task_id:op`）：双击/IPC 重发时复用它去重（审查 R02）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_key: Option<String>,
    /// 已受理的用户取消意图；**先落盘**，恢复时据此记 `cancelled` 而不是
    /// `interrupted`（审查 R15）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancel_requested: bool,
    /// 曾因夜间策略被延期：日间恢复后仍保留“延期唤醒”身份，用于错峰
    /// （审查 R11，避免中间状态变成 waiting_ready 后丢掉错峰）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub night_deferred: bool,
}

impl RunRecord {
    pub fn manual(run_id: String, task_id: String, at: Timestamp) -> Self {
        Self::queued(run_id, task_id, TriggerSource::Manual, at)
    }

    pub fn queued(run_id: String, task_id: String, trigger: TriggerSource, at: Timestamp) -> Self {
        let parent_run_id = match &trigger {
            TriggerSource::AfterSuccess { parent_run_id } => Some(parent_run_id.clone()),
            _ => None,
        };
        Self {
            run_id,
            task_id,
            attempt: 1,
            parent_run_id,
            trigger,
            phase: Phase::Queued,
            mode: RunMode::Normal,
            steps_done: Vec::new(),
            action_results: Vec::new(),
            current_action: None,
            last_instance_id: None,
            created_at: at,
            started_at: None,
            deadline_at: None,
            waiting_reason: Some(WaitingReason::Queued),
            resume_at: None,
            defer_override: false,
            dispatched: false,
            close: None,
            log_dir: None,
            execution_key: None,
            config_revision: None,
            operation_key: None,
            cancel_requested: false,
            night_deferred: false,
        }
    }

    /// 生成新的尝试，已关闭的历史记录保持只读。
    pub fn retry(&self, precheck: String, at: Timestamp) -> Result<Self, TransitionError> {
        let mut next = self.retry_queued(at)?;
        advance(
            &mut next,
            RunEvent::BeginPrecheck {
                action: precheck,
                at,
            },
        )?;
        Ok(next)
    }

    pub fn retry_queued(&self, at: Timestamp) -> Result<Self, TransitionError> {
        if self.phase != Phase::Closed
            || !self
                .close
                .as_ref()
                .is_some_and(|close| close.outcome.retryable())
        {
            return Err(TransitionError::Invalid);
        }
        let mut next = Self::manual(self.run_id.clone(), self.task_id.clone(), at);
        next.attempt = self
            .attempt
            .checked_add(1)
            .ok_or(TransitionError::AttemptOverflow)?;
        next.trigger = self.trigger.clone();
        next.parent_run_id.clone_from(&self.parent_run_id);
        Ok(next)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextAction {
    Step(String),
    Verify(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEvent {
    BeginPrecheck { action: String, at: Timestamp },
    PrecheckOk { first_step: String },
    PrecheckSkip(RunClose),
    StepOk { next: NextAction },
    Verified(RunClose),
    Close(RunClose),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionError {
    Closed,
    Invalid,
    AttemptOverflow,
}

pub fn advance(record: &mut RunRecord, event: RunEvent) -> Result<(), TransitionError> {
    use Phase::*;
    if record.phase == Closed {
        return Err(TransitionError::Closed);
    }

    match (record.phase, event) {
        (Queued, RunEvent::BeginPrecheck { action, at }) => {
            record.phase = Prechecking;
            record.started_at = Some(at);
            record.current_action = Some(action);
            record.waiting_reason = None;
            record.resume_at = None;
        }
        (Prechecking, RunEvent::PrecheckOk { first_step }) => {
            record.phase = Executing;
            record.current_action = Some(first_step);
        }
        (Executing, RunEvent::StepOk { next }) => {
            let action = record
                .current_action
                .take()
                .ok_or(TransitionError::Invalid)?;
            record.steps_done.push(action);
            let (phase, action) = match next {
                NextAction::Step(action) => (Executing, action),
                NextAction::Verify(action) => (Verifying, action),
            };
            record.phase = phase;
            record.current_action = Some(action);
        }
        (Prechecking, RunEvent::PrecheckSkip(close)) if close.outcome == Outcome::Skipped => {
            finish(record, close);
        }
        (Verifying, RunEvent::Verified(close)) if close.outcome == Outcome::Succeeded => {
            finish(record, close);
        }
        (Queued, RunEvent::Close(close))
            if matches!(close.outcome, Outcome::Skipped | Outcome::Cancelled) =>
        {
            finish(record, close);
        }
        (Prechecking | Executing | Verifying, RunEvent::Close(close))
            if close.outcome != Outcome::Succeeded =>
        {
            finish(record, close);
        }
        _ => return Err(TransitionError::Invalid),
    }
    record.dispatched = false;
    Ok(())
}

fn finish(record: &mut RunRecord, close: RunClose) {
    record.phase = Phase::Closed;
    record.current_action = None;
    record.close = Some(close);
}

#[cfg(test)]
mod tests;
