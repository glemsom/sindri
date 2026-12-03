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

Asynchronous output attribution, background budget accounting, recoverable
foreground cancellation and complete descendant ownership are outside this
protocol change. They remain requirements of the persistent-shell migration.
