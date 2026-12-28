# Architecture

What exists today. Plans live in [ROADMAP.md](ROADMAP.md).

## Process

One process. `flashagent` (crate `flashagent-tui`) runs the terminal UI, the
agent loop, the tools and the permission layer together. There is no
background service and no IPC.

## Crates

| Crate | What it holds |
|---|---|
| `core` | Agent loop and its events, permission modes and approval gating, subagents, memory (rule files and the fact vault), system prompt in three sizes, config, auto-effort learning, tool-calling check. |
| `llm` | One model client and the protocols it speaks: OpenAI-compatible, Anthropic, Gemini, Ollama. Thinking-preset discovery, text tool-call parsing, JSON repair, token estimates. |
| `tools` | The built-in tools, one per job (files, shell, git, web, memory, subagents, user_interaction), the MCP client and marketplace. |
| `tui` | The terminal UI: chat view, composer, menus, settings, setup wizard, `/goal`, image attachments, what's-new screen. |
| `svc` | The self-updater. |

`core` does not depend on `tools` or `tui`; the loop talks to tools and to
the model through traits (`ToolExec`, `LlmSource`), which is also how the
tests drive it with mocks.

```mermaid
graph TD
    tui["tui — the flashagent binary"] --> core
    tui --> tools
    tui --> llm
    tui --> svc
    tools --> core
    tools --> llm
    svc --> core
    core --> llm
```

## One turn

```mermaid
sequenceDiagram
    actor User
    participant TUI as tui (App)
    participant Turn as core::AgentLoop
    participant Model as llm::Client
    participant Gate as core::PermissionedTools
    participant Tools as tools::BuiltinTools

    User->>TUI: Enter
    TUI->>Turn: spawn the turn (history, budgets, cancel token)
    loop until the model answers without a tool call
        Turn->>Model: stream the history
        Model-->>Turn: text, reasoning, tool calls
        Turn-->>TUI: LoopEvent per delta
        Turn->>Gate: each tool call
        alt the mode allows it
            Gate->>Tools: run
        else it needs a person
            Gate-->>TUI: approval card
            User->>TUI: allow / always / deny
            TUI->>Gate: the answer
            Gate->>Tools: run, or refuse
        end
        Tools-->>Turn: result, fed back to the model
    end
    Turn-->>TUI: Done
    TUI->>TUI: save the session
```

The loop runs on its own task. The UI never waits on it: events arrive
through a channel and are drawn when they come. Enter while a turn runs
sends a steering message down another channel into the same turn.

`run_shell` with `background: true`, or a foreground command the user moves
there with Ctrl+B, becomes a task in `tools::shell::ShellRegistry`, whose
watcher sends one notice when it exits. The app hands the notice to the
model (`core::NoticeInbox` makes sure it arrives once): down the steering
channel into a running turn, or as a follow-up turn when the app is idle
and no approval, question or typed draft is open, and not after the user
stopped a turn with Esc. A task killed on purpose wakes nobody. `/tasks`
lists them; quitting stops them.

## Agent loop

`core::loop_` streams a turn from the model, collects tool calls (native, or
parsed out of text for models that write them inline), runs each call
through the permission layer, feeds results back, and repeats until the
model answers without a call or a budget runs out. Budgets: steps, total
tokens, generated tokens, wall-clock time. Every event (text, reasoning,
tool start and finish, usage) is emitted for the UI.

Every tool call the model makes gets a result, including when the user
cancels, because strict servers reject a history with an unanswered call.

