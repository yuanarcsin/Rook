use super::*;
use crate::config::{WorkflowCanvasUpdate, WorkflowDraft, save_workflow_canvas};
use crate::engine::{Action, ReadyProbe};
use crate::restart::RestartEvent;
use crate::runtime::PowerStamp;
use crate::snapshot::Snapshot;
use crate::state_store::{DesiredOverride, PausedReason};

const WEDNESDAY_WINDOWS: &str = r#"
[tasks.schedule]
enabled = true
windows = [
    { days = ["wed"], start = "08:00", end = "09:00" },
    { days = ["wed"], start = "09:00", end = "10:00" },
]
"#;

fn job(id: &str, fields: &str, schedule: &str) -> String {
    SOURCE[SOURCE.find("[[tasks]]").unwrap()..]
        .replace("inventory", id)
        .replace("[tasks.job]", &format!("{fields}\n[tasks.job]"))
        + schedule
}

fn child(id: &str, fields: &str, schedule: &str) -> String {
    job(
        id,
        &format!("trigger = {{ type = \"after_success\", task = \"inventory\" }}\n{fields}"),
        schedule,
    )
}

fn heartbeat_service(id: &str, fields: &str) -> String {
    format!(
        r#"
[[tasks]]
id = "{id}"
name = "{id}"
command = "node"
args = ["-e", "setInterval(() => {{}}, 1000)"]
working_dir = "."
{fields}
[tasks.health]
type = "heartbeat"
max_age_ms = 10000
"#
    )
}

fn observe_service(
    engine: &mut Engine,
    id: &str,
    ready: Option<bool>,
    success: Option<ServiceSuccess>,
) {
    let now = Instant::now();
    let stamp = engine.power_stamp();
    if engine.runtimes[id].status() != TaskStatus::Running {
        let plan = engine.begin_command(id, Action::Start).unwrap().unwrap();
        let runtime = plan
            .runtime
            .start_with_context(plan.context.as_ref().unwrap())
            .unwrap();
        engine.finish_command(id, Action::Start, plan.generation);
        let supervisor = engine.supervisors.get_mut(id).unwrap();
        supervisor.machine.handle(RestartEvent::Started, now);
        supervisor.instance_id = runtime.instance_id;
    }
    let supervisor = engine.supervisors.get_mut(id).unwrap();
    supervisor.ready_probe = Some(ReadyProbe {
        instance_id: supervisor.instance_id.clone().unwrap(),
        at: now,
        stamp,
        workflow_ready: ready,
        success,
    });
}

#[test]
fn workflow_only_releases_existing_service_starts_with_explicit_readiness() {
    let source = SOURCE.to_owned()
        + &heartbeat_service("network", "")
        + &heartbeat_service("signin", "requires_ready = \"network\"")
        + &heartbeat_service("idle", "requires_ready = \"network\"");
    let (_dir, mut engine, _store) = fixture_with_config(&source);
    assert!(engine.loaded.as_ref().unwrap().is_task_valid("signin"));
    observe_service(&mut engine, "network", None, None);
    assert!(
        engine
            .begin_command("signin", Action::Start)
            .unwrap()
            .is_none()
    );
    engine.refresh();
    let signin = engine
        .snapshot
        .tasks
        .iter()
        .find(|task| task.id == "signin")
        .unwrap();
    assert!(signin.waiting_ready && signin.allowed_actions.stop);
    assert!(engine.scheduler_work(Instant::now(), []).starts.is_empty());
    observe_service(&mut engine, "network", Some(true), None);
    let work = engine.scheduler_work(Instant::now(), []);
    assert_eq!(work.starts.len(), 1);
    assert_eq!(work.starts[0].task_id, "signin");
    assert!(engine.scheduler_work(Instant::now(), []).starts.is_empty());
    engine.runtimes["network"]
        .stop(Duration::from_secs(3))
        .unwrap();
}

