use super::*;
use crate::process::StopMode;

const SCRIPT: &str = r#"
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
const context = JSON.parse(readFileSync(process.env.CAMPUS_SENTRY_CONTEXT, 'utf8'));
const kind = process.argv[2];
console.log('executed', context.action);
if (kind === 'hang') setInterval(() => {}, 10);
else if (kind !== 'missing') {
  const receipt = {
    schema: context.schema, run_id: context.run_id, attempt: context.attempt,
    instance_id: kind === 'invalid' ? 'old' : context.instance_id,
    action: context.action, status: ['ok','skip','fail','needs_human'].includes(kind) ? kind : 'ok',
    code: 'fixture_code', summary: 'fixture summary',
  };
  writeFileSync(context.result_path + '.tmp', JSON.stringify(receipt));
  renameSync(context.result_path + '.tmp', context.result_path);
}
if (kind === 'exit') process.exitCode = 37;
"#;

fn request(dir: &std::path::Path, kind: &str) -> ActionRequest {
    let script = dir.join("action.mjs");
    fs::write(&script, SCRIPT).unwrap();
    ActionRequest {
        task_id: "inventory".into(),
        run_id: "r1".into(),
        attempt: 2,
        instance_id: "i7".into(),
        parent_run_id: Some("r0".into()),
        trigger: None,
        action_phase: ActionPhase::Precheck,
        action: "check".into(),
        mode: RunMode::Normal,
        program: "node".into(),
        args: vec![script.to_string_lossy().into_owned(), kind.into()],
        working_dir: Some(dir.to_path_buf()),
        env: vec![],
        logs: LogParams::new(dir.join("logs")),
        watch: WatchOptions {
            method: StopMode::Graceful,
            grace: Duration::from_millis(150),
            ..WatchOptions::default()
        },
        timeout: Duration::from_secs(10),
        context_dir: dir.join("runs/r1/2"),
    }
}

fn execute(kind: &str) -> ActionResult {
    let dir = tempfile::tempdir().unwrap();
    let req = request(dir.path(), kind);
    run_action(&req, &AtomicBool::new(false))
}

#[test]
fn ok_action_writes_expected_paths_context_and_logs() {
    let dir = tempfile::tempdir().unwrap();
    let req = request(dir.path(), "ok");
    let result = run_action(&req, &AtomicBool::new(false));
    assert!(result.phase_ok, "{result:?}");
    assert_eq!(result.exit_code, Some(0));
    let path = req.context_dir.join("i7.context.json");
    let context: ActionContext = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let result_path = req.context_dir.join("i7.json");
    assert_eq!(context.result_path.as_deref(), result_path.to_str());
    assert_eq!(context.phase, "precheck");
    assert_eq!(context.attempt, 2);
    assert_eq!(context.parent_run_id.as_deref(), Some("r0"));
    assert_eq!(
        result.receipt.unwrap().code.as_deref(),
        Some("fixture_code")
    );
    assert!(
        fs::read_to_string(req.logs.current_path())
            .unwrap()
            .contains("executed check")
    );
}

#[test]
fn skip_result_preserves_summary() {
    let result = execute("skip");
    assert!(!result.phase_ok);
    assert!(result.failure.is_none());
    let receipt = result.receipt.unwrap();
    assert_eq!(receipt.status, ReceiptStatus::Skip);
    assert_eq!(receipt.summary.as_deref(), Some("fixture summary"));
}

macro_rules! failure_test {
    ($test:ident, $input:literal, $stage:literal) => {
        #[test]
        fn $test() {
            let result = execute($input);
            assert!(!result.phase_ok);
            let failure = result.failure.unwrap();
            assert_eq!(failure.stage, $stage, "{}", failure.message);
        }
    };
}

failure_test!(failure_receipt, "fail", "business");
failure_test!(needs_human_receipt, "needs_human", "needs_human");
failure_test!(missing_receipt, "missing", "receipt_missing");
failure_test!(invalid_receipt, "invalid", "receipt_invalid");

#[test]
fn nonzero_exit_takes_precedence_over_ok_receipt() {
    let result = execute("exit");
    assert_eq!(result.exit_code, Some(37));
    assert_eq!(result.failure.unwrap().stage, "exit_code");
    assert!(result.receipt.is_none());
}

#[test]
fn timeout_stops_running_process() {
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(dir.path(), "hang");
    req.timeout = Duration::from_millis(1000);
    let result = run_action(&req, &AtomicBool::new(false));
    assert!(result.exit_timed_out);
    assert_eq!(result.failure.unwrap().stage, "timeout");
    assert!(result.exit_code.is_some());
}

#[test]
fn cancellation_stops_an_action_already_running() {
    let dir = tempfile::tempdir().unwrap();
    let req = request(dir.path(), "hang");
    let cancelled = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| run_action(&req, &cancelled));
        let started = Instant::now();
        while !fs::read_to_string(req.logs.current_path())
            .is_ok_and(|log| log.contains("executed check"))
        {
            assert!(started.elapsed() < Duration::from_secs(8), "动作未开工");
            std::thread::sleep(Duration::from_millis(20));
        }
        cancelled.store(true, Ordering::Release);
        let result = worker.join().unwrap();
        assert!(!result.exit_timed_out);
        assert_eq!(result.failure.unwrap().stage, "cancelled");
        assert!(result.exit_code.is_some());
    });
}
