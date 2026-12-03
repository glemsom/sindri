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
installation for development. The library still depends on that host's libc.

The existing release probe builds a static x86_64-unknown-linux-musl executable
with cargo-zigbuild and rejects dynamic loaders and store paths. CI uses devbox
without Bash development headers. A host-compiled shared library is not a
portable extension of that release contract, even when embedded in a static
Rust executable. Full release and default execution suites remain blocked.

A maintainer decision is required before enabling production execution:
- Own and distribute a pinned Bash plus matching driver/configuration and libc
  strategy, accepting packaging, licensing and security-update responsibility.
- Redesign around a supported external evaluator/protocol, proving persistent
  state and completion semantics without internal Bash ABI dependencies.
- Explicitly change the supported release/runtime contract to managed native
  Bash installations with matching headers; version checks alone are not enough.

On the tested Bash 5.3.20(1)-release, function return preserves its status;
top-level return reports status 2 and leaves readiness intact. DEBUG runs for
submitted commands, not completion reporting; ERR runs on failure and `$?`
survives between submissions. Unhandled errexit terminates readiness rather
than continuing or restarting. These are launch-seam regressions, not a claim
of identical diagnostic source names or call-stack introspection to a script.

Asynchronous output attribution, background budget accounting, recoverable
foreground cancellation and complete descendant ownership are outside this
protocol change. They remain requirements of the persistent-shell migration.