#[test]
fn saving_canvas_removal_clears_service_waiting_status_on_reload() {
    let source = SOURCE.replace(
        "[autostart]",
        "[workflow_canvas]\nnodes = { network = { x = 0, y = 0 }, signin = { x = 1, y = 0 } }\n[autostart]",
    ) + &heartbeat_service("network", "")
        + &heartbeat_service("signin", "requires_ready = \"network\"");
    let (dir, mut engine, _store) = fixture_with_config(&source);
    let config_path = dir.path().join("config.toml");
    engine.args.config = Some(config_path.clone());
    engine.args.data_dir = Some(dir.path().to_path_buf());
    assert!(
        engine
            .begin_command("signin", Action::Start)
            .unwrap()
            .is_none()
    );
    engine.refresh();
    let signin = engine
        .snapshot
        .tasks
        .iter()
        .find(|task| task.id == "signin")
        .unwrap();
    assert_eq!(signin.requires_ready.as_deref(), Some("network"));
    assert!(signin.waiting_ready);
    assert_eq!(signin.display_status, "waiting");

    let mut canvas = engine.snapshot.workflow_canvas.clone().unwrap();
    canvas.nodes.remove("network").unwrap();
    let saved = save_workflow_canvas(
        &config_path,
        &canvas,
        &[WorkflowCanvasUpdate {
            task_id: "signin".into(),
            draft: WorkflowDraft {
                trigger_kind: "manual".into(),
                trigger_task: None,
                trigger_event: None,
                requires_ready: None,
            },
        }],
        &engine.snapshot.config_revision,
        Some(dir.path()),
    )
    .unwrap();
    assert!(saved.changed);

    let snapshot = engine.reload();
    assert_eq!(snapshot.config_revision, saved.revision);
    assert_eq!(snapshot.workflow_canvas, Some(canvas));
    let signin = snapshot
        .tasks
        .iter()
        .find(|task| task.id == "signin")
        .unwrap();
    assert_eq!(signin.requires_ready, None);
    assert!(!signin.waiting_ready);
    assert_eq!(signin.display_status, "stopped");
}

#[test]
fn service_receipt_waits_for_its_window_and_keeps_one_run_across_restart() {
    let source = SOURCE.to_owned()
        + &heartbeat_service("signin", "")
        + &job(
            "reservation",
            r#"trigger = { type = "after_service_success", task = "signin", event = 'checkin_succeeded' }"#,
            WEDNESDAY_WINDOWS,
        );
    let (dir, mut engine, store) = fixture_with_config(&source);
    let time = |hour| {
        local_timestamp(
            chrono::NaiveDate::from_ymd_opt(2026, 11, 25)
                .unwrap()
                .and_hms_opt(hour, 0, 0)
                .unwrap(),
        )
        .unwrap()
    };
    let receipt = ServiceSuccess {
        event: "checkin_succeeded".into(),
        id: "sign-42".into(),
        at: time(7),
        expires_at: time(10),
    };
    assert_eq!(
        engine
            .run_task_manual_at("reservation", time(7))
            .unwrap_err()
            .stage,
        "waiting_success"
    );
    observe_service(&mut engine, "signin", Some(true), Some(receipt.clone()));
    assert!(actions(&mut engine, time(7)).is_empty());
    let run = engine.run_task_manual_at("reservation", time(7)).unwrap();
    assert_eq!(run.waiting_reason, Some(WaitingReason::WaitingWindow));
    assert_eq!(run.resume_at, Some(time(8)));
    assert_eq!(store.load().state.runs[&run.run_id], run);
    engine.runtimes["signin"]
        .stop(Duration::from_secs(3))
        .unwrap();
    drop(engine);

    let mut restarted = restart_test_engine(dir.path(), &store, time(7));
    let mut another_receipt = receipt.clone();
    another_receipt.id = "sign-43".into();
    observe_service(&mut restarted, "signin", Some(true), Some(another_receipt));
    assert!(actions(&mut restarted, time(7)).is_empty());
    assert_eq!(store.load().state.runs.len(), 1);
    observe_service(&mut restarted, "signin", Some(true), Some(receipt));
    let work = actions(&mut restarted, time(8));
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].request.run_id, run.run_id);
    assert_eq!(work[0].request.trigger.as_ref(), Some(&run.trigger));
    assert!(actions(&mut restarted, time(8)).is_empty());
    restarted.runtimes["signin"]
        .stop(Duration::from_secs(3))
        .unwrap();
}

fn advance_parent_to_verify(engine: &mut Engine, time: Timestamp) -> Arc<ActionJob> {
    for action in ["check", "list", "write"] {
        let job = actions(engine, time).pop().unwrap();
        assert_eq!(job.request.action, action);
        assert!(engine.apply_action_result(job, success(), time));
        assert!(engine.state.run_dedup.is_empty());
    }
    let job = actions(engine, time).pop().unwrap();
    assert_eq!(job.request.action, "verify");
    job
}

