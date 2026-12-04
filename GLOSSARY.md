# Sindri

An AI assistant that is a Unix filter and a terminal UI. `sindri-core` makes every decision and
knows no terminal; the `sindri` **front end** — terminal UI or batch mode — reads keys, draws and
writes.

## The run

- **Launch** — one `sindri` process. It owns the config, boundary, session, record, temp and skills
  for its whole life, across every prompt.
- **Run** — one prompt driven to a **stop**: a loop of turns under the launch's limits (turns, clock,
  output).
- **Turn** — one exchange with the model: the prompt, the answer, the tool calls it asked for and
  what they actually returned. Its reasoning is shown and recorded, never replayed.
- **Shell** — the launch's one persistent Bash environment, shared across sequential calls and
  runs, including conversation reset and compaction. A separate launch has independent state.
- **Shell loss** — the shell can no longer accept commands; its state is unavailable, not silently
  replaced with a fresh environment.
- **Command clock** — wall time spent with foreground or background work active, counted once
  regardless of concurrency. An idle shell alone spends none.
- **Background work** — commands started with native Bash `&`, controlled through that shell.
- **Conversation** — the turns a request replays as context. `/new` resets it, and the loaded-skill
  set with it.
- **Stop** — why a run ended: `final`, `max_turns`, `budget`, `cancelled` or `error`. It carries the
  exit code.
- **Refusal** — the launch never started, so there is a message and an exit code and no stop.
- **Context window** — the tokens a request may fill: 128,000 unless the reader names another. At
  three quarters of it a run **compacts**, asking the model to summarize older exchanges.

## Confinement

- **Boundary** — what a run may touch: writable paths, timeout, command and output budgets, the
  **enforcement**, and the network.
- **Enforcement** — `bubblewrap` or `unsafe`. Unsafe comes only from `--yolo-unsafe`: no config key,
  no environment variable.
- **Network isolation** — commands and everything they start get no network. Off by default, and
  inert where there is no enforcement.

## The wire

- **Wire** — the API family Sindri speaks: `anthropic`, `openai`, `copilot`.
- **Endpoint** — a wire at an address.
- **Route** — `chat` or `responses`; Copilot serves both, but its Responses continuation and
  compaction stay unknown.

## Sessions and skills

- **Session** — a GUID directory under `$XDG_STATE_HOME/sindri/sessions`, holding `session.json`,
  `transcript.jsonl`, `status.json`, and its `tmp` directory.
- **Record** — a launch writing what its run did into that session.
- **Recall** — the reader's own past prompts, across launches, walked with the arrow keys. Not a
  run's history.
- **Skill** — instructions loaded on demand, with a scope: `repo` beats `user` beats `builtin`.
- **Loaded-skill set** — the skills a conversation has activated. A run sees this set as it stood
  when the run started.
- **Preamble** — what every request carries before the conversation: persona, principles, the
  environment, and the workspace's `AGENTS.md`.

## The screen

- **Transcript** — the conversation as rows.
- **Rail** — the column of facts beside the transcript.
- **Composer** — the input area holding the **draft**, which becomes a prompt when sent.
- **Frame** — one painted screen at a given size. Frames are golden-tested against fixtures, one per
  view.
