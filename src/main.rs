mod hypr;
mod notify;
mod proc_tree;
mod pulse;

use notify::OsdBackend;
use proc_tree::ProcSnapshot;
use pulse::Action;
use std::env;
use std::process;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    Up,
    Down,
    Mute,
}

struct CliConfig {
    kind: CommandKind,
    step: u32,
    max: u32,
    osd: OsdBackend,
}

fn print_help() {
    println!(
        "hypr-appvol {} — zero-daemon active-window volume & mute controller\n\n\
USAGE:\n    hypr-appvol <up|down|mute> [OPTIONS]\n\n\
OPTIONS:\n    \
    --step <N>                    Volume step percentage (1..=100, default: 2)\n    \
    --max <N>                     Maximum volume percentage (1..=200, default: 100)\n    \
    --osd <auto|swayosd|notify|none>  OSD notification backend (default: auto)\n    \
    -h, --help                    Print help\n    \
    -V, --version                 Print version",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_osd(val: &str) -> Result<OsdBackend, String> {
    match val.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(OsdBackend::Auto),
        "swayosd" => Ok(OsdBackend::SwayOsd),
        "notify" | "notify-send" => Ok(OsdBackend::NotifySend),
        "none" | "off" => Ok(OsdBackend::None),
        other => Err(format!("invalid --osd value '{other}'")),
    }
}

fn parse_u32_range(flag: &str, val: &str, min: u32, max: u32) -> Result<u32, String> {
    let parsed = val
        .parse::<u32>()
        .map_err(|_| format!("invalid {flag} value '{val}'"))?;
    if parsed < min || parsed > max {
        return Err(format!("{flag} must be between {min} and {max}"));
    }
    Ok(parsed)
}

fn parse_args() -> Result<Option<CliConfig>, String> {
    let mut args = env::args().skip(1);
    let mut kind: Option<CommandKind> = None;
    let mut step = 2u32;
    let mut max = 100u32;
    let mut osd = OsdBackend::Auto;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("hypr-appvol {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "up" => kind = Some(CommandKind::Up),
            "down" => kind = Some(CommandKind::Down),
            "mute" => kind = Some(CommandKind::Mute),
            "--step" => {
                let val = args.next().ok_or("--step requires a value")?;
                step = parse_u32_range("--step", &val, 1, 100)?;
            }
            "--max" => {
                let val = args.next().ok_or("--max requires a value")?;
                max = parse_u32_range("--max", &val, 1, 200)?;
            }
            "--osd" => {
                let val = args.next().ok_or("--osd requires a value")?;
                osd = parse_osd(&val)?;
            }
            _ if arg.starts_with("--step=") => {
                step = parse_u32_range("--step", &arg["--step=".len()..], 1, 100)?;
            }
            _ if arg.starts_with("--max=") => {
                max = parse_u32_range("--max", &arg["--max=".len()..], 1, 200)?;
            }
            _ if arg.starts_with("--osd=") => {
                osd = parse_osd(&arg["--osd=".len()..])?;
            }
            other => return Err(format!("unknown argument '{other}' (see --help)")),
        }
    }

    let kind = kind.ok_or_else(|| "missing command: expected up, down, or mute".to_owned())?;
    Ok(Some(CliConfig {
        kind,
        step,
        max,
        osd,
    }))
}

fn run() -> Result<(), String> {
    let Some(cfg) = parse_args()? else {
        return Ok(());
    };

    let Some(win) = hypr::query_active_window()? else {
        return Ok(());
    };

    let inputs = pulse::list_sink_inputs()?;
    if inputs.is_empty() {
        return Ok(());
    }

    let snap = ProcSnapshot::capture();
    let matched = pulse::match_sink_inputs(&inputs, &win, &snap);
    if matched.is_empty() {
        return Ok(());
    }

    let action = match cfg.kind {
        CommandKind::Up => Action::Up {
            step: cfg.step,
            max: cfg.max,
        },
        CommandKind::Down => Action::Down {
            step: cfg.step,
            max: cfg.max,
        },
        CommandKind::Mute => Action::Mute,
    };

    let res = pulse::apply_action(&matched, action)?;
    let app = pulse::display_name(&win, &matched);
    notify::send_osd(cfg.osd, &app, res.volume_pct, res.muted);

    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("hypr-appvol: {err}");
        process::exit(1);
    }
}
