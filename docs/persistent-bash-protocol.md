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

Building requires a C compiler and GNU Bash development headers, by default in
`/usr/include/bash`. Set `CC` and `BASH_INCLUDE_DIR` to override these locations.
The resulting shared object is embedded in sindri-core and extracted into the
launch temp directory before loading. Failure to compile or load is fatal, not a
fallback to a different shell execution mode.

This uses Bash's internal `parse_and_execute` ABI. The build headers, target
architecture, runtime Bash and dynamic C runtime must be compatible. Automatic
ABI/version validation, distributable musl/cross builds, and a supported Bash
version matrix remain unresolved; the current build targets the native host.
This is migration work, not a release-ready portable protocol.

The evaluator is a native builtin, not Bash's top-level script reader. Diagnostic
source names and builtin call-stack introspection therefore differ from a script.
No claim is made that every introspective shell variable or top-level `return`
has identical semantics to Bash reading a script directly.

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
tracking, recoverable foreground cancellation and complete descendant ownership
remain requirements of the migration; this slice adds no replacement jobs table.
