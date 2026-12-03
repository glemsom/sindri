use serde_json::{Value, json};
use sindri_core::provider::transport::{Canned, Http, Replay};
use sindri_core::provider::{Ask, Client, Credential, Deltas, Route, Turn, Verdict};
use sindri_core::redact::SecretSet;
use sindri_core::wire::Wire;

const ANTHROPIC: &str = include_str!("fixtures/providers/anthropic_stream.sse");
const ANTHROPIC_TRUNCATED: &str = include_str!("fixtures/providers/anthropic_truncated.sse");
const OPENAI_RESPONSES: &str = include_str!("fixtures/providers/openai_responses_stream.sse");
const CHAT: &str = include_str!("fixtures/providers/copilot_chat_stream.sse");
const BAD_REQUEST: &str = r#"{"error":{"message":"unknown model","type":"invalid_request_error"}}"#;

#[derive(Debug, Default)]
struct Transcript {
    text: String,
    reasoning: String,
}

impl Deltas for Transcript {
    fn text(&mut self, fragment: &str) {
        self.text.push_str(fragment);
    }

    fn reasoning(&mut self, fragment: &str) {
        self.reasoning.push_str(fragment);
    }
}

fn anthropic_ask() -> Ask {
    Ask::new(Wire::Anthropic, "claude-sonnet-4-6")
        .key("sk-ant-recorded")
        .prompt("Say hello")
}

fn client_over(replay: &Replay) -> Client {
    Client::over(replay.clone(), SecretSet::default())
}

#[test]
fn an_anthropic_reply_streams_its_text_and_reasoning_and_reports_usage() {
    let replay = Replay::new([Canned::stream(ANTHROPIC)]);
    let mut transcript = Transcript::default();

    let answer = client_over(&replay)
        .ask(&anthropic_ask(), &mut transcript)
        .expect("a recorded reply answers");

    assert_eq!(
        transcript.reasoning, "Let me think.",
        "the thought streamed"
    );
    assert_eq!(transcript.text, "Hello world", "the answer streamed");
    assert_eq!(answer.text, "Hello world");
    assert_eq!(answer.reasoning.as_deref(), Some("Let me think."));
    assert_eq!(answer.usage.input, Some(11));
    assert_eq!(answer.usage.output, Some(7));
    assert_eq!(answer.usage.total, Some(18));
    assert_eq!(answer.usage.reasoning, None, "this reply reported no split");
}

#[test]
fn an_openai_reply_streams_its_text_and_reasoning_and_reports_usage() {
    let replay = Replay::new([Canned::stream(OPENAI_RESPONSES)]);
    let mut transcript = Transcript::default();
    let ask = Ask::new(Wire::Openai, "gpt-5")
        .key("sk-recorded")
        .prompt("Say hi");

    let answer = client_over(&replay)
        .ask(&ask, &mut transcript)
        .expect("a recorded reply answers");

    assert_eq!(transcript.reasoning, "Weighing it.");
    assert_eq!(transcript.text, "Hi there");
    assert_eq!(answer.text, "Hi there");
    assert_eq!(answer.reasoning.as_deref(), Some("Weighing it."));
    assert_eq!(answer.usage.input, Some(9));
    assert_eq!(answer.usage.output, Some(4));
    assert_eq!(answer.usage.total, Some(13));
    assert_eq!(answer.usage.reasoning, Some(2), "the thought is counted");
    assert_eq!(
        answer.usage.cached_input,
        Some(3),
        "the cache read is counted"
    );
    assert_eq!(
        replay.requests()[0].url,
        "https://api.openai.com/v1/responses",
        "the dialect chose the route the name demands"
    );
}

