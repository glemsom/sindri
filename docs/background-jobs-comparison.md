# Background completion, model feedback, and caching: Sindri vs Pi vs OpenCode

## Scope and evidence

Three independent subagents audited first-party source; the parent independently checked GitHub commit identities and the key OpenCode and Pi delivery functions. Static inspection only: no runtime or cache-hit benchmarks.

**Version/date caveat:** the fetched upstream default branches identify Pi commit `9f9eb42d977966e375cc42ec8cf432b32012dab3` and OpenCode commit `f3c155a85d2d2976324cef482427d7d890407fcb`, both dated December 2026 by GitHub. That is later than this session’s stated date, February 6, 2026. Findings are about these pinned snapshots, not guaranteed released behavior as of the session date. OpenCode’s snapshot is v2 (`shell`), not the older v1 `bash` implementation. Pi’s canonical repository in this snapshot is `earendil-works/pi`, redirected from `badlogic/pi-mono`.

Detailed source citations live in the three companion audits linked below.

## Executive comparison

| Question | Sindri local source | Pi pinned source | OpenCode pinned v2 source |
|---|---|---|---|
| Managed background command? | Yes: explicit background or timeout promotion | Not in core bash; shell ampersand is not managed supervision | Yes: shell background or foreground-wait promotion |
| Completion observed independently of model? | Yes: supervising writer records journal status | Only while built-in tool waits; no retained detached-server watcher | Yes: tracked job settlement/watcher |
| Idle crash starts inference? | No | Not by core bash; extension can explicitly trigger a turn | Yes in normal live-session background-shell path; guards and exceptions apply |
| Crash during a model request? | Later tool result/request snapshot, if another occurs | Extension queues at a safe boundary; core has no detached-job event | Synthetic input queued for next execution boundary |
| UI event equivalent to model delivery? | No; UI polls disk | No; UI notifications and extension bus are separate from messages | No; shell/PTY events differ from synthetic input admission |
| Dynamic job state in early preamble? | Yes, including elapsed time, bytes and tail | No core job table; extension messages can be chronological | Completion appended as synthetic conversation input |
| Provider cache setup? | No explicit cache policy on inspected request path | Provider-specific cache controls and continuation | Provider-specific automatic markers, affinity and continuation |

## The webserver-crash test

Start a server, allow the assistant to finish, then let the tracked command exit 1.

**Sindri:** the supervisor records exit 1 and the UI eventually refreshes. No new model run starts. The next user-driven interaction gets current job context. While a run remains active, a later tool result or request can expose it.

**Pi core:** a foreground server keeps the tool pending; exit 1 reaches the model as a tool error. A server launched with redirected output and shell ampersand is not a Pi-managed job: its later crash has no core completion callback. An added supervisor extension could send a message with an explicit turn trigger.

**OpenCode v2 snapshot:** a background shell watcher records completion, constructs a bounded result including exit information, admits durable synthetic input, and normally wakes the idle session. If generation is in progress, the result reaches the next safe boundary, not the already-sent request. PTY exits alone do not take this path. Deleted/reverted sessions and some worker teardown paths suppress or alter notification/wake behavior.

Across all three: launching a daemon that escapes the tracked command is not equivalent to monitoring the actual service. None of these findings establishes an automatic service-restart policy.

## What the actual feedback APIs teach us

OpenCode separates shell lifecycle events from model-facing delivery. Its shell watcher calls `sessions.synthetic(...)`; synthetic admission defaults to steering delivery and calls `wake(sessionID)` unless resumption is disabled or the session is reverted. This is the bridge missing in Sindri. It also retains notification identity/acknowledgment machinery for recovery; do not reduce it to a fire-and-forget event bus.

Pi exposes a useful policy vocabulary even without core jobs: `sendMessage` can steer, follow up, defer until the next prompt, append without triggering, or start an idle run with `triggerTurn: true`. UI notification and extension event emission are separate. It defers some messages to avoid inserting context between an assistant tool call and its required tool result.

Sindri currently equates collection with adding a table to a successful tool result. It is not model acknowledgment. The audit found the table can subsequently be suppressed for headroom, and some historical enrichment is removed on replay. A bounded display table is therefore not a reliable pending-event queue.

