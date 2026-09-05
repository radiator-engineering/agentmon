# How-to guides

Each guide here solves one task. It assumes you have already built agentmon and
run it once. If you have not, start with the [Tutorial](tutorial.md).

## Install agentmon on your PATH

Build the release binary and copy it to a directory on your `PATH`:

```sh
cargo build --release
install -m 755 target/release/agentmon ~/.local/bin/agentmon
```

Confirm the shell finds it:

```sh
which agentmon
```

You can now run `agentmon` from any directory.

## Point agentmon at a remote agentsview daemon

By default agentmon reads the daemon at `http://127.0.0.1:8080`. To read a
daemon on another host or port, pass `--url`:

```sh
agentmon --url http://192.168.1.20:8080
```

agentmon strips a trailing slash from the URL, so `.../` and `...` both work.

Note: cost figures come from the local `agentsview` command-line tool, not from
the daemon URL. A remote `--url` does not change where cost comes from. See
[Run without cost](#run-without-cost-figures) if the local CLI is absent.

## Run system-only, with no agents data

To watch only the machine and skip all agentsview network calls, pass
`--no-agentsview`:

```sh
agentmon --no-agentsview
```

The Overview and System tabs work as normal. The Agents tab and the spend and
session panels show a calm offline message. This is the right mode on a host
that has no daemon.

## Run without cost figures

Cost comes from running `agentsview usage daily --json` as a subprocess. To skip
those calls, for example when the `agentsview` CLI is not installed, pass
`--no-cost`:

```sh
agentmon --no-cost
```

The spend panel shows `cost n/a`. Everything else, including the session list
from the daemon, still works.

## Change how often agentmon polls

Two intervals control polling:

- `--fast <MS>` sets the session and message-tail poll interval. The default is
  2000 ms. The floor is 250 ms.
- `--slow <MS>` sets the cost and projects poll interval. The default is
  30000 ms. The floor is 1000 ms.

To poll sessions twice as often and cost every minute:

```sh
agentmon --fast 1000 --slow 60000
```

Lower intervals give fresher data at the cost of more requests. Values below the
floor are raised to the floor.

## Show only recent sessions, or start fresh each run

By default agentmon lists the most recent sessions, including old ones. To limit
the list by start time, use `--since`.

To start the list clean on every run, so it shows only sessions that begin after
the monitor starts:

```sh
agentmon --since launch
```

To show only sessions from a specific date onward:

```sh
agentmon --since 2026-09-05
```

To use an exact instant, pass an RFC 3339 timestamp:

```sh
agentmon --since 2026-09-05T18:00:00Z
```

Notes:

- This is a display filter. It hides older sessions in agentmon and deletes
  nothing in agentsview.
- The filter uses each session's start time. A session that started before the
  cutoff stays hidden even if it is still running.
- Cost and projects are aggregate figures and are not filtered.

To delete old sessions from agentsview itself, which affects every agentsview
tool, use the agentsview command instead. Preview first with `--dry-run`:

```sh
agentsview prune --before 2026-09-05 --dry-run
```

agentsview syncs sessions from the agents' own transcript files, so a later full
resync can re-import pruned sessions. The agentmon filter above avoids that
problem because it deletes nothing.

## Run agentmon in a herdr terminal workspace

To give agentmon its own full-width tab in a herdr workspace, create the tab,
name the pane, and run the binary in it. Replace `w2` with your workspace id.

```sh
herdr tab create --workspace w2 --cwd "$HOME" --label "monitor: system + agents" --no-focus
# read the new pane id from the JSON result, for example w2:p7
herdr pane rename w2:p7 agentmon
herdr pane run w2:p7 "agentmon"
```

To confirm it is drawing, read the visible viewport:

```sh
herdr pane read w2:p7 --source visible --lines 40
```

agentmon runs on the terminal's alternate screen. A larger `--lines` value does
not recover scrolled-off rows, because alternate-screen rows do not enter the
host scrollback. Read `--source visible` for the current frame.

## Reconnect after the daemon was down

If agentmon shows the daemon offline, start or restart the daemon, then press
`r` inside agentmon. This forces an immediate poll rather than waiting for the
next interval. The status dot returns to its connected color when the next fetch
succeeds.

## Read the process table for a specific resource

On the System tab:

1. Press `p` to cycle the sort between CPU, memory, and name. The panel title
   shows the current sort.
2. Press `f` to show only recognized coding-agent processes. Press `f` again, or
   `Esc`, to clear the filter.
3. Move the selection with `j` and `k` or the arrow keys.

## Recover a frozen or garbled terminal

agentmon restores the terminal on every exit path, including a panic. If a force
kill (for example `kill -9`) leaves the terminal in a raw state, reset it:

```sh
reset
```

This is a terminal recovery command, not an agentmon command. You rarely need
it.