#[test]
fn the_wire_is_addressed_by_its_own_endpoint_and_sends_the_ask() {
    let replay = Replay::new([Canned::stream(ANTHROPIC)]);

    client_over(&replay)
        .ask(&anthropic_ask(), &mut Transcript::default())
        .expect("a recorded reply answers");

    let sent = replay.requests();
    let [request] = sent.as_slice() else {
        panic!("one request was sent, got {sent:?}");
    };
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "https://api.anthropic.com/v1/messages");
    assert!(
        request.body.contains(r#""model":"claude-sonnet-4-6""#),
        "the ask names its model: {}",
        request.body
    );
}

#[test]
fn the_transport_carries_the_runs_extra_headers_to_the_wire() {
    let replay = Replay::new([Canned::stream(ANTHROPIC)]);
    let headers = vec![("x-sindri-session".to_owned(), "s-1".to_owned())];
    let client = Client::over(
        Http::new(headers).over(replay.clone()),
        SecretSet::default(),
    );

    client
        .ask(&anthropic_ask(), &mut Transcript::default())
        .expect("a recorded reply answers");

    let request = &replay.requests()[0];
    assert!(
        request
            .headers
            .contains(&("x-sindri-session".to_owned(), "s-1".to_owned())),
        "the header reached the request: {:?}",
        request.headers
    );
}

