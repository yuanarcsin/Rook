use super::*;
use crate::config::{LoadContext, SystemEnv, load_file};
use crate::job::context::{ActionContext, Receipt};
use crate::job::execute::run_action;
use crate::state_store::StateStore;
use std::fs;

mod chain;
mod relations;

const SOURCE: &str = r#"
version = 3
[autostart]
enabled = false
[[tasks]]
id = "inventory"
name = "采集"
kind = "job"
command = "node"
args = ["action.mjs"]
working_dir = "."
[tasks.job]
precheck = "check"
steps = ["list", "write"]
verify = "verify"
"#;

fn fixture() -> (tempfile::TempDir, Engine, StateStore) {
    fixture_with_config(SOURCE)
}

fn fixture_with_config(source: &str) -> (tempfile::TempDir, Engine, StateStore) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    fs::write(&config, source).unwrap();
    let loaded = load_test_config(dir.path());
    assert!(loaded.is_task_valid("inventory"), "{:?}", loaded.issues);
    let store = StateStore::in_dir(dir.path());
    let mut engine = Engine::for_test(loaded);
    engine.state_store = Some(store.clone());
    (dir, engine, store)
}

fn load_test_config(dir: &std::path::Path) -> LoadedConfig {
    load_file(&LoadContext {
        config_path: &dir.join("config.toml"),
        data_dir_override: Some(dir),
        local_appdata: None,
        env: &SystemEnv,
    })
    .unwrap()
}

fn restart_test_engine(dir: &std::path::Path, store: &StateStore, at: Timestamp) -> Engine {
    let mut engine = Engine::for_test(load_test_config(dir));
    engine.state = store.load().state;
    engine.state_store = Some(store.clone());
    engine.restore_jobs(at);
    engine
}

fn dispatch(engine: &mut Engine) -> Arc<ActionJob> {
    let mut work = SchedulerWork::default();
    engine.job_work(Timestamp::now(), &mut work);
    assert_eq!(work.actions.len(), 1);
    work.actions.pop().unwrap()
}

#[test]
fn restored_job_uses_log_directory_from_config_for_view_and_dispatch() {
    let (dir, mut engine, store) = fixture();
    let run = engine.run_task_manual("inventory").unwrap();
    let expected = run.log_dir.unwrap();
    let mut state = store.load().state;
    state.runs.get_mut(&run.run_id).unwrap().log_dir = Some(dir.path().join("other-logs"));
    store.save(&state).unwrap();

    let mut restarted = restart_test_engine(dir.path(), &store, Timestamp::now());
    assert_eq!(
        restarted.job_log_directory("inventory"),
        Some(expected.clone())
    );
    let job = dispatch(&mut restarted);
    assert_eq!(job.request.logs.dir, expected);
}

