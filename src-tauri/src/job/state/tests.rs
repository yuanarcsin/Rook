use super::*;

fn at() -> Timestamp {
    Timestamp::parse("2026-11-25T10:00:00Z").unwrap()
}

fn record(phase: Phase) -> RunRecord {
    let mut run = RunRecord::manual("r7".into(), "inventory".into(), at());
    run.phase = phase;
    run.current_action = Some("action".into());
    run.dispatched = true;
    run
}

#[test]
fn phase_event_matrix_rejects_illegal_transitions_without_mutation() {
    use Outcome::*;
    use Phase::*;
    let cases = [
        (
            RunEvent::BeginPrecheck {
                action: "check".into(),
                at: at(),
            },
            &[Queued][..],
        ),
        (
            RunEvent::PrecheckOk {
                first_step: "first".into(),
            },
            &[Prechecking],
        ),
        (
            RunEvent::PrecheckSkip(RunClose::new(Skipped, "skipped", at())),
            &[Prechecking],
        ),
        (
            RunEvent::PrecheckSkip(RunClose::new(Failed, "failed", at())),
            &[],
        ),
        (
            RunEvent::StepOk {
                next: NextAction::Step("next".into()),
            },
            &[Executing],
        ),
        (
            RunEvent::StepOk {
                next: NextAction::Verify("verify".into()),
            },
            &[Executing],
        ),
        (
            RunEvent::Verified(RunClose::new(Succeeded, "succeeded", at())),
            &[Verifying],
        ),
        (
            RunEvent::Verified(RunClose::new(Failed, "failed", at())),
            &[],
        ),
    ];
    let close_outcomes = [Succeeded, Failed, Skipped, Cancelled, Interrupted, Stopped];
    for phase in [Queued, Prechecking, Executing, Verifying, Closed] {
        for (event, phases) in &cases {
            assert_transition(phase, event.clone(), phases.contains(&phase));
        }
        for outcome in close_outcomes {
            let allowed = match phase {
                Queued => matches!(outcome, Skipped | Cancelled),
                Prechecking | Executing | Verifying => outcome != Succeeded,
                Closed => false,
            };
            assert_transition(
                phase,
                RunEvent::Close(RunClose::new(outcome, "test", at())),
                allowed,
            );
        }
    }
}

fn assert_transition(phase: Phase, event: RunEvent, allowed: bool) {
    let mut run = record(phase);
    let previous = run.clone();
    let result = advance(&mut run, event);
    if allowed {
        assert_eq!(result, Ok(()));
        assert!(!run.dispatched);
    } else {
        let error = if phase == Phase::Closed {
            TransitionError::Closed
        } else {
            TransitionError::Invalid
        };
        assert_eq!(result, Err(error));
        assert_eq!(run, previous);
    }
}

#[test]
fn successful_run_tracks_order_and_only_verification_closes_it() {
    let mut run = RunRecord::manual("r1".into(), "inventory".into(), at());
    advance(
        &mut run,
        RunEvent::BeginPrecheck {
            action: "check".into(),
            at: at(),
        },
    )
    .unwrap();
    assert_eq!(run.phase, Phase::Prechecking);
    assert_eq!(run.started_at, Some(at()));
    advance(
        &mut run,
        RunEvent::PrecheckOk {
            first_step: "list".into(),
        },
    )
    .unwrap();
    assert_eq!(run.current_action.as_deref(), Some("list"));
    advance(
        &mut run,
        RunEvent::StepOk {
            next: NextAction::Step("write".into()),
        },
    )
    .unwrap();
    advance(
        &mut run,
        RunEvent::StepOk {
            next: NextAction::Verify("verify".into()),
        },
    )
    .unwrap();
    assert_eq!(run.steps_done, ["list", "write"]);
    assert_eq!(run.phase, Phase::Verifying);
    assert_eq!(run.current_action.as_deref(), Some("verify"));
    advance(
        &mut run,
        RunEvent::Verified(RunClose::new(Outcome::Succeeded, "succeeded", at())),
    )
    .unwrap();
    assert_eq!(run.phase, Phase::Closed);
    assert_eq!(run.current_action, None);
}

#[test]
fn retry_preserves_identity_but_resets_attempt_progress() {
    let mut run = record(Phase::Executing);
    run.parent_run_id = Some("r3".into());
    run.trigger = TriggerSource::AfterSuccess {
        parent_run_id: "r3".into(),
    };
    run.steps_done.push("first".into());
    advance(
        &mut run,
        RunEvent::Close(RunClose::new(Outcome::Failed, "failed", at())),
    )
    .unwrap();
    let retry = run.retry("check".into(), at()).unwrap();
    assert_eq!(retry.run_id, run.run_id);
    assert_eq!(retry.parent_run_id, run.parent_run_id);
    assert_eq!(retry.trigger, run.trigger);
    assert_eq!(retry.attempt, run.attempt + 1);
    assert_eq!(retry.phase, Phase::Prechecking);
    assert_eq!(retry.current_action.as_deref(), Some("check"));
    assert!(retry.steps_done.is_empty());
    assert!(retry.close.is_none());
    assert!(run.close.is_some());
}
