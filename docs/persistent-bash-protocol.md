# Persistent Bash command protocol

Both front ends share one launch-owned Bash, initially in the workspace, and one
persistent confinement environment. Calls execute sequentially in model-declared
order with matching results, never parallel foreground submissions. Bash state
persists honestly across calls, final answers, subsequent runs, conversation reset
and compaction, including mutations before a command fails. A child launch owns
an independent shell. Native `&` supplies concurrency within a shell.

The launch loads an embedded native Bash builtin once. That builtin receives
length-delimited command strings on descriptor 4, evaluates each in the owning
Bash process, and writes status on descriptor 3. No shell command runs between
submissions: completion does not overwrite `$?` or trigger a user DEBUG trap.
The parser sees end-of-input at each submission, including incomplete syntax.
Syntax errors return parser status 2; they do not imply shell death. Bash's
here-document EOF warning can accompany a successful command, just as in a script.

The host still supervises process identity, control descriptor loss, deadlines,
cancellation, exit and exec. Ordinary stdout and stderr cannot signal completion.
The control descriptors are not a security boundary against commands deliberately
writing to them or replacing them; those commands can damage their own session.

## Build and compatibility constraints

Persistent Bash is the only execution mode and is enabled in default builds.
Production supports managed native Linux GNU installations only: ship and test
Sindri together with the matching Bash binary, development headers, configuration,
C compiler and runtime libraries. There is no musl/static portability contract,
cross-compilation support or legacy execution fallback. The embedded shared
library depends on the managed installation's native loader and libc; the Rust
executable is not a standalone distribution.

Builds require a native C compiler (`CC`, default `cc`) and GNU Bash development
headers (`BASH_INCLUDE_DIR`, default `/usr/include/bash`). `BASH_DRIVER_BASH`
selects the build-time Bash (default `/bin/bash`); execution uses `/bin/bash`.
Runtime Bash must have the identical full BASH_VERSION, checked before loading
the embedded library. The builtin rejects header distribution/build version
mismatches before evaluating commands. Cross and non-GNU targets fail at build.

These are known-mismatch rejection checks, not an ABI guarantee. Bash exposes no
stable ABI fingerprint for internal structs, configure options, vendor patches
or `parse_and_execute`. Matching version strings cannot validate those properties.
The residual assumption is that the operator supplies Bash and headers from the
same configured/patched build, with a compatible native compiler and runtime.
Do not replace any of those components independently without rebuilding and
rerunning the real-process shell regressions. Unmanaged Bash installations are
not supported even when their version strings match.

Devbox supplies Rust and auxiliary tools; the host supplies the managed Bash,
headers and C toolchain. On Debian/Ubuntu install `bash`, `bash-builtins` and
`build-essential` together. CI uses that installation for default builds and
shell regressions. The toolchain probe builds sindri-core with these headers;
the release probe builds a native release, runs it in its managed runtime and
runs launch-seam persistent-shell regressions. It does not assert loader-free,
Nix-store-free or arbitrary-host portability.

On the tested Bash 5.3.20(1)-release, function return preserves its status;
top-level return reports status 2 and leaves readiness intact. DEBUG runs for
submitted commands, not completion reporting; ERR runs on failure and `$?`
survives between submissions. Unhandled errexit terminates readiness rather
than continuing or restarting. These are launch-seam regressions, not a claim
of identical diagnostic source names or call-stack introspection to a script.

## Native background work and output

Commands may use `&`, save `$!`, and use `jobs`, `kill`, and `wait` in later
calls and runs. Completion status describes the submitted foreground command;
it does not wait for inherited stdout/stderr to close. This is a scripting
shell, not a PTY or a guarantee of interactive `fg`/`bg` support.

Redirect background logs explicitly, for example `server >server.log 2>&1 &`.
Once Bash has launched asynchronous work, all subsequently delivered shared
stdout/stderr is labelled **unassigned asynchronous shell output**, including
bytes from the current foreground command. The streams cannot reliably identify
their writer. This conservative label persists for the launch: waiting for a
Bash job does not prove that descendants have closed their inherited streams.
The native driver reports this ambiguity on the control channel, independently
of user output. Exit status remains the current submitted command's status.

Two launch-owned readers continuously drain stdout/stderr, including between
calls and runs, retaining at most 4 MiB per stream. Overflow is discarded, not
backpressured onto the child. Previews are consumed by subsequent call results;
no per-job registry or output ownership is inferred.

`Shell::captured_bytes()` and `Persistent::captured_bytes()` expose a monotonic
launch total of raw bytes read from both streams, including discarded overflow.
Reading the total does not consume it; taking a preview does not increment it.
The total remains observable after shell loss or shutdown. Run accounting
charges deltas from a launch-owned watermark, including between calls and across
runs, rather than charging preview lengths or adding this total to them.
A host supervisor checks limits every 5 ms, including between calls and runs.
The command clock charges wall time once while a foreground submission is active
or the launch supervisor has descendants other than its persistent Bash. Sleeping,
stopped, detached and disowned work counts; an idle Bash alone does not. This is
sampled wall time, not CPU time, and concurrent children do not multiply it.

Each run gets its configured allowance. A launch-owned watermark carries all
unreconciled clock/output spending into the next run, including work after a final
answer; it never charges a rendered preview. Until another run starts, background
work remains subject to the previous run's remaining allowance. Direct shell use
starts with the boundary's allowance. Detection has polling and pipe-drain latency,
so these are not exact byte/rate caps. A budget breach is launch-fatal: the existing
supervisor terminates and reaps all descendants, and readiness is never restarted.
There is no jobs registry.

## Foreground interruption

The native driver enables Bash process-group job control without a terminal.
Host supervision snapshots existing descendants before submission and protects
those process groups during interruption. Cancellation and per-call timeout
send INT to new descendant groups, escalate to KILL after 250 ms, and allow
at most one second for Bash to report completion. Neither outcome promotes work.
No signal handler or cancellation trap is installed in the user's shell.

A busy builtin blocked inside the shell itself has no descendant group to
interrupt, so the escalation releases the protected groups the builtin is waiting
on rather than losing the shell; the timeout still reports `timed_out`. Readiness
that cannot be recovered (a builtin holding no descendant, disabled job control, a
partial command delivery, or foreground work sharing a protected process group)
explicitly reports shell loss, and launch-owned cleanup terminates the session.
A later call never silently starts a replacement. Recovery preserves safely
attributable earlier background work, not arbitrary detached work or terminal
semantics. When earlier work exists, a newly adopted
worker outside Bash's current descendants cannot reliably be attributed to the
foreground call or to an earlier service. Interruption then reports shell loss
and cleans up all launch-owned work, including earlier services. This deliberately
sacrifices recovery even for detached foreground workers in that situation;
there is no ancestry history or ownership registry. Run cancellation is not launch
shutdown when recovery succeeds. The existing run stop remains cancelled; timeout remains a
timed-out tool result.

`exit`, `exec` (including replacement by a long-lived command), killed Bash and
control-readiness loss are explicit shell loss, not successful preservation of an
environment. Subsequent calls report unavailable shell. Launch teardown, fatal
budgets and unrecoverable loss stop and reap descendants before session resources
are released; see [launch cleanup](launch-cleanup.md) for supervision and OS limits.
