//! `.env` 文件读写与 `{{process.env.X}}` 变量层。
//!
//! 布局沿用 Bruno：集合的 `.env*` 放在集合根目录，工作区的放在工作区目录。
//! 文件名与前端 `EnvironmentList` 的校验保持一致（`.env` 后只允许字母、数字、`.` `_` `-`），
//! 防止通过 IPC 传入 `../` 写到集合/工作区之外。
//!
//! 解析/序列化规则对齐前端 `DotEnvFileEditor/utils.js` 与 `@usebruno/common` 的
//! `jsonToDotenv`：忽略空行与 `#` 注释；单引号/反引号内容原样，双引号内容解开
//! `\"` / `\n` / `\r`；含换行或首尾空白的值写回时会加引号。

use crate::interpolate::Vars;
use serde_json::{json, Value as J};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAIN_FILE: &str = ".env";

/// 校验 IPC 传入的 `.env` 文件名，杜绝路径穿越。
pub fn validate_filename(name: &str) -> Result<(), String> {
    let tail = name.strip_prefix(".env");
    let valid = tail
        .map(|tail| {
            tail.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        })
        .unwrap_or(false);
    if valid {
        Ok(())
    } else {
        Err("文件名必须以 .env 开头，且只能包含字母、数字、. _ -".to_string())
    }
}

fn file_path(dir: &Path, filename: &str) -> Result<PathBuf, String> {
    validate_filename(filename)?;
    Ok(dir.join(filename))
}

/// 原始文本 → 前端 DotEnvFileEditor 期望的变量数组。
pub fn parse(raw: &str) -> Vec<J> {
    let mut out = Vec::new();
    for (index, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((raw_name, raw_value)) = trimmed.split_once('=') else {
            continue;
        };
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        let value = unquote(raw_value.trim());
        out.push(json!({
            "uid": format!("dotenv-{index}-{name}"),
            "name": name,
            "value": value,
            "enabled": true,
            "secret": false
        }));
    }
    out
}

fn unquote(raw: &str) -> String {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0] as char;
        let last = bytes[bytes.len() - 1] as char;
        if matches!(first, '\'' | '`' | '"') && first == last {
            let inner = &raw[1..raw.len() - 1];
            if first == '"' {
                return inner
                    .replace("\\\"", "\"")
                    .replace("\\n", "\n")
                    .replace("\\r", "\r");
            }
            return inner.to_string();
        }
    }
    raw.to_string()
}

fn scalar(value: &J) -> String {
    match value {
        J::String(s) => s.clone(),
        J::Number(n) => n.to_string(),
        J::Bool(b) => b.to_string(),
        J::Null => String::new(),
        other => other.to_string(),
    }
}

