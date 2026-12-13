//! 配置 schema 的逐版本迁移。
//!
//! v1 → v2 → v3 只更新版本号；新字段由校验层填入缺省值。
//! 加载时保留原文件字节，state.json 的 schema 仍为 1。

use std::path::{Path, PathBuf};

use super::model::SCHEMA_VERSION;

pub(super) fn target_version(from: i64) -> Option<i64> {
    let v2 = if from == 1 { 2 } else { from };
    match v2 {
        2 => Some(3),
        SCHEMA_VERSION => Some(SCHEMA_VERSION),
        _ => None,
    }
}

/// 把已知旧版本迁移到当前 schema；字段全部保留。
pub fn migrate_value(mut value: toml::Value, from: i64) -> Result<toml::Value, String> {
    let target = target_version(from).ok_or_else(|| format!("不支持的配置迁移来源版本 {from}"))?;
    if from != target {
        let table = value
            .as_table_mut()
            .ok_or_else(|| "配置迁移失败：顶层不是 TOML 表".to_owned())?;
        table.insert("version".to_owned(), toml::Value::Integer(target));
    }
    Ok(value)
}

/// 迁移前的备份路径：同目录 `<文件名>.v{from}.bak`。
pub fn backup_path(path: &Path, from: i64) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".v{from}.bak"));
    path.with_file_name(name)
}

/// 从表头读取需要显式升级的旧版本。
pub(super) fn legacy_version(doc: &toml_edit::DocumentMut) -> Option<i64> {
    doc.get("version")
        .and_then(toml_edit::Item::as_integer)
        .filter(|&version| target_version(version).is_some_and(|target| target > version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_v1_version_and_preserves_every_other_key() {
        let value: toml::Value =
            toml::from_str("version = 1\nname = \"demo\"\n\n[tasks.restart]\nwindow_ms = 600000\n")
                .expect("解析 v1");

        let migrated = migrate_value(value, 1).expect("迁移 v1");
        assert_eq!(
            migrated.get("version").and_then(toml::Value::as_integer),
            Some(3)
        );
        assert_eq!(
            migrated.get("name").and_then(toml::Value::as_str),
            Some("demo")
        );
        assert_eq!(
            migrated
                .get("tasks")
                .and_then(toml::Value::as_table)
                .and_then(|tasks| tasks.get("restart"))
                .and_then(toml::Value::as_table)
                .and_then(|restart| restart.get("window_ms"))
                .and_then(toml::Value::as_integer),
            Some(600_000)
        );
    }

    #[test]
    fn current_version_is_returned_unchanged() {
        let value: toml::Value = toml::from_str("version = 3\nname = \"demo\"\n").expect("解析 v3");
        assert_eq!(migrate_value(value.clone(), 3), Ok(value));
    }

    #[test]
    fn unsupported_source_version_is_an_error() {
        let value: toml::Value = toml::from_str("version = 4\n").expect("解析 v4");
        let error = migrate_value(value, 4).expect_err("v4 不应迁移");
        assert!(error.contains('4'), "{error}");
    }

    #[test]
    fn backup_name_contains_source_version() {
        assert_eq!(
            backup_path(Path::new("config.toml"), 1),
            PathBuf::from("config.toml.v1.bak")
        );
    }
}