#[test]
fn manual_job_persists_queue_dispatch_and_verified_close() {
    let (dir, mut engine, store) = fixture();
    assert!(engine.runtimes.is_empty());
    assert!(engine.supervisors.is_empty());
    fs::write(
        dir.path().join("action.mjs"),
        r#"
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
const c = JSON.parse(readFileSync(process.env.CAMPUS_SENTRY_CONTEXT, 'utf8'));
if (process.env.CAMPUS_SENTRY_WORK_MODE !== 'active' ||
    process.env.CAMPUS_SENTRY_START_REASON !== 'user_start' ||
    process.env.CAMPUS_SENTRY_INSTANCE_ID !== c.instance_id) process.exit(4);
const { schema, run_id, attempt, instance_id, action } = c;
writeFileSync(c.result_path + '.tmp', JSON.stringify({
  schema, run_id, attempt, instance_id, action, status: 'ok', summary: 'verified', code: 'checked',
}));
renameSync(c.result_path + '.tmp', c.result_path);
console.log(action);
"#,
    )
    .unwrap();
    let run = engine.run_task_manual("inventory").unwrap();
    assert_eq!(store.load().state.runs[&run.run_id].phase, Phase::Queued);
    assert!(engine.run_task_manual("inventory").is_err());
    for action in ["check", "list", "write", "verify"] {
        let job = dispatch(&mut engine);
        let on_disk = store.load().state.runs.remove(&run.run_id).unwrap();
        assert!(on_disk.dispatched);
        assert_eq!(on_disk.current_action.as_deref(), Some(action));
        assert_eq!(
            on_disk.last_instance_id.as_deref(),
            Some(job.request.instance_id.as_str())
        );
        let result = run_action(&job.request, &job.cancelled);
        assert!(result.phase_ok, "{result:?}");
        let context_path = job
            .request
            .context_dir
            .join(format!("{}.context.json", job.request.instance_id));
        let context: ActionContext =
            serde_json::from_slice(&fs::read(context_path).unwrap()).unwrap();
        assert_eq!(context.action.as_deref(), Some(action));
        assert!(engine.apply_action_result(job.clone(), result.clone(), Timestamp::now()));
        assert!(!engine.apply_action_result(job, result, Timestamp::now()));
    }
    let state = store.load().state;
    assert!(state.runs.is_empty());
    let closed = &state.recent_runs[0];
    assert_eq!(closed.outcome, Outcome::Succeeded);
    assert_eq!(closed.steps_done, ["list", "write"]);
    assert_eq!(closed.message.as_deref(), Some("verified"));
    assert_eq!(closed.code.as_deref(), Some("checked"));
    engine.refresh();
    let task = &engine.snapshot.tasks[0];
    let run = task.run.as_ref().unwrap();
    assert_eq!(run.phase, Phase::Closed);
    assert_eq!(task.last_close, run.close);
    let reopened = RunView::capture(&closed.to_run_record(), false);
    assert_eq!(reopened.action_results, run.action_results);
    assert_eq!(
        reopened
            .action_results
            .iter()
            .map(|item| (item.phase, item.action.as_str(), item.outcome))
            .collect::<Vec<_>>(),
        [
            (Phase::Prechecking, "check", Outcome::Succeeded),
            (Phase::Executing, "list", Outcome::Succeeded),
            (Phase::Executing, "write", Outcome::Succeeded),
            (Phase::Verifying, "verify", Outcome::Succeeded),
        ]
    );
    assert!(task.allowed_actions.run);
    assert!(!task.allowed_actions.retry);
}

#[test]
fn dispatched_jobs_restore_as_interrupted_and_queued_jobs_survive() {
    let (_dir, mut engine, store) = fixture();
    let run = engine.run_task_manual("inventory").unwrap();
    dispatch(&mut engine);
    let mut state = store.load().state;
    let queued = RunRecord::manual("r37".into(), "other".into(), Timestamp::now());
    state.record_run(&queued);
    store.save(&state).unwrap();
    engine.run_plans.clear();
    engine.state = store.load().state;
    engine.restore_jobs(Timestamp::now());
    assert_eq!(engine.run_seq, 37);
    let after = store.load().state;
    assert_eq!(after.runs.get("r37"), Some(&queued));
    assert!(!after.runs.contains_key(&run.run_id));
    assert_eq!(after.recent_runs[0].outcome, Outcome::Interrupted);
    assert_eq!(after.recent_runs[0].failed_action.as_deref(), Some("check"));
    let retry = engine.retry_run(&run.run_id).unwrap();
    assert_eq!(retry.run_id, run.run_id);
    assert_eq!(retry.attempt, 2);
    assert_eq!(retry.phase, Phase::Queued);
    assert_eq!(dispatch(&mut engine).request.action, "check");
    assert_eq!(store.load().state.recent_runs[0].attempt, 1);
}

#[test]
fn cancellation_wins_over_late_success_and_stops_further_dispatch() {
    let (_dir, mut engine, store) = fixture();
    let run = engine.run_task_manual("inventory").unwrap();
    let job = dispatch(&mut engine);
    engine.cancel_run(&run.run_id).unwrap();
    assert!(job.cancelled.load(Ordering::Acquire));
    let result = success();
    assert!(engine.apply_action_result(job, result, Timestamp::now()));
    let close = &store.load().state.recent_runs[0];
    assert_eq!(close.outcome, Outcome::Cancelled);
    assert_eq!(close.reason, "cancelled(user)");
    assert!(
        engine
            .scheduler_work(std::time::Instant::now(), [])
            .actions
            .is_empty()
    );
}