fn reload(engine: &mut Engine, dir: &std::path::Path, source: &str) {
    fs::write(dir.join("config.toml"), source).unwrap();
    let loaded = load_test_config(dir);
    let snapshot = Snapshot::from_loaded(&loaded);
    engine.apply_load_result(Some(loaded), snapshot);
}

#[test]
fn verified_parent_persists_fanout_once_in_config_order() {
    let config = SOURCE.to_owned() + &child("z", "", "") + &child("a", "", "");
    let (_dir, mut engine, store) = fixture_with_config(&config);
    let time = Timestamp::now();
    let parent = engine.run_task_manual_at("inventory", time).unwrap();
    let verify = advance_parent_to_verify(&mut engine, time);
    assert!(engine.apply_action_result(verify.clone(), success(), time));
    assert!(!engine.apply_action_result(verify, success(), time));
    let state = store.load().state;
    assert_eq!(state.recent_runs[0].outcome, Outcome::Succeeded);
    assert_eq!(state.runs.len(), 2);
    assert_eq!(state.run_dedup.len(), 2);
    for (id, task_id) in [("r2", "z"), ("r3", "a")] {
        let run = &state.runs[id];
        assert_eq!(run.task_id, task_id);
        assert_eq!(run.phase, Phase::Queued);
        assert_eq!(run.parent_run_id.as_deref(), Some(parent.run_id.as_str()));
        assert_eq!(
            run.trigger,
            TriggerSource::AfterSuccess {
                parent_run_id: parent.run_id.clone()
            }
        );
        assert_eq!(run.attempt, 1);
        assert_eq!(
            state.run_dedup[&format!("{}:{task_id}", parent.run_id)],
            time
        );
    }
}

#[test]
fn automatic_skip_decisions_are_durable_and_deduplicated() {
    let source = SOURCE.to_owned()
        + &child("disabled", "enabled = false", "")
        + &child("invalid", "requires_ready = \"unknown\"", "")
        + &child("closed", "", WEDNESDAY_WINDOWS)
        + &child("stopped", "", "")
        + &child("paused", "", "")
        + &child("suppressed", "", WEDNESDAY_WINDOWS);
    let (_dir, mut engine, store) = fixture_with_config(&source);
    let finish = at(&mut engine, "2026-11-25 09:59");
    let commit = local_timestamp(local("2026-11-25 10:00")).unwrap();
    engine.state.task_mut("stopped").desired_override = Some(DesiredOverride::Stopped);
    engine.state.task_mut("paused").desired_override = Some(DesiredOverride::Paused);
    engine.state.task_mut("suppressed").schedule_suppressed = Some("2026-11-25T08:00".into());
    let parent = engine.run_task_manual_at("inventory", finish).unwrap();
    let verify = advance_parent_to_verify(&mut engine, finish);
    assert!(engine.submit_action_result(verify.clone(), success(), finish, commit));
    assert!(!engine.submit_action_result(verify, success(), finish, commit));
    let state = store.load().state;
    assert_eq!(state.run_dedup.len(), 6);
    assert!(state.runs.is_empty());
    for (id, reason) in [
        ("disabled", "skipped(disabled)"),
        ("invalid", "skipped(invalid_task)"),
        ("closed", "skipped(window_closed)"),
        ("stopped", "skipped(automatic_suppressed)"),
        ("paused", "skipped(automatic_suppressed)"),
        ("suppressed", "skipped(window_closed)"),
    ] {
        let run = state
            .recent_runs
            .iter()
            .find(|run| run.task_id == id)
            .unwrap();
        assert_eq!(run.reason, reason);
        assert_eq!(run.outcome, Outcome::Skipped);
        assert_eq!(run.parent_run_id.as_deref(), Some(parent.run_id.as_str()));
    }
}

