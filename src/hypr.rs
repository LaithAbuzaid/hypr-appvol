use serde_json::Value;
use std::env;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

const IPC_TIMEOUT: Duration = Duration::from_secs(2);

/// Focused Hyprland window metadata from `j/activewindow`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveWindow {
    pub pid: u32,
    pub class: String,
    pub initial_class: String,
    pub title: String,
}

fn socket_path() -> Result<PathBuf, String> {
    let sig = env::var_os("HYPRLAND_INSTANCE_SIGNATURE")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "HYPRLAND_INSTANCE_SIGNATURE is not set".to_owned())?;

    if let Some(runtime_dir) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let candidate = PathBuf::from(runtime_dir)
            .join("hypr")
            .join(&sig)
            .join(".socket.sock");
        if candidate.exists() {
            return Ok(candidate);
        }
    }

    let fallback = PathBuf::from("/tmp")
        .join("hypr")
        .join(&sig)
        .join(".socket.sock");
    if fallback.exists() {
        return Ok(fallback);
    }

    Err("Hyprland .socket.sock not found".to_owned())
}

/// Queries Hyprland's `.socket.sock` directly with `j/activewindow`.
pub fn query_active_window() -> Result<Option<ActiveWindow>, String> {
    let path = socket_path()?;
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("failed to connect to {}: {e}", path.display()))?;
    stream
        .set_read_timeout(Some(IPC_TIMEOUT))
        .map_err(|e| format!("failed to set read timeout: {e}"))?;
    stream
        .set_write_timeout(Some(IPC_TIMEOUT))
        .map_err(|e| format!("failed to set write timeout: {e}"))?;

    stream
        .write_all(b"j/activewindow")
        .map_err(|e| format!("failed to write IPC command: {e}"))?;

    let mut buf = Vec::with_capacity(1024);
    stream
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to read IPC response: {e}"))?;

    parse_active_window(&buf)
}

/// Parses `j/activewindow` JSON bytes; returns `Ok(None)` when no window is focused.
pub fn parse_active_window(raw: &[u8]) -> Result<Option<ActiveWindow>, String> {
    let trimmed = raw
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .collect::<Vec<u8>>();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let val: Value = serde_json::from_slice(&trimmed)
        .map_err(|e| format!("invalid j/activewindow JSON: {e}"))?;
    let Some(obj) = val.as_object() else {
        return Ok(None);
    };
    if obj.is_empty() {
        return Ok(None);
    }

    let Some(pid_i64) = obj.get("pid").and_then(Value::as_i64) else {
        return Ok(None);
    };
    if pid_i64 <= 0 {
        return Ok(None);
    }
    let Ok(pid) = u32::try_from(pid_i64) else {
        return Ok(None);
    };

    let str_field = |key: &str| -> String {
        obj.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned()
    };

    Ok(Some(ActiveWindow {
        pid,
        class: str_field("class"),
        initial_class: str_field("initialClass"),
        title: str_field("title"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_active_window() {
        let json = r#"{
            "address": "0x1234",
            "class": "firefox",
            "initialClass": "Mozilla Firefox",
            "title": "Video — Mozilla Firefox",
            "pid": 4242
        }"#
        .as_bytes();
        let win = parse_active_window(json).unwrap().unwrap();
        assert_eq!(win.pid, 4242);
        assert_eq!(win.class, "firefox");
        assert_eq!(win.initial_class, "Mozilla Firefox");
        assert_eq!(win.title, "Video — Mozilla Firefox");
    }

    #[test]
    fn empty_object_returns_none() {
        assert_eq!(parse_active_window(b"{}").unwrap(), None);
        assert_eq!(parse_active_window(b"   ").unwrap(), None);
    }

    #[test]
    fn negative_or_missing_pid_returns_none() {
        assert_eq!(
            parse_active_window(br#"{"class":"kitty","pid":-1}"#).unwrap(),
            None
        );
        assert_eq!(
            parse_active_window(br#"{"class":"kitty"}"#).unwrap(),
            None
        );
    }
}