/// 变量数组 → dotenv 文本（与前端 `jsonToDotenv` 的可见行为一致）。
pub fn serialize(variables: &[J]) -> String {
    let mut lines = Vec::new();
    for var in variables {
        if var.get("enabled").and_then(J::as_bool) == Some(false) {
            continue;
        }
        let Some(name) = var.get("name").and_then(J::as_str) else {
            continue;
        };
        if name.trim().is_empty() {
            continue;
        }
        let value = scalar(var.get("value").unwrap_or(&J::Null));
        let rendered = if value.contains('\n') || value.contains('\r') {
            format!("\"{}\"", value.replace('\n', "\\n").replace('\r', "\\r"))
        } else if value.starts_with(char::is_whitespace) || value.ends_with(char::is_whitespace) {
            format!("'{value}'")
        } else {
            value
        };
        lines.push(format!("{name}={rendered}"));
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

pub fn read(dir: &Path, filename: &str) -> Result<(String, Vec<J>), String> {
    let path = file_path(dir, filename)?;
    let raw = fs::read_to_string(&path).map_err(|e| format!("读取 {filename} 失败：{e}"))?;
    let variables = parse(&raw);
    Ok((raw, variables))
}

/// 原子写：同目录临时文件 + rename，避免编辑器读到半截内容。
pub fn write(dir: &Path, filename: &str, content: &str) -> Result<(), String> {
    let path = file_path(dir, filename)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let tmp = path.with_file_name(format!(".{filename}.bruno-rs-tmp-{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("写入 {filename} 失败：{e}"))?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("保存 {filename} 失败：{e}"));
    }
    Ok(())
}

pub fn create(dir: &Path, filename: &str) -> Result<(), String> {
    let path = file_path(dir, filename)?;
    if path.exists() {
        return Err(format!("{filename} 已存在"));
    }
    write(dir, filename, "")
}

pub fn delete(dir: &Path, filename: &str) -> Result<(), String> {
    let path = file_path(dir, filename)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除 {filename} 失败：{e}")),
    }
}

/// 列出目录下所有 `.env*`，`.env` 排最前，其余按文件名排序。
pub fn list(dir: &Path) -> Vec<J> {
    let mut names: Vec<String> = match fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                if validate_filename(&name).is_ok() && entry.path().is_file() {
                    Some(name)
                } else {
                    None
                }
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    names.sort_by(|a, b| {
        if a == MAIN_FILE {
            std::cmp::Ordering::Less
        } else if b == MAIN_FILE {
            std::cmp::Ordering::Greater
        } else {
            a.cmp(b)
        }
    });
    names
        .into_iter()
        .filter_map(|filename| {
            let (raw, variables) = read(dir, &filename).ok()?;
            Some(json!({
                "filename": filename,
                "variables": variables,
                "exists": true,
                "rawContent": raw
            }))
        })
        .collect()
}

/// 所有 `.env*` 合并出的 `process.env.*` 变量；`.env` 优先级最高。
pub fn process_env(files: &[J]) -> J {
    let mut out = serde_json::Map::new();
    let apply = |out: &mut serde_json::Map<String, J>, file: &J| {
        let Some(variables) = file.get("variables").and_then(J::as_array) else {
            return;
        };
        for var in variables {
            let Some(name) = var.get("name").and_then(J::as_str) else {
                continue;
            };
            if name.is_empty() || var.get("enabled").and_then(J::as_bool) == Some(false) {
                continue;
            }
            out.insert(name.to_string(), scalar(var.get("value").unwrap_or(&J::Null)).into());
        }
    };
    for file in files.iter().filter(|f| f.get("filename").and_then(J::as_str) != Some(MAIN_FILE)) {
        apply(&mut out, file);
    }
    for file in files.iter().filter(|f| f.get("filename").and_then(J::as_str) == Some(MAIN_FILE)) {
        apply(&mut out, file);
    }
    J::Object(out)
}

/// 供 HTTP / WS / gRPC 插值使用：把前端下发的 processEnvVariables 加成带前缀的变量层。
pub(crate) fn process_env_layer(collection: &J) -> Vars {
    let mut out = Vars::new();
    // 工作区层在前，集合层在后（同名时集合覆盖）
    for field in ["workspaceProcessEnvVariables", "processEnvVariables"] {
        let Some(value) = collection.get(field) else {
            continue;
        };
        for (name, value) in crate::runner::json_vars(Some(value)) {
            out.insert(format!("process.env.{name}"), value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_validation_blocks_path_traversal() {
        assert!(validate_filename(".env").is_ok());
        assert!(validate_filename(".env.local-2").is_ok());
        assert!(validate_filename(".env/../secret").is_err());
        assert!(validate_filename(".env$").is_err());
        assert!(validate_filename("secret").is_err());
    }

    #[test]
    fn parse_matches_frontend_raw_to_variables() {
        let raw = "# comment\nA=plain\nB='literal\\n'\nC=\"line1\\nline2\"\nexport SKIPPED=1\n";
        let vars = parse(raw);
        // `export` 前缀与前端一致：会原样当成变量名的一部分，不做特殊处理
        assert_eq!(vars.len(), 4);
        assert_eq!(vars[0]["name"], json!("A"));
        assert_eq!(vars[0]["value"], json!("plain"));
        assert_eq!(vars[1]["value"], json!("literal\\n"));
        assert_eq!(vars[2]["value"], json!("line1\nline2"));
        assert_eq!(vars[3]["name"], json!("export SKIPPED"));
    }

    #[test]
    fn serialize_roundtrip_values() {
        let vars = json!([
            { "name": "A", "value": "plain" },
            { "name": "B", "value": "line1\nline2" },
            { "name": "C", "value": " padded " },
            { "name": "disabled", "value": "x", "enabled": false }
        ]);
        let vars = vars.as_array().unwrap();
        let raw = serialize(vars);
        assert_eq!(raw, "A=plain\nB=\"line1\\nline2\"\nC=' padded '\n");
        let parsed = parse(&raw);
        assert_eq!(parsed[0]["value"], json!("plain"));
        assert_eq!(parsed[1]["value"], json!("line1\nline2"));
        assert_eq!(parsed[2]["value"], json!(" padded "));
    }

    #[test]
    fn process_env_main_file_wins() {
        let files = json!([
            { "filename": ".env", "variables": [{ "name": "A", "value": "main" }] },
            { "filename": ".env.local", "variables": [{ "name": "A", "value": "local" }, { "name": "B", "value": "2" }] }
        ]);
        let env = process_env(files.as_array().unwrap());
        assert_eq!(env["A"], json!("main"));
        assert_eq!(env["B"], json!("2"));
    }
}