#[test]
fn queued_cancellation_closes_before_any_action_is_dispatched() {
    let (_dir, mut engine, store) = fixture();
    let run = engine.run_task_manual("inventory").unwrap();
    let closed = engine.cancel_run(&run.run_id).unwrap();
    assert_eq!(closed.phase, Phase::Closed);
    assert_eq!(
        store.load().state.recent_runs[0].outcome,
        Outcome::Cancelled
    );
    assert!(
        engine
            .scheduler_work(std::time::Instant::now(), [])
            .actions
            .is_empty()
    );
}

#[test]
fn failed_second_step_preserves_only_completed_steps_and_never_verifies() {
    let (_dir, mut engine, store) = fixture();
    let run = engine.run_task_manual("inventory").unwrap();
    for action in ["check", "list"] {
        let job = dispatch(&mut engine);
        assert_eq!(job.request.action, action);
        assert!(engine.apply_action_result(job, success(), Timestamp::now()));
    }
    let job = dispatch(&mut engine);
    assert_eq!(job.request.action, "write");
    assert!(engine.apply_action_result(
        Arc::clone(&job),
        ActionResult::failed("business", "写入索引失败"),
        Timestamp::now(),
    ));
    assert!(!engine.apply_action_result(job, success(), Timestamp::now()));
    let state = store.load().state;
    let closed = &state.recent_runs[0];
    assert_eq!(closed.run_id, run.run_id);
    assert_eq!(closed.steps_done, ["list"]);
    assert_eq!(closed.failed_action.as_deref(), Some("write"));
    assert_eq!(
        closed.action_results.last().unwrap().outcome,
        Outcome::Failed
    );
    assert!(actions(&mut engine, Timestamp::now()).is_empty());
}

#[test]
fn needs_human_is_persisted_and_cleared_only_after_precheck_passes() {
    let (_dir, mut engine, store) = fixture();
    let run = engine.run_task_manual("inventory").unwrap();
    let job = dispatch(&mut engine);
    let mut result = ActionResult::failed("needs_human", "更新凭据");
    result.exit_code = Some(0);
    assert!(engine.apply_action_result(job, result, Timestamp::now()));
    let before = store.load().state;
    assert!(before.task("inventory").unwrap().needs_human.active);
    assert_eq!(before.recent_runs[0].reason, "needs_human");
    let retry = engine.retry_run(&run.run_id).unwrap();
    assert_eq!(retry.attempt, 2);
    assert_eq!(retry.run_id, run.run_id);
    assert_eq!(retry.phase, Phase::Queued);
    // 审查 R09 / 契约 §2：重试入队时**不**解除人工处理标志，前置检查通过才解除。
    let after = store.load().state;
    assert!(
        after.task("inventory").unwrap().needs_human.active,
        "重试入队不应提前清掉人工处理提示"
    );
    assert_eq!(after.runs[&run.run_id], retry);
    let precheck = dispatch(&mut engine);
    assert_eq!(precheck.request.action, "check");
    assert!(engine.apply_action_result(precheck, success(), Timestamp::now()));
    assert!(
        !store
            .load()
            .state
            .task("inventory")
            .unwrap()
            .needs_human
            .active,
        "前置检查通过后应解除人工处理标志"
    );
}