#[test]
fn failed_parent_commit_keeps_parent_and_children_unpublished_until_retry() {
    let initial = SOURCE.to_owned() + &child("old-child", "", "");
    let (dir, mut engine, store) = fixture_with_config(&initial);
    let time = Timestamp::now();
    let parent = engine.run_task_manual_at("inventory", time).unwrap();
    let verify = advance_parent_to_verify(&mut engine, time);
    let old_file = dir.path().join("state-before-success.json");
    fs::rename(store.path(), &old_file).unwrap();
    fs::create_dir(store.path()).unwrap();
    assert!(engine.apply_action_result(verify.clone(), success(), time));
    assert_eq!(engine.state.runs[&parent.run_id].phase, Phase::Verifying);
    assert!(engine.state.recent_runs.is_empty());
    assert!(engine.state.run_dedup.is_empty());
    assert!(actions(&mut engine, time).is_empty());
    fs::remove_dir(store.path()).unwrap();
    fs::rename(old_file, store.path()).unwrap();
    reload(
        &mut engine,
        dir.path(),
        &(SOURCE.to_owned() + &child("new-child", "", "")),
    );
    let work = actions(&mut engine, time);
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].request.task_id, "new-child");
    assert!(!engine.apply_action_result(verify, success(), time));
    let after = store.load().state;
    assert_eq!(after.recent_runs[0].outcome, Outcome::Succeeded);
    assert!(after.run_dedup.contains_key("r1:new-child"));
    assert_eq!(after.run_dedup.len(), 1);
}

#[test]
fn non_success_terminal_paths_produce_no_child_or_dedup_key() {
    let source = SOURCE.to_owned() + &child("report", "", "");
    for (failure, expected, stage) in [
        ("skip", Outcome::Skipped, "check"),
        ("missing", Outcome::Failed, "check"),
        ("cancel", Outcome::Cancelled, "check"),
        ("verify_fail", Outcome::Failed, "verify"),
    ] {
        let (_dir, mut engine, store) = fixture_with_config(&source);
        let time = Timestamp::now();
        let run = engine.run_task_manual_at("inventory", time).unwrap();
        let job = if stage == "verify" {
            advance_parent_to_verify(&mut engine, time)
        } else {
            actions(&mut engine, time).pop().unwrap()
        };
        assert_eq!(job.request.action, stage);
        let result = match failure {
            "skip" => ActionResult {
                receipt: Some(Receipt {
                    schema: 1,
                    run_id: run.run_id,
                    attempt: 1,
                    instance_id: job.request.instance_id.clone(),
                    action: stage.into(),
                    status: ReceiptStatus::Skip,
                    code: None,
                    summary: None,
                }),
                phase_ok: false,
                ..success()
            },
            "missing" => ActionResult::failed("receipt_missing", "脚本未写回执"),
            "cancel" => {
                engine.cancel_run(&run.run_id).unwrap();
                success()
            }
            _ => ActionResult::failed("business", "验证不通过"),
        };
        assert!(engine.apply_action_result(job, result, time));
        let after = store.load().state;
        assert_eq!(after.recent_runs[0].outcome, expected);
        assert!(after.runs.is_empty());
        assert!(after.run_dedup.is_empty());
    }
}

#[test]
fn window_trigger_consumes_only_its_merged_window_across_restart_and_rollback() {
    let source = "version = 3\n".to_owned()
        + &job(
            "inventory",
            "trigger = { type = \"window_enter\" }",
            WEDNESDAY_WINDOWS,
        )
        + &job("manual", "", WEDNESDAY_WINDOWS)
        + &child("report", "", WEDNESDAY_WINDOWS);
    let (dir, mut engine, store) = fixture_with_config(&source);
    let outside = at(&mut engine, "2026-11-25 07:59");
    assert!(actions(&mut engine, outside).is_empty());
    let inside = at(&mut engine, "2026-11-25 08:30");
    let action = actions(&mut engine, inside).pop().unwrap();
    let saved = store.load().state;
    assert_eq!(saved.consumed_windows.len(), 1);
    assert_eq!(saved.consumed_windows["inventory:2026-11-25T08:00"], inside);
    let record = &saved.runs[&action.request.run_id];
    assert_eq!(
        record.trigger,
        TriggerSource::WindowEnter {
            window_key: "2026-11-25T08:00".into()
        }
    );
    assert!(record.dispatched);
    drop(engine);

    let mut engine = restart_test_engine(dir.path(), &store, inside);
    let merged = at(&mut engine, "2026-11-25 09:30");
    assert!(actions(&mut engine, merged).is_empty());
    let view = engine
        .snapshot
        .tasks
        .iter()
        .find(|task| task.id == "inventory")
        .unwrap()
        .run
        .as_ref()
        .unwrap();
    assert_eq!(view.close.as_ref().unwrap().outcome, Outcome::Interrupted);
    assert_eq!(
        view.close.as_ref().unwrap().failed_action.as_deref(),
        Some("check")
    );
    let next_week = at(&mut engine, "2026-12-02 08:30");
    assert_eq!(actions(&mut engine, next_week).len(), 1);
    assert!(actions(&mut engine, inside).is_empty());
    assert_eq!(store.load().state.consumed_windows.len(), 2);
}