The loop nudges the model on its own at times: to go on with an answer cut
off at the output limit, to answer instead of ending on a scratchpad, or to
make a call it announced and did not make. A nudge goes out with one
request and is not stored, and a continuation is merged into the answer it
continues. A reply that carries signed state (Anthropic's thinking) is the
exception: the signature is bound to the request as sent, so the nudge and
what it answered stay in the history as they were. `core::is_prompt` tells
such messages, like tool pictures and task notices, from what the user
said.

Start-up reads the working folder three times — the project's `.mcp.json`,
its rule files and the outline for the prompt — and each read runs on a
blocking thread behind a two-second clock (the outline walk also stops at a
fixed number of entries per folder). A folder that answers slowly — a dump
with millions of entries was found in the wild — costs its rules and its
outline, not the interface. `FLASHAGENT_TRACE=1` appends every start-up
phase to `~/.flashagent/startup-trace.log`, and a panic inside the
alternate screen restores the terminal before the message prints.

`run_shell` uses `sh` on Unix. On Windows it uses Git Bash when Git for
Windows is installed, since models write Unix commands and cmd.exe runs
none of them; otherwise cmd.exe, and the system prompt names the shell
either way. Output that is not UTF-8 is decoded from the console's OEM code
page, which is what cmd.exe and most Windows tools write to a pipe.

## What the model is given before it answers

The system prompt and the tool schemas are a fixed cost on every step of
every turn, and that cost is flat: 20k at every window (`core::budget`).
The prompt is capped at 10k (the one part that cannot be scaled down
without making the model worse), and the schemas get the rest, split
between the built-in set and what MCP servers add, with a tenth kept spare
because the total is a ceiling. A small window no longer trims the toolset:
what the window buys is room for the conversation.

`BuiltinTools::specs` drops schemas from the optional end until that
allowance is spent. What did not fit is reported rather than left silently
missing, and the tools a task cannot happen without are offered whatever it
costs.

Counting is one function, `flashagent_llm::count_tokens(model, text)`, for
the budget, the context bar, the compaction, the memory block and the status
line. The server's own usage corrects the estimate per model, and the
difference is written to `~/.flashagent/tokens.json` and carried into the
next run. Responses calibration pairs the raw visible output with its count
minus reported reasoning tokens, before the loop strips tool markup or repeated
continuation tails. A reasoning summary is never measured against the hidden
reasoning it describes. Native tool calls, unsupported output and reasoning
without a usable breakdown are not calibration samples. The full reported
completion still counts towards usage and budgets.

The last line of the system prompt carries what the context has used and
what is left, rounded down to a twentieth of the window. It moves in steps
rather than every turn because the provider caches the prefix of a request:
a system message that changed each turn would invalidate the memory block
and the whole conversation behind it. It is written before the warm-up,
which exists to prefill exactly the prefix the first turn will send.

The prompt itself is a method followed by repairs on it (decide what done
means, take the next step, check it, say what happened), and every section
below that is something that was seen to go wrong. A test holds them in that
order and holds a rule to a single place, because a rule stated twice is a
rule to keep in sync. Sections that only apply in one mode are left out
otherwise: the rules for a `/goal` run and the rules for delegating.

The prompt comes in three sizes — compact (about 650 tokens: the loop, the
tools, how to edit and verify), standard (about 2,100) and full (about 3,900,
the whole method). `PromptDetail::auto` follows the model: a small local
window takes the compact one, a large cloud window the full one; `/prompt`
pins a size until `auto` is asked for again. The tier is rebuilt only when
the model, the provider or `/prompt` changes, never per turn, so the
provider's prompt cache keeps matching.

## Permissions

Five modes: Planning (read-only; shell commands on a short list of programs
that only read run, everything else is refused), Manual (ask before anything
that is not a read), Accept Edits (file changes allowed, shell asks), Accept
All, and YOLO — which only exists once Settings → General turns it on:
nothing asks, the dangerous-command blacklist stands down, and files outside
the project and local addresses go through. Safe mode and switched-off tools
still hold over every mode. Shell approvals can be remembered per command
prefix, and a prefix never covers a different subcommand: approving `npm
test` does not approve `npm publish`. A remembered rule is kept in the
config, survives a restart, and `/rules` lists what stands and takes a rule
back. A file outside the project asks in Manual and Accept Edits and is
refused in Planning and during `/goal`; Accept All and YOLO let it through,
since their shell already reaches any file. A short blacklist of dangerous
commands (recursive force deletes, `sudo`, force pushes, hard resets, ...)
still asks in Accept All and is refused outright during `/goal`, where
nobody is there to answer. A declined call is returned to the model as an
error it must not retry. The mode the user is in is saved as the one to
start in next time.

Safe mode is a layer on top of the permission mode, not a fifth mode: reading
and editing inside the project, and nothing else. The shell, the web and the
subagents are off. A project MCP server asks every time and nothing is
remembered while it is on.

## Model backend

`llm::Client` holds what outlives a request (the endpoint, the model, what
the server was found to support and to refuse) and hands each request to
the module for the protocol its endpoint speaks:

| Protocol | Speaks to |
|---|---|
| OpenAI-compatible (`/chat/completions`) | LM Studio, llama.cpp, vLLM, Jan, KoboldCpp, text-generation-webui, LocalAI, OpenAI, OpenRouter, DeepSeek, Mistral, Groq, xAI, Together, Fireworks, Cerebras, any other copy |
| Anthropic (`/v1/messages`) | Anthropic |
| Gemini (`generateContent`) | Google Gemini |
| Ollama (`/api/chat`) | Ollama, which can set the context window there and not on its `/v1` |

The protocol is chosen with the provider, never guessed per request: one
address can speak two (Ollama answers both). An address typed by hand gets
`ApiProtocol::detect`, which recognises only hosts that speak one protocol
and takes anything else as OpenAI-compatible. What a model supports (context
window, tool use, vision, thinking presets) is read from the server; the
thinking profile is re-read when the model changes. A model without tool
support (Ollama's without the `tools` capability, Gemma on the Gemini API),
or one that refuses them, gets its tools described in the system prompt
instead (`llm::text_tools`), its earlier calls and results written back as
Hermes markup, and the loop's text-call parser reads its calls out of the
reply. Gemma also refuses a system instruction; it then opens the first
user message.

**Responses replay.** An exact pre-stream HTTP 400 about another Azure resource
permits one retry with visible reasoning in place of opaque replay items. The
request's endpoint, model, tools, call ids, images, limits and `store: false`
stay unchanged. Accepted streams are never retried. Successful compatibility
learning is merged for the current endpoint/model generation, so a late answer
cannot teach a configuration the user has since switched to. Supported reasoning
models request `summary: auto` even when the effort is left to the provider.

**Providers.** `config.json` keeps a list of providers (`ProviderProfile`
in `core::config`: name, protocol, address, key, model) and the name of the
one in use; `AppConfig::endpoint()` is that one's. The presets
(`BackendPreset`) carry their protocol and the environment variables a key
is looked for in. A provider with no saved key uses the first of those that
is set, then `FLASHAGENT_API_KEY`. A config from before providers
(`backend_url`, `api_key`, `model`) is read as one provider named after its
server's preset; saving writes those three fields too, from a provider the
OpenAI protocol reaches, so an older build still finds a server, but they
are never read back while `providers` exists. `--url` is a provider for the
one run, never saved. An Ollama provider can set the context window it runs
with (`num_ctx`); otherwise FlashAgent picks it once per model and keeps it,
since a change makes Ollama load the model again.

**Sampling.** The presets (Coding, Gemma, ...) are tuned for local models.
Anthropic and Gemini get none of them unless the user set sampling by hand
(Custom): their makers tune their own models, and Gemini 3 loops below
temperature 1.0. `Client::set_user_sampling` applies this to every request.

**Switching.** `/provider`, Settings and the setup wizard change the provider
while the app runs (`provider_switch.rs`): `Client::set_endpoint` drops what
was learned about the old server, discovery asks the new one, and the model
saved for the provider is taken up if the server lists it, else the loaded
or first one. The context window, thinking profile, vision, effort bias,
model list, system prompt and welcome card follow the model, and the new
server's prompt cache is warmed. The history is protocol-neutral, so the
conversation carries on. A switch is refused while a turn runs. The
endpoint changes on the UI thread, so quick switches reach the client in
order. The client counts endpoint changes: a look at a server reads the
count before it asks, and its answer is dropped if the count moved, so a
look at the old server that ends after the switch changes nothing.

A local server reuses the part of a request it has already read, so each
request keeps its opening fixed: system prompt, voice example, history, and
only then anything temporary. The first message would still start cold, so
`warm.rs` sends that opening ahead, with a one-token answer, while the user
types: at start, after `--resume`, after a change of model, provider or
voice. It is skipped when a turn has just read the same prefix from the
same server, and for a hosted API, which bills it and reads a prompt in a
second anyway: only Ollama, a server that runs local models, or one at a
local address is warmed.

## Memory

- Rule files: `MEMORY.md`, `CLAUDE.md`, `AGENTS.md` and `.agents/rules/` in
  the project, and `~/.flashagent/` globally, injected into the prompt. They
  are instructions, and they outrank memory.
- Remembered facts are a vault: `~/.flashagent/projects/<project-slug>/memory/`
  for the project, `~/.flashagent/memory/` for facts about the user. Each fact
  is one topic file with frontmatter (name, description, kind, date); the
  `MEMORY.md` index links them, and only the index rides in the prompt —
  fitted to a token budget, read once per session, so the provider's prompt
  cache keeps matching. A body is read through the `memory` tool when the
  model needs it. Files are private (0600 in a 0700 directory), written
  atomically, and never followed through symlinks. Writes are refused during
  `/goal`.
- The previous store (facts inside `MEMORY.md` behind generated markers) is
  still readable: `/migrate-memory` lists what it holds, backs it up, and
  imports it fact by fact; `/memory` browses both stores and names the old
  one until it is migrated.

## Terminal UI

The app runs on the alternate screen. `render.rs` builds each frame as the
rows that should be on it: the end of the transcript, then the "tail" (the
turn in progress, the composer and the footer). `screen::Screen` compares
them with the rows already on the terminal and writes only those that
changed, each over the old one by absolute position. Nothing is cleared
first, so a terminal that shows a frame half-written shows old rows beside
new ones, never a blank screen. On Windows the frame goes to the console in
one `WriteConsoleW` call, since the standard library splits console output
into pieces of about 2 KB and the console draws between them. The setup
wizard, the release notes and the trust question draw through the same
`Screen`.

```mermaid
graph LR
    E[LoopEvent] --> C[ChatView lines]
    C -->|render_split| S[settled rows, shared]
    C -->|render_split| L[live rows]
    S --> V[viewport: last screenful]
    L --> T[tail: live + composer + footer] --> V
    V --> D[Screen: changed rows only] --> R[theme recolour] --> O[terminal]
```

- `ChatView::render_split` keeps the settled rows in a cache shared through
  an `Arc`. A frame reads again only from the turn the settled boundary
  falls in, and a new question no longer throws the cache away: its cost
  barely grows with the length of the session (see
  [docs/numbers.md](docs/numbers.md)).
- [`work.rs`](crates/tui/src/work.rs) groups completed steps by turn. The
  application calls `begin_work` and `finish_work` at run boundaries. A
  section stores indices into the original transcript. It never rewrites
  messages, tool output or provider input. The final answer and any
  refusals or errors stay visible when a section is closed. Restoring a
  session rebuilds the sections without starting a clock.
- `Click::Work` toggles a section. Each visible step still owns its own
  controls. A change in the latest turn preserves the earlier rendered
  rows and their click targets. Resizing or changing the language rebuilds
  the cache.
- A compaction card stays in the live tail with a spinner and elapsed time
  until its summary lands. Successful compaction retires the old server prompt
  count immediately; the gauge counts the rewritten history, not the archived
  transcript. A failed or empty summary leaves the history and count intact.
- Every row is measured in display cells and clipped or wrapped to the
  width. A row wider than the terminal would wrap and push every row under
  it down. The bottom row stays one column short, because a character in
  the last cell makes some consoles scroll the screen.
- The conversation scrolls; the composer and the footer under it do not.
  Scrolled back, the view stays on the same lines while new ones arrive.
- `ChatView::render_split` also records which conversation line each row
  came from, so a click on a thought or a tool call opens or folds that one
  (`ChatLine::is_expanded` overrides F2 for it).
- The mouse works the whole frame: every list scrolls with the wheel, each
  overlay offers a clickable `[Esc]` shortcut, the permission-mode label, the context gauge,
  the status row's provider and model names and the plan box are buttons, a
  drag selects transcript text and copies it when the button comes up, and
  the reading screens (`/usage`, `/memory`, `/agents`) answer clicks on
  their rows and hint words the way their keys do. Shift belongs to the
  terminal, so text selection stays available.
- The model's plan draws in a box at the screen's top-right corner, under
  the welcome card, while the transcript keeps a one-line summary. The box
  wraps long steps, stands down when every step is done, and any press on
  it sends it away until the next `plan` call.
- Nothing moves the layout while it animates: the welcome card holds its
  full height while it draws itself in, and the tip line keeps the same
  number of rows for every tip at a given width.
- Every symbol the UI draws is in both Consolas and Cascadia Mono: a Windows
  console outside Windows Terminal falls back to no other font and shows a
  missing one as a box. `crates/tui/tests/glyphs.rs` checks the source.
- Shortcuts are read by the key, not the letter: with a Russian layout
  Ctrl+D arrives as Ctrl+в and is turned back into Ctrl+D. A character the
  layout lacks (`{` on a Russian one) comes from the console as an Alt code,
  a key release with no press before it, and is taken as typed.
- Themes are applied to the finished frame by rewriting its 24-bit colour
  sequences, so the drawing code has one palette. Configured `theme_palettes`
  inherit a built-in base and override named colour roles matched to that
  palette's anchors and nearby shades. `Screen` compares the resolved base and
  colours, so switching two palettes with the same base repaints settled rows.
  `/theme` previews without changing config; Enter saves, Esc and the close
  button restore the previous selection.
- Motion (Settings → Animations) goes through `anim::enabled()`. Off, only
  the spinner moves.
- The composer is `composer::Composer`: text and a cursor that steps over
  grapheme clusters. It folds its text into rows for the box, and the box
  grows up to a third of the screen, then scrolls around the cursor.
- The interface text goes through `i18n::tr`, with an English key and a
  Russian entry in one table; the system prompt is not translated. A new
  screen cannot ship in one language: `untranslated.rs` walks the UI sources
  and fails on a phrase that reaches the screen without an entry or a written
  reason.

## Sessions

A conversation is saved after each turn and on exit, to
`~/.flashagent/sessions/<id>.json`.

- The id is `session_<unix seconds>_<process id>`. Two instances running at
  once never share a process id, so they never share a session file.
- A save writes a temporary file beside the target, syncs it, and renames it
  over the target. A crash leaves the old session or the new one, never half.
- A failed save is shown on screen and retried after the next turn. On
  exit there is no next turn, so the conversation goes to the temporary
  folder instead, and the message says where.
- A `--resume` whose file cannot be read starts a new session under a new
  id. The damaged file is left as it is.

## Storage

Plain files under `~/.flashagent/`: `config.json` (settings and the saved
providers, keys included), `sessions/*.json`,
`snapshots/<session>/` (file copies for `/rewind`), `prompt_history.jsonl`
(what was sent, for ↑ and Ctrl+F; kept only while sessions are saved),
`projects/<project-slug>/memory/` and `memory/` (the fact vaults, project
and global), `memory-backup/` (what `/migrate-memory` saved before it
moved anything), `usage.json` (lifetime token and cost totals),
`rules/`, `skills/`, `mcp.json`, `effort.json`,
`image-costs.json`, `prefill_cache.json`, `tokens.json` (how far the local
tokenizer is from each model). A project can add its own `.mcp.json`,
`.agents/rules/` and `.agents/skills/`.

## Updates

GitHub Releases, `beta` and `stable` channels. Version formats (`b287`,
`v1.0.0+b290`), how they compare, and how to release are in
[VERSIONING.md](VERSIONING.md). The updater downloads the
release asset, checks it against `SHA256SUMS`, and replaces the binary; the
new version runs on the next start.

## Tests

- Unit tests next to the code.
- Loop tests against a mock model.
- Render tests that assert no row overflows the terminal width.
- `crates/tools/tests/every_tool.rs` calls every built-in tool for real in a
  temporary project.
- `crates/tui/tests/scenarios.rs` runs the real binary in a pseudo-terminal
  (`portable-pty` + `vt100`) against a scripted model server, types into
  it, and reads the screen.

CI runs `cargo test --workspace` and `cargo clippy --all-targets
-D warnings` on Linux and Windows, checks that the workspace builds
on Rust 1.88, and the same run gates every release. The tests that need the internet run nightly
(`.github/workflows/web-tools.yml`).
