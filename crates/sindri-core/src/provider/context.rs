use super::{Endpoint, Route};
use crate::wire::Wire;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextEvidence {
    Protocol,
    OperatorAssertion,
    Implementation,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextFeature {
    pub support: Support,
    pub reason: &'static str,
    pub evidence: ContextEvidence,
}

impl ContextFeature {
    pub fn supported(self) -> bool {
        self.support == Support::Supported
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextCapabilities {
    pub endpoint: Endpoint,
    pub route: Option<Route>,
    pub model: String,
    pub continuation: ContextFeature,
    pub native_compaction: ContextFeature,
    pub server_compaction: ContextFeature,
    pub chain_compaction: ContextFeature,
}

impl Endpoint {
    pub fn context_capabilities(
        &self,
        model: &str,
        continuation_verified: bool,
        compaction_verified: bool,
    ) -> ContextCapabilities {
        use ContextEvidence::{Implementation, None, OperatorAssertion, Protocol};
        use Support::{Supported, Unknown, Unsupported};
        let feature = |support, reason, evidence| ContextFeature {
            support,
            reason,
            evidence,
        };
        let route = self.route_of(model);
        let chat = route == Some(Route::Chat);
        let continuation = if chat || self.wire() == Wire::Anthropic {
            feature(
                Unsupported,
                "Continuation requires the Responses route",
                Protocol,
            )
        } else if self.wire() == Wire::Copilot {
            feature(
                Unknown,
                "No endpoint/model evidence for Copilot Responses continuation",
                None,
            )
        } else if continuation_verified {
            feature(
                Supported,
                "responses_continuation_verified=true is an operator assertion for this endpoint/model, not a probe",
                OperatorAssertion,
            )
        } else if self.base_url().is_none() {
            feature(
                Supported,
                "The default OpenAI Responses endpoint supports stored response continuation",
                Protocol,
            )
        } else {
            feature(
                Unknown,
                "Custom endpoint/model requires responses_continuation_verified=true",
                None,
            )
        };
        let native_compaction = if chat {
            feature(
                Unsupported,
                "Chat has no native compaction contract",
                Protocol,
            )
        } else if self.wire() == Wire::Copilot {
            feature(
                Unknown,
                "No endpoint/model evidence for Copilot Responses compaction",
                None,
            )
        } else if compaction_verified {
            feature(
                Supported,
                "native_compaction_verified=true is an operator assertion for this endpoint/model, not a probe",
                OperatorAssertion,
            )
        } else {
            feature(
                Unknown,
                "Native compaction requires native_compaction_verified=true for this endpoint/model",
                None,
            )
        };
        ContextCapabilities {
            endpoint: self.clone(),
            route,
            model: model.to_owned(),
            continuation,
            native_compaction,
            server_compaction: feature(
                Unsupported,
                "Automatic server compaction is not implemented; native compaction is explicit",
                Implementation,
            ),
            chain_compaction: feature(
                Unsupported,
                "Standalone compaction cannot prune a Responses continuation chain; disable continuation or native compaction",
                Implementation,
            ),
        }
    }
}