#[test]
fn window_write_failure_does_not_consume_or_dispatch_and_retries_in_window() {
    let source = "version = 3\n".to_owned()
        + &job(
            "inventory",
            "trigger = { type = \"window_enter\" }",
            WEDNESDAY_WINDOWS,
        );
    let (_dir, mut engine, store) = fixture_with_config(&source);
    let inside = at(&mut engine, "2026-11-25 09:00");
    fs::create_dir(store.path()).unwrap();
    assert!(actions(&mut engine, inside).is_empty());
    assert!(engine.state.consumed_windows.is_empty());
    assert!(engine.runs.is_empty());
    fs::remove_dir(store.path()).unwrap();
    assert_eq!(actions(&mut engine, inside).len(), 1);
    assert_eq!(store.load().state.consumed_windows.len(), 1);
}

#[test]
fn suppressed_window_commits_one_skip_decision() {
    let source = "version = 3\n".to_owned()
        + &job(
            "inventory",
            "trigger = { type = \"window_enter\" }",
            WEDNESDAY_WINDOWS,
        );
    let (_dir, mut engine, store) = fixture_with_config(&source);
    let state = engine.state.task_mut("inventory");
    state.schedule_suppressed = Some("2026-11-25T08:00".into());
    let inside = at(&mut engine, "2026-11-25 09:00");
    assert!(actions(&mut engine, inside).is_empty());
    let state = store.load().state;
    assert_eq!(state.recent_runs[0].reason, "skipped(automatic_suppressed)");
    assert_eq!(state.consumed_windows.len(), 1);
}

#[test]
fn window_save_retry_after_boundary_records_a_skip_on_the_original_key() {
    let source = "version = 3\n".to_owned()
        + &job(
            "inventory",
            "trigger = { type = \"window_enter\" }",
            WEDNESDAY_WINDOWS,
        );
    let (_dir, mut engine, store) = fixture_with_config(&source);
    let inside = at(&mut engine, "2026-11-25 09:59");
    fs::create_dir(store.path()).unwrap();
    assert!(actions(&mut engine, inside).is_empty());
    fs::remove_dir(store.path()).unwrap();
    let ended = at(&mut engine, "2026-11-25 10:00");
    assert!(actions(&mut engine, ended).is_empty());
    let state = store.load().state;
    assert_eq!(state.recent_runs[0].reason, "skipped(window_closed)");
    assert_eq!(state.consumed_windows["inventory:2026-11-25T08:00"], ended);
    assert!(actions(&mut engine, inside).is_empty());
}

#[test]
fn a_successful_parent_retry_derives_once_and_child_waits_on_its_own_service() {
    let source = SOURCE.to_owned()
        + &child("report", "requires_ready = \"source\"", "")
        + r#"
[[tasks]]
id = "source"
name = "source"
command = "node"
health = { type = "http", url = "http://127.0.0.1/ready" }
"#;
    let (_dir, mut engine, store) = fixture_with_config(&source);
    let time = Timestamp::now();
    let parent = engine.run_task_manual_at("inventory", time).unwrap();
    let precheck = actions(&mut engine, time).pop().unwrap();
    assert!(engine.apply_action_result(
        precheck,
        ActionResult::failed("business", "重试样本"),
        time
    ));
    assert!(store.load().state.run_dedup.is_empty());
    let retry = engine.retry_run(&parent.run_id).unwrap();
    let time = Timestamp::now();
    assert_eq!(retry.attempt, 2);
    let verify = advance_parent_to_verify(&mut engine, time);
    assert!(engine.apply_action_result(verify.clone(), success(), time));
    assert!(!engine.apply_action_result(verify, success(), time));
    assert!(actions(&mut engine, time).is_empty());
    let state = store.load().state;
    let report = state.runs.values().next().unwrap();
    assert_eq!(
        report.parent_run_id.as_deref(),
        Some(parent.run_id.as_str())
    );
    assert_eq!(report.waiting_reason, Some(WaitingReason::WaitingReady));
    assert_eq!(state.run_dedup.len(), 1);
}

