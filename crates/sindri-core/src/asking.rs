use std::sync::{Arc, Mutex};

use crate::provider::{Answer, Ask, Client, Deltas, Failure};
use crate::run::{Reply, Request, Responder};
use crate::tools::ToolSet;
use crate::turn::Usage;

type Compacted = Option<(Vec<crate::turn::Turn>, Vec<crate::turn::Turn>)>;

#[derive(Clone, Debug)]
pub struct Asking {
    client: Client,
    ask: Ask,
    tools: ToolSet,
    spent: Arc<Mutex<Usage>>,
    compacted: Arc<Mutex<Compacted>>,
    event: Arc<Mutex<bool>>,
}

impl Asking {
    pub fn new(client: Client, ask: Ask, tools: ToolSet) -> Asking {
        Asking {
            client,
            ask,
            tools,
            spent: Arc::new(Mutex::new(Usage::default())),
            compacted: Arc::new(Mutex::new(None)),
            event: Arc::new(Mutex::new(false)),
        }
    }

    pub fn spent(&self) -> Usage {
        *self
            .spent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn redacted_turn(&self, mut turn: crate::turn::Turn) -> crate::turn::Turn {
        for completion in &mut turn.completions {
            completion.text = self.client.secrets().redact(&completion.text).to_string();
        }
        turn
    }

    fn ask(&self, request: &Request) -> Ask {
        self.ask
            .clone()
            .completions(
                request
                    .completions()
                    .iter()
                    .cloned()
                    .map(|mut completion| {
                        completion.text = self.client.secrets().redact(completion.text).to_string();
                        completion
                    })
                    .collect(),
            )
            .earlier(
                request
                    .earlier()
                    .iter()
                    .map(|turn| self.redacted_turn(replay(turn))),
            )
            .turns(request.history().iter().enumerate().map(|(index, turn)| {
                self.redacted_turn(if index + 1 == request.history().len() {
                    turn.clone()
                } else {
                    replay(turn)
                })
            }))
            .tools(self.tools.tools())
            .prompt(request.prompt())
            .recovery(request.continuation())
    }
}

impl Responder for Asking {
    fn compacted(&self) -> bool {
        std::mem::take(
            &mut *self
                .event
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
    fn observed_usage(&self) -> Usage {
        self.spent()
    }
    fn replay_loss(&self, earlier: &[crate::turn::Turn]) -> bool {
        self.ask.transition(earlier).1
    }
    fn respond(&self, request: &Request, deltas: &mut dyn Deltas) -> Result<Reply, Failure> {
        let mut earlier: Vec<_> = request
            .earlier()
            .iter()
            .map(|turn| self.redacted_turn(replay(turn)))
            .collect();
        let mut cache = self
            .compacted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((original, replacement)) = cache.as_ref() {
            if earlier.starts_with(original) {
                earlier = replacement
                    .iter()
                    .cloned()
                    .chain(earlier[original.len()..].iter().cloned())
                    .collect();
            } else {
                *cache = None;
            }
        }
        let asked = self.ask(request).earlier(earlier);
        let compacted = asked.compact(&self.client)?;
        if let Some(compacted) = &compacted {
            self.spent
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .charge(&compacted.compaction_usage());
            *self
                .event
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        }
        let mut answer = self
            .client
            .ask(compacted.as_ref().unwrap_or(&asked), deltas)?;
        self.spent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .charge(&answer.usage);
        if let Some(compacted) = compacted {
            answer.usage.charge(&compacted.compaction_usage());
            *cache = Some((request.earlier().to_vec(), compacted.retained().to_vec()));
        }
        Ok(Reply::from(answer))
    }
}

impl From<Answer> for Reply {
    fn from(answer: Answer) -> Reply {
        Reply {
            assistant: answer.assistant,
            text: answer.text,
            reasoning: answer.reasoning,
            responses: answer.responses,
            calls: answer.calls,
            length_limited: answer.length_limited,
            usage: answer.usage,
        }
    }
}

pub(crate) fn replay(turn: &crate::turn::Turn) -> crate::turn::Turn {
    let mut turn = turn.clone();
    for result in &mut turn.results {
        if let Some(original) = result.original_text.take() {
            result.text = original;
        }
    }
    turn
}
