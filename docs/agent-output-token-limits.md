# Coding-agent response output-token limits

Public-source inspection: **2026-12-03 UTC**. Pi: official [badlogic/pi-mono](https://github.com/badlogic/pi-mono), commit **`ea0a5d9262aacd482ea6e824fc893c898ec675c4`**. OpenCode: [opencode.ai](https://opencode.ai) links to **[anomalyco/opencode](https://github.com/anomalyco/opencode)** (not the older similarly named projects); examined `dev` at **`37c71eb0f660491e4a7def1d8d780e9340b03b5c`**. Code citations below pin these revisions. No authenticated or inference requests were made.

## Answer in brief

**Both have output-limit machinery analogous to Sindri's request cap, but neither has a universal 4,096-token normal-response default. Neither simply equates its compaction reserve with its output ceiling.**

| Agent | Normal primary-response policy | Separate context policy |
| --- | --- | --- |
| Sindri, integrated workspace | `max_output_tokens`, default **32,768**, fitted to configured remaining context | Separate `output_headroom` and `tool_result_headroom`, each default **4,096** |
| Pi | Coding agent delegates to pi-ai's simple API: **model metadata `maxTokens`, fitted to remaining context**, subject to provider/thinking adjustments | Auto-compaction reserve defaults to **16,384**; SDK context fitting has an additional safety margin |
| OpenCode | Before hooks: **catalog output**, fallback **32,000**, capped at **256,000**, fitted to context | Separate compaction buffer; request fitting leaves 1% of context plus estimation allowance |

**Important exception:** OpenCode's built-in OpenAI provider removes the calculated output limit. An absent request field does not establish a numeric backend default.

Sindri local evidence: [`provider.rs`](../crates/sindri-core/src/provider.rs), [`config.rs`](../crates/sindri-core/src/config.rs), and [`launch.rs`](../crates/sindri-core/src/launch.rs). Explicit legacy `output_headroom` still supplies the generation ceiling when `max_output_tokens` is unset. Sindri does not discover model output metadata; see [response limits and recovery](output-limits.md). Upstream evidence follows.

## Pi: agent → SDK → wire

The agent's [loop configuration](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/agent/src/agent.ts#L476-L505) does not impose its own `maxTokens`; the coding-agent SDK [uses the simple stream path](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/coding-agent/src/core/sdk.ts#L403-L423). The [shared simple-options builder](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/simple-options.ts#L15-L60) starts with `options.maxTokens ?? model.maxTokens`, then fits it as follows, for estimated input `I` and context window `C`:

```text
room = C - I - max(4096, ceil(0.15 * I))
if room < 32768:
    room = min(32768, C - I - 4096)
limit = min(requested, max(1, room))
```

Nonpositive `C` instead returns `max(1, requested)`. This adjusts the response ceiling; it does not truncate input or guarantee an already oversized prompt fits.

### Metadata and concrete defaults

- The checked-in **Codex catalog** assigns **128,000 output tokens** to every listed model. For example, `gpt-6.2-sol` has context 500,000 and `gpt-6.2-astra` 272,000. With short input, their simple-path output allowance starts at **128,000**, not 4,096. These are repository metadata, not independently verified service capacities. [Catalog entries and common limits](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/catalog/providers/openai-codex.ts#L16-L60).
- Imported catalog metadata uses source limits first, provider defaults second, then **4,096** as a construction fallback. Copilot's provider fallback is **8,192 output**, not an unconditional Copilot response limit. [Catalog construction](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/catalog/define.ts#L122-L136); [Copilot defaults](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/catalog/providers/github-copilot.ts#L117-L128).
- Custom models default to **16,384** output if unspecified; model overrides can replace the metadata. This is not the ordinary agent's universal default. [Composition](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/coding-agent/src/core/provider-composer.ts#L200-L248).

### Provider qualifications

The **simple API supplies a default**; direct low-level SDK calls can behave differently:

| Adapter | Serialization / exception |
| --- | --- |
| OpenAI Chat | Supplied limit becomes `max_tokens` or `max_completion_tokens`; omitted low-level value means no field. [Builder](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/openai-completions.ts#L766-L773) |
| OpenAI Responses | `max_output_tokens`, minimum 16, only when supported and not the ChatGPT-sign-in path. [Builder](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/openai-responses.ts#L356-L372) |
| Codex Responses | Normally sends simple-path `max_output_tokens`; compatibility flag `supportsMaxOutputTokens: false` suppresses it. [Builder](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/openai-codex-responses.ts#L593-L607) |
| Anthropic | Low-level `max_tokens` defaults to model metadata. Budget-based thinking can modify the simple-path total and reclamp it. [Default](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/anthropic-messages.ts#L1370); [thinking adjustment](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/anthropic-messages.ts#L1124-L1137) |
| Google / Bedrock | Google sends supplied `maxOutputTokens`; Bedrock defaults to metadata for Anthropic, otherwise omits an unspecified limit. [Google](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/google-generative-ai.ts#L391-L393); [Bedrock](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/ai/src/api/bedrock-converse-stream.ts#L288-L305) |

Pi's **16,384 compaction reserve** is independently configured: compaction triggers when `contextTokens > contextWindow - reserveTokens`. It is not the request output cap or the SDK safety margin. [Defaults](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/coding-agent/src/core/settings-defaults.ts#L9-L16); [trigger](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/coding-agent/src/core/compaction/compaction.ts#L267-L269).

## OpenCode: agent policy, then provider hooks

The durable runner [passes its input estimate](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/runner/llm.ts#L271-L285) into request preparation. For catalog output `O`, context `C`, measured input component `M` and estimated component `E`, the [default primary policy](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/model-request.ts#L55-L105) is:

```text
requested = min(O > 0 ? O : 32000, 256000)
room = floor(C * 0.99) - M - ceil(E * 1.15)
limit = min(requested, max(1024, room))
```

With no input estimate or nonpositive context, use `requested`. The 1,024 floor applies to room, not the catalog value, and can exceed actual remaining context. Compaction requests use the same helper without the 1% window margin; title/generate requests do not receive this default. Hooks can change or remove the limit before [final request construction](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/model-request.ts#L291-L356).

### Representative checked-in metadata

With ample room and no overriding hook:

| Provider/model | Context | Catalog output / starting allowance |
| --- | ---: | ---: |
| `anthropic/claude-sonnet-4-5` | 200,000 | **64,000** |
| `google/gemini-2.5-pro` | 1,048,576 | **65,536** |
| `openai/gpt-5` | 400,000 | **128,000 calculated, then removed by OpenAI hook** |

Source: [bundled catalog snapshot, single JSON line](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/models-dev/snapshot.txt#L1). Runtime catalogs can refresh from `models.opencode.ai`; pinning the code does not freeze future runtime metadata. [Source configuration](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/models-dev.ts#L762-L765); [loading and refresh](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/models-dev.ts#L985-L1046).

### Provider and SDK qualifications

- **Built-in OpenAI removes `maxTokens` for both primary-context and compaction hooks**, not just ChatGPT login. Consequently its final limit cannot be inferred from the general formula. [Hook](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/plugin/provider/openai.ts#L339-L345).
- **Claude-agent** removes the primary-context limit; this is distinct from native Anthropic Messages. [Hook](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/plugin/provider/claude-agent/session.ts#L34-L40).
- The lower-level SDK's `maxTokens` is [optional](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/schema/options.ts#L150-L169), not the owner of the agent formula. Native Anthropic uses `request.maxTokens ?? 32_000`; that **32k SDK fallback** is not the agent default when metadata survives hooks. [Serializer](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/protocols/anthropic-messages.ts#L1040-L1053).
- Native [Responses](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/protocols/open-responses.ts#L848-L856), [Chat](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/protocols/openai-chat.ts#L888-L912), and [Gemini](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/protocols/gemini.ts#L425-L433) serialize the surviving value as `max_output_tokens`, `max_completion_tokens`/`max_tokens`, and `maxOutputTokens`, respectively. Bedrock suppresses it for Nova 2 high reasoning; Venice-specific options can take precedence. [Bedrock](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/protocols/bedrock-converse.ts#L561-L568); [Venice](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/ai/src/protocols/venice-chat.ts#L190-L200).

Compaction instead uses an input window `W` (minimum of nonzero catalog input/context limits), reserving by default `max(floor(W * 0.15), W >= 32000 ? 16000 : 0)`. Configured numeric/percentage buffers can replace it. This reserve is **not the output maximum**. [Window](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/compaction.ts#L130-L136); [threshold](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/compaction.ts#L1206-L1229).

## Model awareness and length-truncated tool arguments

Neither stock prompt builder inserts a numeric output-token allowance: Pi says to be concise, and OpenCode likewise uses conciseness/tool guidance. The cap is a **request parameter**, not automatically a “you have N tokens” instruction. This finding excludes custom prompts/extensions and does not establish what a provider internally tells its model. [Pi builder](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/coding-agent/src/core/system-prompt.ts#L118-L203); [OpenCode stock prompt](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/runner/prompt/system.txt#L1-L16); [OpenCode rendering](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/model-request.ts#L117-L127).

- **Pi:** when `stopReason === "length"`, it fails **all tool calls in that assistant message without executing them**, including apparently complete calls. Error results ask for complete arguments; the loop can continue. [Guard](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/agent/src/agent-loop.ts#L267-L306); [failure helper](https://github.com/badlogic/pi-mono/blob/ea0a5d9262aacd482ea6e824fc893c898ec675c4/packages/agent/src/agent-loop.ts#L488-L512).
- **OpenCode:** malformed tool input ending at `length` becomes a failed-tool event explicitly saying it was not executed and asking for smaller, complete payloads. This is **not evidence that all complete calls in a length-stopped response are suppressed**. [Error text](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/runner/publish-stream-event.ts#L49-L64); [malformed-input handling](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/runner/publish-stream-event.ts#L350-L383). The runner supports continuation and stops after three consecutive length finishes; it does not thereby increase the cap. [Continuation and bound](https://github.com/anomalyco/opencode/blob/37c71eb0f660491e4a7def1d8d780e9340b03b5c/packages/core/src/session/runner/llm.ts#L357-L387).

## Interpretation for Sindri

A large single tool-call file write can still exceed either agent's allowance: larger metadata-derived limits are not unlimited output or guaranteed valid JSON. The original Sindri behavior coupled admission and generation at 4,096 tokens. The integrated implementation now separates those policies, communicates its effective numeric ceiling, and recovers from length finishes without executing partial calls; unlike these agents, it does not consume model-catalog output limits. A wire cap is not evidence that the model has been informed of its numeric value.

Evidence boundary: static built-in paths and committed metadata, not captured requests for every provider/configuration. Hooks, custom models, runtime catalogs, reasoning settings and backend enforcement can change the actual limit. Omitted fields leave service defaults **unknown**, not infinite.