#[test]
fn a_thinking_run_tells_the_wire_to_think_and_a_plain_run_does_not() {
    let thinking = Replay::new([Canned::stream(ANTHROPIC)]);
    client_over(&thinking)
        .ask(&anthropic_ask().thinking(true), &mut Transcript::default())
        .expect("a recorded reply answers");

    let plain = Replay::new([Canned::stream(ANTHROPIC)]);
    client_over(&plain)
        .ask(&anthropic_ask(), &mut Transcript::default())
        .expect("a recorded reply answers");

    assert!(
        thinking.requests()[0].body.contains(r#""thinking""#),
        "a thinking ask asks for it: {}",
        thinking.requests()[0].body
    );
    assert!(
        !plain.requests()[0].body.contains(r#""thinking""#),
        "a plain ask leaves it to the model: {}",
        plain.requests()[0].body
    );
}

#[test]
fn a_client_error_comes_back_with_a_verdict_that_forbids_retrying() {
    let replay = Replay::new([Canned::reply(400, BAD_REQUEST)]);

    let failure = client_over(&replay)
        .ask(&anthropic_ask(), &mut Transcript::default())
        .expect_err("a 400 is not an answer");

    assert_eq!(failure.verdict, Verdict::Client);
    assert!(!failure.retryable, "a client error retries nowhere");
    assert!(!failure.streamed, "nothing had streamed");
    assert!(
        failure.to_string().contains("400"),
        "the failure names what the wire said: {failure}"
    );
}

#[test]
fn a_rate_limited_ask_is_reported_as_retryable() {
    let replay = Replay::new(std::iter::repeat_n(Canned::reply(429, BAD_REQUEST), 3));

    let failure = Client::over(replay.clone(), SecretSet::default())
        .waits(|_| {})
        .ask(&anthropic_ask(), &mut Transcript::default())
        .expect_err("a 429 is not an answer");

    assert_eq!(failure.verdict, Verdict::RateLimited);
    assert!(failure.retryable, "a rate limit is worth another attempt");
    assert!(!failure.streamed);
    assert_eq!(
        replay.requests().len(),
        3,
        "every attempt was rate limited, so all three were spent"
    );
}

#[test]
fn a_reply_cut_short_after_it_streamed_text_is_marked_as_streamed() {
    let replay = Replay::new([Canned::stream(ANTHROPIC_TRUNCATED)]);
    let mut transcript = Transcript::default();

    let failure = client_over(&replay)
        .ask(&anthropic_ask(), &mut transcript)
        .expect_err("a reply without its end is not an answer");

    assert_eq!(transcript.text, "Hello", "what arrived, arrived");
    assert_eq!(failure.verdict, Verdict::Transport);
    assert!(
        failure.streamed,
        "text had already streamed, so the rule forbids a retry"
    );
}

#[test]
fn a_wire_that_needs_a_credential_never_sends_without_one() {
    let replay = Replay::new([Canned::stream(ANTHROPIC)]);
    let ask = Ask::new(Wire::Anthropic, "claude-sonnet-4-6").prompt("Say hello");

    let failure = client_over(&replay)
        .ask(&ask, &mut ())
        .expect_err("nothing can be sent uncredentialed");

    assert_eq!(failure.verdict, Verdict::Unconfigured);
    assert!(!failure.retryable);
    assert!(
        replay.requests().is_empty(),
        "the wire was never asked: {:?}",
        replay.requests()
    );
}

#[test]
fn a_credential_is_never_printed() {
    let ask = Ask::new(Wire::Openai, "gpt-5").key("sk-do-not-print-me");

    let printed = format!("{ask:?}");

    assert!(
        !printed.contains("sk-do-not-print-me"),
        "the Debug of an ask hides its credential: {printed}"
    );
    assert_eq!(
        Credential::new("sk-do-not-print-me"),
        Credential::new("sk-do-not-print-me")
    );
}

fn sent_body(replay: &Replay) -> Value {
    serde_json::from_str(&replay.requests()[0].body).expect("a wire's body is JSON")
}

#[test]
fn an_openai_ask_on_the_responses_route_replays_the_turns_that_ended_before_it() {
    let replay = Replay::new([Canned::stream(OPENAI_RESPONSES)]);
    let ask = Ask::new(Wire::Openai, "gpt-5")
        .key("sk-recorded")
        .prompt("what is my name?")
        .earlier([Turn::answered(
            1,
            "hi my name is Glenn",
            "nice to meet you, Glenn",
        )]);

    client_over(&replay)
        .ask(&ask, &mut Transcript::default())
        .expect("a recorded reply answers");

    let mut body = sent_body(&replay);
    let guidance = body["input"].as_array_mut().unwrap().pop().unwrap();
    assert!(guidance.to_string().contains("Harness instruction"));
    body["input"][1]["id"] = json!("replayed-assistant");
    assert_eq!(
        body["input"],
        json!([
            {
                "type": "message",
                "role": "user",
                "content": [{"type": "input_text", "text": "hi my name is Glenn"}]
            },
            {
                "type": "message",
                "role": "assistant",
                "id": "replayed-assistant",
                "status": "completed",
                "content": [
                    {
                        "type": "output_text",
                        "text": "nice to meet you, Glenn",
                        "annotations": []
                    }
                ]
            },
            {
                "type": "message",
                "role": "user",
                "content": [{"type": "input_text", "text": "what is my name?"}]
            },
        ]),
        "the earlier prompt and its answer are the route's own messages, ahead of the new prompt"
    );
}

#[test]
fn an_openai_ask_on_the_chat_route_replays_them_the_way_that_route_spells_them() {
    let replay = Replay::new([Canned::stream(CHAT)]);
    let ask = Ask::new(Wire::Openai, "gpt-4o")
        .key("sk-recorded")
        .prompt("what is my name?")
        .route(Route::Chat)
        .earlier([Turn::answered(
            1,
            "hi my name is Glenn",
            "nice to meet you, Glenn",
        )]);

    client_over(&replay)
        .ask(&ask, &mut Transcript::default())
        .expect("a recorded reply answers");

    let mut body = sent_body(&replay);
    let content = body["messages"][2]["content"].as_array_mut().unwrap();
    assert!(
        content.pop().unwrap()["text"]
            .as_str()
            .unwrap()
            .contains("Harness instruction")
    );
    body["messages"][2]["content"] = json!("what is my name?");
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": "hi my name is Glenn"},
            {"role": "assistant", "content": "nice to meet you, Glenn"},
            {"role": "user", "content": "what is my name?"},
        ]),
        "the same prompts read the same on either route"
    );
}