Nonzero exit and job infrastructure failure should remain separate: a process can be successfully collected with exit 1. OpenCode’s completed Job does not necessarily mean a successful command; Sindri likewise must inspect exit/signal, not just completed state.

## Cache lessons, without overclaiming

Sindri appends live job telemetry to leading preamble content, before history. Elapsed time alone can change every request; bytes, tail, state and row order add more churn. A further audit found response-output-ceiling guidance is inserted even earlier and can also vary. Moving jobs alone may not stabilize the earliest prefix.

OpenCode’s background result is chronological conversation content. Its instruction-baseline/update mechanism also avoids rewriting the original prefix for every instruction change. Pi supports chronological extension messages and, for compatible models, system-section updates; other models may collapse updates back into leading instructions. Neither product guarantees immutable prefixes on every route.

Pi and OpenCode both explicitly address provider cache configuration. Anthropic adapters place cache breakpoints; OpenAI paths use appropriate cache affinity/retention controls. Exact behavior varies by model and route. Sindri’s dependency exposes related controls, but the inspected Sindri request path does not explicitly activate them. This does not mean server-side automatic caching is absent.

Three mechanisms must remain distinct:

- **Prefix caching:** reuses matching prompt computation; early changes can shorten reuse.
- **Cache affinity/key/retention:** influences routing or cache policy; does not make different prefixes equal.
- **Server-side continuation:** references retained state and may transmit only a delta; it is neither a cache-hit guarantee nor fresh external-state monitoring.

No latency, token-savings, TTL effectiveness or cache-hit rates were measured. The expected benefit of late immutable completion messages is an architectural inference to validate with real provider usage counters.

## Recommended Sindri direction

1. **Keep the existing job supervisor and journal.** Pi is not a reason to replace them; Sindri already provides stronger core background ownership than Pi’s built-in bash.
2. **Replace live preamble telemetry with bounded chronological completion facts.** Keep elapsed time and streaming bytes in the UI; expose running details on demand. Preserve original tool results and append later endings rather than rewriting the past.
3. **Separate completion delivery from display/collection.** Use typed events with stable IDs, pending/delivered bookkeeping and whole-message bounds. Preserve pending endings when context admission suppresses feedback; include an omission count rather than cutting a row mid-text.
4. **Make idle wake policy explicit.** For example: off, failures-only, or all completions. Active runs consume queued facts at safe boundaries; idle launches start a bounded run only when policy permits. Do not silently give every old background job unlimited autonomous follow-up.
5. **Treat lifecycle as policy, not just a callback.** Specify behavior for cancellation, shutdown, user input arriving at the same time, multiple completions, duplicate/recovered events, budgets, and crashes after model final but before idle settlement. Treat logs as untrusted process output.
6. **Measure caching after fixing layout.** Verify serialized request order on each wire, including ceiling guidance and continuation; add deliberate provider breakpoints/keys only where supported and useful.

A minimal first step could be cache-friendly completion delivery without idle auto-wake. It would improve active-run feedback while preserving today’s user-driven execution policy. Add opt-in failures-only wake separately if proactive crash diagnosis is desired.

## Tests worth borrowing from these boundaries

- Crash while idle versus while streaming a model response.
- Exit racing promotion, model final, user input, cancellation or shutdown.
- Duplicate completion, context suppression and later retry without lost endings.
- More pending endings than fit in the table; stderr-only crash diagnostics.
- Nonzero process exit versus job-recording failure; daemonized grandchildren.
- Wire-level stable-prefix assertions and real cache usage before/after changes.

## Source audits

- [Pi source audit](pi-background-jobs-research.md): core bash limitations, extension delivery matrix, provider cache/continuation paths, pinned source links.
- [OpenCode source audit](opencode-background-jobs-research.md): shell/PTY distinction, durable synthetic delivery, wake guards, instruction baseline and provider caching, pinned source links.
- [Sindri source audit](sindri-background-feedback-cache.md): exact local source references, feedback loss boundaries, preamble ordering and dependency cache defaults.

**Conclusion:** the strongest lesson is not “copy their background job runner.” Keep Sindri’s runner; learn OpenCode’s explicit completion-to-model bridge, Pi’s delivery-policy separation, and both projects’ distinction between stable instructions, chronological events, caching and continuation.