#[test]
fn verify_failure_and_precheck_skip_close_with_correct_metadata() {
    for (status, failure, expected) in [
        (ReceiptStatus::Fail, Some("business"), Outcome::Failed),
        (ReceiptStatus::Skip, None, Outcome::Skipped),
    ] {
        let (_dir, mut engine, store) = fixture();
        let run = engine.run_task_manual("inventory").unwrap();
        if failure.is_some() {
            for _ in 0..3 {
                let job = dispatch(&mut engine);
                assert!(engine.apply_action_result(job, success(), Timestamp::now()));
            }
        }
        let job = dispatch(&mut engine);
        let mut result = failure.map_or_else(success, |stage| {
            ActionResult::failed(stage, "fixture mismatch")
        });
        result.phase_ok = false;
        result.receipt = Some(Receipt {
            schema: 1,
            run_id: run.run_id.clone(),
            attempt: run.attempt,
            instance_id: job.request.instance_id.clone(),
            action: job.request.action.clone(),
            status,
            code: Some("fixture".into()),
            summary: Some("fixture mismatch".into()),
        });
        assert!(engine.apply_action_result(job, result, Timestamp::now()));
        let after = store.load().state;
        let close = &after.recent_runs[0];
        assert_eq!(close.outcome, expected);
        assert_eq!(close.code.as_deref(), Some("fixture"));
        if failure.is_some() {
            assert_eq!(close.failed_action.as_deref(), Some("verify"));
            assert_eq!(close.failure_stage.as_deref(), failure);
        } else {
            assert!(close.steps_done.is_empty());
        }
        assert!(after.runs.is_empty());
    }
}

#[test]
fn state_save_failure_blocks_dispatch_and_retry_of_results_is_safe() {
    let (_dir, mut engine, store) = fixture();
    fs::create_dir(store.path()).unwrap();
    assert_eq!(
        engine.run_task_manual("inventory").unwrap_err().stage,
        "state_save"
    );
    assert!(engine.runs.is_empty());
    fs::remove_dir(store.path()).unwrap();
    let run = engine.run_task_manual("inventory").unwrap();
    fs::remove_file(store.path()).unwrap();
    fs::create_dir(store.path()).unwrap();
    let mut work = SchedulerWork::default();
    engine.job_work(Timestamp::now(), &mut work);
    assert!(work.actions.is_empty());
    assert_eq!(engine.runs[&run.run_id].phase, Phase::Queued);
    fs::remove_dir(store.path()).unwrap();
    let job = dispatch(&mut engine);
    fs::remove_file(store.path()).unwrap();
    fs::create_dir(store.path()).unwrap();
    assert!(engine.apply_action_result(job, success(), Timestamp::now()));
    assert_eq!(engine.pending_action_results.len(), 1);
    assert_eq!(engine.runs[&run.run_id].phase, Phase::Prechecking);
    fs::remove_dir(store.path()).unwrap();
    let next = dispatch(&mut engine);
    assert_eq!(next.request.action, "list");
    assert!(engine.pending_action_results.is_empty());
}

#[test]
fn service_commands_reject_jobs_with_stable_error() {
    let (_dir, mut engine, _store) = fixture();
    for action in [
        crate::engine::Action::Start,
        crate::engine::Action::Stop,
        crate::engine::Action::Restart,
    ] {
        let Err(error) = engine.begin_command("inventory", action) else {
            panic!("job 不能使用常驻命令");
        };
        assert_eq!(error.stage, "job_task");
        assert_eq!(error.message, "一次性任务请使用「运行一次」");
    }
}

fn success() -> ActionResult {
    ActionResult {
        phase_ok: true,
        exit_code: Some(0),
        exit_timed_out: false,
        receipt: None,
        failure: None,
    }
}

fn local(input: &str) -> chrono::NaiveDateTime {
    chrono::NaiveDateTime::parse_from_str(input, "%Y-%m-%d %H:%M").unwrap()
}

fn at(engine: &mut Engine, input: &str) -> Timestamp {
    let local = local(input);
    let timestamp = local_timestamp(local).unwrap();
    engine.update_day_mode(local, timestamp, std::time::Instant::now());
    timestamp
}

fn jobs(engine: &mut Engine, policies: &[(&str, NightPolicy)]) {
    let config = &mut engine.loaded.as_mut().unwrap().config;
    config.night.enabled = true;
    let task = config.tasks[0].clone();
    config.tasks = policies
        .iter()
        .map(|(id, policy)| TaskConfig {
            id: (*id).to_owned(),
            night_policy: *policy,
            ..task.clone()
        })
        .collect();
    engine.snapshot = crate::snapshot::Snapshot::from_loaded(engine.loaded.as_ref().unwrap());
}

fn actions(engine: &mut Engine, at: Timestamp) -> Vec<Arc<ActionJob>> {
    let mut work = SchedulerWork::default();
    engine.job_work(at, &mut work);
    engine.refresh();
    work.actions
}