#[test]
fn server_continuation_never_client_compacts_or_admits_only_the_handle_delta() {
    let replay = Replay::new([Canned::stream(OPENAI_RESPONSES)]);
    let client = client_over(&replay);
    let ask = Ask::new(Wire::Openai, "gpt-5")
        .route(Route::Responses)
        .key("sk-recorded")
        .continuation(true, Some(true), false)
        .prompt("FIRST_CHAIN_SENTINEL");
    let answer = client.ask(&ask, &mut ()).unwrap();
    let mut turn = Turn::answered(1, "FIRST_CHAIN_SENTINEL", answer.text);
    turn.responses = answer.responses;
    let mut earlier = Vec::new();
    for _ in 0..4 {
        let mut retained = turn.clone();
        retained.prompt = "CHAIN_EVIDENCE".repeat(4000);
        earlier.push(retained);
    }
    let ask = ask
        .earlier(earlier)
        .prompt("NEW_CHAIN_INPUT")
        .capacity(Some(40_000), 1024, 1024);
    assert!(ask.compact(&client).unwrap().is_none());
    assert!(ask.guard_capacity().is_err());
    assert!(client.ask(&ask, &mut ()).is_err());
    assert_eq!(replay.requests().len(), 1);
}

#[test]
fn exposed_cache_reads_and_writes_are_measured_without_logging_response_artifacts() {
    let fixture = include_str!("fixtures/providers/anthropic_stream_cached.sse").replace(
        "\"cache_read_input_tokens\":4",
        "\"cache_read_input_tokens\":4,\"cache_creation_input_tokens\":9",
    );
    let fixture = Box::leak(fixture.into_boxed_str());
    let replay = Replay::new([Canned::stream(fixture)]);
    let answer = client_over(&replay).ask(&anthropic_ask(), &mut ()).unwrap();
    let usage = serde_json::to_value(answer.usage).unwrap();
    assert_eq!(usage["cache_read"], 4);
    assert_eq!(usage["cache_write"], 9);
    assert!(usage["request_ms"].is_u64());
    assert!(usage.get("client_compactions").is_none());
    assert!(usage.get("native_compactions").is_none());
    assert!(!usage.to_string().contains("sk-ant-recorded"));
    assert!(!usage.to_string().contains("Hello"));
}

