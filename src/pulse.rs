use crate::hypr::ActiveWindow;
use crate::proc_tree::ProcSnapshot;
use serde_json::Value;
use std::process::Command;

/// Parsed PipeWire / PulseAudio sink-input stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkInput {
    pub index: u32,
    pub mute: bool,
    pub volume_pct: u32,
    pub pid: Option<u32>,
    pub app_name: String,
    pub process_binary: String,
    pub app_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up { step: u32, max: u32 },
    Down { step: u32, max: u32 },
    Mute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyResult {
    pub volume_pct: u32,
    pub muted: bool,
}

/// Lists active sink-inputs via `pactl -f json list sink-inputs`.
pub fn list_sink_inputs() -> Result<Vec<SinkInput>, String> {
    let output = Command::new("pactl")
        .args(["-f", "json", "list", "sink-inputs"])
        .output()
        .map_err(|e| format!("failed to run pactl: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("pactl exited with {}: {}", output.status, stderr.trim()));
    }

    parse_sink_inputs_json(&output.stdout)
}

/// Parses `pactl -f json list sink-inputs` JSON output.
pub fn parse_sink_inputs_json(raw: &[u8]) -> Result<Vec<SinkInput>, String> {
    if raw.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(Vec::new());
    }

    let arr: Vec<Value> = serde_json::from_slice(raw)
        .map_err(|e| format!("invalid pactl sink-inputs JSON: {e}"))?;

    let mut inputs = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(idx_u64) = obj.get("index").and_then(Value::as_u64) else {
            continue;
        };
        let Ok(index) = u32::try_from(idx_u64) else {
            continue;
        };
        let mute = obj.get("mute").and_then(Value::as_bool).unwrap_or(false);
        let volume_pct = parse_volume_percent(obj.get("volume"));

        let props = obj.get("properties").and_then(Value::as_object);
        let prop_str = |key: &str| -> String {
            props
                .and_then(|p| p.get(key))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned()
        };

        let pid = prop_str("application.process.id").parse::<u32>().ok();
        let app_name = prop_str("application.name");
        let process_binary = prop_str("application.process.binary");
        let app_id = {
            let id = prop_str("application.id");
            if id.is_empty() {
                prop_str("pipewire.access.portal.app_id")
            } else {
                id
            }
        };

        inputs.push(SinkInput {
            index,
            mute,
            volume_pct,
            pid,
            app_name,
            process_binary,
            app_id,
        });
    }

    Ok(inputs)
}

fn parse_volume_percent(volume_val: Option<&Value>) -> u32 {
    let Some(map) = volume_val.and_then(Value::as_object) else {
        return 100;
    };
    let mut sum = 0u64;
    let mut count = 0u64;

    for channel in map.values() {
        let Some(ch) = channel.as_object() else {
            continue;
        };
        if let Some(pct_str) = ch.get("value_percent").and_then(Value::as_str) {
            let cleaned = pct_str.trim().trim_end_matches('%').trim();
            if let Ok(pct) = cleaned.parse::<u32>() {
                sum += u64::from(pct);
                count += 1;
                continue;
            }
        }
        if let Some(raw_val) = ch.get("value").and_then(Value::as_u64) {
            let pct = ((raw_val as f64 / 65536.0) * 100.0).round() as u32;
            sum += u64::from(pct);
            count += 1;
        }
    }

    if count == 0 {
        100
    } else {
        ((sum + count / 2) / count) as u32
    }
}

/// 3-tier matching:
/// 1. Exact descendant PID tree of the focused window
/// 2. Non-boundary parent / sibling / process-group PID tree
/// 3. Case-insensitive fallback on `process_binary`, `app_name`, or `app_id`
pub fn match_sink_inputs<'a>(
    inputs: &'a [SinkInput],
    win: &ActiveWindow,
    proc_snap: &ProcSnapshot,
) -> Vec<&'a SinkInput> {
    let descendants = proc_snap.descendant_pids(win.pid);
    let tier1: Vec<&SinkInput> = inputs
        .iter()
        .filter(|s| s.pid.is_some_and(|p| descendants.contains(&p)))
        .collect();
    if !tier1.is_empty() {
        return tier1;
    }

    let related = proc_snap.related_pids(win.pid);
    let tier2: Vec<&SinkInput> = inputs
        .iter()
        .filter(|s| s.pid.is_some_and(|p| related.contains(&p)))
        .collect();
    if !tier2.is_empty() {
        return tier2;
    }

    let candidates = class_candidates(win);
    if candidates.is_empty() {
        return Vec::new();
    }

    let exact: Vec<&SinkInput> = inputs
        .iter()
        .filter(|s| stream_matches_candidates(s, &candidates, false))
        .collect();
    if !exact.is_empty() {
        return exact;
    }

    inputs
        .iter()
        .filter(|s| stream_matches_candidates(s, &candidates, true))
        .collect()
}