#[test]
fn night_slot_holds_through_verification_and_preserves_numeric_acceptance_order() {
    let (_dir, mut engine, _store) = fixture();
    jobs(
        &mut engine,
        &[
            ("a", NightPolicy::Keep),
            ("b", NightPolicy::Keep),
            ("c", NightPolicy::Keep),
        ],
    );
    engine.run_seq = 8;
    let night = at(&mut engine, "2026-11-25 23:00");
    for id in ["a", "b", "c"] {
        engine.run_task_manual_at(id, night).unwrap();
    }
    for (index, id) in ["a", "b", "c"].into_iter().enumerate() {
        for action in ["check", "list", "write", "verify"] {
            let work = actions(&mut engine, night);
            assert_eq!(work.len(), 1);
            assert_eq!(work[0].request.task_id, id);
            assert_eq!(work[0].request.action, action);
            assert_eq!(work[0].request.mode, RunMode::Normal);
            assert_eq!(engine.snapshot.night.waiting_jobs as usize, 2 - index);
            assert_eq!(engine.active_job_count(), 1);
            assert!(actions(&mut engine, night).is_empty());
            assert!(engine.apply_action_result(work[0].clone(), success(), night));
        }
    }
    assert!(engine.runs.is_empty());
}

#[test]
fn deferred_job_restores_its_queue_and_starts_once_at_dawn() {
    let (_dir, mut engine, store) = fixture();
    jobs(&mut engine, &[("inventory", NightPolicy::Defer)]);
    let night = at(&mut engine, "2026-11-25 23:15");
    let dawn = local_timestamp(local("2026-11-26 07:00")).unwrap();
    let run = engine.run_task_manual_at("inventory", night).unwrap();
    assert_eq!(run.waiting_reason, Some(WaitingReason::NightDeferred));
    assert_eq!(run.resume_at, Some(dawn));
    assert_eq!(
        RunView::capture(&run, false).resume_at,
        Some(dawn.datetime().timestamp_millis())
    );
    engine.state = store.load().state;
    engine.run_plans.clear();
    engine.restore_jobs(night);
    assert!(actions(&mut engine, night).is_empty());
    assert_eq!(engine.snapshot.night.waiting_jobs, 1);
    assert_eq!(at(&mut engine, "2026-11-26 07:00"), dawn);
    let work = actions(&mut engine, dawn);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].request.run_id, run.run_id);
    assert_eq!(work[0].request.mode, RunMode::Normal);
    assert_eq!(engine.snapshot.night.waiting_jobs, 0);
    assert!(actions(&mut engine, dawn).is_empty());
}

#[test]
fn run_now_overrides_one_run_and_waits_for_slot_then_keeps_its_mode() {
    let (_dir, mut engine, store) = fixture();
    jobs(
        &mut engine,
        &[
            ("a", NightPolicy::Keep),
            ("b", NightPolicy::Defer),
            ("c", NightPolicy::Defer),
        ],
    );
    let night = at(&mut engine, "2026-11-25 23:00");
    let a = engine.run_task_manual_at("a", night).unwrap();
    let b = engine.run_task_manual_at("b", night).unwrap();
    let c = engine.run_task_manual_at("c", night).unwrap();
    let running = actions(&mut engine, night).pop().unwrap();
    assert_eq!(running.request.run_id, a.run_id);
    assert!(engine.run_task_now(&c.run_id).unwrap().defer_override);
    assert!(actions(&mut engine, night).is_empty());
    let persisted = store.load().state;
    assert_eq!(
        persisted.runs[&b.run_id].waiting_reason,
        Some(WaitingReason::NightDeferred)
    );
    assert!(!persisted.runs[&b.run_id].defer_override);
    assert_eq!(
        persisted.runs[&c.run_id].waiting_reason,
        Some(WaitingReason::WaitingSlot)
    );
    assert!(persisted.runs[&c.run_id].defer_override);
    engine.cancel_run(&a.run_id).unwrap();
    assert!(engine.apply_action_result(running, success(), night));
    let work = actions(&mut engine, night);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].request.run_id, c.run_id);
    assert_eq!(work[0].request.mode, RunMode::NightLight);
    assert!(engine.apply_action_result(work[0].clone(), success(), night));
    let dawn = at(&mut engine, "2026-11-26 07:00");
    let work = actions(&mut engine, dawn);
    assert_eq!(work.len(), 2);
    assert_eq!(work[0].request.run_id, b.run_id);
    assert_eq!(work[0].request.mode, RunMode::Normal);
    assert_eq!(work[1].request.run_id, c.run_id);
    assert_eq!(work[1].request.mode, RunMode::NightLight);
}

