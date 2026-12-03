# Response limits and recovery

Settings → **Maximum output tokens** (`max_output_tokens`, environment
`SINDRI_MAX_OUTPUT_TOKENS`) controls the response ceiling, including tool arguments.
The default is **32,768 tokens**. Token shorthand such as `32k` means 32,000;
use `32768` for the exact default.

**Output headroom** (`output_headroom`) reserves **4,096 tokens** for context admission;
**Tool result headroom** (`tool_result_headroom`) reserves another **4,096** for tool results.
Neither reserve increases the model's actual capacity. Each request fits its response
ceiling to the configured context window minus estimated input and tool-result reserve.
The model receives the effective numeric ceiling and instructions to chunk large writes.
Sindri does not discover a model's output limit: lower the ceiling if your endpoint rejects it.

For compatibility, explicitly configured `output_headroom` also supplies the generation
ceiling **only while `max_output_tokens` is unset**. To keep admission at 4,096 but permit
longer responses, set both:

```toml
output_headroom = 4096
max_output_tokens = 32768
```

A provider length stop preserves partial text but executes none of that response's tool
calls. Sindri requests smaller, complete chunks and stops after three consecutive length
stops. Earlier successful tool effects remain; inspect them before retrying instead of
repeating completed work. If this keeps happening, ask for smaller patches or file-write
chunks, increase the response ceiling if supported, or start a new conversation if context
is crowded. Malformed tool arguments can be retried; infrastructure failures remain errors.