#[test]
fn unsigned_anthropic_thinking_is_refused_before_accepting_tools() {
    let fixture = include_str!("fixtures/providers/anthropic_thinking_tool_use.sse");
    let unsigned = fixture
        .split("\n\n")
        .filter(|event| !event.contains("signature_delta"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let replay = Replay::new([Canned::stream(Box::leak(unsigned.into_boxed_str()))]);
    let result = client_over(&replay).ask(&anthropic_ask(), &mut Transcript::default());
    assert!(
        result.is_err(),
        "unsigned thinking must not authorize tools"
    );
}

#[test]
fn failed_tool_outcomes_are_explicit_on_chat_and_responses() {
    use sindri_core::turn::{Acted, Call, Exit};
    for route in [Route::Chat, Route::Responses] {
        let replay = Replay::new([Canned::stream(if route == Route::Chat {
            CHAT
        } else {
            OPENAI_RESPONSES
        })]);
        let mut turn = Turn::answered(1, "A", "operation started");
        turn.calls.push(Call {
            id: "call_failed".into(),
            name: "bash".into(),
            arguments: r#"{"command":"exit 1"}"#.into(),
        });
        turn.results.push(Acted {
            original_text: None,
            text: "plausible success prefix".into(),
            bytes: 0,
            elapsed: std::time::Duration::ZERO,
            exit: Exit::Code(1),
        });
        client_over(&replay)
            .ask(
                &Ask::new(Wire::Openai, "gpt-5")
                    .key("test-key")
                    .route(route)
                    .earlier([turn])
                    .prompt("B"),
                &mut (),
            )
            .unwrap();
        assert!(
            replay.requests()[0].body.contains("exit 1"),
            "the outcome must survive the serializer"
        );
        assert!(replay.requests()[0].body.contains("Tool outcome: failed"));
    }
}

#[test]
fn context_resolution_is_scoped_and_unknown_never_enables_replay() {
    use sindri_core::provider::{ContextEvidence, Support};
    for wire in [Wire::Openai, Wire::Copilot, Wire::Anthropic] {
        for route in [Route::Chat, Route::Responses] {
            for verified in [false, true] {
                let ask = Ask::new(wire, "served-model")
                    .base_url("https://example.invalid/v1")
                    .route(route)
                    .continuation(false, None, verified)
                    .native_compaction(false, verified);
                let resolved = ask.context_capabilities();
                assert_eq!(resolved.model, "served-model");
                assert_eq!(resolved.endpoint.wire(), wire);
                assert_eq!(resolved.route, ask.route_of());
                let replay = ask.replay_capabilities();
                assert_eq!(replay.continuation, resolved.continuation.supported());
                assert_eq!(replay.compaction, resolved.native_compaction.supported());
                assert!(!resolved.server_compaction.supported());
                assert!(!resolved.chain_compaction.supported());
                if wire == Wire::Copilot && route == Route::Responses {
                    assert_eq!(resolved.continuation.support, Support::Unknown);
                    assert_eq!(resolved.native_compaction.support, Support::Unknown);
                    assert_eq!(resolved.continuation.evidence, ContextEvidence::None);
                }
                if wire != Wire::Anthropic && route == Route::Chat {
                    assert_eq!(resolved.continuation.support, Support::Unsupported);
                    assert_eq!(resolved.native_compaction.support, Support::Unsupported);
                }
                if wire == Wire::Openai && route == Route::Responses && verified {
                    assert_eq!(
                        resolved.continuation.evidence,
                        ContextEvidence::OperatorAssertion
                    );
                    assert_eq!(
                        resolved.native_compaction.evidence,
                        ContextEvidence::OperatorAssertion
                    );
                }
            }
        }
    }
}

#[test]
fn config_and_ask_resolve_the_same_endpoint_model_assertions() {
    use sindri_core::config::Config;
    let mut config = Config::default();
    assert!(config.context_capabilities().is_none());
    config.provider = Some(Wire::Openai);
    config.model = Some("served-model".into());
    config.base_url = Some("https://example.invalid/v1".into());
    config.route = Some(Route::Responses);
    config.responses_continuation_verified = Some(true);
    config.native_compaction_verified = Some(true);
    let ask = Ask::of(config.endpoint().unwrap(), "served-model")
        .continuation(false, None, true)
        .native_compaction(false, true);
    assert_eq!(
        config.context_capabilities(),
        Some(ask.context_capabilities())
    );
    assert!(
        Ask::new(Wire::Openai, "served-model")
            .route(Route::Responses)
            .replay_capabilities()
            .continuation
    );
}

#[test]
fn invalid_context_features_refuse_before_credentials_or_transport() {
    let replay = Replay::new([]);
    let client = Client::over(replay.clone(), SecretSet::default());
    for (ask, reason) in [
        (
            Ask::new(Wire::Copilot, "served-model")
                .route(Route::Responses)
                .continuation(true, Some(true), true),
            "No endpoint/model evidence",
        ),
        (
            Ask::new(Wire::Openai, "served-model")
                .route(Route::Chat)
                .native_compaction(true, true),
            "Chat has no native compaction contract",
        ),
        (
            Ask::new(Wire::Openai, "served-model")
                .route(Route::Responses)
                .continuation(true, None, false),
            "responses_store=true",
        ),
        (
            Ask::new(Wire::Openai, "served-model")
                .route(Route::Responses)
                .continuation(true, Some(true), true)
                .native_compaction(true, true),
            "cannot prune",
        ),
    ] {
        let error = client.ask(&ask, &mut ()).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
        assert!(ask.compact(&client).is_err());
    }
    assert!(replay.requests().is_empty());
}

#[test]
fn whole_jobs_spend_reserved_headroom_or_refuse_without_truncation() {
    let base = Ask::new(Wire::Anthropic, "claude-sonnet-4-6").prompt("hi");
    let window = (1..20000)
        .find(|window| {
            base.clone()
                .capacity(Some(*window), 32, 4096)
                .guard_capacity()
                .is_ok()
        })
        .unwrap();
    assert!(
        base.clone()
            .capacity(Some(window), 32, 4096)
            .jobs("jobs: 1 running")
            .guard_capacity()
            .is_ok()
    );
    assert!(
        base.capacity(Some(window), 32, 4096)
            .jobs("large whole row ".repeat(8000))
            .guard_capacity()
            .is_err()
    );
}

#[test]
fn combined_escaped_job_injection_never_prevents_admission() {
    use sindri_core::turn::{Acted, Call, Exit, Turn};
    let mut turn = Turn::answered(1, "work", "started");
    for id in 0..8 {
        turn.calls.push(Call::new(id.to_string(), "bash", "{}"));
        turn.results.push(Acted {
            original_text: Some("not finished; log: journal".into()),
            text: format!(
                "not finished; log: journal\noutput preview:\n{}\n\njobs:\n{}",
                "\"\\\n".repeat(256),
                "\"\\\n".repeat(256)
            ),
            bytes: 0,
            elapsed: std::time::Duration::ZERO,
            exit: Exit::Promoted,
        });
    }
    let mut original = turn.clone();
    for result in &mut original.results {
        result.text = result.original_text.take().unwrap();
    }
    let base = Ask::new(Wire::Anthropic, "claude-sonnet-4-6")
        .prompt("hi")
        .turns([original]);
    let window = (1..20000)
        .find(|window| {
            base.clone()
                .capacity(Some(*window), 32, 128)
                .guard_capacity()
                .is_ok()
        })
        .unwrap();
    let injected = Ask::new(Wire::Anthropic, "claude-sonnet-4-6")
        .prompt("hi")
        .turns([turn])
        .capacity(Some(window), 32, 128)
        .jobs("jobs: running");
    assert!(injected.guard_capacity().is_ok());
}

#[test]
fn capacity_counts_tokens_instead_of_serialized_bytes() {
    let ask = anthropic_ask()
        .prompt("ordinary source code and prose ".repeat(4000))
        .capacity(Some(40_000), 4096, 4096);
    assert!(ask.guard_capacity().is_ok());
    assert!(
        ask.capacity(Some(1000), 4096, 4096)
            .guard_capacity()
            .is_err()
    );
}

#[test]
fn encrypted_reasoning_does_not_consume_text_capacity_or_change_replay() {
    let mut seed = 7u64;
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let ciphertext: String = (0..190_000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            alphabet[(seed % 64) as usize] as char
        })
        .collect();
    let fixture = OPENAI_RESPONSES.replace(
        r#""type":"reasoning","summary":["#,
        &format!(r#""type":"reasoning","encrypted_content":"{ciphertext}","summary":["#),
    );
    let replay = Replay::new([
        Canned::stream(Box::leak(fixture.into_boxed_str())),
        Canned::stream(OPENAI_RESPONSES),
    ]);
    let client = client_over(&replay);
    let ask = Ask::new(Wire::Openai, "gpt-5")
        .key("sk-recorded")
        .prompt("Say hi");
    let answer = client.ask(&ask, &mut ()).unwrap();
    let mut turn = Turn::answered(1, "Say hi", answer.text);
    turn.assistant = answer.assistant;
    turn.responses = answer.responses;
    let retained = ask.turns([turn]).capacity(Some(128_000), 4096, 4096);
    assert!(retained.guard_capacity().is_ok());
    assert!(retained.compact(&client).unwrap().is_none());
    client.ask(&retained, &mut ()).unwrap();
    let body: Value = serde_json::from_str(&replay.requests()[1].body).unwrap();
    assert!(
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["encrypted_content"].as_str() == Some(ciphertext.as_str()) })
    );
    let oversized = retained.prompt("ordinary source code and prose ".repeat(30_000));
    let refusal = oversized.guard_capacity().unwrap_err().to_string();
    for detail in [
        "Estimated context:",
        "output headroom: 4096",
        "remaining tool-result headroom: 4096",
        "required:",
        "configured window: 128000",
    ] {
        assert!(refusal.contains(detail), "{refusal}");
    }
}

