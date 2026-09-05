# agentmon

A terminal UI that monitors this Mac and your live agentsview coding-agent
activity in one view. It shows an htop-style system panel (CPU, per-core load,
memory, swap, load average, processes) beside agentsview sessions, spend, and a
live message tail.

Built with [ratatui](https://ratatui.rs) 0.30, [sysinfo](https://docs.rs/sysinfo)
0.39, [reqwest](https://docs.rs/reqwest) 0.13, and [tokio](https://tokio.rs) 1.53.

## What you see

Three tabs, each with a header (logo, tab strip, clock, uptime, live dot) and a
footer (key hints, an agentsview status dot, today/7-day spend):

- **Overview** — a calm digest: CPU gauge and sparkline, memory bar, load and
  uptime, top processes, plus spend, active sessions, and top projects.
- **System** — htop-style: a CPU history strip, one gauge per core, memory and
  swap bars, and the full scrollable process table (sortable, filterable).
- **Agents** — master/detail: a selectable session list on the left; the
  selected session's header and live, role-tinted message tail on the right.

The layout recomputes every frame from the terminal size. Panels drop rather
than render squished. Below 40x10 it shows a single "too small" message.

## Requirements

- macOS (the load average and per-process CPU normalization assume a Unix host).
- Rust 1.86 or newer (this crate uses edition 2024). Verified on rustc 1.96.
- The agentsview daemon on `http://127.0.0.1:8080` for the agents panels, and
  the `agentsview` CLI on `PATH` for dollar cost. Both are optional — without
  them the system panels still work and the agents panels show a calm offline
  or "cost n/a" message.

## Build and run

```sh
cargo run --release
```

Options:

```
--url <URL>        agentsview base URL (default http://127.0.0.1:8080)
--fast <MS>        session poll interval in ms (default 2000, min 250)
--slow <MS>        cost/projects poll interval in ms (default 30000)
--no-agentsview    run system-only; do not poll the daemon
--no-cost          skip the `agentsview usage daily` cost calls
-h, --help         print help
```

## Keys

| Key | Action |
| --- | --- |
| `q` / `Ctrl-C` | quit |
| `Tab` / `Shift-Tab` | next / previous tab |
| `1` / `2` / `3` | jump to Overview / System / Agents |
| `j` / `k` or `↓` / `↑` | move selection (sessions on Agents, processes on System) |
| `Enter` | pin the selected session's tail and follow it |
| `PgUp` / `PgDn` | scroll the message tail (detaches follow) |
| `g` / `G` | top / bottom of the tail |
| `Space` | pause / resume live updates |
| `r` | force a refresh / reconnect |
| `f` | agents-only filter in the process table (System) |
| `p` | cycle the process sort: cpu → mem → name (System) |
| `?` | toggle the help overlay |
| `Esc` | close help, or clear the process filter |

## How it stays reliable

- **The event loop never blocks on I/O.** All reqwest calls and the `agentsview`
  subprocess run in a spawned tokio task and deliver results over a channel. A
  hung or absent daemon cannot freeze or crash the UI.
- **It degrades gracefully.** On a failed fetch it keeps the last good data,
  marks the status dot offline (amber when stale, red when down), and shows a
  calm reconnect message.
- **The terminal is always restored.** `ratatui::init` installs a panic hook,
  and the render loop lives in its own function so restore runs on every exit
  path.
- **No panics in the steady state.** No `unwrap`/`expect` or panicking index is
  reachable from the loop, poller, or render. Float sorts use
  `partial_cmp(...).unwrap_or(Equal)`.

## Notes

- The header clock is UTC (no timezone dependency is pulled in).
- Cost is CLI-only; there is no REST route for the daily series. All money is
  microdollars (dollars = microdollars / 1,000,000).
- The `/api/v1/projects` route is accepted as either the wrapped object the live
  daemon returns or the bare array the reference documents.

## Tests

```sh
cargo test
```

Unit tests cover the pure logic (byte/count/dollar/age formatting, RFC3339
parsing, agent classification, word wrapping, breakpoint selection, and the
app's key/selection reducer). A deserialization test parses trimmed but real
JSON captured from the live daemon and CLI, so field names and casing stay
correct without a running daemon.