fn class_candidates(win: &ActiveWindow) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |s: &str| {
        let norm = s.trim().to_ascii_lowercase();
        if !norm.is_empty() && !out.contains(&norm) {
            out.push(norm);
        }
    };

    for raw in [&win.class, &win.initial_class] {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        push_unique(trimmed);

        if trimmed.contains('.') {
            let parts: Vec<&str> = trimmed.split('.').filter(|p| !p.is_empty()).collect();
            if let Some(&last) = parts.last() {
                if !is_generic_segment(last) {
                    push_unique(last);
                } else if parts.len() >= 2 {
                    push_unique(parts[parts.len() - 2]);
                }
            }
            if parts.len() >= 2 && !is_generic_segment(parts[parts.len() - 2]) {
                push_unique(parts[parts.len() - 2]);
            }
        }
    }

    out
}

fn is_generic_segment(seg: &str) -> bool {
    matches!(
        seg.to_ascii_lowercase().as_str(),
        "client" | "app" | "desktop" | "gui" | "bin" | "launcher"
    )
}

fn stream_matches_candidates(stream: &SinkInput, candidates: &[String], allow_substr: bool) -> bool {
    let bin_base = stream
        .process_binary
        .rsplit('/')
        .next()
        .unwrap_or(&stream.process_binary);
    let fields = [
        bin_base.to_ascii_lowercase(),
        stream.app_name.to_ascii_lowercase(),
        stream.app_id.to_ascii_lowercase(),
    ];

    for cand in candidates {
        for field in &fields {
            if field.is_empty() {
                continue;
            }
            if field == cand {
                return true;
            }
            if allow_substr && cand.len() >= 3 && (field.contains(cand) || cand.contains(field)) {
                return true;
            }
        }
    }

    false
}

/// Computes a clean display name for OSD/notifications.
pub fn display_name(win: &ActiveWindow, matched: &[&SinkInput]) -> String {
    if let Some(first) = matched.first() {
        let app = first.app_name.trim();
        if !app.is_empty() && !is_generic_app_name(app) {
            return app.to_owned();
        }
    }

    let class = win.class.trim();
    if !class.is_empty() {
        return capitalize_first(class);
    }

    if let Some(first) = matched.first()
        && !first.app_name.trim().is_empty()
    {
        return first.app_name.trim().to_owned();
    }

    let title = win.title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }

    "App".to_owned()
}

fn is_generic_app_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "chromium" | "alsa plug-in" | "pipewire" | "pulseaudio" | "sdl application"
    )
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Pure calculation of the target volume percentage and mute state for an `Action`.
pub fn compute_target(matched: &[&SinkInput], action: Action) -> ApplyResult {
    let avg_pct = if matched.is_empty() {
        0
    } else {
        let sum: u64 = matched.iter().map(|s| u64::from(s.volume_pct)).sum();
        let count = matched.len() as u64;
        ((sum + count / 2) / count) as u32
    };
    let all_muted = !matched.is_empty() && matched.iter().all(|s| s.mute);
    let all_unmuted = !matched.is_empty() && matched.iter().all(|s| !s.mute);

    match action {
        Action::Up { step, max } => ApplyResult {
            volume_pct: avg_pct.saturating_add(step).min(max),
            muted: all_muted,
        },
        Action::Down { step, max } => ApplyResult {
            volume_pct: avg_pct.saturating_sub(step).min(max),
            muted: all_muted,
        },
        Action::Mute => {
            let new_muted = if all_muted {
                false
            } else if all_unmuted {
                true
            } else {
                true
            };
            ApplyResult {
                volume_pct: avg_pct,
                muted: new_muted,
            }
        }
    }
}

/// Applies the volume or mute action to every matched stream via `pactl`.
pub fn apply_action(matched: &[&SinkInput], action: Action) -> Result<ApplyResult, String> {
    let target = compute_target(matched, action);
    let uniform_mute = matched.windows(2).all(|w| w[0].mute == w[1].mute);

    for stream in matched {
        let id = stream.index.to_string();
        match action {
            Action::Up { .. } | Action::Down { .. } => {
                let vol_arg = format!("{}%", target.volume_pct);
                run_pactl(&["set-sink-input-volume", &id, &vol_arg])?;
            }
            Action::Mute => {
                let mute_arg = if uniform_mute { "toggle" } else { "1" };
                run_pactl(&["set-sink-input-mute", &id, mute_arg])?;
            }
        }
    }

    Ok(target)
}