#[test]
fn queue_rechecks_definition_after_restart_and_closes_changed_or_disabled_jobs() {
    for (changed, reason) in [
        (
            SOURCE.replace("command = \"node\"", "command = \"cmd.exe\""),
            "skipped(config_changed)",
        ),
        (
            SOURCE.replace("action.mjs", "changed.mjs"),
            "skipped(config_changed)",
        ),
        (
            SOURCE.replace("working_dir = \".\"", "working_dir = \"./work\""),
            "skipped(config_changed)",
        ),
        (
            SOURCE.replace("\"list\"", "\"new_step\""),
            "skipped(config_changed)",
        ),
        (
            SOURCE.replace("kind = \"job\"", "kind = \"job\"\nenabled = false"),
            "cancelled(config_removed)",
        ),
        ("version = 3".into(), "cancelled(config_removed)"),
    ] {
        let (dir, mut engine, store) = fixture();
        let time = Timestamp::now();
        let run = engine.run_task_manual_at("inventory", time).unwrap();
        drop(engine);
        fs::create_dir(dir.path().join("work")).unwrap();
        fs::write(dir.path().join("config.toml"), changed).unwrap();
        let mut engine = restart_test_engine(dir.path(), &store, time);
        assert!(actions(&mut engine, time).is_empty());
        let after = store.load().state;
        assert_eq!(after.recent_runs[0].run_id, run.run_id);
        assert_eq!(after.recent_runs[0].reason, reason);
        assert!(after.recent_runs[0].message.is_some());
    }
}

#[test]
fn active_job_keeps_its_actions_and_revision_but_uses_relations_at_success() {
    let initial = SOURCE.to_owned() + &child("old", "", "");
    let (dir, mut engine, store) = fixture_with_config(&initial);
    let time = Timestamp::now();
    let origin_revision = engine.loaded.as_ref().unwrap().revision.clone();
    engine.run_task_manual_at("inventory", time).unwrap();
    let precheck = actions(&mut engine, time).pop().unwrap();
    let updated = SOURCE.replace("\"list\", \"write\"", "\"replacement\"") + &child("new", "", "");
    reload(&mut engine, dir.path(), &updated);
    assert!(engine.apply_action_result(precheck, success(), time));
    for action in ["list", "write", "verify"] {
        let job = actions(&mut engine, time).pop().unwrap();
        assert_eq!(job.request.action, action);
        assert!(engine.apply_action_result(job, success(), time));
    }
    let after = store.load().state;
    assert_eq!(
        after.recent_runs[0].config_revision.as_deref(),
        Some(origin_revision.as_str())
    );
    assert_eq!(after.recent_runs[0].steps_done, ["list", "write"]);
    assert_eq!(after.runs["r2"].task_id, "new");
}

#[test]
fn disconnected_after_success_run_is_skipped_after_reload_or_restart() {
    let initial = SOURCE.to_owned() + &child("report", "", "");
    let updated = SOURCE.to_owned() + &job("report", "", "");
    for restart in [false, true] {
        let (dir, mut engine, store) = fixture_with_config(&initial);
        let time = Timestamp::now();
        let parent = engine.run_task_manual_at("inventory", time).unwrap();
        let verify = advance_parent_to_verify(&mut engine, time);
        assert!(engine.apply_action_result(verify, success(), time));
        assert_eq!(store.load().state.runs["r2"].phase, Phase::Queued);

        if restart {
            drop(engine);
            fs::write(dir.path().join("config.toml"), &updated).unwrap();
            engine = restart_test_engine(dir.path(), &store, time);
        } else {
            reload(&mut engine, dir.path(), &updated);
        }

        assert!(actions(&mut engine, time).is_empty());
        let state = store.load().state;
        assert!(state.runs.is_empty());
        let report = &state.recent_runs[0];
        assert_eq!(report.task_id, "report");
        assert_eq!(report.outcome, Outcome::Skipped);
        assert_eq!(report.reason, "skipped(config_changed)");
        assert_eq!(
            report.parent_run_id.as_deref(),
            Some(parent.run_id.as_str())
        );
    }
}

