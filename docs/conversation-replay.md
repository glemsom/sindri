# Conversation replay

Conversation requests replay retained client-side material, including native assistant
blocks and Responses output items. By default they do not use `previous_response_id`; explicit verified Responses
continuation is described in [Responses continuation](responses-continuation.md).
Responses requests leave `store` unset, preserving the pre-existing endpoint storage
policy rather than silently switching it on or off. Full client replay does not itself
promise stateless operation or disable the endpoint's default persistence.

Reasoning is spent with the turn that produced it. A request may ask for it, and what
comes back is retained and displayed, but a replay carries it only where the provider
refuses the alternative: an Anthropic assistant turn whose tool result is the request's own
pending input keeps its `thinking` and `redacted_thinking` blocks unmodified, because the API
answers a modified one with an error. Every other replay — Responses `reasoning` items,
encrypted copies, and any Anthropic turn already answered — carries none. A replayed
assistant turn is otherwise its text, its tool calls and their outcomes, and a call whose
thought is gone keeps no provider item id.

Spending a thought costs the cached prefix once: the turn that kept it for its tool result
loses it in the next request, so the prefix breaks at that message and nowhere else.

Native replay uses the same truthful tool-result completion as ordinary replay:
failed results remain failures and unexecuted calls receive explicit error outcomes.
Activated skill snapshots remain in model-facing requests. [Slash skill invocation](skills.md)
starts a turn even when the skill is already loaded. Only `/name [request]` invokes a skill.
Configured capacity estimates tokens with the embedded cl100k tokenizer over a context-only
projection of the completion request: canonical assistant content, instructions, tools and
retained results, plus output and expected-tool-result headroom. Duplicate native items and
assistant replay metadata are excluded; a compacted window's opaque context omits the
ciphertext it cannot measure. The projection never changes the retained or transmitted replay.
The same estimate drives admission, compaction and tool-result headroom. This is a cross-model
proxy, not the provider's exact token count; protocol serialization still adds overhead and
opaque compacted context cannot be measured exactly. Capacity refusals report estimated context,
reserved headroom, required tokens and the configured window. Retained material is never silently
truncated.

Verification uses canned streaming responses and real launch request capture, not
live-provider compatibility evidence. The wire goldens sit among the ignored eval
suites, which run with:

```sh
devbox run -- make evals
```

## Conversation reset

`/new` uses core `Conversation::reset` to clear retained turns (including native
artifacts) and the launch's loaded instruction snapshots/names. Runs receive a
scoped loaded-skill view: reset invalidates their authority to activate instructions.
Retained reports join only their captured conversation generation. The frontend
captures that generation when a run starts, not when a prompt enters the queue.
Late display/session reports do not become retained model-facing material.

Reset leaves launch ownership, session-temp lifetime and confinement unchanged.
Provider continuation handles belong to retained native turns and obey this same
generation check, not a frontend cache.

## Wire target changes

Captured native material is bound to its endpoint address, effective route, exact
served model and inherited storage policy. Model matching is deliberately stricter
than family matching: no cross-model opaque compatibility has been verified.
Changing any of these creates a visible-message boundary: prompts, assistant text,
call IDs, original arguments and actual tool outcomes replay, while incompatible
native artifacts are omitted. The terminal reports that loss. Local
retained material remains available; no completed tool is executed by the transition.

`Ask::replay_target`, `Ask::transition` and `Ask::replay_capabilities` expose the
core decision. Explicit verified standalone native compaction is described in [Native compaction](native-compaction.md). Continuation is opt-in and gated
by route, endpoint verification and explicit storage authorization. Same-target native replay remains supported
by the existing adapter capture tests; that is not verification of custom endpoint
continuation features.

## Client-managed compaction

Every run has a context window: 128,000 tokens unless the reader names another. Requests
reaching three quarters of the window in force (96,000 for the default) attempt a separate
ordinary, tool-free model summary request. The summary asks for objectives, constraints, exact identifiers,
evidence, actual side effects versus plans, unresolved errors and next actions.
Skill-delivery exchanges, standalone instruction snapshots, incomplete exchanges and the
last two retained turns remain exact; current-run exchanges are never split. Older completed
tool exchanges enter the summary atomically rather than accumulating in the protected prefix.
Repeated skill calls are still protected, so pathological skill-loading conversations can
exhaust admission. Summary fidelity depends on the model; deterministic captures verify the
summary request includes evidence and the supplied summary retains continuation facts.
Native artifacts are not transferred into the new summary prefix. Protected exchanges use the ordinary target-compatibility transition.

Both the summary request and the resulting continuation must pass capacity admission.
Failure leaves original material intact and refuses rather than submitting oversized
input. Fully protected conversations may require a larger configured window or `/new`.
Original session records are not replaced. Successful continuation reports a compaction
status event. This deliberate prefix transition is not provider-native compaction, storage
opt-in or a continuation handle; `replay_capabilities` distinguishes verified native support from client summarization. No live-provider summary-quality guarantee is claimed.
