# 0001 — A launch's commands may run with no network

## Status

Accepted. Network policy remains binding under persistent Bash.

## Execution-model clarification

The launch now owns one persistent sandbox/network namespace, not a new namespace
per call. Any earlier per-call interpretation is superseded. The decision below
is preserved as recorded: isolation prevents external networking, not communication
between processes inside that launch. Native background listeners can answer on
its shared loopback; “nothing answers” is not a lasting empty-loopback guarantee.
Unsafe execution still cannot claim isolation. See
[the current execution contract](../persistent-bash-protocol.md).

## Context

A boundary stops a run at its writes, and every command the run asks for still has this machine's
network: it can fetch a page, install a package, or send out what it read from the checkout. A reader
working in a tree they do not fully trust can give up the network today only by giving up the sandbox
whole, with `--yolo-unsafe`, which hands back every other limit with it. So isolation is wanted as a
setting of its own, and the calls it rests on are recorded here rather than discovered later as a bug
report.

## Decision

1. **Off by default.** Unset and off are one run: a launch keeps the machine's network until a reader
   asks otherwise, in the config or in the environment, and unset is never a third state.
2. **It rides the boundary, not the enforcement.** Enforcement answers whether a run is confined at all
   and stays two-valued; isolation is a second fact the boundary carries beside it, so the sealed
   handoff hands it to a child launch and a command inside the sandbox never restates it.
3. **It narrows commands and everything they start.** A command, and every process below it, has no
   route out, no name resolved, only a loopback nothing answers on. It does not narrow the `open`
   tool's handover of a judged target to the host's browser: that target still leaves by the machine's
   own way, which is an accepted way out of this setting and not a hole to be closed quietly.
4. **An unsafe launch is never isolated.** The setting is inert where there is no enforcement, and the
   tool's description and the record say `unsafe`, so nothing claims a network that is not confined.
5. **A machine that cannot isolate refuses by a check of its own.** The proof asks the network question
   in its own check, after the ones a machine that cannot confine at all fails first, and that check's
   remedy names `network_isolation` and `--yolo-unsafe` rather than blaming bubblewrap in general.
6. **The record and the report state it; the rail does not.** A session's record and `doctor` each say
   whether the network was shared or isolated, and the rail keeps its one word for confinement, because
   a narrow column does not give up a fact for this.

## Consequences

A config holding `network_isolation` is refused by a binary that does not know it — the schema refuses
keys it was not written for — so an older Sindri errors where it would otherwise have run with a
network the reader believed was gone. An accepted handover to the browser is the one way out, and a
run's own requests to its wire are untouched: a run must still reach its endpoint. There is no
allowlist, no per-prompt override, no flag and no rail fact; isolation is all or nothing, and the boot
proof grows a fourth check only when the boundary asks for it.