#[test]
fn entering_night_waits_for_all_daytime_jobs_to_drain() {
    let (_dir, mut engine, _store) = fixture();
    jobs(
        &mut engine,
        &[
            ("a", NightPolicy::Keep),
            ("b", NightPolicy::Keep),
            ("c", NightPolicy::Keep),
        ],
    );
    let day = at(&mut engine, "2026-11-25 22:59");
    for id in ["a", "b"] {
        engine.run_task_manual_at(id, day).unwrap();
    }
    let daytime = actions(&mut engine, day);
    assert_eq!(daytime.len(), 2);
    let night = at(&mut engine, "2026-11-25 23:00");
    engine.run_task_manual_at("c", night).unwrap();
    for (index, job) in daytime.into_iter().enumerate() {
        assert!(actions(&mut engine, night).is_empty());
        engine.cancel_run(&job.request.run_id).unwrap();
        assert!(engine.apply_action_result(job, success(), night));
        assert_eq!(engine.active_job_count(), 1 - index);
    }
    let work = actions(&mut engine, night);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].request.task_id, "c");
}

#[test]
fn windows_bound_admission_queue_lifetime_and_running_job() {
    use crate::schedule::{Weekday, Window};
    let (_dir, mut engine, store) = fixture();
    jobs(
        &mut engine,
        &[("a", NightPolicy::Defer), ("b", NightPolicy::Keep)],
    );
    for task in &mut engine.loaded.as_mut().unwrap().config.tasks {
        task.schedule.enabled = true;
        task.schedule.windows = vec![Window {
            days: vec![Weekday::Wed],
            start: local("2026-11-25 23:00").time(),
            end: local("2026-11-25 23:30").time(),
        }];
    }
    let outside = at(&mut engine, "2026-11-25 22:59");
    let skipped = engine.run_task_manual_at("a", outside).unwrap();
    assert_eq!(skipped.close.unwrap().reason, "skipped(window_closed)");
    let inside = at(&mut engine, "2026-11-25 23:00");
    let end = local_timestamp(local("2026-11-25 23:30")).unwrap();
    let queued = engine.run_task_manual_at("a", inside).unwrap();
    assert_eq!(queued.deadline_at, Some(end));
    engine.run_task_manual_at("b", inside).unwrap();
    let running = actions(&mut engine, inside).pop().unwrap();
    assert_eq!(running.request.task_id, "b");
    assert_eq!(at(&mut engine, "2026-11-25 23:30"), end);
    assert!(actions(&mut engine, end).is_empty());
    assert!(running.cancelled.load(Ordering::Acquire));
    assert!(engine.apply_action_result(running, success(), end));
    let state = store.load().state;
    assert_eq!(state.recent_runs[0].reason, "cancelled(window_ended)");
    assert_eq!(state.recent_runs[1].reason, "skipped(expired)");
    assert!(state.runs.is_empty());
}

#[test]
fn old_queued_record_expires_at_24_hours() {
    let (_dir, mut engine, store) = fixture();
    let accepted = at(&mut engine, "2026-11-25 23:00");
    let run = RunRecord::manual("r1".into(), "inventory".into(), accepted);
    engine.state.record_run(&run);
    engine.restore_jobs(accepted);
    let next = at(&mut engine, "2026-11-26 23:00");
    assert!(actions(&mut engine, next).is_empty());
    assert_eq!(store.load().state.recent_runs[0].reason, "skipped(expired)");
}

