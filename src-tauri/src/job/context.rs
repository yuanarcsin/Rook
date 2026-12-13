//! 单动作文件位于 `<data>/runs/<run_id>/<attempt>/`。
//! 上下文为 `<instance_id>.context.json`，脚本回执为 `<instance_id>.json`。

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use super::state::TriggerSource;

pub const SCHEMA: u32 = 1;
const MAX_RECEIPT_BYTES: u64 = 64 * 1024;
static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionContext {
    pub schema: u32,
    pub task_id: String,
    pub run_id: String,
    pub attempt: u32,
    pub instance_id: String,
    pub parent_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<TriggerSource>,
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    Ok,
    Skip,
    Fail,
    NeedsHuman,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub schema: u32,
    pub run_id: String,
    pub attempt: u32,
    pub instance_id: String,
    pub action: String,
    pub status: ReceiptStatus,
    pub code: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug)]
pub enum ReceiptError {
    Missing,
    Read(io::Error),
    TooLarge,
    Json(serde_json::Error),
    Mismatch(&'static str),
    SkipOutsidePrecheck,
}

impl std::fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(f, "脚本未写入动作回执"),
            Self::Read(error) => write!(f, "读取动作回执失败：{error}"),
            Self::TooLarge => write!(f, "动作回执超过 {MAX_RECEIPT_BYTES} 字节"),
            Self::Json(error) => write!(f, "回执 JSON 无效：{error}"),
            Self::Mismatch(field) => write!(f, "回执字段 {field} 与当前动作不匹配"),
            Self::SkipOutsidePrecheck => write!(f, "仅前置检查可以返回 skip"),
        }
    }
}

impl std::error::Error for ReceiptError {}

pub fn write_context_atomic(path: &Path, context: &ActionContext) -> io::Result<()> {
    let mut temp_name = path.as_os_str().to_os_string();
    let sequence = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    temp_name.push(format!(".{}.{sequence}.tmp", std::process::id()));
    let temp = std::path::PathBuf::from(temp_name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| {
        serde_json::to_writer(&mut file, context)?;
        file.flush()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn read_receipt(path: &Path) -> Result<Receipt, ReceiptError> {
    let file = fs::File::open(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            ReceiptError::Missing
        } else {
            ReceiptError::Read(error)
        }
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_RECEIPT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(ReceiptError::Read)?;
    if bytes.len() as u64 > MAX_RECEIPT_BYTES {
        return Err(ReceiptError::TooLarge);
    }
    serde_json::from_slice(&bytes).map_err(ReceiptError::Json)
}

pub fn validate_receipt(receipt: &Receipt, context: &ActionContext) -> Result<(), ReceiptError> {
    let matches = [
        (
            "schema",
            receipt.schema == SCHEMA && receipt.schema == context.schema,
        ),
        ("run_id", receipt.run_id == context.run_id),
        ("attempt", receipt.attempt == context.attempt),
        ("instance_id", receipt.instance_id == context.instance_id),
        (
            "action",
            Some(receipt.action.as_str()) == context.action.as_deref(),
        ),
    ];
    for (field, valid) in matches {
        if !valid {
            return Err(ReceiptError::Mismatch(field));
        }
    }
    if receipt.status == ReceiptStatus::Skip && context.phase != "precheck" {
        return Err(ReceiptError::SkipOutsidePrecheck);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