fn run_pactl(args: &[&str]) -> Result<(), String> {
    let status = Command::new("pactl")
        .args(args)
        .status()
        .map_err(|e| format!("failed to run pactl {}: {e}", args.join(" ")))?;
    if !status.success() {
        return Err(format!("pactl {} failed with {status}", args.join(" ")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc_tree::ProcInfo;

    fn win(pid: u32, class: &str, initial_class: &str) -> ActiveWindow {
        ActiveWindow {
            pid,
            class: class.to_owned(),
            initial_class: initial_class.to_owned(),
            title: "Window".to_owned(),
        }
    }

    #[test]
    fn parses_pactl_sink_inputs_json() {
        let json = br#"[
            {
                "index": 84,
                "mute": false,
                "volume": {
                    "front-left": { "value": 49152, "value_percent": "75%" },
                    "front-right": { "value": 49152, "value_percent": "75%" }
                },
                "properties": {
                    "application.name": "Firefox",
                    "application.process.id": "1907",
                    "application.process.binary": "firefox"
                }
            }
        ]"#;
        let parsed = parse_sink_inputs_json(json).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].index, 84);
        assert!(!parsed[0].mute);
        assert_eq!(parsed[0].volume_pct, 75);
        assert_eq!(parsed[0].pid, Some(1907));
        assert_eq!(parsed[0].app_name, "Firefox");
        assert_eq!(parsed[0].process_binary, "firefox");
    }

    #[test]
    fn three_tier_matching_and_fallback() {
        let mut snap = ProcSnapshot::default();
        snap.children.insert(100, vec![101]);
        snap.procs.insert(
            100,
            ProcInfo {
                ppid: 10,
                pgrp: 100,
                comm: "reaper".to_owned(),
            },
        );
        snap.procs.insert(
            101,
            ProcInfo {
                ppid: 100,
                pgrp: 100,
                comm: "game.exe".to_owned(),
            },
        );
        snap.procs.insert(
            102,
            ProcInfo {
                ppid: 100,
                pgrp: 100,
                comm: "wineserver".to_owned(),
            },
        );
        snap.children.get_mut(&100).unwrap().push(102);

        let inputs = vec![
            SinkInput {
                index: 1,
                mute: false,
                volume_pct: 80,
                pid: Some(102),
                app_name: "Wine".to_owned(),
                process_binary: "wine64-preloader".to_owned(),
                app_id: String::new(),
            },
            SinkInput {
                index: 2,
                mute: false,
                volume_pct: 60,
                pid: Some(9999),
                app_name: "Spotify".to_owned(),
                process_binary: "spotify".to_owned(),
                app_id: "com.spotify.Client".to_owned(),
            },
        ];

        // Tier 2 matches sibling Wine audio (pid 102) for focused window pid 101
        let m1 = match_sink_inputs(&inputs, &win(101, "game.exe", "game.exe"), &snap);
        assert_eq!(m1.len(), 1);
        assert_eq!(m1[0].index, 1);

        // Tier 3 matches Flatpak/detached Spotify via reverse-DNS class
        let m2 = match_sink_inputs(&inputs, &win(5555, "com.spotify.Client", "Spotify"), &snap);
        assert_eq!(m2.len(), 1);
        assert_eq!(m2[0].index, 2);
    }

    #[test]
    fn volume_clamping_and_display_name() {
        let s1 = SinkInput {
            index: 10,
            mute: false,
            volume_pct: 99,
            pid: Some(1),
            app_name: "Chromium".to_owned(),
            process_binary: "discord".to_owned(),
            app_id: String::new(),
        };
        let matched = vec![&s1];
        assert_eq!(
            compute_target(&matched, Action::Up { step: 2, max: 100 }).volume_pct,
            100
        );
        assert_eq!(
            compute_target(&matched, Action::Up { step: 2, max: 150 }).volume_pct,
            101
        );

        let s_low = SinkInput {
            volume_pct: 1,
            ..s1.clone()
        };
        assert_eq!(
            compute_target(&[&s_low], Action::Down { step: 2, max: 100 }).volume_pct,
            0
        );

        let w = win(1, "discord", "discord");
        assert_eq!(display_name(&w, &matched), "Discord");
    }
}
