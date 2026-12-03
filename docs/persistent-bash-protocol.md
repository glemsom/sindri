# Persistent Bash command protocol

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

The native evaluator is disabled by default. Default builds need no Bash headers
or driver compiler; Bash execution returns an explicit unavailable-foundation
error. This is a migration gate, not a working release or a legacy execution
fallback. Do not ship this branch as a completed replacement.

For native Linux GNU development, enable sindri-core's
`experimental-native-bash` Cargo feature. This requires a C compiler and GNU Bash
development headers (`CC`, `BASH_INCLUDE_DIR`, default `/usr/include/bash`).
`BASH_DRIVER_BASH` selects the build-time Bash (default `/bin/bash`). Runtime
Bash must have the identical full BASH_VERSION, checked before loading the
embedded library. The builtin also checks header distribution/build versions
before evaluating commands. Cross and musl feature builds fail explicitly.

These checks reject known mismatches; they do not prove ABI compatibility.
Bash exposes no stable ABI fingerprint for its internal structs, configure
options, vendor patches or `parse_and_execute`. Matching version strings cannot
validate those properties. Use only a trusted matching Bash/header/toolchain
installation. The library still depends on that host's libc.

The existing release probe builds a static x86_64-unknown-linux-musl executable
with cargo-zigbuild and rejects dynamic loaders and store paths. CI uses devbox
without Bash development headers. A host-compiled shared library is not a
portable extension of that release contract, even when embedded in a static
Rust executable. Full release and default execution suites remain blocked.

The selected production contract supports managed native Bash installations only,
with matching Bash headers, configuration and toolchain. There is no musl
portability promise and no legacy execution fallback. Version checks remain
necessary rejection checks, not proof of ABI compatibility. Release packaging
and CI must adopt this native contract before production execution is enabled.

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
The total remains observable after shell loss or shutdown. The budget slice
must charge deltas from a launch-owned watermark, including between calls and
across runs, rather than charging preview lengths or adding this total to them.
This observation is not yet enforcement between calls. Active-work clock
tracking and complete descendant ownership
remain requirements of the migration; this slice adds no replacement jobs table.

## Foreground interruption

The native driver enables Bash process-group job control without a terminal.
Host supervision snapshots existing descendants before submission and protects
those process groups during interruption. Cancellation and per-call timeout
send INT to new descendant groups, escalate to KILL after 250 ms, and allow
at most one second for Bash to report completion. Neither outcome promotes work.
No signal handler or cancellation trap is installed in the user's shell.

If readiness cannot be recovered (for example a busy shell builtin, disabled
job control, a partial command delivery, or foreground work sharing a protected
process group), the call explicitly reports shell loss and launch-owned cleanup
terminates the session. A later call never silently starts a replacement.
Recovery preserves earlier background groups, not arbitrary detached foreground
work or terminal semantics. Run cancellation is not launch shutdown when
recovery succeeds. The existing run stop remains cancelled; timeout remains a
timed-out tool result.