#[test]
fn fresh_requests_have_a_generation_ceiling_independent_of_admission_reserve() {
    let replay = Replay::new([Canned::stream(ANTHROPIC)]);
    client_over(&replay)
        .ask(
            &anthropic_ask().capacity(Some(128_000), 4096, 4096),
            &mut Transcript::default(),
        )
        .unwrap();
    assert_eq!(sent_body(&replay)["max_tokens"], 32768);
}

#[test]
fn provider_length_stops_preserve_partial_text_and_report_the_normalized_reason() {
    for (wire, model, fixture) in [
        (
            Wire::Anthropic,
            "claude-sonnet-4-6",
            include_str!("fixtures/providers/anthropic_length.sse"),
        ),
        (
            Wire::Copilot,
            "gpt-4o",
            include_str!("fixtures/providers/copilot_chat_length.sse"),
        ),
        (
            Wire::Openai,
            "gpt-5",
            include_str!("fixtures/providers/openai_responses_length.sse"),
        ),
    ] {
        let replay = Replay::new([Canned::stream(fixture)]);
        let answer = client_over(&replay)
            .ask(
                &Ask::new(wire, model).key("recorded").prompt("Hello"),
                &mut Transcript::default(),
            )
            .unwrap();
        assert!(answer.length_limited, "{wire:?}");
        assert!(!answer.text.is_empty(), "{wire:?}");
    }
}

