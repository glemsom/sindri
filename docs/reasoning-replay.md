# Replaying reasoning

Scope: public documentation, official SDK types and public source reads only; no live provider
calls. Snapshot 2026-12-04. Source links track default branches and may move.

Whether to send a model's reasoning or thinking output back in the next request has no global
answer: it is **required** by some endpoints, **recommended** by some, **meaningless** on others
and **forbidden** by one. On Chat Completions specifically the question usually does not arise —
the assistant message parameter has no field to put it in.

## The question is API-shaped

- **OpenAI Chat Completions has no channel.** `ChatCompletionAssistantMessageParam` accepts
  `role`, `content`, `audio`, `function_call`, `name`, `refusal`, `tool_calls`. `reasoning_effort`
  is input-only. Reasoning tokens "are not visible via the API" but "still occupy space in the
  model's context window and are billed as output tokens" — inside the turn, not across turns.
  OpenAI now directs reasoning-model function calling to the Responses API; Chat Completions does
  not support function calling with its newest models. Sources: [assistant param type](https://github.com/openai/openai-python/blob/main/src/openai/types/chat/chat_completion_assistant_message_param.py),
  [Reasoning guide](https://developers.openai.com/api/docs/guides/reasoning).
- **xAI states the same from the other side:** "Chat Completions is unaffected; it has no field
  for the ciphertext." Source: [Reasoning](https://docs.x.ai/docs/guides/reasoning).
- **OpenAI-compatible servers that do accept a field disagree with each other.** DeepSeek uses
  `reasoning_content` and mandates it whenever `tools` is present; Mistral wants `ThinkChunk`
  always; Qwen/DashScope returns `reasoning_content` and documents no replay. A client written
  against one of these breaks on the next.

So replay is a real decision only on the Responses API, Anthropic Messages, Gemini, and
DeepSeek-with-tools.

## Provider requirements

| Endpoint | Artifact | Replay | If dropped |
| --- | --- | --- | --- |
| OpenAI Responses | `reasoning` items (`id`, `encrypted_content`, `summary`) | Recommended; inside a tool loop, pass the items back "along with the tool outputs" | No error. Incompatible items are omitted and reported through `input_transformations` (`prefix_mismatch`, `end_user_mismatch`, `model_mismatch`); the model re-reasons |
| OpenAI Responses, `store:false` | `encrypted_content` | Required to keep reasoning at all | Nothing to rehydrate; the reasoning is gone |
| Anthropic Messages, inside a tool-use turn | `thinking` / `redacted_thinking` + `signature` | **Required**, complete and unmodified | `400 invalid_request_error`: "`thinking` or `redacted_thinking` blocks in the latest assistant message cannot be modified" |
| Anthropic Messages, later turns | same | Optional. The API filters per model and bills only what it renders | No error; the model re-reasons from the visible turns |
| DeepSeek `deepseek-reasoner`, request carries `tools` | `reasoning_content` | **Required for every prior turn**, including turns with no call | `400` |
| DeepSeek, no `tools` | `reasoning_content` | Forbidden-in-effect | Silently ignored; never concatenated into context |
| Gemini 3.x, `generateContent` / Vertex | `thoughtSignature` on parts | **Required**, even at `MINIMAL` thinking | `400`, surfacing as `MISSING_THOUGHT_SIGNATURE` / "Function call is missing a thought_signature in functionCall parts." |
| Gemini Interactions API | `thought` steps with `signature` | **Required** when stateless | `400` on a resend with a stripped signature; `store:true` + `previous_interaction_id` moves the job server-side |
| Mistral (reasoning models) | `ThinkChunk` in the assistant message | Recommended, full assistant message | No error; "Dropping the reasoning trace across turns degrades model performance" |
| OpenRouter | `reasoning_details` (alias `reasoning`, `reasoning_content`) | Passthrough: upstream's rule decides | Preserve structure and content unchanged; "useful specifically for tool calling" |
| AWS Bedrock Converse | `reasoningContent` (`reasoningText.signature`, `redactedContent`) | Optional in the API model | Underlying provider semantics apply |
| Azure OpenAI | OpenAI's artifacts | Same as OpenAI | Same as OpenAI |

Three tiers, and the tier decides the client's job: **hard** (`400` on drop — Anthropic tool
turns, Gemini 3.x, DeepSeek with tools), **soft** (silent degradation — Responses, Mistral,
OpenRouter, Bedrock, Anthropic after the turn), **absent** (Chat Completions everywhere but
DeepSeek/Mistral-shaped compatible servers).

Sources: [Anthropic thinking](https://platform.claude.com/docs/en/build-with-claude/thinking) ·
[thinking troubleshooting](https://platform.claude.com/docs/en/build-with-claude/thinking-troubleshooting) ·
[DeepSeek thinking mode](https://api-docs.deepseek.com/guides/thinking_mode) ·
[Gemini thought signatures](https://ai.google.dev/gemini-api/docs/thinking#signatures) ·
[Vertex thought signatures](https://docs.cloud.google.com/vertex-ai/generative-ai/docs/thought-signatures) ·
[Mistral reasoning](https://docs.mistral.ai/capabilities/reasoning/) ·
[OpenRouter reasoning tokens](https://openrouter.ai/docs/use-cases/reasoning-tokens) ·
[Bedrock `ReasoningContentBlock`](https://docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_ReasoningContentBlock.html).

## What clients do

Public source at HEAD; closed-source clients are marked unverifiable rather than guessed.

| Client | Behaviour | Evidence |
| --- | --- | --- |
| openai/codex | Replays every `ResponseItem::Reasoning`; asks for `include: ["reasoning.encrypted_content"]`, so only the ciphertext round-trips, never plaintext | `codex-rs/core/src/context_manager/history.rs`, `codex-rs/core/src/client.rs` |
| Microsoft vscode-copilot-chat | Replays reasoning items (`id` + `encrypted_content`) ahead of assistant text, for every turn in the pruned history | `src/platform/endpoint/node/responsesApi.ts` |
| Roo Code | Replays signed Anthropic thinking blocks and OpenAI encrypted reasoning stored on the message | `src/core/task/Task.ts`, `src/api/transform/anthropic-filter.ts` |
| Zed | Replays signed thinking as `RequestContent::Thinking`; a block with no signature is dropped | `crates/agent/src/thread.rs`, `crates/anthropic/src/completion.rs` |
| charmbracelet/crush | Replays reasoning that carries replay data (`Signature`, `ThoughtSignature`, `ResponsesData`); contents without it are not emitted | `internal/message/content.go` |
| Cline | Replays signed thinking; a thinking block with no signature is filtered out before the request | `apps/vscode/src/shared/messages/content.ts` |
| Continue | Same rule: a `thinking` message becomes an Anthropic block only when it has a signature | `core/llm/llms/Anthropic.ts` |
| block/goose | Replays signed thinking; unsigned only under `preserve_unsigned_thinking`; drops everything when thinking is off, `strip_thinking_history` is set, or the block came from another model | `oi-kit-provider-types/src/formats/anthropic.rs` |
| sst/opencode | Replays native proof only when `message.model.id` equals the current model; across a switch, text only | `packages/core/src/session/runner/to-llm-message.ts` |
| OpenHands SDK | Sends `thinking_blocks` always; sends `reasoning_content` only when the model's `send_reasoning_content` feature is on — **default false** | `openhands/sdk/llm/utils/model_features.py` |
| Google gemini-cli | Strips thought text (`stripThoughts`) but keeps and patches `thoughtSignature`, injecting a synthetic signature when a `functionCall` lost one | `packages/core/src/utils/historyHardening.ts` |
| Aider | Never stores reasoning: folded into a `<thinking-content>` tag for display, then removed before the reply enters history | `aider/coders/base_coder.py`, `aider/reasoning_tags.py` |
| Vercel AI SDK | Replays `reasoning` parts with provider options; Anthropic emits a `thinking` block only with a signature, `anthropic.sendReasoning` defaults true | `packages/anthropic/src/convert-to-anthropic-prompt.ts` |
| LiteLLM proxy | Passes `reasoning_content` / `thinking_blocks` through, rebuilds Anthropic blocks and drops unsigned ones, strips response-only fields for strict compatible servers | `litellm/litellm_core_utils/prompt_templates/` |
| LangChain | `ChatAnthropic` re-emits blocks verbatim; `ChatOpenAI` does not extract `reasoning_content` at all | `libs/partners/anthropic/`, `libs/partners/openai/` |
| Claude Code, Cursor, Sourcegraph Amp | Not verifiable: closed source, and the published docs say nothing about replay. Claude Code rides Anthropic's contract, which requires blocks within a tool turn and filters later turns server-side | [Anthropic thinking](https://platform.claude.com/docs/en/build-with-claude/thinking) |

Two divisions matter more than the roster. **Strip the words, keep the proof** — gemini-cli is
the clear case, and any client that fabricates a signature when it finds none is doing the same.
**Replay everything** is a Responses-API pattern, and only because the replay unit is an opaque
blob that also makes a cheap cache key.

## Practices

1. **Replay inside a tool-use turn, unconditionally.** The turn is unfinished, so the reasoning
   behind the call must survive the tool result. This is enforced, not advised: `400` from
   DeepSeek-with-tools, Anthropic's modified-block error, Gemini's missing signature.
2. **Replay verbatim, in order, never re-authored.** Anthropic decrypts the signature to
   reconstruct the original thinking, ignores any text you substitute, and rejects reordering or
   partial drops; on its preserved-thinking models an edited earlier message fails a prefix check.
   OpenAI reaches the same rule from the other direction: on current models a change anywhere
   before a reasoning item — rewriting an earlier tool result, deleting a user message — drops the
   item as `prefix_mismatch`, while appending after it does not.
3. **Do not hand-prune; use the provider's knob.** Pass everything and, when bytes matter, set
   `clear_thinking_20251015` (Anthropic), `reasoning.context: current_turn` (OpenAI) or an
   equivalent. Preservation defaults are per model, and the API bills only the blocks it actually
   renders — client-side deletion instead breaks the cached prefix.
4. **Budget replayed reasoning as prompt input at input or cached-input rates.** Anthropic: prior
   thinking blocks "remain in context, count toward the window, and are billed as input tokens like
   the rest of the conversation history". Mistral documents it arithmetically: 187 completion tokens from turn 1
   "are replayed as prompt tokens in turn 2". Kimi says the same.
5. **Never replay across a model, family or endpoint boundary.** Blocks are readable only by the
   producing model and some relatives; OpenAI omits incompatible reasoning even when
   `reasoning.context` is `all_turns`. Strip on a switch and say so in the UI.
6. **Never convert reasoning into text you author** — no "previous thinking" preamble, no memory
   note, no user message. That makes chain-of-thought an injection channel: thought-styled
   injection succeeded where the same payload in user voice never did, and tag-stripping was
   unreliable ([arXiv 2611.08811](https://arxiv.org/abs/2611.08811)).
7. **Treat reasoning as sensitive as the user's data.** Traces carry recoverable user data and
   more test-time compute leaks more ([arXiv 2506.15674](https://arxiv.org/abs/2506.15674));
   forged reasoning planted in agent memory reached up to 100% attack success and defeated
   keyword and consensus defenses ([arXiv 2607.05029](https://arxiv.org/abs/2607.05029)).
8. **For long horizons, prefer measured compaction to accumulation.** Once state is externalised,
   older reasoning is often replaceable: dropping rank-selected reasoning blocks over 260
   long-horizon tasks raised mean reward 0.699 → 0.718 while cutting input tokens 25.5%
   ([arXiv 2609.29875](https://arxiv.org/abs/2609.29875)); truncating and summarising beat vanilla
   reasoning in all nine settings tested and by 10 points on AIME at a 128k budget
   ([arXiv 2611.31621](https://arxiv.org/abs/2611.31621)); and rewriting prior reasoning into compact
   records shortens future reasoning, with quality depending on the compressor
   ([arXiv 2611.03852](https://arxiv.org/abs/2611.03852)).

Every "preserved thinking improves accuracy" claim from a vendor — Z.ai, Kimi, MiniMax, and
Anthropic's "no intelligence impact" — is unquantified assertion. No independent study measures
keep-versus-drop *within* a tool loop; practice 1 rests on provider mechanism, practice 8 on a
different question.

## Sindri evidence and boundaries

Sindri replays a thought only where practice 1 says the provider enforces it. The policy is stated
in [Conversation replay](conversation-replay.md) as "reasoning is spent with the turn that produced
it". `crates/sindri-core/src/provider.rs::without_reasoning` drops the reasoning blocks from a
replayed assistant turn and removes the `id` from a call whose reasoning is gone, so the provider
cannot resolve it against items it no longer holds. The one exception is an Anthropic turn whose
tool result is the request's own pending input: it replays verbatim, because the API answers a
modified block with an error. `tests/launch.rs` and `tests/provider.rs` pin which request keeps the
signed block, and that no later one does.

Two consequences follow from the provider table. Spending the thought costs the cached prefix once,
at the message that loses it. And on Responses the policy forgoes the cache-key benefit reasoning
items exist to provide: replay there is recommended, never required, so nothing forces that cost.

The failure mode this document predicts — a provider refusing the empty-replay case — is
**unsampled**: the wire goldens are canned streams, not provider responses, and neither the strip
nor the kept-block replay has been checked live.

## Unknown versus unsupported

Established: the field-level contracts in the provider table, and the client behaviour read from
source. Not established: whether Anthropic, DeepSeek or Gemini accept Sindri's current stripped
replay live; whether any Responses endpoint honours replayed ciphertext through Sindri's adapter;
what Copilot serves on either route; and the accuracy delta of any replay policy, which no source
here measures.
