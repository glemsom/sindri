use serde_json::Value;
use sindri_core::provider::replay::{Canned, Replay};
use sindri_core::provider::{Ask, Client, Route};
use sindri_core::redact::SecretSet;
use sindri_core::wire::Wire;

const CHAT: &str = include_str!("fixtures/providers/copilot_chat_stream.sse");

const OPENAI: &str = include_str!("fixtures/providers/openai_responses_stream.sse");

#[test]
fn openai_affinity_is_opaque_per_ask_and_not_sent_to_copilot() {
    let ask = Ask::new(Wire::Openai, "gpt-5")
        .key("secret-credential")
        .prompt("secret prompt");
    let a = body(&ask, OPENAI);
    let b = body(&ask.clone().prompt("next prompt"), OPENAI);
    let c = body(
        &Ask::new(Wire::Openai, "gpt-5").key("other").prompt("hi"),
        OPENAI,
    );
    assert_eq!(a["prompt_cache_key"], b["prompt_cache_key"]);
    assert_ne!(a["prompt_cache_key"], c["prompt_cache_key"]);
    let key = a["prompt_cache_key"].as_str().unwrap();
    assert_eq!(key.len(), 32);
    assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(a.get("prompt_cache_retention").is_none());
    let copilot = body(
        &Ask::new(Wire::Copilot, "gpt-4o")
            .route(Route::Chat)
            .key("other")
            .prompt("hi"),
        CHAT,
    );
    assert!(copilot.get("prompt_cache_key").is_none());
}

fn body(ask: &Ask, stream: &'static str) -> Value {
    let replay = Replay::new([Canned::stream(stream)]);
    Client::over(replay.clone(), SecretSet::default())
        .ask(ask, &mut ())
        .unwrap();
    serde_json::from_str(&replay.requests()[0].body).unwrap()
}