#[test]
fn disconnected_after_success_run_can_still_finish_and_be_retried() {
    let initial = SOURCE.to_owned() + &child("report", "", "");
    let updated = SOURCE.to_owned() + &job("report", "", "");
    let (dir, mut engine, _store) = fixture_with_config(&initial);
    let time = Timestamp::now();
    let parent = engine.run_task_manual_at("inventory", time).unwrap();
    let verify = advance_parent_to_verify(&mut engine, time);
    assert!(engine.apply_action_result(verify, success(), time));
    let report = actions(&mut engine, time).pop().unwrap();
    assert_eq!(report.request.task_id, "report");
    let report_run_id = report.request.run_id.clone();

    reload(&mut engine, dir.path(), &updated);
    assert!(!report.cancelled.load(Ordering::Acquire));
    let failed = ActionResult::failed("business", "重试样本");
    assert!(engine.apply_action_result(report, failed, time));

    let retried = engine.retry_run(&report_run_id).unwrap();
    assert_eq!(retried.attempt, 2);
    assert_eq!(
        retried.parent_run_id.as_deref(),
        Some(parent.run_id.as_str())
    );
    let retry = actions(&mut engine, Timestamp::now()).pop().unwrap();
    assert_eq!(retry.request.run_id, report_run_id);
}

#[test]
fn reload_cancels_active_disabled_job_and_skips_changed_queued_job() {
    let source = SOURCE.to_owned() + &job("queued", "night_policy = \"defer\"", "");
    let (dir, mut engine, store) = fixture_with_config(&source);
    let time = Timestamp::now();
    engine.run_task_manual_at("inventory", time).unwrap();
    let active = actions(&mut engine, time).pop().unwrap();
    engine.run_task_manual_at("queued", time).unwrap();
    let updated = source.replacen("kind = \"job\"", "kind = \"job\"\nenabled = false", 1)
        + "\nphase_timeout_ms = 12345\n";
    reload(&mut engine, dir.path(), &updated);
    assert!(active.cancelled.load(Ordering::Acquire));
    assert!(engine.apply_action_result(active, success(), time));
    assert!(actions(&mut engine, time).is_empty());
    let after = store.load().state;
    assert_eq!(
        after
            .recent_runs
            .iter()
            .find(|run| run.task_id == "inventory")
            .unwrap()
            .reason,
        "cancelled(config_removed)"
    );
    assert_eq!(
        after
            .recent_runs
            .iter()
            .find(|run| run.task_id == "queued")
            .unwrap()
            .reason,
        "skipped(config_changed)"
    );
}

#[test]
fn ready_probe_requires_matching_instance_epoch_generation_and_freshness() {
    let now = Instant::now();
    let stamp = PowerStamp {
        epoch: 1,
        generation: 2,
    };
    let probe = ReadyProbe {
        instance_id: "i1".into(),
        at: now,
        stamp,
        workflow_ready: None,
        success: None,
    };
    let mut health = HealthConfig {
        kind: HealthKind::Heartbeat,
        interval_ms: 1000,
        timeout_ms: 500,
        max_age_ms: Some(3000),
        ..HealthConfig::default()
    };
    for (kind, limit) in [(HealthKind::Heartbeat, 3000), (HealthKind::Http, 1500)] {
        health.kind = kind;
        let max_age = readiness_max_age(&health).unwrap();
        assert_eq!(max_age, Duration::from_millis(limit));
        assert!(probe.is_fresh(Some("i1"), stamp, now + max_age, max_age));
        assert!(!probe.is_fresh(
            Some("i1"),
            stamp,
            now + max_age + Duration::from_millis(1),
            max_age
        ));
        assert!(!probe.is_fresh(Some("i2"), stamp, now, max_age));
        assert!(!probe.is_fresh(None, stamp, now, max_age));
        assert!(!probe.is_fresh(Some("i1"), PowerStamp { epoch: 2, ..stamp }, now, max_age));
        assert!(!probe.is_fresh(
            Some("i1"),
            PowerStamp {
                generation: 3,
                ..stamp
            },
            now,
            max_age
        ));
    }
    health.kind = HealthKind::Process;
    assert_eq!(readiness_max_age(&health), None);

    let latency = Duration::from_millis(750);
    let http = crate::health::ProbeReport::healthy(latency);
    let latest = ReadyProbe::capture(&http, "i1", stamp, now, &mut None).unwrap();
    let limit = Duration::from_millis(1500);
    assert!(latest.is_fresh(Some("i1"), stamp, now + latency + limit, limit));
}

