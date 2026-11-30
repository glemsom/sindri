# Copilot context capabilities

Scope: public documentation and source reads only; no credentials, authenticated calls, inference requests, calls. Public source snapshot: VS Code Copilot Chat main resolved to `5863f5a7088958050792b5dccbe8b46c6e13eccc`. Source links below track branches and may change; substitute this SHA for `main` for the Copilot Chat snapshot. Client implementation demonstrates client behavior, not a universal service contract.

## Copilot-specific evidence

- **Chaining exists, but is transport/session scoped in the inspected client.** VS Code constructs `previous_response_id` from a model-matching stateful marker and sends only messages after it. However, the endpoint normally enables markers only for an active Responses WebSocket connection with conversation/turn identifiers. Its request body explicitly sets `store: false`. This is evidence against assuming Copilot chaining requires `store: true`, not proof of durable HTTP response storage or cross-connection continuation. Sources: [request construction, lines 32–88 and 106–176](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/endpoint/node/responsesApi.ts#L32-L176); [transport gating and recovery, lines 385–411](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/endpoint/node/chatEndpoint.ts#L385-L411).
- **Server context management has explicit client support.** The client conditionally sends `context_management: [{type: 'compaction', compact_threshold: ...}]`, at 90% of prompt capacity (50,000 fallback), gated by experiment/config and model exclusions. The exclusion set names `gpt-5`, `gpt-5.1`, and `gpt-5.2`; this is a client exclusion, not a complete server support matrix. Sources: [request builder](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/endpoint/node/responsesApi.ts#L59-L69); [type and exclusions](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/networking/common/openai.ts#L90-L105).
- **Compaction replay differs from chaining.** The converter starts at the latest message containing compaction and suppresses `previous_response_id` in that case; it reconstructs the opaque compaction item's type, ID, and encrypted content. The stream processor captures returned compaction items. Source: [conversion and stream handling](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/endpoint/node/responsesApi.ts) (`rawMessagesToResponseAPI`, `extractCompactionData`, `response.output_item.done`).
- **Tools/reasoning are retained protocol material.** The client requests `reasoning.encrypted_content`, replays reasoning IDs and ciphertext with an empty summary, and serializes both `function_call` and matching `function_call_output` using `call_id`. Human-readable summaries alone are not the replay representation. Source: [Responses implementation](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/endpoint/node/responsesApi.ts#L88-L258).
- **Missing-handle recovery is implemented.** HTTP 400 with `code: previous_response_not_found` maps to invalid-previous-ID handling; the endpoint retries with `ignoreStatefulMarker: true`, rebuilding input from retained messages (or the retained compacted suffix). This does not imply safe replay of external tool side effects. Sources: [error classification](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/extension/prompt/node/chatMLFetcher.ts#L1502-L1510); [retry](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/platform/endpoint/node/chatEndpoint.ts#L403-L410).

## OpenAI baseline — not a Copilot guarantee

- `previous_response_id` chains responses; it cannot accompany `conversation`. Prior `instructions` are not inherited. `store` controls response retention for later API retrieval; encrypted reasoning supports stateless replay with `store: false`. Source: [official SDK request schema](https://github.com/openai/openai-python/blob/main/src/openai/types/responses/response_create_params.py) (`previous_response_id`, `instructions`, `store`, `include`).
- **Standalone `POST /responses/compact`:** fully stateless; submit the complete current window while it still fits. Replay its **entire returned output window unchanged**, including retained items—not only the encrypted compaction item. Source: [OpenAI compaction guide, “Standalone compact endpoint”](https://developers.openai.com/api/docs/guides/compaction); [official SDK endpoint](https://github.com/openai/openai-python/blob/main/src/openai/resources/responses/responses.py) (`compact`).
- **Server `context_management`:** configured on ordinary `/responses`; threshold crossing emits compaction in the generation stream, without a separate compact request. OpenAI documents stateless output replay and ID chaining as distinct continuation modes, and `store: false` as ZDR-friendly. Source: [OpenAI compaction guide, “Server-side compaction”](https://developers.openai.com/api/docs/guides/compaction).

## Unknown versus unsupported

Public code inspected establishes Copilot client paths for session chaining, server compaction, encrypted replay, and missing-marker recovery. It does **not** establish Copilot support for standalone `/responses/compact`, durable `store: true` HTTP chains, retention duration, handle portability, or every model/route/account combination. These remain **unknown**, not demonstrated unsupported. Do not promote OpenAI semantics or another client's generic provider abstraction into a Copilot service guarantee. Safest design inference: retain ordered local protocol material, isolate transport-specific handles, preserve opaque fields, and recover without re-executing completed tools.


## Sindri evidence and boundaries

Inspected `crates/sindri-core/src/provider.rs`, `provider/endpoint.rs`, `provider/context.rs`, `provider/transport.rs`, and `tests/{provider,eval_wire}.rs`. The resolver distinguishes protocol support, operator assertions, implementation limitations and missing evidence.

- `Endpoint::serving` uses rig's Copilot dialect; route selection can explicitly request Responses. The existing Copilot eval golden covers **Chat only**. A route override or successful synthetic fixture does not establish service acceptance.
- `Ask::validate_context` currently requires explicit `responses_store=true` for continuation; the resolver leaves Copilot Responses continuation and standalone compaction unknown, even with operator assertions. This is a **Sindri policy/implementation boundary**, not upstream refusal evidence. In particular it cannot exercise VS Code's session-scoped `store:false` chaining contract.
- Native Responses compaction constructs a separate `/responses/compact` request and retains a returned window bound to the replay target. It is not server `context_management`; the inspected implementation does not emit that field. Server compaction and chain-plus-standalone combinations are **unsupported by this Sindri implementation**, not established unsupported by Copilot.
- `Client::ask` retries a missing previous-response handle only before streaming, after a client-error message containing `previous_response_id` or `previous_response_not_found`, with continuation disabled and a capacity check. This is broader string matching than a structured error contract. Retained material must remain sufficient; an opaque compacted prefix cannot be reconstructed if the service rejects it.
- Existing provider tests cover local capability/refusal gates and capacity behavior. `Replay`/`Canned` capture requests without a network transport. New `tests/copilot_context_compat.rs` is a synthetic test using that same infrastructure: explicit Copilot Responses route, `store:false`, tool-call parsing, absence of chaining/server-compaction fields. It executes **no tool** and makes **no live request**. It proves neither upstream tool execution nor reasoning replay interoperability.

## Capability verdicts

| Contract | Verdict | Evidence boundary |
| --- | --- | --- |
| Responses session chaining with `store:false` | Supported in first-party client | WebSocket/session gated; not a durable HTTP promise |
| Server threshold compaction | Supported in first-party client | Model/config gated; account availability unknown |
| Encrypted reasoning, function calls/results, compaction replay | Supported in first-party client | Exact model/transport acceptance still needs controlled validation |
| Missing previous-response recovery | Supported client recovery path | Does not guarantee recovery after partial output or opaque-state loss |
| Standalone Copilot `/responses/compact` | Unknown | OpenAI endpoint documentation is insufficient evidence |
| Durable HTTP `store:true`, lifetime, cross-session/model portability | Unknown | No service contract established |
| Chat `previous_response_id` / Responses compaction fields | Unsupported as a Chat protocol contract | Do not transplant Responses fields onto Chat |
| Sindri automatic server compaction | Unsupported locally | Implementation gap, not upstream verdict |

## Proposed opt-in live test matrix (not executed)

Require a separate explicit paid-network consent flag, manually supplied credential, exact endpoint/served model/route/transport, request/token caps, and a disposable account/session. Never auto-discover credentials, refresh sign-in, run in default CI, or fall back from Replay to real HTTP. Record sanitized request shape, status/error code, response IDs hashed for comparison, usage, timing, and model/version; never persist credentials or opaque ciphertext. A negative result applies only to the tested tuple and date. Distinguish client refusal, authorization failure, unknown field rejection, model rejection, and semantic loss.

| Probe | Variants | Required assertion |
| --- | --- | --- |
| Baseline | Chat; explicit HTTP Responses; WebSocket Responses if implemented | Correct route, transport and model; tiny deterministic canary |
| Chaining | `store:false` same socket; reconnect; separate HTTP `store:true` with consent | New input only, earlier canary recalled; no assumption of portability |
| Handle recovery | Deliberately invalid ID; expired/disconnected session | At most one replay; no replay after streamed output; earlier material preserved |
| Standalone compaction | `/responses/compact`, `store:false`; representative served models | If accepted, replay entire returned window unchanged; canary and pending work survive |
| Server compaction | `context_management` with accepted bounded threshold | Observe actual compaction item, not just HTTP 200; resume without separate compact call |
| Tools | Harmless in-memory echo, single/parallel calls, across continuation/compaction | Preserve call IDs, ordering and results; completed side effects never rerun |
| Reasoning | Encrypted reasoning with tools; stateless replay and chained delta | Preserve opaque items and required adjacency; summary is not a substitute |
| Recovery boundaries | 400 missing ID, 401/403, 429/5xx, partial stream, oversized retained window | No blind paid retry, no secret leak, original material retained; explicit failure when replay unsafe |
| Isolation | Different model, endpoint, storage policy, reset/generation | Never reuse a bound handle/window across mismatches |

These are proposed direct protocol probes, not tests to bypass Sindri's refusal gates. WebSocket chaining and server compaction require transport/representation support before they can be meaningfully tested through Sindri.

## Validation limitations

No authenticated or inference requests were made. Public GitHub source/API reads only. The isolated eval could not run: scoped `cargo` was unavailable; scoped `devbox run -- cargo ...` then failed to connect to the user scope bus (`No data available`). Both attempts used `systemd-run --user --scope -p CPUWeight=20 -p IOWeight=20`; no unscoped compilation/check fallback was attempted. The new test is consequently uncompiled here. The synthetic test is part of the default offline suite; no live probe is enabled.
