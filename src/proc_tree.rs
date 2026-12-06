use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;

/// Minimal process metadata extracted from `/proc/<pid>/stat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcInfo {
    pub ppid: u32,
    pub pgrp: u32,
    pub comm: String,
}

/// Snapshot of running processes and parent-to-children links from `/proc`.
#[derive(Debug, Default)]
pub struct ProcSnapshot {
    pub procs: HashMap<u32, ProcInfo>,
    pub children: HashMap<u32, Vec<u32>>,
}

impl ProcSnapshot {
    /// Captures a single-pass snapshot of `/proc/<pid>/stat`.
    pub fn capture() -> Self {
        let mut snap = Self::default();
        let Ok(entries) = fs::read_dir("/proc") else {
            return snap;
        };

        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            let Ok(pid) = name_str.parse::<u32>() else {
                continue;
            };
            let Ok(line) = fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            if let Some((parsed_pid, info)) = parse_stat_line(&line)
                && parsed_pid == pid
            {
                snap.children.entry(info.ppid).or_default().push(pid);
                snap.procs.insert(pid, info);
            }
        }

        snap
    }

    /// Returns `root_pid` and all of its transitive descendants.
    pub fn descendant_pids(&self, root_pid: u32) -> HashSet<u32> {
        let mut set = HashSet::new();
        let mut queue = VecDeque::new();
        set.insert(root_pid);
        queue.push_back(root_pid);

        while let Some(pid) = queue.pop_front() {
            if let Some(kids) = self.children.get(&pid) {
                for &kid in kids {
                    if set.insert(kid) {
                        queue.push_back(kid);
                    }
                }
            }
        }
        set
    }

    /// Returns `descendant_pids(root_pid)` plus non-boundary parent/sibling/process-group trees.
    pub fn related_pids(&self, root_pid: u32) -> HashSet<u32> {
        let mut set = self.descendant_pids(root_pid);
        let Some(info) = self.procs.get(&root_pid) else {
            return set;
        };

        if info.ppid > 1
            && let Some(parent) = self.procs.get(&info.ppid)
            && !is_boundary_comm(&parent.comm)
        {
            set.extend(self.descendant_pids(info.ppid));
        }

        if info.pgrp > 1 {
            let pgrp_boundary = self
                .procs
                .get(&info.pgrp)
                .is_some_and(|leader| is_boundary_comm(&leader.comm));
            if !pgrp_boundary {
                let same_pgrp: Vec<u32> = self
                    .procs
                    .iter()
                    .filter(|(_, p)| p.pgrp == info.pgrp)
                    .map(|(&pid, _)| pid)
                    .collect();
                for pid in same_pgrp {
                    set.extend(self.descendant_pids(pid));
                }
            }
        }

        set
    }
}

/// Returns `true` for session, compositor, shell, terminal, and launcher roots
/// that should never be traversed upward into unrelated sibling apps.
pub fn is_boundary_comm(comm: &str) -> bool {
    matches!(
        comm.trim().to_ascii_lowercase().as_str(),
        "systemd"
            | "init"
            | "hyprland"
            | "sway"
            | "river"
            | "wayfire"
            | "kwin_wayland"
            | "gnome-shell"
            | "xwayland"
            | "dbus-daemon"
            | "dbus-broker"
            | "pipewire"
            | "wireplumber"
            | "bash"
            | "zsh"
            | "fish"
            | "sh"
            | "dash"
            | "ash"
            | "nu"
            | "kitty"
            | "alacritty"
            | "foot"
            | "wezterm-gui"
            | "ghostty"
            | "konsole"
            | "tmux"
            | "screen"
            | "login"
            | "sddm"
            | "gdm"
            | "lightdm"
            | "steam"
    )
}

/// Parses a single `/proc/<pid>/stat` line safely, handling spaces and `)` inside `comm`.
pub fn parse_stat_line(line: &str) -> Option<(u32, ProcInfo)> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }

    let pid = line[..open].trim().parse::<u32>().ok()?;
    let comm = line[open + 1..close].to_owned();
    let rest = line.get(close + 1..)?.trim_start();

    let mut fields = rest.split_ascii_whitespace();
    let _state = fields.next()?;
    let ppid = fields.next()?.parse::<u32>().ok()?;
    let pgrp = fields.next()?.parse::<u32>().ok()?;

    Some((pid, ProcInfo { ppid, pgrp, comm }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_snapshot(rows: &[(u32, u32, u32, &str)]) -> ProcSnapshot {
        let mut snap = ProcSnapshot::default();
        for &(pid, ppid, pgrp, comm) in rows {
            snap.children.entry(ppid).or_default().push(pid);
            snap.procs.insert(
                pid,
                ProcInfo {
                    ppid,
                    pgrp,
                    comm: comm.to_owned(),
                },
            );
        }
        snap
    }

    #[test]
    fn parses_stat_with_spaces_and_parens_in_comm() {
        let line = "12345 (Web (Content) Helper) S 1000 999 999 0 -1 4194304";
        let (pid, info) = parse_stat_line(line).unwrap();
        assert_eq!(pid, 12345);
        assert_eq!(info.comm, "Web (Content) Helper");
        assert_eq!(info.ppid, 1000);
        assert_eq!(info.pgrp, 999);
    }

    #[test]
    fn descendant_tree_includes_root_and_children() {
        let snap = build_snapshot(&[
            (100, 1, 100, "systemd"),
            (200, 100, 200, "firefox"),
            (201, 200, 200, "RDD Process"),
            (202, 201, 200, "AudioIPC"),
            (300, 100, 300, "kitty"),
        ]);
        let desc = snap.descendant_pids(200);
        assert!(desc.contains(&200));
        assert!(desc.contains(&201));
        assert!(desc.contains(&202));
        assert!(!desc.contains(&300));
        assert!(!desc.contains(&100));
    }

    #[test]
    fn related_pids_catches_wine_proton_siblings_without_crossing_boundaries() {
        let snap = build_snapshot(&[
            (10, 1, 10, "Hyprland"),
            (20, 10, 20, "steam"),
            (30, 20, 30, "reaper"),
            (31, 30, 30, "wine64-preloader"),
            (32, 30, 30, "wineserver"),
            (40, 10, 40, "kitty"),
            (41, 40, 41, "fish"),
            (42, 41, 42, "mpv"),
            (43, 41, 43, "paplay"),
        ]);

        // Wine/Proton window (31) shares non-boundary parent `reaper` (30) -> catches wineserver (32), stops before steam (20)
        let wine_related = snap.related_pids(31);
        assert!(wine_related.contains(&30));
        assert!(wine_related.contains(&31));
        assert!(wine_related.contains(&32));
        assert!(!wine_related.contains(&20));
        assert!(!wine_related.contains(&10));

        // Terminal window (40) or mpv (42) must NOT pull in sibling `paplay` (43) across `fish`/`kitty`
        let mpv_related = snap.related_pids(42);
        assert!(mpv_related.contains(&42));
        assert!(!mpv_related.contains(&41));
        assert!(!mpv_related.contains(&40));
        assert!(!mpv_related.contains(&43));
    }
}
