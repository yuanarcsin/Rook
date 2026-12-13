//! Exercises the checked-in example with the real Node and HTTP probe paths.

use super::*;
use crate::engine::{Action, ProbeCapture};
use serde_json::{Value, json};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc;
use std::time::SystemTime;

fn chain_fixture() -> (tempfile::TempDir, Engine, StateStore) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = include_str!("../../../../../examples/job-chain/config.example.toml")
        .replace("127.0.0.1:8765", &format!("127.0.0.1:{port}"))
        .replace(
            "args = [\"source.mjs\"]",
            &format!("args = [\"source.mjs\"]\nenv = {{ ROOK_CHAIN_PORT = \"{port}\" }}"),
        )
        .replace(
            "args = [\"inventory.mjs\"]",
            &format!("args = [\"inventory.mjs\"]\nenv = {{ ROOK_CHAIN_URL = \"http://127.0.0.1:{port}\" }}"),
        );
    let (dir, engine, store) = fixture_with_config(&config);
    assert_eq!(
        engine.loaded.as_ref().unwrap().errors().count(),
        0,
        "{:?}",
        engine.loaded.as_ref().unwrap().issues
    );
    for (file, source) in [
        (
            "action.mjs",
            include_str!("../../../../../examples/job-chain/action.mjs"),
        ),
        (
            "source.mjs",
            include_str!("../../../../../examples/job-chain/source.mjs"),
        ),
        (
            "inventory.mjs",
            include_str!("../../../../../examples/job-chain/inventory.mjs"),
        ),
        (
            "report.mjs",
            include_str!("../../../../../examples/job-chain/report.mjs"),
        ),
    ] {
        fs::write(dir.path().join(file), source).unwrap();
    }
    drop(listener);
    (dir, engine, store)
}

fn set_source(dir: &Path, ready: bool, count: u32, scenario: &str) {
    fs::write(
        dir.join("source.json"),
        json!({ "ready": ready, "count": count, "scenario": scenario }).to_string(),
    )
    .unwrap();
}

fn start_source(engine: &mut Engine) {
    let (tx, rx) = mpsc::channel();
    engine.events = tx;
    let plan = engine
        .begin_command("local-source", Action::Start)
        .unwrap()
        .unwrap();
    plan.runtime
        .start_with_context(plan.context.as_ref().unwrap())
        .unwrap();
    engine.finish_command("local-source", Action::Start, plan.generation);
    for event in rx.try_iter() {
        engine.handle_runtime_event(&event, Instant::now(), Timestamp::now());
    }
    assert!(engine.supervisors["local-source"].monitor.is_some());
}

fn probe(engine: &mut Engine) -> Option<u16> {
    let now = Instant::now();
    let capture = ProbeCapture {
        stamp: engine.power_stamp(),
        started_mono: now,
        started_wall: SystemTime::now(),
    };
    let supervisor = engine.supervisors.get_mut("local-source").unwrap();
    let id = supervisor.instance_id.clone().unwrap();
    let mut monitor = supervisor.monitor.take().unwrap();
    let verdict = monitor.check(now);
    let status = monitor.last_report().and_then(|report| report.http_status);
    let (_, stop) = engine.apply_probe("local-source", &id, monitor, verdict, capture, now);
    assert!(stop.is_none());
    status
}

