use super::*;

use crate::config::{LoadContext, SystemEnv, load_bytes};
use crate::engine::Action;

const CONFIG: &str = r#"
version = 3
[night]
enabled = true
[[tasks]]
id = "light"
name = "轻量服务"
command = "node"
args = ["service.mjs"]
working_dir = "."
night_policy = "light"
[[tasks]]
id = "keep"
name = "普通服务"
command = "node"
args = ["service.mjs"]
working_dir = "."
night_policy = "keep"
"#;

fn fixture() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let loaded = load_bytes(
        &LoadContext {
            config_path: &dir.path().join("config.toml"),
            data_dir_override: Some(dir.path()),
            local_appdata: None,
            env: &SystemEnv,
        },
        CONFIG.as_bytes(),
    )
    .unwrap();
    assert!(loaded.is_task_valid("light"), "{:?}", loaded.issues);
    assert!(loaded.is_task_valid("keep"), "{:?}", loaded.issues);
    (dir, Engine::for_test(loaded))
}

fn at(engine: &mut Engine, local: &str, now: Instant) {
    let local = NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M:%S%.f").unwrap();
    let at = chrono::DateTime::from_timestamp_millis(to_epoch_millis(local).unwrap()).unwrap();
    engine.update_day_mode(local, Timestamp::new(at), now);
    // 生产路径由调度线程在锁外写回；测试里同步执行同样的动作。
    engine.flush_service_contexts_for_test();
    engine.refresh();
}

#[test]
fn night_notifications_keep_task_banners_and_emit_one_digest_per_window() {
    let (_dir, mut engine) = fixture();
    let now = Instant::now();
    at(&mut engine, "2026-11-25 23:00:00", now);
    assert!(engine.raise_notification("light", NotificationKind::NeedsHuman, "更新凭据".into()));
    at(&mut engine, "2026-11-26 00:01:00", now);
    assert!(engine.raise_notification("keep", NotificationKind::CrashLoop, "连续失败".into()));
    let night = engine.drain_notifications();
    assert_eq!(night.len(), 2);
    assert!(
        night
            .iter()
            .all(|(item, toast)| !toast && item.task_id.is_some())
    );
    at(&mut engine, "2026-11-26 07:00:00", now);
    let dawn = engine.drain_notifications();
    assert_eq!(dawn.len(), 1);
    let (digest, toast) = &dawn[0];
    assert!(*toast);
    assert_eq!(digest.kind, "night_digest");
    assert_eq!(digest.level, NotificationLevel::High);
    assert_eq!(digest.count, 2);
    assert!(engine.drain_notifications().is_empty());

    at(&mut engine, "2026-11-26 06:30:00", now);
    assert!(engine.raise_notification("keep", NotificationKind::StopTimeout, "停止超时".into()));
    at(&mut engine, "2026-11-26 07:00:00", now);
    let replay = engine.drain_notifications();
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].0.kind, "stop_timeout");
    assert!(!replay[0].1);
}

#[test]
fn disabled_notifications_discard_night_digest_at_dawn() {
    let (_dir, mut engine) = fixture();
    let now = Instant::now();
    at(&mut engine, "2026-11-25 23:00:00", now);
    engine.raise_notification("light", NotificationKind::NeedsHuman, "更新凭据".into());
    engine.loaded.as_mut().unwrap().config.notifications.enabled = false;
    at(&mut engine, "2026-11-26 07:00:00", now);
    assert!(engine.drain_notifications().is_empty());
    engine.loaded.as_mut().unwrap().config.notifications.enabled = true;
    at(&mut engine, "2026-11-26 07:01:00", now);
    assert!(engine.drain_notifications().is_empty());
}

#[test]
fn scheduler_uses_daytime_tick_and_backs_off_at_night_until_boundary() {
    let (_dir, mut engine) = fixture();
    let now = Instant::now();
    at(&mut engine, "2026-11-25 12:00:00", now);
    assert_eq!(engine.scheduler_idle_timeout(now), SCHEDULER_TICK);
    at(&mut engine, "2026-11-25 23:00:00", now);
    assert_eq!(engine.scheduler_idle_timeout(now), Duration::from_secs(1));
    at(&mut engine, "2026-11-26 06:59:59.600", now);
    assert_eq!(
        engine.scheduler_idle_timeout(now),
        Duration::from_millis(400)
    );
    let plan = engine
        .begin_command("light", Action::Start)
        .unwrap()
        .unwrap();
    assert_eq!(engine.scheduler_idle_timeout(now), SCHEDULER_TICK);
    engine.finish_command("light", Action::Start, plan.generation);
}

#[test]
fn light_service_updates_live_context_with_same_instance_and_pid() {
    let (dir, mut engine) = fixture();
    std::fs::write(
        dir.path().join("service.mjs"),
        r#"
import { readFileSync, writeFileSync } from 'node:fs';
const context = JSON.parse(readFileSync(process.env.CAMPUS_SENTRY_CONTEXT, 'utf8'));
if (context.instance_id !== process.env.CAMPUS_SENTRY_INSTANCE_ID) process.exit(2);
writeFileSync(context.task_id + '.ready', context.mode);
setInterval(() => {}, 1000);
"#,
    )
    .unwrap();
    let now = Instant::now();
    at(&mut engine, "2026-11-25 22:59:00", now);
    let light = engine
        .begin_command("light", Action::Start)
        .unwrap()
        .unwrap();
    let started = light
        .runtime
        .start_with_context(light.context.as_ref().unwrap())
        .unwrap();
    engine.finish_command("light", Action::Start, light.generation);

    at(&mut engine, "2026-11-25 23:00:00", now);
    let keep = engine
        .begin_command("keep", Action::Start)
        .unwrap()
        .unwrap();
    keep.runtime
        .start_with_context(keep.context.as_ref().unwrap())
        .unwrap();
    engine.finish_command("keep", Action::Start, keep.generation);
    assert_eq!(engine.scheduler_idle_timeout(now), SCHEDULER_TICK);
    let read = |id| {
        let path = dir
            .path()
            .join("runs/service")
            .join(id)
            .join("context.json");
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap()
    };
    let night_context = read("light");
    assert_eq!(night_context["mode"], "night_light");
    assert_eq!(night_context["phase"], "service");
    assert_eq!(
        night_context["instance_id"],
        started.instance_id.as_deref().unwrap()
    );
    assert!(night_context.get("action").is_none());
    assert!(night_context.get("result_path").is_none());
    assert_eq!(light.runtime.snapshot().pid, started.pid);
    assert_eq!(read("keep")["mode"], "normal");

    at(&mut engine, "2026-11-26 07:00:00", now);
    let day_context = read("light");
    let mut expected = night_context;
    expected["mode"] = "normal".into();
    assert_eq!(day_context, expected);
    assert_eq!(light.runtime.snapshot().pid, started.pid);
    let deadline = Instant::now() + Duration::from_secs(4);
    while !dir.path().join("light.ready").exists() || !dir.path().join("keep.ready").exists() {
        assert!(
            Instant::now() < deadline,
            "脚本没有从环境变量读取有效的服务上下文"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(light.runtime.snapshot().instance_id, started.instance_id);
    light.runtime.stop(light.timeout).unwrap();
    keep.runtime.stop(keep.timeout).unwrap();
}
