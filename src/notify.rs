use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsdBackend {
    Auto,
    SwayOsd,
    NotifySend,
    None,
}

/// Sends a replaceable OSD or desktop notification for the updated stream state.
pub fn send_osd(backend: OsdBackend, app_name: &str, volume_pct: u32, muted: bool) {
    if backend == OsdBackend::None {
        return;
    }

    let icon = select_icon(volume_pct, muted);
    let label = if muted {
        format!("{app_name}  Muted")
    } else {
        format!("{app_name}  {volume_pct}%")
    };

    match backend {
        OsdBackend::Auto => {
            if !try_swayosd(icon, &label, volume_pct, muted) {
                try_notify_send(icon, app_name, volume_pct, muted);
            }
        }
        OsdBackend::SwayOsd => {
            let _ = try_swayosd(icon, &label, volume_pct, muted);
        }
        OsdBackend::NotifySend => {
            try_notify_send(icon, app_name, volume_pct, muted);
        }
        OsdBackend::None => {}
    }
}

fn select_icon(volume_pct: u32, muted: bool) -> &'static str {
    if muted || volume_pct == 0 {
        "audio-volume-muted-symbolic"
    } else if volume_pct <= 33 {
        "audio-volume-low-symbolic"
    } else if volume_pct <= 66 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

fn try_swayosd(icon: &str, label: &str, volume_pct: u32, muted: bool) -> bool {
    let mut cmd = Command::new("swayosd-client");
    cmd.args(["--custom-icon", icon]);

    if muted {
        cmd.args(["--custom-message", label]);
    } else {
        let progress = (volume_pct as f64 / 100.0).clamp(0.0, 1.0);
        let progress_str = format!("{progress:.2}");
        cmd.args([
            "--custom-progress",
            &progress_str,
            "--custom-progress-text",
            label,
        ]);
    }

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn try_notify_send(icon: &str, app_name: &str, volume_pct: u32, muted: bool) {
    let bar_pct = if muted { 0 } else { volume_pct.min(100) };
    let value_hint = format!("int:value:{bar_pct}");
    let body = if muted {
        "Muted".to_owned()
    } else {
        format!("{volume_pct}%")
    };

    let _ = Command::new("notify-send")
        .args([
            "-a",
            "hypr-appvol",
            "-u",
            "low",
            "-t",
            "1500",
            "-i",
            icon,
            "-h",
            "string:x-canonical-private-synchronous:hypr-appvol",
            "-h",
            &value_hint,
            app_name,
            &body,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
