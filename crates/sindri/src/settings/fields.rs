pub(super) struct FieldView {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) group: &'static str,
    pub(super) help: &'static str,
}

pub(super) const FIELDS: [FieldView; 25] = [
    FieldView {
        key: "provider",
        label: "Wire",
        group: "CONNECTION",
        help: "Select the wire used to ask the endpoint.",
    },
    FieldView {
        key: "model",
        label: "Model",
        group: "CONNECTION",
        help: "Choose a served name; Ctrl-U in the listing enters one manually.",
    },
    FieldView {
        key: "route",
        label: "Route",
        group: "CONNECTION",
        help: "Automatic follows the model. Anthropic needs no route.",
    },
    FieldView {
        key: "base_url",
        label: "Base URL",
        group: "CONNECTION",
        help: "Set an alternate endpoint address (base_url).",
    },
    FieldView {
        key: "api_key",
        label: "Credential",
        group: "CONNECTION",
        help: "Kept hidden, not verified. Choose Replace or Remove explicitly.",
    },
    FieldView {
        key: "extra_headers",
        label: "Extra headers",
        group: "CONNECTION",
        help: "Additional request headers (extra_headers).",
    },
    FieldView {
        key: "responses_continuation",
        label: "Responses continuation",
        group: "RUN & LIMITS",
        help: "Use stored response handles instead of full replay; requires Responses storage.",
    },
    FieldView {
        key: "responses_store",
        label: "Responses storage",
        group: "RUN & LIMITS",
        help: "Allow or disable server storage; unset leaves it to the endpoint.",
    },
    FieldView {
        key: "responses_continuation_verified",
        label: "Verified continuation",
        group: "RUN & LIMITS",
        help: "Operator assertion for this model; cleared when the model or endpoint changes.",
    },
    FieldView {
        key: "native_compaction",
        label: "Native compaction",
        group: "RUN & LIMITS",
        help: "Explicit standalone provider compaction; needs a window and its verified flag.",
    },
    FieldView {
        key: "native_compaction_verified",
        label: "Verified compaction",
        group: "RUN & LIMITS",
        help: "Operator assertion for this model; cleared when the model or endpoint changes.",
    },
    FieldView {
        key: "thinking",
        label: "Thinking",
        group: "RUN & LIMITS",
        help: "Enable model thinking where the wire supports it.",
    },
    FieldView {
        key: "context_window",
        label: "Context window",
        group: "RUN & LIMITS",
        help: "Model capacity in tokens; default 128,000 until named. Try 128k, 1M, 200,000 or 133.5k; summarization begins at three quarters.",
    },
    FieldView {
        key: "max_output_tokens",
        label: "Maximum output tokens",
        group: "RUN & LIMITS",
        help: "Response ceiling, fitted to context. Default 32,768; an explicit output headroom is the legacy fallback. Includes tool arguments; split large writes.",
    },
    FieldView {
        key: "output_headroom",
        label: "Output headroom",
        group: "RUN & LIMITS",
        help: "Admission reserve, default 4,096 tokens; independent of the response ceiling when maximum output tokens is set.",
    },
    FieldView {
        key: "tool_result_headroom",
        label: "Tool result headroom",
        group: "RUN & LIMITS",
        help: "Room reserved for the next tool result. Try 4k or 4,096 tokens.",
    },
    FieldView {
        key: "max_turns",
        label: "Maximum turns",
        group: "RUN & LIMITS",
        help: "Stop after this many model turns (max_turns).",
    },
    FieldView {
        key: "timeout",
        label: "Command timeout",
        group: "RUN & LIMITS",
        help: "Seconds before foreground work is interrupted as timed_out; no background promotion. Ctrl-C cancels the run and interrupts foreground work. A healthy shell and earlier background work survive; shell loss is explicit (timeout).",
    },
    FieldView {
        key: "command_budget_ms",
        label: "Command budget",
        group: "RUN & LIMITS",
        help: "Active shell wall time in milliseconds: foreground work or live background descendants, including between calls and prompts; idle Bash is free. Spending carries across prompts; exhaustion stops the shell and descendants (command_budget_ms).",
    },
    FieldView {
        key: "output_budget_bytes",
        label: "Output budget",
        group: "RUN & LIMITS",
        help: "Captured shell bytes, including background output between calls and prompts, count once. Redirect background logs to files; late shared-stream output is not a later call's result. Exhaustion stops the shell and descendants (output_budget_bytes).",
    },
    FieldView {
        key: "extra_writable_paths",
        label: "Extra writable paths",
        group: "ACCESS & APPEARANCE",
        help: "Additional writable paths (extra_writable_paths).",
    },
    FieldView {
        key: "network_isolation",
        label: "Network isolation",
        group: "ACCESS & APPEARANCE",
        help: "Commands run with no network; the next prompt runs under the new boundary \
               (network_isolation).",
    },
    FieldView {
        key: "ssh_agent",
        label: "SSH agent",
        group: "ACCESS & APPEARANCE",
        help: "Allow ssh inside confinement: its agent and its config (ssh_agent).",
    },
    FieldView {
        key: "status",
        label: "Status reporting",
        group: "ACCESS & APPEARANCE",
        help: "Report status to the terminal (status).",
    },
    FieldView {
        key: "face",
        label: "Sindri's face",
        group: "ACCESS & APPEARANCE",
        help: "Show Sindri's face where the terminal can place it (face).",
    },
];

pub(super) fn grouped(value: &str) -> String {
    if value.parse::<u64>().is_err() {
        return value.to_owned();
    }
    let mut result = String::new();
    for (at, glyph) in value.chars().enumerate() {
        if at > 0 && (value.len() - at).is_multiple_of(3) {
            result.push(',');
        }
        result.push(glyph);
    }
    result
}
