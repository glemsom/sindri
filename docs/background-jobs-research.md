# Background jobs: implementation research

Scope: current working-tree source and tests, including pre-existing uncommitted changes. Tests were read, not executed. No code was changed.

## Findings at a glance

Jobs are launch-owned supervised commands, not restartable detached services. Their logs and endings persist, but ownership and collection state do not. There is **no built-in `/jobs` command**: visibility comes through the terminal rail, model request context, subsequent tool results, and session files. The command catalogue and parser enumerate six built-ins without `/jobs` (`crates/sindri/src/commands.rs:12–55,257–287`).

## Lifecycle and ownership

Only terminal launches attach a `Jobs` registry to the shell; batch launches do not (`crates/sindri-core/src/launch.rs:283–298`). Explicit `background` must be boolean and is refused without a journal (`crates/sindri-core/src/run.rs:939–949`). With a registry, an unfinished ordinary command promotes when its configured timeout expires; explicit background shortens this initial wait to 100 ms. Commands finishing sooner remain ordinary foreground results. Cancellation takes precedence over promotion and stops the command (`crates/sindri-core/src/bash.rs:715–776`).

Promotion transfers the child and both stream readers to a writer thread. The registry tracks paths, start times, accounting baselines, stopping flags and thread handles; cloned shells share it through `Arc` (`crates/sindri-core/src/bash.rs:74–89,274–322`; `crates/sindri-core/src/run.rs:869,893–901`). A promoted result says “not finished” and supplies its journal path and initial byte count rather than pretending the command succeeded (`crates/sindri-core/src/run.rs:981–999`).

At most eight writer threads may remain active. Refusing a ninth promotion stops and waits for that child; finished writers free capacity even without collection. Finished entries and notices are retained until shutdown, so eight is a concurrency limit, not a lifetime storage limit (`crates/sindri-core/src/bash.rs:25,234–244,314–329`). Tests exercise refusal and reuse (`crates/sindri-core/tests/jobs.rs:491–542`).

The writer polls for termination, shutdown requests and the command-clock budget measured from original start. It records an ending independently of future model calls. Background elapsed time and retained output bytes are reconciled into run spending at turn/tool checkpoints, not by a continuously enforcing run-budget thread (`crates/sindri-core/src/bash.rs:204–222,282–305`; `crates/sindri-core/src/run.rs:639–658,718–720,749–757`). Command-clock enforcement has a real-process test (`crates/sindri-core/tests/jobs.rs:671–705`).

## Journal persistence and collection

Each promotion creates `jobs/<id>/` containing `cmd`, `started_ms`, `pid`, `pgid`, `out`, `err`, and stdout `tail`. The recorded PID/PGID identify the supervisor. Final JSON `status` contains exit, signal, elapsed milliseconds and `promoted`; it is written using `status.tmp` plus rename after the child exits and both readers finish (`crates/sindri-core/src/bash.rs:92–108,245–268,296–312,700–705`). This provides atomic publication, **not demonstrated power-loss durability**: the writer does not fsync.

Each stream journal retains at most 4 MiB while continuing to drain. Stdout alone maintains a rolling 1 KiB tail; stderr has no matching preview. Later write/rename failures are ignored, so files can silently under-report output. Initial journal creation failures propagate instead (`crates/sindri-core/src/pipe.rs:12–40,90–103`). Tests verify both caps without blocking the command and process cleanup on journal setup failure (`crates/sindri-core/tests/jobs.rs:80–122,266–292`). Raw commands/output are written without redaction; rendered tool results are redacted (`crates/sindri-core/src/bash.rs:253,264`; `crates/sindri-core/src/run.rs:1174–1177`).

Collection is reporting, not reaping, deletion or a dedicated tool. After a successful tool execution, the shell appends `table(true)`; completed notices become collected. Subsequent tables retain exit/signal but omit their tail. Request-context tables use `table(false)` and do not collect (`crates/sindri-core/src/run.rs:1085–1090,1164–1172`; `crates/sindri-core/src/bash.rs:122–185`). The table prioritizes uncollected entries, displays at most eight, and previews only the final stdout line, limited to 80 characters. Thus old collected jobs can disappear from tables without disappearing from disk. A test verifies one completed preview followed by “collected” without replay (`crates/sindri-core/tests/jobs.rs:560–595`).

## Restart and failure cases

New registries start at ID 1 with empty ownership/notices; they do not scan or adopt journals. Normal launches create fresh GUID sessions (`crates/sindri-core/src/bash.rs:112–119`; `crates/sindri-core/src/launch.rs:179`; `crates/sindri-core/src/session.rs:32–55`). Reusing an old journal root would collide with existing IDs rather than resume jobs, because promotion uses `create_dir`, not overwrite (`crates/sindri-core/src/bash.rs:245–251`).

Abrupt process death can leave no terminal status. An explicit restart-style test kills the launch, creates another registry over the same root, and verifies later calls and dropping that registry never repair the old journal (`crates/sindri-core/tests/jobs.rs:429–487`). Disk-derived facts classify missing status as “running” without checking PID liveness; elapsed time keeps increasing. Corrupt status or unreadable command drops the entry entirely rather than exposing “unknown/error” (`crates/sindri-core/src/records.rs:767–815`). Malformed-status omission is tested (`crates/sindri-core/tests/records.rs:2005–2017`). Consequently, “running” is journal state, not proof of a living process.

Worker I/O/wait errors can leave status absent; shutdown joins use `expect`, making writer errors/panics shutdown panics rather than recoverable diagnostics. The writer also waits without a deadline for reader completion (`crates/sindri-core/src/bash.rs:189–200,282–312`). These are source-derived risks, not experimentally reproduced failures.

## User visibility and shutdown

Every terminal paint reads job facts and refreshes persisted status; polling continues while any row says running. Rows show ID, state, elapsed time and exit/signal, with live/success/failure markers, but no command or output. Available height truncates rows (`crates/sindri/src/tui.rs:219–225,254–264`; `crates/sindri/src/ledger.rs:761–798`). Golden tests cover empty, running and finished layouts at two terminal sizes (`crates/sindri/tests/frames.rs:610–636`).

Status snapshots include job facts with redacted commands; refresh preserves previously published command text and appends only changed snapshots. Growing elapsed time therefore generates new snapshots while running (`crates/sindri-core/src/records.rs:243–250,818–833`). Persistence tests cover running-to-finished transitions (`crates/sindri-core/tests/records.rs:1975–2002`).

`Launch::close` stops/joins jobs, refreshes status, then clears session temp contents; journal directories remain. Registry drop also stops jobs (`crates/sindri-core/src/launch.rs:382–386`; `crates/sindri-core/src/bash.rs:189–202,335–338`; `crates/sindri-core/src/session.rs:113–139`). Stop sends SIGTERM to the supervisor; its subreaper cleanup kills/reaps descendants, including escaped process groups (`crates/sindri-core/src/bash.rs:621–672,805–808,812–866`). Tests verify signal recording and descendant removal (`crates/sindri-core/tests/jobs.rs:348–425`).

Terminal exit cancels an active run and waits only its grace period for launch handback; temp cleanup occurs even without handback. Explicit close runs only when a launch is returned, so this path is weaker than unconditional synchronous job shutdown. Reconfiguration closes an incompatible held launch before replacement (`crates/sindri/src/tui.rs:126–134,459–464,500–512`). Close-time persistence errors print diagnostics, but do not prevent subsequent cleanup (`crates/sindri-core/src/launch.rs:382–386,554–557`).