#[test]
fn generation_is_fitted_to_context_and_the_model_is_told_the_effective_ceiling() {
    let replay = Replay::new([Canned::stream(ANTHROPIC)]);
    client_over(&replay)
        .ask(
            &anthropic_ask()
                .preamble("Preserve these original system instructions.")
                .capacity(Some(10_000), 1024, 4096)
                .max_output_tokens(32768),
            &mut Transcript::default(),
        )
        .unwrap();
    let body = sent_body(&replay);
    let ceiling = body["max_tokens"].as_u64().unwrap();
    assert!(
        body.to_string()
            .contains("Preserve these original system instructions.")
    );
    assert!(ceiling > 1024 && ceiling < 5904, "{ceiling}");
    let sent = body.to_string();
    assert!(sent.contains(&format!("Response output ceiling: {ceiling} tokens")));
    assert!(sent.contains("Split large writes into smaller complete chunks"));
}

#[test]
fn fitting_generation_counts_original_system_instructions_and_output_guidance() {
    let ceilings: Vec<_> = [
        "Original system instructions.".to_owned(),
        "Retain this instruction. ".repeat(200),
    ]
    .into_iter()
    .map(|preamble| {
        let replay = Replay::new([Canned::stream(ANTHROPIC)]);
        client_over(&replay)
            .ask(
                &anthropic_ask()
                    .preamble(preamble.clone())
                    .capacity(Some(10_000), 1024, 4096)
                    .max_output_tokens(32768),
                &mut Transcript::default(),
            )
            .unwrap();
        let body = sent_body(&replay);
        let sent = body.to_string();
        assert!(sent.contains(&preamble));
        let ceiling = body["max_tokens"].as_u64().unwrap();
        assert!(sent.contains(&format!("Response output ceiling: {ceiling} tokens")));
        ceiling
    })
    .collect();
    assert!(ceilings[0] > ceilings[1] + 500, "{ceilings:?}");
}
