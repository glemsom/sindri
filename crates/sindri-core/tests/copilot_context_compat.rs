use serde_json::Value;
use sindri_core::provider::transport::{Canned, Replay};
use sindri_core::provider::{Ask, Client, Route};
use sindri_core::redact::SecretSet;
use sindri_core::wire::Wire;

#[test]
fn copilot_responses_parses_tool_calls_and_sends_explicit_stateless_storage() {
    let replay = Replay::new([Canned::stream(include_str!(
        "fixtures/providers/openai_responses_tool_use.sse"
    ))]);
    let client = Client::over(replay.clone(), SecretSet::default());
    let ask = Ask::new(Wire::Copilot, "served-model")
        .key("synthetic-compat-key")
        .route(Route::Responses)
        .continuation(false, Some(false), false)
        .prompt("Return a tool call");
    let answer = client.ask(&ask, &mut ()).expect("synthetic tool reply");
    assert_eq!(answer.calls.len(), 1);
    assert_eq!(answer.calls[0].id, "call_01");
    assert_eq!(answer.calls[0].name, "bash");
    assert_eq!(answer.calls[0].arguments, r#"{"command":"ls"}"#);
    let requests = replay.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].url.ends_with("/responses"));
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["store"], false);
    assert!(body.get("previous_response_id").is_none());
    assert!(body.get("context_management").is_none());
}
