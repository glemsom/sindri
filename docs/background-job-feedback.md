# Background job feedback

Jobs belong to the launch, not a notification run. Pending completion facts are
included in ordinary model requests and acknowledged only after a successful
model response. Failed responses leave them pending for a later user turn. Cancellation does
not acknowledge facts unless a model response has already succeeded.

`job_completion_wake` accepts `off` (the default), `failures-only`, or `all` in
config TOML. `SINDRI_JOB_COMPLETION_WAKE` overrides the file. `failures-only`
includes signals, nonzero exits, and unknown exits; only exit zero without a
signal is success. The config field registry supports parsing, choices, merging,
and saving this policy. The settings card exposes the same choices.

The TUI coalesces pending endings into one ordinary run under the configured run
limits. It wakes only with an idle, held, compatible launch, no queued prompt or
model-list request, and the composer visible. User input and queued prompts take
precedence. Reconfiguration does not open a launch just to deliver a notification;
shutdown does not schedule one. Batch mode never starts an idle notification run.

The existing job polling cadence is 80 ms, not an immediate completion callback.
Busy turns, settings, and terminal input can defer notification. A completion
racing the final paint remains eligible for the next poll. All pending IDs are
marked wake-attempted together before starting; cancellation or failure does not
cause an endless unsolicited retry. A later new completion can trigger another
coalesced attempt, and a user turn can still receive retained pending facts.

The harness prompt identifies background completion and asks the model to examine
included facts. It establishes no automatic restart policy. Enabling wake permits
unsolicited model usage and ordinary tool use within the launch boundary.

## Request layout and caching

Live elapsed time, output counters, and running previews stay out of automatic
model context. Bounded completion messages include identity, exit/signal and
stdout/stderr tails labeled as untrusted data. Failed/signalled endings take
priority when a batch is full; other endings remain pending. Accepted turns keep
completion facts chronologically, before the response that consumed them.
Client summarization protects those turns rather than silently discarding their
structured evidence; retained evidence can eventually require a new conversation.

The launch preamble stays stable. Completion messages and changing response-output
ceiling guidance appear after conversation history, without splitting tool calls
from results. Anthropic requests enable the dependency's manual prompt-cache
breakpoints. OpenAI requests use an opaque per-Ask affinity key retained by clones;
Copilot does not receive that key. No extended cache retention is requested.
These settings improve cache eligibility, not a guarantee of cache hits or savings.
Native continuation remains separate from provider caching.

Completion acknowledgement and wake-attempt bookkeeping are launch-memory state;
this does not add cross-launch job adoption or restartable delivery. Journals remain
on disk. Supervision watches launch-process death through Linux pidfds, so a job
can outlive its spawning run thread without outliving the launch. Unsupported or
denied pidfd creation refuses command setup rather than weakening cleanup.
