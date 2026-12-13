//! 执行一次阶段动作。调用方在派发前提交状态，并裁决已受理的取消。

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use super::context::{
    ActionContext, Receipt, ReceiptError, ReceiptStatus, SCHEMA, read_receipt, validate_receipt,
    write_context_atomic,
};
use super::state::RunMode;
use crate::logs::{LogCollector, LogParams};
use crate::process::{ExitWatcher, SpawnRequest, StopMode, WatchOptions, spawn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionPhase {
    Precheck,
    Step,
    Verify,
}

impl ActionPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Precheck => "precheck",
            Self::Step => "step",
            Self::Verify => "verify",
        }
    }
}

#[derive(Debug)]
pub struct ActionRequest {
    pub task_id: String,
    pub run_id: String,
    pub attempt: u32,
    pub instance_id: String,
    pub parent_run_id: Option<String>,
    pub trigger: Option<super::state::TriggerSource>,
    pub action_phase: ActionPhase,
    pub action: String,
    pub mode: RunMode,
    pub program: OsString,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub env: Vec<(OsString, OsString)>,
    pub logs: LogParams,
    pub watch: WatchOptions,
    pub timeout: Duration,
    pub context_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ActionFailure {
    pub stage: &'static str,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ActionResult {
    pub phase_ok: bool,
    pub exit_code: Option<u32>,
    pub exit_timed_out: bool,
    pub receipt: Option<Receipt>,
    pub failure: Option<ActionFailure>,
}

impl ActionResult {
    pub(crate) fn failed(stage: &'static str, message: impl Into<String>) -> Self {
        Self {
            phase_ok: false,
            exit_code: None,
            exit_timed_out: false,
            receipt: None,
            failure: Some(ActionFailure {
                stage,
                message: message.into(),
            }),
        }
    }
}

pub fn run_action(request: &ActionRequest, cancelled: &AtomicBool) -> ActionResult {
    let is_cancelled = || cancelled.load(Ordering::Acquire);
    let cancelled_result = || ActionResult::failed("cancelled", "动作已收到取消请求");
    if is_cancelled() {
        return cancelled_result();
    }

    let context_path = request
        .context_dir
        .join(format!("{}.context.json", request.instance_id));
    let result_path = request
        .context_dir
        .join(format!("{}.json", request.instance_id));
    let context = ActionContext {
        schema: SCHEMA,
        task_id: request.task_id.clone(),
        run_id: request.run_id.clone(),
        attempt: request.attempt,
        instance_id: request.instance_id.clone(),
        parent_run_id: request.parent_run_id.clone(),
        trigger: request.trigger.clone(),
        phase: request.action_phase.as_str().to_owned(),
        action: Some(request.action.clone()),
        mode: request.mode.as_str().to_owned(),
        result_path: Some(result_path.to_string_lossy().into_owned()),
    };
    if let Err(error) = fs::create_dir_all(&request.context_dir)
        .and_then(|()| write_context_atomic(&context_path, &context))
    {
        return ActionResult::failed("context", format!("写入动作上下文失败：{error}"));
    }
    if is_cancelled() {
        return cancelled_result();
    }

    let mut env = request.env.clone();
    env.push((
        "CAMPUS_SENTRY_CONTEXT".into(),
        context_path.into_os_string(),
    ));
    let mut child = match spawn(SpawnRequest {
        program: request.program.clone(),
        args: request.args.clone(),
        working_dir: request.working_dir.clone(),
        env,
    }) {
        Ok(child) => child,
        Err(error) => return ActionResult::failed("spawn", error.to_string()),
    };
    let started = Instant::now();
    let collector = match LogCollector::start(
        child.take_stdout(),
        child.take_stderr(),
        request.logs.clone(),
    ) {
        Ok(collector) => collector,
        Err(error) => {
            let _ = child.terminate();
            return ActionResult::failed("logs", error.to_string());
        }
    };
    let (sender, receiver) = mpsc::channel();
    let watcher =
        match ExitWatcher::start(&request.instance_id, child, sender, request.watch.clone()) {
            Ok(watcher) => watcher,
            Err(error) => return ActionResult::failed("watch", error.to_string()),
        };

    let mut exit_timed_out = false;
    let mut stop_exit_code = None;
    let exit = loop {
        let remaining = request.timeout.saturating_sub(started.elapsed());
        let cancelled = is_cancelled();
        if cancelled || remaining.is_zero() {
            if let Ok(event) = receiver.try_recv() {
                break Some(event);
            }
            exit_timed_out = !cancelled;
            let stop = if exit_timed_out {
                watcher.request_stop_with_mode(request.watch.stop_timeout, StopMode::Graceful)
            } else {
                watcher.request_stop(request.watch.stop_timeout)
            };
            if let Err(error) = &stop {
                tracing::warn!(instance = %request.instance_id, %error, "动作停止等待失败");
            }
            stop_exit_code = stop.ok().map(|status| status.code);
            break receiver.try_recv().ok();
        }
        match receiver.recv_timeout(remaining.min(Duration::from_millis(25))) {
            Ok(event) => break Some(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break None,
        }
    };
    let exit_code = exit
        .as_ref()
        .map(|event| event.exit_code)
        .or(stop_exit_code);
    drop(watcher);
    // Job 已退出或回收；日志线程有自己的停止预算。
    if collector.wait(request.logs.stop_timeout) {
        collector.join();
    } else {
        drop(collector);
    }

    let mut result = if is_cancelled() {
        cancelled_result()
    } else if exit_timed_out {
        ActionResult::failed("timeout", "动作执行超时")
    } else if exit.is_some_and(|event| !event.tree_empty) {
        ActionResult::failed("watch", "动作进程树未确认退出")
    } else {
        match exit_code {
            Some(0) => match read_receipt(&result_path).and_then(|receipt| {
                validate_receipt(&receipt, &context)?;
                Ok(receipt)
            }) {
                Ok(receipt) => interpret(receipt),
                Err(ReceiptError::Missing) => {
                    ActionResult::failed("receipt_missing", ReceiptError::Missing.to_string())
                }
                Err(error) => ActionResult::failed("receipt_invalid", error.to_string()),
            },
            Some(code) => ActionResult::failed("exit_code", format!("动作进程退出码为 {code}")),
            None => ActionResult::failed("watch", "未收到动作进程退出结果"),
        }
    };
    result.exit_code = exit_code;
    result.exit_timed_out = exit_timed_out;
    result
}

fn interpret(receipt: Receipt) -> ActionResult {
    let failure = match receipt.status {
        ReceiptStatus::Ok | ReceiptStatus::Skip => None,
        ReceiptStatus::Fail => Some(("business", "脚本报告动作失败")),
        ReceiptStatus::NeedsHuman => Some(("needs_human", "脚本报告需要人工处理")),
    }
    .map(|(stage, default)| ActionFailure {
        stage,
        message: receipt
            .summary
            .clone()
            .unwrap_or_else(|| default.to_owned()),
    });
    ActionResult {
        phase_ok: receipt.status == ReceiptStatus::Ok,
        exit_code: None,
        exit_timed_out: false,
        receipt: Some(receipt),
        failure,
    }
}

#[cfg(test)]
mod tests;
