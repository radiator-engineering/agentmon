//! agentmon — a terminal UI that monitors this Mac (htop-style system view)
//! alongside live agentsview coding-agent activity.
//!
//! Reliability contract (see the build spec): memory-safe and panic-free in
//! the steady state, the event loop never blocks on I/O (all reqwest and
//! `agentsview` subprocess calls run in a spawned task and arrive over a
//! channel), the terminal is always restored, and the UI degrades gracefully
//! when the daemon is offline.

mod agentsview;
mod app;
mod sys;
mod ui;
mod util;

use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{Event, EventStream};
use futures_util::StreamExt;
use tokio::sync::{Notify, mpsc, watch};

use crate::agentsview::{AgentData, PollConfig, poll_task};
use crate::app::App;
use crate::sys::SystemMonitor;

/// Runtime configuration, assembled from command-line arguments.
struct Config {
    base_url: String,
    fast: Duration,
    slow: Duration,
    tick: Duration,
    use_agentsview: bool,
    use_cli_cost: bool,
    /// When set, show only sessions that started at or after this Unix-seconds
    /// cutoff. `None` shows the full recent list.
    since: Option<i64>,
}

impl Config {
    /// Parse a small set of flags. Unknown flags print usage and exit; bad
    /// values fall back to defaults rather than failing.
    fn from_args() -> Config {
        let mut cfg = Config {
            base_url: "http://127.0.0.1:8080".to_string(),
            fast: Duration::from_secs(2),
            slow: Duration::from_secs(30),
            tick: Duration::from_millis(250),
            use_agentsview: true,
            use_cli_cost: true,
            since: None,
        };
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--no-agentsview" => cfg.use_agentsview = false,
                "--no-cost" => cfg.use_cli_cost = false,
                "--url" => {
                    if let Some(v) = args.next() {
                        cfg.base_url = v.trim_end_matches('/').to_string();
                    }
                }
                "--fast" => {
                    if let Some(ms) = args.next().and_then(|v| v.parse::<u64>().ok()) {
                        cfg.fast = Duration::from_millis(ms.max(250));
                    }
                }
                "--slow" => {
                    if let Some(ms) = args.next().and_then(|v| v.parse::<u64>().ok()) {
                        cfg.slow = Duration::from_millis(ms.max(1000));
                    }
                }
                "--since" => {
                    // A bad value here would silently show everything, which is
                    // the opposite of the request, so reject it loudly.
                    let value = args.next().unwrap_or_default();
                    match crate::util::parse_since_arg(&value, crate::ui::now_unix()) {
                        Some(cut) => cfg.since = Some(cut),
                        None => {
                            eprintln!(
                                "agentmon: could not parse --since value '{value}' \
                                 (use 'launch', a date like 2026-09-05, or an RFC 3339 time)\n"
                            );
                            print_usage();
                            std::process::exit(2);
                        }
                    }
                }
                "-h" | "--help" => {
                    print_usage();
                    std::process::exit(0);
                }
                other => {
                    eprintln!("agentmon: unknown argument '{other}'\n");
                    print_usage();
                    std::process::exit(2);
                }
            }
        }
        cfg
    }
}

fn print_usage() {
    println!(
        "agentmon — system + agentsview terminal monitor\n\n\
         USAGE:\n    agentmon [OPTIONS]\n\n\
         OPTIONS:\n\
         \x20   --url <URL>        agentsview base URL (default http://127.0.0.1:8080)\n\
         \x20   --fast <MS>        session poll interval in ms (default 2000, min 250)\n\
         \x20   --slow <MS>        cost/projects poll interval in ms (default 30000, min 1000)\n\
         \x20   --since <WHEN>     show only sessions started at/after WHEN:\n\
         \x20                      'launch' (this run), a date (2026-09-05), or an RFC 3339 time\n\
         \x20   --no-agentsview    run system-only; do not poll the daemon\n\
         \x20   --no-cost          skip the `agentsview usage daily` cost calls\n\
         \x20   -h, --help         print this help\n\n\
         KEYS: q quit · Tab switch · 1/2/3 tabs · j/k move · Enter pin · Space pause · ? help"
    );
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = Config::from_args();
    // ratatui::init installs a panic hook that restores the terminal, so a
    // panic anywhere still leaves the user's shell intact.
    let mut terminal = ratatui::init();
    let result = run(&mut terminal, cfg).await;
    ratatui::restore();
    result
}

/// The event loop, kept in its own function so `restore()` always runs after
/// it — on the normal path and on any `?` early return.
async fn run(terminal: &mut ratatui::DefaultTerminal, cfg: Config) -> anyhow::Result<()> {
    let mut app = App::new(SystemMonitor::host_name());
    let mut monitor = SystemMonitor::new();

    // Prime the first system snapshot so the opening frame is not empty.
    app.on_tick(monitor.refresh());

    // Poller -> UI data channel, plus the selected-session watch and a manual
    // refresh signal. All agentsview I/O lives in the spawned task.
    let (data_tx, mut data_rx) = mpsc::channel::<AgentData>(16);
    let (sel_tx, sel_rx) = watch::channel::<Option<String>>(None);
    let refresh = Arc::new(Notify::new());
    if cfg.use_agentsview {
        let poll_cfg = PollConfig {
            base_url: cfg.base_url.clone(),
            fast: cfg.fast,
            slow: cfg.slow,
            use_cli_cost: cfg.use_cli_cost,
            since_unix: cfg.since,
        };
        tokio::spawn(poll_task(poll_cfg, data_tx, sel_rx, Arc::clone(&refresh)));
    }

    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(cfg.tick);
    let mut last_selected: Option<String> = None;

    loop {
        terminal.draw(|f| ui::render(f, &mut app))?;
        if app.should_quit {
            return Ok(());
        }

        tokio::select! {
            maybe_ev = events.next() => {
                match maybe_ev {
                    Some(Ok(Event::Key(key))) => {
                        // `r` triggers an immediate poller refresh.
                        if matches!(key.code, crossterm::event::KeyCode::Char('r'))
                            && key.kind != crossterm::event::KeyEventKind::Release
                        {
                            refresh.notify_one();
                        }
                        app.handle_key(key);
                    }
                    Some(Ok(_)) => {}                 // resize/mouse/paste: next draw reflows
                    Some(Err(_)) | None => return Ok(()), // input stream closed
                }
            }
            _ = ticker.tick() => {
                app.tick = app.tick.wrapping_add(1);
                if !app.paused {
                    app.on_tick(monitor.refresh());
                }
            }
            Some(data) = data_rx.recv() => {
                if !app.paused {
                    app.apply(data);
                }
            }
        }

        // Tell the poller which session's tail to follow when it changes.
        let current = app.selected_session_id();
        if current != last_selected {
            let _ = sel_tx.send(current.clone());
            last_selected = current;
        }
    }
}