fn wait_for_status(engine: &mut Engine, expected: u16) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = probe(engine);
        if status == Some(expected) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "HTTP /ready returned {status:?}, expected {expected}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn run_script(engine: &mut Engine, time: Timestamp, run_id: &str, action: &str) -> ActionResult {
    let work = actions(engine, time);
    assert_eq!(work.len(), 1, "expected {run_id} {action}");
    let job = &work[0];
    assert_eq!(job.request.run_id, run_id);
    assert_eq!(job.request.action, action);
    let result = run_action(&job.request, &job.cancelled);
    assert!(engine.apply_action_result(job.clone(), result.clone(), time));
    result
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn node_http_chain_waits_then_preserves_24_and_25_item_parents_across_restart() {
    let (dir, mut engine, store) = chain_fixture();
    set_source(dir.path(), false, 24, "ok");
    start_source(&mut engine);
    wait_for_status(&mut engine, 503);
    let night = at(&mut engine, "2026-11-25 23:30");
    let first = engine.run_task_manual_at("inventory", night).unwrap();
    assert_eq!(first.waiting_reason, Some(WaitingReason::WaitingReady));
    assert_eq!(
        RunView::capture(&first, false).waiting_reason,
        Some(WaitingReason::WaitingReady)
    );
    assert!(actions(&mut engine, night).is_empty());
    assert!(!dir.path().join("out/actions.jsonl").exists());

    set_source(dir.path(), true, 24, "ok");
    assert_eq!(probe(&mut engine), Some(200));
    assert!(engine.service_ready("local-source", Instant::now()));

    engine.state.task_mut("local-source").needs_human.active = true;
    assert!(actions(&mut engine, night).is_empty());
    engine.state.task_mut("local-source").needs_human.active = false;
    let now = Instant::now();
    let wall = SystemTime::now();
    engine.handle_power_suspend(now, wall);
    engine.handle_power_resume(now, wall);
    assert!(actions(&mut engine, night).is_empty());
    assert!(!dir.path().join("out/actions.jsonl").exists());
    assert_eq!(probe(&mut engine), Some(200));
    assert_eq!(probe(&mut engine), Some(200));
    assert_eq!(engine.runs.len(), 1);

    for action in ["check_source", "list_files", "write_index", "verify_index"] {
        assert!(run_script(&mut engine, night, &first.run_id, action).phase_ok);
    }
    let state = store.load().state;
    let report_24 = state.runs.values().next().unwrap();
    assert_eq!(report_24.waiting_reason, Some(WaitingReason::NightDeferred));
    assert_eq!(
        report_24.parent_run_id.as_deref(),
        Some(first.run_id.as_str())
    );
    let report_24_id = report_24.run_id.clone();
    assert!(actions(&mut engine, night).is_empty());
    drop(engine);

    let mut engine = restart_test_engine(dir.path(), &store, night);
    assert_eq!(engine.runs.len(), 1);
    assert_eq!(engine.runs[&report_24_id], *report_24);
    assert_eq!(engine.state.run_dedup.len(), 1);
    at(&mut engine, "2026-11-25 23:31");
    assert!(actions(&mut engine, night).is_empty());

    set_source(dir.path(), true, 25, "ok");
    start_source(&mut engine);
    wait_for_status(&mut engine, 200);
    let second = engine.run_task_manual_at("inventory", night).unwrap();
    assert_ne!(first.run_id, second.run_id);
    for action in ["check_source", "list_files", "write_index", "verify_index"] {
        assert!(run_script(&mut engine, night, &second.run_id, action).phase_ok);
    }
    assert_eq!(engine.runs.len(), 2);
    let report_25_id = engine
        .runs
        .values()
        .find(|run| run.parent_run_id.as_deref() == Some(&second.run_id))
        .unwrap()
        .run_id
        .clone();
    let dawn = at(&mut engine, "2026-11-26 07:00");
    // 契约 §4：日间恢复时延期任务按 `start_stagger_ms` 错峰逐个释放。
    // 本用例有两个延期的日报，第二个必须等到错峰间隔之后才有动作。
    let stagger = engine
        .loaded
        .as_ref()
        .unwrap()
        .config
        .supervisor
        .start_stagger_ms;
    let mut clock = dawn;
    for (parent, child, total) in [
        (&first.run_id, &report_24_id, 24),
        (&second.run_id, &report_25_id, 25),
    ] {
        for action in ["read_index", "build_report", "compare_totals"] {
            assert!(run_script(&mut engine, clock, child, action).phase_ok);
        }
        let report = read_json(&dir.path().join("out").join(child).join("report.json"));
        assert_eq!(
            report,
            json!({ "run_id": child, "parent_run_id": parent, "total": total })
        );
        let index = read_json(&dir.path().join("out").join(parent).join("index.json"));
        assert_eq!(index["total"], total);
        assert_eq!(index["files"].as_array().unwrap().len(), total as usize);
        eprintln!("inventory {parent} -> daily-report {child}: {total} items");
        clock = Timestamp::new(clock.datetime() + chrono::TimeDelta::milliseconds(stagger as i64));
    }
    assert!(actions(&mut engine, clock).is_empty());
    let after = store.load().state;
    assert_eq!(after.run_dedup.len(), 2);
    assert_eq!(after.recent_runs.len(), 4);
    assert!(
        after
            .recent_runs
            .iter()
            .all(|run| run.outcome == Outcome::Succeeded)
    );
    let audit = fs::read_to_string(dir.path().join("out/actions.jsonl")).unwrap();
    assert_eq!(audit.lines().count(), 14);
}