#[test]
fn dawn_staggers_deferred_jobs_without_limiting_daytime_concurrency() {
    let (_dir, mut engine, _store) = fixture();
    jobs(
        &mut engine,
        &[
            ("a", NightPolicy::Defer),
            ("b", NightPolicy::Defer),
            ("c", NightPolicy::Keep),
        ],
    );
    engine
        .loaded
        .as_mut()
        .unwrap()
        .config
        .supervisor
        .start_stagger_ms = 500;
    let night = at(&mut engine, "2026-11-25 23:00");
    for id in ["a", "b"] {
        engine.run_task_manual_at(id, night).unwrap();
    }
    let dawn = at(&mut engine, "2026-11-26 07:00");
    engine.run_task_manual_at("c", dawn).unwrap();
    let work = actions(&mut engine, dawn);
    assert_eq!(
        work.iter()
            .map(|job| job.request.task_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "c"]
    );
    let next_start = Timestamp::new(dawn.datetime() + chrono::TimeDelta::milliseconds(500));
    let work = actions(&mut engine, next_start);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].request.task_id, "b");
    assert_eq!(engine.active_job_count(), 3);
}

#[test]
fn job_failure_and_manual_intervention_update_tray_and_banners_at_night() {
    use crate::tray_summary::{TrayTone, classify};

    let (_dir, mut engine, _store) = fixture();
    jobs(
        &mut engine,
        &[("failed", NightPolicy::Keep), ("human", NightPolicy::Keep)],
    );
    let night = at(&mut engine, "2026-11-25 23:00");
    for (id, reason, tone, kind) in [
        ("failed", "business", TrayTone::Failing, "job_failed"),
        ("human", "needs_human", TrayTone::NeedsHuman, "needs_human"),
    ] {
        engine.run_task_manual_at(id, night).unwrap();
        let job = actions(&mut engine, night).pop().unwrap();
        assert!(engine.apply_action_result(job, ActionResult::failed(reason, "验证用故障"), night));
        engine.refresh();
        let task = engine
            .snapshot
            .tasks
            .iter()
            .find(|task| task.id == id)
            .unwrap();
        assert_eq!(classify(task), tone);
        assert_eq!(
            task.run.as_ref().unwrap().close.as_ref().unwrap().outcome,
            Outcome::Failed
        );
        let raised = engine.drain_notifications();
        assert_eq!(raised.len(), 1);
        assert_eq!(raised[0].0.kind, kind);
        assert!(!raised[0].1);
    }
}

// ---------------------------------------------------------------- 审查 R02：操作 ID 去重

#[test]
fn repeated_operation_id_reuses_the_run_before_and_after_it_closes() {
    let (_dir, mut engine, store) = fixture();
    let first = engine
        .run_task_manual_with_op("inventory", Some("op-12345678"))
        .unwrap();
    let again = engine
        .run_task_manual_with_op("inventory", Some("op-12345678"))
        .unwrap();
    assert_eq!(again.run_id, first.run_id, "同一操作 ID 不应创建第二次运行");

    let other = engine
        .run_task_manual_with_op("inventory", Some("op-87654321"))
        .unwrap_err();
    assert_eq!(other.stage, "invalid_state", "任务已有运行时不允许并行启动");

    // 关闭后再用同一操作 ID 重发：仍复用已结束的运行，不重复执行业务。
    engine.cancel_run(&first.run_id).unwrap();
    let closed = engine
        .run_task_manual_with_op("inventory", Some("op-12345678"))
        .unwrap();
    assert_eq!(closed.run_id, first.run_id);
    assert_eq!(closed.phase, Phase::Closed);
    assert_eq!(
        store
            .load()
            .state
            .recent_runs
            .iter()
            .filter(|run| run.run_id == first.run_id)
            .count(),
        1,
        "去重命中不应产生新的历史记录"
    );
}

#[test]
fn operation_id_format_is_validated() {
    assert!(!valid_operation_id("short"));
    assert!(!valid_operation_id("has space here"));
    assert!(!valid_operation_id("../escape00"));
    assert!(valid_operation_id("op-12345678"));
    assert!(valid_operation_id(&"a".repeat(64)));
}
