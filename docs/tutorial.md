# Tutorial: your first run of agentmon

This tutorial takes you from a fresh checkout to a running monitor. You will
build the binary, start it, move between its three tabs, and follow one live
agent session. It should take about ten minutes.

By the end you will know what each tab shows and how to drive the interface by
keyboard.

## Before you start

You need:

- A macOS machine. The load average and per-process CPU figures assume a Unix
  host.
- A Rust toolchain, version 1.85 or newer. Check it with `rustc --version`.
- The source checked out at a path you can `cd` into.

The agents tabs read the agentsview daemon. You do not need it for this
tutorial. When the daemon is absent, the agents panels show a calm offline
message and the system panels keep working. If you do run agentsview, the
agents tabs fill with real data as you go.

## Step 1: build the binary

From the project root, build a release binary:

```sh
cargo build --release
```

The first build downloads and compiles the dependencies, so it takes a few
minutes. Later builds are fast. When it finishes, the binary is at
`target/release/agentmon`.

Expected result: the last line reads `Finished \`release\` profile`.

## Step 2: start the monitor

Run it:

```sh
cargo run --release
```

The terminal switches to a full-screen view. You see a header across the top
with the agentmon logo, a tab strip, a clock, and the host uptime. The body
shows the Overview tab. A footer runs along the bottom with key hints and, on
the right, today's spend.

Expected result: the CPU gauge and the memory bar show live numbers that change
as you watch.

## Step 3: read the Overview tab

The Overview tab is a calm digest of the whole machine and your agents. Read it
left to right:

- The CPU gauge and its history sparkline.
- The memory bar.
- Load average and uptime.
- The top processes by CPU.
- On the right: spend, the active session list, and the top projects.

You do not act on this tab. It is the at-a-glance summary.

## Step 4: switch to the System tab

Press `2`.

The System tab is the htop-style view. On the left is a CPU history strip over
one gauge per core. On the right are the memory and swap bars, the load and
uptime, and the full process table.

Now sort the process table. Press `p` once to sort by memory, again for name,
and a third time to return to CPU. The title of the panel shows the current
sort.

Filter the table to agent processes only. Press `f`. The table now lists only
recognized coding-agent processes. Press `f` again, or `Esc`, to clear the
filter.

Expected result: the process table reorders when you press `p`, and shrinks to
agent processes when you press `f`.

## Step 5: follow a live agent session

Press `3` to open the Agents tab.

The left column is a list of agentsview sessions. The right column is the
detail: a header for the selected session and its live message tail.

Move the selection with `j` and `k` (or the arrow keys). As you move, the
detail on the right updates to the session you land on, and its message tail
starts to follow.

Press `Enter` to pin the tail to the selected session and follow the newest
messages. New messages appear at the bottom.

Scroll back through the history with `PgUp`. This detaches the follow, so the
view stays where you put it. Press `G` to jump back to the bottom and resume
following. Press `g` to jump to the top.

Expected result: with agentsview running, the message tail shows real, time-
stamped, role-tinted messages, and `G` snaps you to the newest one.

If agentsview is not running, this panel shows `agentsview offline`. That is
expected. Start the daemon and press `r` to reconnect.

## Step 6: pause and quit

Press `Space` to pause live updates. The clock and gauges hold their last
values. Press `Space` again to resume.

Press `q` to quit. The terminal returns to your shell, restored to its normal
state.

Expected result: your shell prompt returns with no visual artifacts left on
screen.

## What you learned

You built and ran agentmon, read all three tabs, sorted and filtered the
process table, and followed a live agent session. You now know the core key
bindings: `1` `2` `3` to switch tabs, `j` `k` to move, `Enter` to pin, `Space`
to pause, and `q` to quit.

## Next steps

- To solve specific tasks, such as pointing agentmon at a remote daemon or
  running it inside a terminal workspace, read the [How-to guides](how-to.md).
- For the full list of flags, keys, and panels, read the [Reference](reference.md).
- To understand how agentmon stays responsive and never freezes, read the
  [Explanation](explanation.md).