#[test]
fn heartbeat_readiness_requires_changed_content_after_resume_and_preserves_age() {
    use crate::health::{HeartbeatReport, ProbeReport};

    let now = Instant::now() + Duration::from_secs(3);
    let before = PowerStamp {
        epoch: 1,
        generation: 1,
    };
    let after = PowerStamp {
        epoch: 2,
        generation: 2,
    };
    let mut stamp = Some(before);
    let mut report = ProbeReport::healthy(Duration::ZERO).with_heartbeat(HeartbeatReport {
        seen: true,
        changed: false,
        status: None,
        seq: None,
        detail: None,
        age: Some(Duration::ZERO),
        workflow_ready: None,
        success: None,
    });
    assert!(ReadyProbe::capture(&report, "i1", after, now, &mut stamp).is_none());
    assert_eq!(stamp, Some(before));

    report.heartbeat.as_mut().unwrap().changed = true;
    assert!(ReadyProbe::capture(&report, "i1", after, now, &mut stamp).is_some());
    let heartbeat = report.heartbeat.as_mut().unwrap();
    heartbeat.changed = false;
    heartbeat.age = Some(Duration::from_secs(2));
    let ready = ReadyProbe::capture(&report, "i1", after, now, &mut stamp).unwrap();
    let max_age = Duration::from_secs(3);
    assert!(ready.is_fresh(Some("i1"), after, now + Duration::from_secs(1), max_age));
    assert!(!ready.is_fresh(Some("i1"), after, now + Duration::from_secs(2), max_age));
}

#[test]
fn automatic_queue_rechecks_pause_and_needs_human_before_start() {
    let source = SOURCE.to_owned() + &child("report", "night_policy = \"defer\"", "");
    let (_dir, mut engine, store) = fixture_with_config(&source);
    let config = &mut engine.loaded.as_mut().unwrap().config;
    config.night.enabled = true;
    config.tasks[0].night_policy = NightPolicy::Keep;
    let night = at(&mut engine, "2026-11-25 23:00");
    engine.run_task_manual_at("inventory", night).unwrap();
    let verify = advance_parent_to_verify(&mut engine, night);
    engine.apply_action_result(verify, success(), night);
    assert_eq!(
        store.load().state.runs["r2"].waiting_reason,
        Some(WaitingReason::NightDeferred)
    );
    engine.state.task_mut("report").paused_reason = Some(PausedReason::UserPause);
    engine.state.task_mut("report").needs_human.active = true;
    let dawn = at(&mut engine, "2026-11-26 07:00");
    assert!(actions(&mut engine, dawn).is_empty());
    assert_eq!(
        store.load().state.recent_runs[0].reason,
        "skipped(automatic_suppressed)"
    );
}

// ---------------------------------------------------------------- 审查 R03：配置不可用时不静默丢派生

#[test]
fn parent_success_rejects_downstream_when_config_is_unavailable() {
    let config = SOURCE.to_owned() + &child("report", "", "");
    let (dir, mut engine, store) = fixture_with_config(&config);
    let time = Timestamp::now();
    let parent = engine.run_task_manual_at("inventory", time).unwrap();
    let verify = advance_parent_to_verify(&mut engine, time);

    // 模拟显式 reload 遇到结构错误：配置被清空（当前实现 `apply_load_result(None, ..)`）。
    let snapshot = Snapshot::from_load_error(
        &crate::config::LoadError::Invalid(crate::config::ConfigError {
            file: dir.path().join("config.toml"),
            line: 1,
            col: 1,
            path: "version".to_owned(),
            message: "模拟结构错误".to_owned(),
        }),
        Some(dir.path()),
    );
    engine.apply_load_result(None, snapshot);
    assert!(engine.loaded.is_none());

    // 父的验证成功不能静默“没有下游”；结果必须保留为待重试（true = 已保留）。
    engine.apply_action_result(verify.clone(), success(), time);
    assert!(
        engine.pending_action_results.contains_key(&parent.run_id),
        "父结果应保留，等配置修复后重试"
    );
    let disk = store.load().state;
    assert!(
        disk.recent_runs.iter().all(|run| run.task_id != "report"),
        "不得生成下游运行"
    );
}
