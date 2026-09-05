# Reference

Technical description of agentmon: its command line, key bindings, tabs and
panels, data sources, status indicator, and layout thresholds. For step-by-step
help, see the [Tutorial](tutorial.md) and the [How-to guides](how-to.md).

## Synopsis

```
agentmon [OPTIONS]
```

agentmon runs until you quit. It draws a full-screen terminal interface and
polls the agentsview daemon in the background.

## Options

| Option | Argument | Default | Description |
| --- | --- | --- | --- |
| `--url` | URL | `http://127.0.0.1:8080` | agentsview daemon base URL. A trailing slash is stripped. |
| `--fast` | milliseconds | `2000` | Session and message-tail poll interval. Floor 250. |
| `--slow` | milliseconds | `30000` | Cost and projects poll interval. Floor 1000. |
| `--since` | when | none | Show only sessions started at or after this cutoff. See below. |
| `--no-agentsview` | none | off | Run system-only. Make no daemon requests. |
| `--no-cost` | none | off | Skip the `agentsview usage daily` cost calls. |
| `-h`, `--help` | none | | Print usage and exit. |

Argument handling:

- A value below a stated floor is raised to the floor.
- An unparsable `--fast` or `--slow` value is ignored and the default stays.
- An unknown flag prints usage and exits with status 2.
- `--help` prints usage and exits with status 0.

### The `--since` cutoff

`--since <WHEN>` accepts one of these forms for `WHEN`:

| Form | Example | Meaning |
| --- | --- | --- |
| `launch` or `now` | `--since launch` | The moment agentmon started. Each run begins clean. |
| A date | `--since 2026-09-05` | Midnight UTC on that date. |
| An RFC 3339 time | `--since 2026-09-05T18:00:00Z` | That exact instant. |

Behavior:

- The filter compares each session's `started_at` to the cutoff. A session that
  started before the cutoff is hidden, even if it is still running.
- A session with an unreadable `started_at` is hidden while a cutoff is set.
- The filter changes only what agentmon shows. It deletes nothing in agentsview.
- Cost and projects are aggregate figures. `--since` does not filter them.
- An unparsable `WHEN` prints an error and usage, then exits with status 2. This
  is stricter than `--fast` and `--slow`, so a typo never silently shows the
  whole history.

## Key bindings

| Key | Context | Action |
| --- | --- | --- |
| `q` | any | Quit. |
| `Ctrl-C` | any | Quit. |
| `Tab` | any | Next tab. |
| `Shift-Tab` | any | Previous tab. |
| `1` | any | Go to Overview. |
| `2` | any | Go to System. |
| `3` | any | Go to Agents. |
| `Space` | any | Pause or resume live updates. |
| `r` | any | Force an immediate poll and reconnect. |
| `?` | any | Toggle the help overlay. |
| `j`, `Down` | any | Move the selection down. |
| `k`, `Up` | any | Move the selection up. |
| `f` | System | Toggle the agents-only process filter. |
| `p` | System | Cycle the process sort: CPU, memory, name. |
| `Enter` | Agents | Pin the tail to the selected session and follow. |
| `PgUp` | Agents | Scroll the tail up. Detaches follow. |
| `PgDn` | Agents | Scroll the tail down. |
| `g` | Agents | Jump to the top of the tail. Detaches follow. |
| `G` | Agents | Jump to the bottom of the tail. Resumes follow. |
| `Esc` | any | Close the help overlay, or clear the process filter. |

The selection keys act on the session list on the Agents tab and on the process
table on the System tab. While the help overlay is open, only `q`, `Esc`, and
`?` respond.

## Tabs and panels

### Overview

A calm digest of the machine and your agents. It contains:

- CPU gauge with a history sparkline.
- Memory bar, with a swap bar when swap exists.
- Load average and uptime.
- Top processes by CPU.
- Spend: today, seven-day, and total.
- The active session list.
- The top projects by session count.

### System

The htop-style view. It contains:

- A CPU history strip.
- One line gauge per core, in a grid.
- Memory and swap bars, with a memory-history sparkline below them.
- Load average, uptime, and the host name.
- The full, scrollable process table, with columns for PID, CPU percent, memory
  percent, and command. Recognized coding-agent processes carry a colored dot.

### Agents

A master/detail view of agentsview sessions. It contains:

- The session list, showing the agent, a health grade, the project, a live
  marker while signals are pending, a tool-failure count, the age, and the
  message count.
- The session header for the current selection: agent, health grade and score,
  project, git branch, termination status, message and token counts, model, and
  the working directory.
- The live message tail, newest at the bottom, tinted by role.

## Data sources

agentmon reads three REST routes on the daemon and one command-line tool:

| Source | Purpose | Poll interval |
| --- | --- | --- |
| `GET /api/v1/sessions?limit=25&include_children=false` | The session list. | `--fast` |
| `GET /api/v1/sessions/{id}/messages?limit=30&direction=desc&roles=user,assistant` | The message tail for the selected session, newest first. | `--fast` |
| `GET /api/v1/projects` | The projects table. | `--slow` |
| `agentsview usage daily --json` | Dollar cost. Run as a subprocess. | `--slow` |

Notes:

- Money values from the CLI are microdollars. Dollars equal microdollars
  divided by 1,000,000.
- The cost series has no REST route. It comes only from the CLI.
- The `/api/v1/projects` route is accepted as either the wrapped object the live
  daemon returns or the bare array the reference documents.
- A single malformed row in a list is dropped. The rest of the list still
  loads.

## Status indicator

The dot in the footer shows the agentsview connection state:

| State | Meaning |
| --- | --- |
| Connected (green) | The last fetch succeeded. |
| Degraded (amber) | Data is stale. A recent fetch did not refresh it. |
| Offline (red) | The daemon is unreachable. |

Press `r` to force a reconnect.

## Layout thresholds

agentmon recomputes its layout every frame from the terminal size. Panels drop
rather than render squished.

| Threshold | Condition | Effect |
| --- | --- | --- |
| Floor | width < 40 or height < 10 | Draw only a "too small" message. |
| Narrow width | width < 80 | Tabs collapse to a single stacked column. |
| Very narrow width | width < 56 | Gauge and column labels are dropped. |
| Short height | height < 24 | Secondary panels, such as spend and projects, are dropped. |
| Very short height | height < 16 | Draw only the most important panel for the tab. |

## Runtime behavior

- The clock in the header is UTC. agentmon pulls in no timezone data.
- The interface runs on the terminal's alternate screen.
- The terminal is restored on every exit path, including a panic.
- When a fetch fails, agentmon keeps the last good data and marks the status
  dot.

## Requirements

- macOS. The load average and per-process CPU figures assume a Unix host.
- A Rust toolchain, version 1.85 or newer, for edition 2024. Verified on
  rustc 1.96.0.
- The agentsview daemon and the `agentsview` CLI are optional. Without them, the
  system panels still work.

## Build profile

The release profile in `Cargo.toml` sets `lto = true` and `strip = true`, so the
release binary is optimized and stripped of debug symbols.
