# hypr-appvol

Minimalist, zero-daemon active-window volume and mute controller for Hyprland (`0 MB` idle RAM, no async runtime).

## Features

- **Direct Hyprland IPC:** Queries `.socket.sock` (`j/activewindow`) via `UnixStream` without forking `hyprctl`.
- **Smart `/proc` PID Matching:** Resolves the active window's full descendant tree plus non-boundary parent/sibling/process-group trees (for Proton/Wine, browsers, and Electron apps) while stopping at compositor/shell/terminal boundaries.
- **Name/Binary Fallback:** Falls back to case-insensitive `application.process.binary`, `application.name`, and `application.id` matching for Flatpak or detached audio helpers.
- **Silent No-Op:** Exits `0` silently when the focused window has no active audio stream.
- **OSD & Notifications:** Uses `swayosd-client` when available and falls back to replaceable `notify-send` notifications (`x-canonical-private-synchronous:hypr-appvol`).

## Requirements

- Hyprland (running session with `$HYPRLAND_INSTANCE_SIGNATURE`)
- `pactl` (from `pipewire-pulse` / `libpulse`)
- Optional OSD: `swayosd-client` (SwayOSD) or `notify-send` (`mako` / `dunst`)

## Build & Install

```bash
git clone https://github.com/LaithAbuzaid/hypr-appvol.git
cd hypr-appvol
cargo build --release
install -Dm755 target/release/hypr-appvol ~/.local/bin/hypr-appvol
```

## Usage

```bash
hypr-appvol up                  # +2% (clamped to 100%)
hypr-appvol down                # -2% (clamped to 0%)
hypr-appvol mute                # toggle mute on focused app
hypr-appvol up --max 150        # allow boost up to 150%
hypr-appvol up --step 5         # custom step size
hypr-appvol up --osd notify     # force notify-send (auto|swayosd|notify|none)
```

## Hyprland Lua Keybinds

```lua
-- Active-Window App Volume (hypr-appvol, 2% steps)
hl.bind(mod .. " + ALT + mouse_down", hl.dsp.exec_cmd("hypr-appvol up"),   { submap_universal = true, description = "App Volume: Up (+2%)" })
hl.bind(mod .. " + ALT + mouse_up",   hl.dsp.exec_cmd("hypr-appvol down"), { submap_universal = true, description = "App Volume: Down (-2%)" })
hl.bind(mod .. " + ALT + Up",         hl.dsp.exec_cmd("hypr-appvol up"),   { repeating = true, submap_universal = true, description = "App Volume: Up (+2%)" })
hl.bind(mod .. " + ALT + Down",       hl.dsp.exec_cmd("hypr-appvol down"), { repeating = true, submap_universal = true, description = "App Volume: Down (-2%)" })
hl.bind(mod .. " + ALT + M",          hl.dsp.exec_cmd("hypr-appvol mute"), { submap_universal = true, description = "App Volume: Toggle Mute" })
```
