use super::*;

fn fixture() -> (ActionContext, Receipt) {
    let context = ActionContext {
        schema: 1,
        task_id: "task".into(),
        run_id: "r1".into(),
        attempt: 2,
        instance_id: "i1".into(),
        parent_run_id: None,
        trigger: None,
        phase: "precheck".into(),
        action: Some("check".into()),
        mode: "normal".into(),
        result_path: Some("i1.json".into()),
    };
    let receipt = Receipt {
        schema: 1,
        run_id: "r1".into(),
        attempt: 2,
        instance_id: "i1".into(),
        action: "check".into(),
        status: ReceiptStatus::Ok,
        code: None,
        summary: None,
    };
    (context, receipt)
}

#[test]
fn every_receipt_identity_field_must_match() {
    let (context, receipt) = fixture();
    let mismatches = [
        (
            "schema",
            Receipt {
                schema: 2,
                ..receipt.clone()
            },
        ),
        (
            "run_id",
            Receipt {
                run_id: "r2".into(),
                ..receipt.clone()
            },
        ),
        (
            "attempt",
            Receipt {
                attempt: 1,
                ..receipt.clone()
            },
        ),
        (
            "instance_id",
            Receipt {
                instance_id: "i2".into(),
                ..receipt.clone()
            },
        ),
        (
            "action",
            Receipt {
                action: "verify".into(),
                ..receipt.clone()
            },
        ),
    ];
    for (field, changed) in mismatches {
        assert!(
            matches!(validate_receipt(&changed, &context), Err(ReceiptError::Mismatch(key)) if key == field)
        );
    }
    validate_receipt(&receipt, &context).unwrap();
}

#[test]
fn skip_requires_precheck() {
    let (mut context, mut receipt) = fixture();
    receipt.status = ReceiptStatus::Skip;
    validate_receipt(&receipt, &context).unwrap();
    for phase in ["step", "verify", "service"] {
        context.phase = phase.into();
        assert!(matches!(
            validate_receipt(&receipt, &context),
            Err(ReceiptError::SkipOutsidePrecheck)
        ));
    }
}

#[test]
fn unknown_status_cannot_be_read_as_a_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("i1.json");
    let (_, receipt) = fixture();
    let mut json = serde_json::to_value(receipt).unwrap();
    json["status"] = "unknown".into();
    fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    assert!(matches!(read_receipt(&path), Err(ReceiptError::Json(_))));
}

#[test]
fn oversized_receipt_is_rejected_before_parsing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("receipt.json");
    fs::write(&path, vec![b' '; MAX_RECEIPT_BYTES as usize + 1]).unwrap();
    assert!(matches!(read_receipt(&path), Err(ReceiptError::TooLarge)));
}

#[test]
fn atomic_context_has_contract_keys_and_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("i1.context.json");
    let (context, _) = fixture();
    write_context_atomic(&path, &context).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(value["parent_run_id"], serde_json::Value::Null);
    assert_eq!(value["result_path"], "i1.json");
    assert_eq!(value["instance_id"], "i1");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}
