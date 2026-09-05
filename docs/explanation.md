# Explanation: how agentmon is built

This document explains the design of agentmon: why it stays responsive, how its
parts fit together, and the reasons behind a few choices that are not obvious
from the code. It is background reading, not a set of instructions. For those,
see the [How-to guides](how-to.md) and the [Reference](reference.md).

## The problem it solves

The agentsview tool has no interface of its own. Its data reaches you through
REST routes and a command-line tool. Watching the machine at the same time means
a second tool, usually htop. agentmon puts both in one view: an htop-style
system panel beside live agentsview sessions, spend, and a message tail.

## The core design rule: never block the event loop

A terminal interface has one job that must never stall: redraw on time and
respond to keys. Network calls and subprocesses are slow and can hang. If the
draw loop waited on them, one slow request would freeze the whole interface.

agentmon keeps all slow work off the draw loop. The design has two halves that
talk over channels:

- The **event loop** runs in `main.rs`. Each pass draws a frame, then waits on
  three sources at once with `tokio::select!`: keyboard and resize events, a
  timer tick, and a channel of fresh data. Whichever is ready first wakes the
  loop. Drawing and key handling never wait on the network.
- The **poller** runs in a separate task, spawned once at start. It owns every
  network call and the cost subprocess. It sends results back to the event loop
  over a channel. It reads which session to follow from a watch channel, and a
  notify handle lets the `r` key trigger an immediate poll.

Because the two halves share nothing but channels, a hung or absent daemon
cannot freeze or crash the interface. The worst case is stale data and an amber
or red status dot.

## Two poll speeds

The poller runs two intervals, not one:

- The **fast interval** (default 2 seconds) refreshes the session list and the
  message tail of the selected session. This is the data you watch change.
- The **slow interval** (default 30 seconds) refreshes the projects table and
  the dollar cost. This data changes slowly, and the cost path runs a
  subprocess, which is more expensive than a REST call.

Splitting the intervals keeps the common case cheap while the numbers you stare
at stay fresh. Both intervals use a delayed catch-up policy, so a slow tick does
not cause a burst of queued ticks afterward.

## The system snapshot

System figures come from the `sysinfo` crate, refreshed on the timer tick. Two
details shape the code:

- CPU percentages need two refreshes spaced apart before the first reading is
  valid. agentmon primes one snapshot at start so the opening frame is not
  empty.
- The per-process CPU figure from the library is summed across cores. agentmon
  divides by the core count so the number matches what htop shows.

The tick also pushes the current CPU and memory percentages into short history
buffers. The sparklines read those buffers.

## Reliability contract

agentmon holds to four rules. They are stated in the header comment of
`main.rs` and enforced through the code.

1. **The event loop never blocks on input or output.** All REST calls and the
   subprocess live in the spawned poller and arrive over a channel.
2. **The interface degrades gracefully.** On a failed fetch, agentmon keeps the
   last good data, marks the status dot, and shows a calm reconnect message. It
   does not clear the screen or error out.
3. **The terminal is always restored.** `ratatui::init` installs a panic hook
   that restores the terminal, and the event loop sits in its own function so
   the restore call runs on every exit path.
4. **No panics in the steady state.** No `unwrap`, `expect`, or panicking index
   is reachable from the loop, poller, or render. Sorts on floating-point values
   use `partial_cmp(...).unwrap_or(Equal)`, which cannot panic on a `NaN`.

The cost subprocess is a specific case of rule 1. It runs under a four-second
timeout with kill-on-drop, so a stuck `agentsview` process cannot hold up the
poller.

## Handling messy real-world data

The daemon's data does not always match its reference. agentmon reads it
defensively:

- **Lenient row parsing.** A list of sessions or messages is parsed row by row.
  One malformed row is dropped and the rest load. A single bad record never
  blanks the whole panel.
- **The projects route has two shapes.** The live daemon wraps the array in an
  object; the reference documents a bare array. agentmon accepts either.
- **Message ordinals are sparse, and the tail must be the newest.** A plain
  request returns the oldest page. agentmon asks for `direction=desc` to get the
  live tail, then sorts ascending for display.
- **Selection follows the session id, not the row.** When the list refreshes and
  rows shift, the selection stays on the same session rather than jumping to
  whatever now sits at the old row number.

## Why the clock is UTC

The header clock is UTC on purpose. A local-time clock would pull in a timezone
database and its lookup rules. For a small monitor, that dependency is not worth
it. The clock is a coarse "is this thing live" signal, not a precise local
timestamp.

## The layout model

Every panel is a function that draws into a rectangle. The root render function
splits the frame from the current terminal size on each pass, so the interface
reflows continuously as you resize. Rather than squeeze a panel into too little
space, the layout drops it: secondary panels go first as height shrinks, and
below a hard floor of 40 by 10 the interface shows a single "too small" message.
Each panel also returns early above a one-row height, so a tight split never
leaves a half-drawn border.

## Module map

| Module | Responsibility |
| --- | --- |
| `main.rs` | Argument parsing, terminal setup, and the event loop. |
| `app.rs` | Application state and the key and selection reducer. |
| `sys.rs` | The `sysinfo` snapshot and process classification. |
| `agentsview.rs` | The poller, the REST and CLI calls, and the data types. |
| `util.rs` | Pure helpers: formatting, parsing, and the layout thresholds. |
| `ui/mod.rs` | The render entry point and the header and footer. |
| `ui/theme.rs` | The color palette and the color-selection functions. |
| `ui/widgets.rs` | Shared render pieces: panels, gauges, sparklines, tables. |
| `ui/overview.rs`, `ui/system.rs`, `ui/agents.rs` | The three tab layouts. |

## Testing approach

The unit tests cover the pure logic: byte, count, dollar, and age formatting;
RFC 3339 parsing; agent classification; word wrapping; the layout thresholds;
and the key and selection reducer. A deserialization test parses trimmed but
real JSON captured from the live daemon and CLI, so the field names and casing
stay correct without a running daemon. This keeps the test suite fast and
independent of any network service.
