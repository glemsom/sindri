# Launch-owned Bash and descendant cleanup

Both front ends use one persistent scripting Bash per launch, created on first
use in the launch workspace. Under bubblewrap it lives in one persistent sandbox
and PID namespace. Unsafe enforcement preserves that lifetime but provides no
confinement or network isolation. Managed native Linux GNU Bash is the only
supported execution contract; see [the protocol](persistent-bash-protocol.md)
for the matching Bash/header/compiler/runtime requirements. There is no alternate
per-call execution mode.

## Calls, runs and shutdown

Bash submissions execute sequentially in model-declared order. Directory,
variables, exports, functions, options, traps and redirects follow Bash semantics;
failed commands do not roll mutations back. Final answers, later prompts, `/new`
and compaction do not reset the shell. Child launches own independent shells.

Start background work with `&`, retain `$!`, and use `jobs`, `kill` and `wait` in
later calls, naming the pid or job you mean: a bare `wait` blocks on every job,
services started in earlier calls included. Redirect logs to files explicitly.
Foreground completion does not wait for background output descriptors to close.
Once asynchronous work has started, shared output is conservatively labelled
unassigned asynchronous shell output, not attributed to a later command. There
are no harness job IDs, collection notices, live job journals or jobs rail.
Historical session records remain historical evidence, not work a new launch
adopts.

A run stop is not launch shutdown. Normal terminal exit, batch exit, explicit
launch close and failure teardown stop the shell and reap its descendants before
session resources are released. Final answers can leave background work alive
only while the launch remains alive and within its allowance.

## Interruption and shell loss

Cancellation and call timeout target new foreground descendant groups while
protecting groups present before submission. Host supervision sends INT, then
KILL after 250 ms, allowing at most one second for completion. A recoverable
interruption preserves the shell and earlier background groups. Timeout reports
`timed_out`; it never hands work off or promotes it. Run cancellation retains its
cancelled stop and is not itself a request to close a healthy launch.

Foreground work that is the shell's own builtin has no descendant group to
interrupt, so supervision escalates: once nothing outside the protected groups is
running, it releases those groups instead, because a job the builtin waits on costs
less than the shell. A builtin holding no descendant at all cannot be recovered, nor
can disabled job control or partial command delivery. Unsafe recovery, `exit`,
`exec`, killed Bash or lost command readiness explicitly reports shell loss and
triggers cleanup. Later calls report unavailable shell; there is no silent restart.
This is not a PTY or interactive `fg`/`bg` contract.

## Accounting and confinement

A host supervisor checks limits every 5 ms, even between calls and runs. Command
clock is sampled wall time charged once while a foreground submission is active
or shell-owned descendants other than Bash remain. Sleeping, stopped, detached
and disowned descendants count; concurrent children do not multiply spending.
An idle Bash alone is free.

Continuous bounded stdout/stderr readers count every captured raw byte, including
discarded overflow, exactly once. Rendering or consuming previews does not charge
again. Each run gets its configured allowance; a launch-owned watermark carries
unreconciled spending across runs. Until the next run starts, background work
uses the previous run's remaining allowance. Direct shell use starts with the
boundary allowance. Limits have sampling and pipe-drain latency, not exact byte
or rate caps. A budget breach is launch-fatal and stops all owned work.

Every descendant retains the resolved writable paths, temp, environment policy
and network boundary. Shell-mutated state cannot broaden host-side grants.
Sealed child-launch handoff and independent child shells remain unchanged.

## Reaping and operating-system limits

The host supervisor is a Linux subreaper outside the sandbox. It retains its
children descriptor, adopts orphaned descendants, kills direct children and
repeats reaping and adoption until none remain. This includes detached and
disowned descendants; Bash's job table is not the cleanup inventory. A launch
pidfd lets supervision notice process death independently of front-end worker
thread lifetime. Bubblewrap namespace teardown and parent-death signals remain
defense in depth, not substitutes for reaping.

Interruption has bounded escalation, but synchronous cleanup cannot promise a
hard wall-clock bound: SIGKILL cannot immediately end kernel-uninterruptible
sleep, and resource exhaustion can delay adoption or reaping. Cleanup must not
claim success with known descendants remaining. Linux `/proc`, pidfd and
subreaper setup are required; setup failure refuses execution. Forced supervisor
death, hostile same-user unsafe interference and machine failure are outside the
normal teardown guarantee. No portability or unsafe fallback is implied.