#[test]
fn node_chain_skip_verify_fail_and_missing_receipt_never_derive_report() {
    let (dir, mut engine, store) = chain_fixture();
    set_source(dir.path(), true, 24, "ok");
    start_source(&mut engine);
    wait_for_status(&mut engine, 200);
    let day = at(&mut engine, "2026-11-25 13:00");
    for (scenario, expected, stage, action_count) in [
        ("skip", Outcome::Skipped, None, 1),
        ("verify_fail", Outcome::Failed, Some("business"), 4),
        (
            "missing_receipt",
            Outcome::Failed,
            Some("receipt_missing"),
            1,
        ),
    ] {
        set_source(dir.path(), true, 24, scenario);
        assert_eq!(probe(&mut engine), Some(200));
        let run = engine.run_task_manual_at("inventory", day).unwrap();
        for action in ["check_source", "list_files", "write_index", "verify_index"]
            .into_iter()
            .take(action_count)
        {
            let result = run_script(&mut engine, day, &run.run_id, action);
            assert_eq!(result.exit_code, Some(0));
        }
        let after = store.load().state;
        assert_eq!(after.recent_runs[0].outcome, expected);
        assert_eq!(after.recent_runs[0].failure_stage.as_deref(), stage);
        assert!(after.run_dedup.is_empty());
        assert!(after.runs.is_empty());
        assert!(actions(&mut engine, day).is_empty());
    }
    let audit = fs::read_to_string(dir.path().join("out/actions.jsonl")).unwrap();
    assert_eq!(audit.lines().count(), 6);
    assert!(!audit.contains("daily-report"));
}

#[test]
fn failed_latest_http_probe_blocks_a_new_request_and_run_now_still_waits() {
    let (dir, mut engine, _store) = chain_fixture();
    set_source(dir.path(), true, 24, "ok");
    start_source(&mut engine);
    wait_for_status(&mut engine, 200);
    set_source(dir.path(), false, 24, "ok");
    assert_eq!(probe(&mut engine), Some(503));
    assert!(!engine.service_ready("local-source", Instant::now()));

    engine
        .loaded
        .as_mut()
        .unwrap()
        .config
        .tasks
        .iter_mut()
        .find(|task| task.id == "inventory")
        .unwrap()
        .night_policy = NightPolicy::Defer;
    let night = at(&mut engine, "2026-11-25 23:00");
    let run = engine.run_task_manual_at("inventory", night).unwrap();
    assert_eq!(run.waiting_reason, Some(WaitingReason::NightDeferred));
    assert!(engine.run_task_now(&run.run_id).unwrap().defer_override);
    assert!(actions(&mut engine, night).is_empty());
    assert_eq!(
        engine.runs[&run.run_id].waiting_reason,
        Some(WaitingReason::WaitingReady)
    );
    set_source(dir.path(), true, 24, "ok");
    assert_eq!(probe(&mut engine), Some(200));
    let released = actions(&mut engine, night);
    assert_eq!(released.len(), 1);
    assert_eq!(released[0].request.run_id, run.run_id);
    assert!(actions(&mut engine, night).is_empty());
}
