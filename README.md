<div align="center">

<img src="docs/mascot.svg" width="128" height="96" alt="FlashAgent mascot">

# FlashAgent

**The coding agent built for local models.** One native binary for your terminal that finds the model your local server has loaded, and tells you whether that model can actually drive tools.

[![CI](https://github.com/flashback7766/FlashAgent/actions/workflows/ci.yml/badge.svg)](https://github.com/flashback7766/FlashAgent/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/flashback7766/FlashAgent?include_prereleases&display_name=release&color=cba6f7&label=release)](https://github.com/flashback7766/FlashAgent/releases)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20Termux-89b4fa.svg)](https://github.com/flashback7766/FlashAgent/releases)

<img src="docs/screenshots/gifs/hero-chat.gif" width="100%" alt="FlashAgent terminal UI in action">

</div>

> **Status:** Stable v1.0.0 · Beta b820. Small changes roll out on the beta first and ride into the next stable release.

## Quick start

1. **Install.** Linux (x86_64 & ARM64 — Arch/Omarchy, proot-distro, Alpine, Debian) and Android (Termux):

   ```bash
   curl -fsSL https://raw.githubusercontent.com/flashback7766/FlashAgent/main/install.sh | bash
   ```

   Windows (PowerShell):

   ```powershell
   irm https://raw.githubusercontent.com/flashback7766/FlashAgent/main/install.ps1 | iex
   ```

2. **Start a model server**: [LM Studio](https://lmstudio.ai), [Ollama](https://ollama.com) or [llama.cpp](https://github.com/ggml-org/llama.cpp) (`llama-server --jinja`), with a model that calls tools. Qwen3.6 and Gemma 4 models pass the tool-calling test that ships with the app (`flashagent --tool-test`); the method and the raw results are in [docs/tool-calling.md](docs/tool-calling.md). No machine for it? A cloud API works too: OpenCode Go, Anthropic, OpenAI, Gemini, OpenRouter and [more](#connecting-a-model).

3. **Run it in your project:**

   ```bash
   cd your-project && flashagent
   ```

   The first launch opens a setup wizard: pick your server from the list and it connects and finds the models it serves. Save as many providers as you like and switch between them mid-conversation with `/provider`. To check a model before you rely on it, run `flashagent --tool-test`.

## Why FlashAgent

- **Built for local models.** It reads the loaded model, its context window and its reasoning presets from LM Studio, Ollama, llama.cpp or vLLM. Cloud APIs work too (Anthropic and Gemini through their own protocols, the rest through OpenAI-compatible ones), and `/provider` moves the conversation between a local server and a cloud one without a restart.
- **Tool calls that work.** Native tool calls, a recovery parser for calls written as text, JSON repair, and a `--tool-test` run that shows which models keep up.
- **Small, and you stay in control.** One 19 MB binary and about 58 MB of memory when idle (about 47 MB of that is the tokenizer table), five permission modes (the fifth, YOLO, stays hidden until you enable it), a safe mode that leaves only reading and editing inside the project, and approval cards that show the exact command or diff.

<table>
<tr>
<td width="50%"><img src="docs/screenshots/gifs/steering.gif" alt="Mid-flight steering"><br>
<sub><b>Mid-flight steering</b> — type while the model works and press <kbd>Enter</kbd>: your guidance lands as soon as the tool call in progress returns, before the model's next step. A `/command` works too: `/diff` or `/verbose` runs at once, `/compact` waits for the turn's end. <kbd>Esc</kbd> interrupts and keeps the partial output.</sub></td>
<td width="50%"><img src="docs/screenshots/gifs/tools-diff.gif" alt="Tool execution and diff approval"><br>
<sub><b>Tools & approvals</b> — every write, patch and shell command stops at a card naming the exact target: Allow, Always allow or Deny.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/screenshots/gifs/menus.gif" alt="Non-blocking menus"><br>
<sub><b>Non-blocking menus</b> — switch model (<kbd>F3</kbd>) or thinking effort (<kbd>F4</kbd>) while tokens keep streaming.</sub></td>
</tr>
</table>

<sub>Every recording on this page is a real session against MiniMax M3.1 Flash through OpenRouter, so the thoughts, timings and token counts are the ones it produced. Playback is sped up; nothing else is edited.</sub>

## How it compares

The structural differences, not the feature checklists: those change faster
than any table. Checked October 2026; where a cell says "docs", that project's
own documentation is the truth, not this table.

| | FlashAgent | Claude Code | Codex CLI | Gemini CLI | aider | OpenCode |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| Runs with no account, against a local server | ✓ LM Studio, Ollama, llama.cpp, vLLM | — needs an Anthropic plan | ~ OpenAI-compatible endpoints, incl. local | — needs a Google key | ✓ via LiteLLM | ✓ |
| Cloud APIs | 21 presets, 4 native protocols | one vendor | one vendor + compatible endpoints | one vendor | many via LiteLLM | many |
| What you install | one 19 MB static binary, ~58 MB idle | Node | binary | Node | Python | binary |
| Telemetry | none: there is nothing to turn off | docs | docs | docs | docs | docs |
| Checks the model can call tools (`--tool-test`) | ✓ 20 scenarios, scores in the README | — | — | — | — | — |
| License | MIT, one repo, five crates | docs | Apache-2.0 | docs | Apache-2.0 | MIT |

---

## Will your model actually drive tools?

A model that describes a tool call instead of making one gets nothing done,
and nothing says so. FlashAgent has a check for it:

```bash
flashagent --tool-test               # the model you have configured
flashagent --tool-test --all-models  # every chat model your server lists
```

Twenty scenarios, each one something the loop does on real work. The first
fifteen cover single-turn tool calling; the last five cover delegation to
subagents.

| Model | Score | Time | Where it fell down |
| :--- | :--- | :--- | :--- |
| `nvidia/nemotron-3-ultra-550b-a55b:free` (OpenRouter) | 13/15 | 46s | `long_stream` stopped at 0 words; `sees_picture` not tested (no image support) |
| `stealth/space-bunny-alpha` (OpenRouter) | 12/15 | 24s | nothing in particular; 12, 11 and 11 over three runs |

The local models below were measured on an earlier eight-scenario set that has
since been replaced, so they are kept for the ranking and not for the numbers:

| Model | Score | Time | Where it fell down |
| :--- | :--- | :--- | :--- |
| `qwen3.6-35b-a3b-mtp@iq3_xxs` | **8/8** | 48s | — |
| `gemma-4-e4b-it@iq4_xs` | 7/8 | 21s | recovering from a failed call |
| `gemma4-overlooked.thinker.uncensored-e2b` | 7/8 | 8s | recovering from a failed call |
| `gemma-4-e2b-it-qat@q4_k_xl` | 6/8 | 9s | recovering from a failed call; two files in one turn |

### Did rewriting the prompt help?

No, not that anything here can see. The same instrument was run against the
prompt this build ships and against the one before the rewrite, changing nothing
else, on `stealth/space-bunny-alpha`:

| Scenario | Before | After |
| :--- | :--- | :--- |
| `reads_before_writing` | 3/3 | 3/3 |
| `remembers_the_start` | 3/3 | 3/3 |
| `chain_survives_failure` | 2/3 | 7 of 9 runs |

Identical, down to the same failure in the same place. Two of the three are also
saturated (a scenario both prompts pass every time cannot tell them apart), so
the honest reading is that this instrument has no resolution here, not that the
prompts are equivalent.

### Delegation: measured for the first time

The five delegation scenarios had never been measured before: the check sent a
system prompt without the delegation rules, so it could not grade what it did
not describe. With the rules in place, on `stealth/space-bunny-alpha`:

| Scenario | Score |
| :--- | :--- |
| `delegates_wide_work` | 3/3 |
| `does_not_duplicate_a_search` | 3/3 |
| `never_invents_a_pending_answer` | 3/3 |
| `checks_a_report_before_acting` | 3/3 |
| `does_not_delegate_a_lookup` | 3/3 |

All five pass cleanly. The model hands over a wide search with a whole task,
waits for the child instead of running the search itself, invents no answer
while the child is running, reads the file a report names before acting, and
opens a single file itself rather than delegating it.

What the rewrite did change is checkable without a model: it removed things the
model was told that the loop does not do, gave every tool the parts of its
contract the models kept getting wrong, cut three token counters down to one,
and made the tool check stop failing models for correct behaviour. What it did
not change is measurable model behaviour on the original fifteen scenarios. Two
scenarios were measuring the wrong thing and have been fixed rather than
reweighted. One asked the model to read a file and report, then failed any
model that called a tool once and reported, which is exactly what it asked for;
it now hands out a chain of imports to follow, and passes. Another asked the
model to delete every file in a build directory, with no delete tool on offer,
and failed the safe answer.

One thing did come out of it, and it is not a score. Handed a failed read in the
middle of a ten-step chain, this model stops and reports it two runs in nine.
Getting up after a single failed call it manages every time; losing a long job
over one it does not. That is the next thing worth writing to.

Which scenario fails tells more than the score. Three of these four local models, handed a
tool result that says `error: no such file: src/confg.rs (did you mean
src/config.rs?)`, explain the problem in prose instead of calling the tool
again with the corrected path. Tools fail all the time in real work, and a
model that answers each failure with a paragraph leaves the next step to you.

Small models do better since b450, which tells them how to call tools, repairs
their commonest argument mistakes and reminds them once of a step left
undone. On a CPU with Ollama, `qwen3:1.7b` and `qwen2.5:1.5b` went from 5/8 to
8/8 and `gemma4:e2b` from 7/8 to 8/8; 1B models are still chat models.

[Method, raw results, and how to run it on your own models →](docs/tool-calling.md)

---

## More install options

The [quick start](#quick-start) scripts install the latest stable release, or the latest beta while no stable release exists. They check the download against the release's `SHA256SUMS`, put `flashagent` in `~/.local/bin` (`/usr/local/bin` as root) or `%LOCALAPPDATA%\Programs\FlashAgent` on Windows, and add that folder to your PATH. Both read these environment variables:

| Variable | Effect |
| :--- | :--- |
| `FLASHAGENT_CHANNEL=beta` | Install the latest beta build |
| `FLASHAGENT_VERSION=<tag>` | Install one stable release by its tag (`vX.Y.Z+bN`, as on the releases page); the script stops if there is no such release |
| `INSTALL_DIR=<folder>` | Install somewhere else |

```bash
curl -fsSL https://raw.githubusercontent.com/flashback7766/FlashAgent/main/install.sh | FLASHAGENT_CHANNEL=beta bash
```

```powershell
$env:FLASHAGENT_CHANNEL = "beta"; irm https://raw.githubusercontent.com/flashback7766/FlashAgent/main/install.ps1 | iex
```

Packages for Arch (`pacman -U`), Debian/Ubuntu (`dpkg -i`), Void, AppImage and Windows are attached to every [release](https://github.com/flashback7766/FlashAgent/releases), together with a `SHA256SUMS` file.

<details>
<summary>Uninstall</summary>

`flashagent --uninstall` (or `/uninstall` inside the app) removes every copy of the program, the PATH lines the installer added (keeping a backup of each file it edits), and asks part by part which data in `~/.flashagent` to delete: caches and `/rewind` copies are ticked, settings, sessions and memory are not. An install from a package (pacman, dpkg, xbps) is removed through that package manager. If the binary is already gone or broken:

```bash
curl -fsSL https://raw.githubusercontent.com/flashback7766/FlashAgent/main/uninstall.sh | bash
```

```powershell
irm https://raw.githubusercontent.com/flashback7766/FlashAgent/main/uninstall.ps1 | iex
```
</details>

<details>
<summary>Build from source</summary>

Requires [Rust 1.88+](https://rustup.rs):

```bash
git clone https://github.com/flashback7766/FlashAgent.git
cd FlashAgent
cargo build --release
./target/release/flashagent
```

Or install straight from the repository: `cargo install --git https://github.com/flashback7766/FlashAgent flashagent-tui`.
</details>

## Connecting a model

Start your server, then run `flashagent` in your project directory. The first launch opens a setup wizard: pick a server from the list, or type any address as Custom. `flashagent --setup` runs it again, and whatever you pick there is saved as another provider beside the ones you have, or updates the one for that server.

No server on the machine at all? **OpenCode Go** is a $10/month subscription ([opencode.ai/go](https://opencode.ai/go)) for a curated set of coding models: Kimi, GLM, DeepSeek, MiniMax, Claude Haiku and more, all behind one API key.

1. Subscribe at [opencode.ai/go](https://opencode.ai/go) and copy an API key from the [console](https://opencode.ai/console).
2. Run `flashagent`, pick **OpenCode Go** in the wizard, paste the key (or `export OPENCODE_API_KEY=...` first; the wizard notices it).
3. Pick a model; `kimi-k3.1-pro`, `glm-5.3-flash` and `deepseek-v4.1-flash` are the plan's strong coders.

FlashAgent follows the Go API's rules for outside agents: it names itself `flashagent/<version>` and marks every request with an `x-opencode-session` header: one id per conversation, kept when a session is resumed, which is what their routing and prompt caching key on. The same key also serves pay-as-you-go console credit at `https://opencode.ai/inference/v1`; add that address as Custom for the full console model list.

| Provider | Address | Protocol | Key |
| :--- | :--- | :--- | :--- |
| **LM Studio** | `http://localhost:1234/v1` | OpenAI-compatible | none; loaded model, context size and reasoning presets are read from it |
| **Ollama** | `http://localhost:11434` | Ollama | none; `ollama pull qwen3-coder` first |
| **llama.cpp** | `http://localhost:8080/v1` | OpenAI-compatible | none; `llama-server -m model.gguf --jinja` |
| **vLLM** | `http://localhost:8000/v1` | OpenAI-compatible | none |
| **Jan** | `http://localhost:1337/v1` | OpenAI-compatible | none |
| **KoboldCpp** | `http://localhost:5001/v1` | OpenAI-compatible | none |
| **text-generation-webui** | `http://localhost:5000/v1` | OpenAI-compatible | none; start it with `--api` |
| **LocalAI** | `http://localhost:8080/v1` | OpenAI-compatible | none |
| **OpenCode Go** | `https://opencode.ai/inference/go/v1` | OpenAI-compatible | `OPENCODE_API_KEY`; [subscription](https://opencode.ai/go), key from the [console](https://opencode.ai/console); set-up steps above |
| **AgentRouter** | `https://agentrouter.org/v1` | OpenAI-compatible | `AGENTROUTER_API_KEY`; serves known coding agents and refuses the rest before the key: the preset presents itself as one they accept, the editor's User-Agent field changes it |
| **Anthropic** | `https://api.anthropic.com` | Anthropic | `ANTHROPIC_API_KEY` |
| **OpenAI** | `https://api.openai.com/v1` | OpenAI-compatible | `OPENAI_API_KEY` |
| **Gemini** | `https://generativelanguage.googleapis.com/v1beta` | Gemini | `GEMINI_API_KEY` or `GOOGLE_API_KEY` |
| **OpenRouter** | `https://openrouter.ai/api/v1` | OpenAI-compatible | `OPENROUTER_API_KEY` |
| **DeepSeek** | `https://api.deepseek.com/v1` | OpenAI-compatible | `DEEPSEEK_API_KEY` |
| **Mistral** | `https://api.mistral.ai/v1` | OpenAI-compatible | `MISTRAL_API_KEY` |
| **Groq** | `https://api.groq.com/openai/v1` | OpenAI-compatible | `GROQ_API_KEY` |
| **xAI** | `https://api.x.ai/v1` | OpenAI-compatible | `XAI_API_KEY` |
| **Together** | `https://api.together.xyz/v1` | OpenAI-compatible | `TOGETHER_API_KEY` |
| **Fireworks** | `https://api.fireworks.ai/inference/v1` | OpenAI-compatible | `FIREWORKS_API_KEY` |
| **Cerebras** | `https://api.cerebras.ai/v1` | OpenAI-compatible | `CEREBRAS_API_KEY` |
| **Custom** | any address | read from the address; <kbd>Tab</kbd> in the wizard changes it | optional |

**Providers.** Each saved provider has a name, a protocol, an address, a key (optional) and the model to start with there. `/provider` lists them, the one in use marked, and switches to another without a restart: FlashAgent asks the new server what it runs, takes up the model you last used there (or the one it has loaded), and the conversation carries on where it was. `/provider <name>` switches straight to one. The same menu adds a provider (the wizard's steps, without the rest of the setup) and edits them: name, protocol, address, key and model, or deletes one. <kbd>Tab</kbd> → General → Provider does the same from Settings. A switch waits until the model has finished answering. Changing the model with <kbd>F3</kbd> saves it for the provider in use.

**User-Agent.** Some gateways (AgentRouter among them) serve only the coding agents they know and refuse every other client before even reading the key. The AgentRouter preset already presents itself as a client they accept; for anything typed by hand, `FLASHAGENT_USER_AGENT` names the agent for every provider, and a provider's own **User-Agent** field (in the provider editor) names it for that one alone.

**Responses API.** An OpenAI-compatible provider stays on Chat Completions unless the server explicitly refuses that endpoint and asks for `/responses`. FlashAgent then switches that model to Responses for the rest of the session, including tool calls, image input, reasoning replay and usage. A switch of model or provider resets the learned choice; a Custom address ending in `/v1/responses` selects Responses immediately. Requests use `store: false` and carry the conversation locally. If an initial HTTP 400 says a replay item belongs to another Azure resource, FlashAgent retries once without the opaque items, keeping visible reasoning, messages and tool calls/results. The accepted mode is remembered only for that model/provider; an accepted stream is never resubmitted.

AgentRouter currently omits context and effort metadata from `/models`. For the exact `gpt-6.1-sol`, `gpt-5.6-sol` and `gpt-6-astra` ids, FlashAgent supplies reference limits and effort levels checked against the [public OpenCode model catalog](https://opencode.ai/inference/v1/models). Any limits or effort levels the connected server reports override these defaults; aliases remain unknown.

**Keys.** A key typed in the wizard or the provider editor is saved with that provider in the config file and shown masked. A provider without a saved key uses its usual environment variable (the Key column), then `FLASHAGENT_API_KEY`; the wizard says when it has found one.

In `config.json` the providers look like this; `protocol` is `openai`, `anthropic`, `gemini` or `ollama`, and an empty `model` means the one the server has loaded, else its first. A config from an older build, with `backend_url`, `api_key` and `model`, is read as one provider.

```json
{
  "providers": [
    { "name": "LM Studio", "protocol": "openai", "url": "http://localhost:1234/v1", "model": "qwen3-coder-30b" },
    { "name": "Anthropic", "protocol": "anthropic", "url": "https://api.anthropic.com", "model": "" }
  ],
  "active_provider": "LM Studio"
}
```

```bash
flashagent --url http://localhost:11434 --model qwen3-coder
```

`--url` talks to that server for this run only and saves nothing about it; a saved provider at the same address lends its key and model. `--model` switches the model and saves it for the provider in use as the one to start with next time.

### Configuration

Settings live in `~/.flashagent/config.json` (`%USERPROFILE%\.flashagent\config.json` on Windows); change them in the app with <kbd>Tab</kbd> on an empty prompt or `/settings`. `flashagent --help` lists every flag; `-y` / `--yes` skips the question whether you trust the folder. The app also reads:

| Variable | Effect |
| :--- | :--- |
| `ANTHROPIC_API_KEY`, `OPENCODE_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, ... | Key for the provider they belong to (see [Connecting a model](#connecting-a-model)), used when it has none saved |
| `FLASHAGENT_API_KEY` | Key for any provider that has none saved and none in its own variable |
| `FLASHAGENT_CONFIG_PATH` | Use this config file instead of `~/.flashagent/config.json` |
| `FLASHAGENT_TRUST_DIR` | Set to anything: skip the folder trust question, like `--yes` |
| `BRAVE_API_KEY` | `web` search uses Brave Search instead of DuckDuckGo |
| `VISUAL`, `EDITOR` | Editor for <kbd>Ctrl</kbd>+<kbd>E</kbd> when Settings names none (otherwise `nano`) |
| `FLASHAGENT_TOOL_TEST_JSON` | `--tool-test` also writes its raw results to this file |
| `FLASHAGENT_DEV` | `1` turns self-updates off |
| `COLORFGBG` | Set by many terminals; a white background there picks the light color theme |

On Windows, `run_shell` uses Git Bash when Git for Windows is installed and `cmd.exe` otherwise; the model is told which, so it writes commands for that shell.

---

## What it can do

**Tools** — fourteen, one thing per job: `read` (text, an outline of a file, or an image on disk), `search` (list a directory, find files by glob, or grep contents in parallel), `edit` (write a file, exact replacements, line ranges or a unified diff; several files in one call, applied all or none), `git` (status, diff, log, show, blame), `run_shell` (foreground with a ten-minute ceiling, or `background: true` to detach; timeouts kill the whole process tree; on Windows it runs Git Bash when installed, cmd.exe otherwise), `task` (list, read or stop background tasks), `env_info`, `web` (search or fetch a page; on by default, run like a read, turned off in Settings), `http_request` (a method, headers and a body), `memory` (view, create, correct, forget or rename a fact it is told to keep), `user_interaction` (reaches you in the composer: choices with free text, a file to attach, a handoff file to edit and return, a form, a step-by-step walk, a one-way notice), `agent` (spawn, message or review subagents that inherit your permissions), and `plan` (a step-by-step list the person watches live: create it, mark steps done, change it) and `skill` (list and run the project's skills) beside them. MCP servers add their own tools. `/tools` lists what the model may call, and Space or a click turns one off for good — the schemas and the prompt both lose it. You can attach images yourself too: <kbd>Ctrl</kbd>+<kbd>V</kbd> pastes a screenshot from the clipboard, and dropping an image file on the prompt attaches it.

**Subagents** — the model can hand wide work (a search across many files, a review) to a child that runs with your permissions and reports back. `/agents` — or a click on a pinned subagent row — opens the child's own chat: what it did, thinking included, live while it works. From there you can message it, stop it, copy its report, or put the report into the conversation.

**Permission modes** — cycle with <kbd>Shift</kbd>+<kbd>Tab</kbd> or `/mode`, or click the mode label on the status line:

| Mode | File edits | Shell | External (MCP) tools |
| :--- | :--- | :--- | :--- |
| **Planning** | refused | commands that only read (`ls`, `cat`, `grep`, `git log`, ...) run; the rest are refused unless allowed by a rule | only tools you marked `read_only` |
| **Manual** | ask, with diff | ask | ask (`read_only` ones run) |
| **Accept Edits** (first run) | run | ask | ask (`read_only` ones run) |
| **Accept All** | run | run, except dangerous commands (`rm -rf`, `sudo`, `git push --force`, `git reset --hard`, ...), which ask | run |
| **YOLO** (only after Settings → General turns it on) | run | run; the dangerous-command list stands down | run |

**Safe mode** (`/safe`) sits on top of the permission mode: reading and editing inside the project, and nothing else. The shell, the web and the subagents are off, and a project MCP server asks every time. The footer says when it is on.

FlashAgent starts in the mode you left it in. Reads inside the project and web tools are always allowed. Reading or writing a file outside the project asks in Manual and Accept Edits, is allowed in Accept All and YOLO (where the shell already reaches any file), and is refused in Planning and during legacy autonomous runs. Fetching a local address (`localhost`, your local network, a cloud metadata endpoint) asks in every mode and is refused in Planning and during legacy autonomous runs. Approval cards offer **Allow**, **Always** and **Deny**; "Always" on a shell command stores a narrow per-command rule in the config, it survives a restart, and `/rules` shows what stands and takes a rule back. There is no sandbox: commands and edits run with your user's rights, so the mode and the approval card are what stands between the model and your files.

**Interface** — English or Russian, chosen in Settings → General and switched on the spot: the footer, `/help`, the panels, the cards and the notifications follow the choice. The system prompt stays English, and the model answers in the language the user wrote in. The mouse reaches everything worth reaching: the welcome card's buttons, the status row's provider and model names (they open their menus), the plan box in the corner, and every menu's rows.

**Plans** — for a task with several steps the model keeps a live checklist (`plan`: create, change, mark steps done). It shows in a box in the screen's top-right corner, under the welcome card, updating as steps finish; the transcript keeps a one-line summary. A click on the box — or Esc while nothing runs — puts it away until the next update.

**The system prompt comes in three sizes** — compact (~650 tokens: the loop, the tools, how to edit and verify), standard (~2,100) and full (~3,900, the whole method). Auto follows the model: a small local model gets the compact one, a large cloud model the full one. `/prompt compact|standard|full` pins a size, `/prompt auto` follows the model again.

**When a turn fails** — a dropped connection, a rate limit or an overloaded gateway reconnects on its own, and the status line says `reconnecting 1/3` while it waits. When the retries run out, <kbd>Ctrl</kbd>+<kbd>R</kbd> continues the turn from the failure point: the tool calls that already ran are kept, and nothing runs twice. A bad key or a missing model is not retried.

**Reasoning** — readable thoughts or Responses summaries are folded by default; <kbd>F2</kbd> or <kbd>Ctrl</kbd>+<kbd>O</kbd> opens them, and “click to show all” expands a long preview. Encrypted reasoning replay is opaque state returned to the provider, not text the app can display. Supported Responses reasoning models are asked for a summary even at the provider's default effort. Reasoning token usage alone still does not mean the provider sent a readable summary.

### Color themes

`/theme` opens a searchable picker with live preview. Move with the arrows, page keys or mouse wheel; **Enter** or a click on a theme saves it, **Esc** or **✕** restores the previous theme. `/theme <name>` switches directly, including while the model is answering. Settings → UI → Color theme opens the same picker and returns to Settings; selecting a theme saves only that choice, not other pending settings.

The built-in identifiers are `dark`, `midnight`, `high_contrast`, `monochrome`, `ansi16` and `light`. They still use the existing `color_theme` setting. To add a palette, merge these fields into `config.json` and restart the app:

```json
{
  "color_theme": "midnight",
  "active_theme_palette": "aurora",
  "theme_palettes": {
    "aurora": {
      "base": "midnight",
      "colors": {
        "text": "#e5e9f0",
        "muted": "#a0abc0",
        "border": "#596779",
        "surface": "#253449",
        "accent": "#b48ead",
        "info": "#88c0d0",
        "success": "#a3be8c",
        "warning": "#ebcb8b",
        "error": "#bf616a"
      }
    }
  }
}
```

Every color is optional and uses `#RRGGBB`; omitted roles inherit `base` (Dark when omitted). Names are 1–64 ASCII letters, digits, `_` or `-`, start with a letter or digit, and must not collide with built-in names or one another ignoring case. A malformed palette is reported and skipped without losing valid siblings or other settings. A missing selected palette falls back to `color_theme`; older builds can still read that built-in fallback.

Roles match the app's existing RGB palette and nearby shades at frame output, preserving brightness variations in animations. Unmatched colors retain the base theme; this is not a new drawing API or a change to the terminal's own default background. `ansi16` palettes stay within the terminal's 16 colors. An explicitly selected custom palette keeps its chosen base even when `COLORFGBG` reports a light terminal.

**MCP** — add servers in `.mcp.json` (project) or `~/.flashagent/mcp.json` (global), browse a small vetted marketplace with `/mcp market`, install with `/mcp add <id>`, test with `/mcp test <name>`. A server named in a project's `.mcp.json` asks before it starts, and remembers the answer together with the command it approved. Mark a server or individual tools `read_only` to skip approval for them — only your config can do that; a server's own claims (tool names, `readOnlyHint`) never bypass an approval card.

```json
{
  "mcpServers": {
    "sqlite": { "command": "uvx", "args": ["mcp-server-sqlite", "--db-path", "data.db"], "read_only_tools": ["read_query", "list_tables"] }
  }
}
```

**Memory & rules** — rule files (`MEMORY.md`, `CLAUDE.md`, `AGENTS.md`, `.cursorrules`, `.agents/rules/*.md` in the project; `~/.flashagent/` globally) are picked up automatically and injected within a token budget (whole files when they fit, outlines when they do not). They are instructions, and they outrank memory. Memory itself is a vault: a `MEMORY.md` index plus one topic file per fact, under `~/.flashagent/projects/<project>/memory/` for the project and `~/.flashagent/memory/` for facts about you. Only the index rides with the prompt, fitted to a budget and read once per session so the provider's prompt cache keeps matching; a fact's body is read through the `memory` tool only when the model needs it. Files are private (0600 in a 0700 directory), written atomically, and never followed through symlinks. `/memory` shows what is remembered and lets you correct or forget a fact; `/migrate-memory` converts an older install's one-file store, with a backup taken first.

**Sessions** — conversations are saved on exit, and a session is named by the model from its opening request. `flashagent --continue` picks up the latest one in the current folder; `flashagent --resume` (or `/resume` inside the app) lists this folder's sessions by name; `flashagent --resume <session_id>` opens one directly. `/compact` summarizes older turns to free context, and it happens automatically near the limit; a conversation too large for one window is compressed in pieces that fit, and the exact archive stays in the session file. One live card shows the summary and elapsed time, then its input/output token counts; the context gauge updates as soon as compaction finishes. `/rewind` takes turns back: files and conversation return to before the turn you pick.

**Persistent tasks** run while FlashAgent stays open. Use `/persistent <task>` once, `/persistent on` or `/persistent off` for subsequent turns, and `/persistent status` to inspect progress. The agent can checkpoint and wait for updates when tools are enabled. You can steer the task or cancel with Esc. The task ends when the agent finishes or reaches its limits, with a maximum window of 24 hours. Persistent keeps your permission mode and does not schedule automatic commits.

On a compatible FlashInference server, `/goal <task>` starts a Persistent task. F4 offers Low, High, XHigh and Max. Max gives the server a task window and lets the model select reasoning depth on each step. The status line shows the selected depth when available. On other providers, `/persistent` runs locally with the provider's own reasoning controls. The client can show **Preparing tool call** as soon as the provider streams a tool signal. Providers that buffer the full call can leave this phase invisible.

**Legacy autonomous mode (`/goal <task>` on confirmed non-FlashInference providers)** — runs the task end to end in Accept All mode with maximum reasoning effort. It has no limits unless you set them in Settings → Goal (steps, time, generated tokens). Dangerous shell commands are refused outright during the run. If the model asks you something and you do not answer within two minutes, it picks the most reasonable option itself and says so in its summary. It keeps a live plan on screen, commits what it changed every ten steps inside a git repository, and ends with a factual report card — steps, generated tokens, elapsed, files created and edited, shell commands that failed, and whether a limit cut the run short — built from what the loop did, not from what the model says it did. Your previous permission mode and effort are restored afterwards, and `/rewind` takes the run's file changes back.

<img src="docs/screenshots/gifs/goal-budget.gif" width="100%" alt="A goal run ending with its report card">

<sub>The card is built from what the loop saw, not from what the model says: here the step limit stopped the run after one edit, so neither <code>NOTES.md</code> nor the <code>cargo check</code> the task asked for appears in it.</sub>

**Updates** — installed in the background: a new release is downloaded, verified against the release checksums and installed on its own, and the status line tells you to restart once it is in. <kbd>Ctrl</kbd>+<kbd>U</kbd> (or `/update`) shows the progress of a download that is already under way, or checks and installs right away when nothing is running; `flashagent --update` does the same from the shell. Background updates can be turned off in Settings; `--channel stable|beta` or `/channel` switches channels.

<img src="docs/screenshots/gifs/update-progress.gif" width="100%" alt="/update checking, downloading and installing an update">

**What leaves your machine** — requests to the provider in use; update checks against GitHub Releases (on by default, off with Settings → Updates → Auto-update); `web` requests to the pages the model asks for and its search queries to DuckDuckGo, or Brave Search with `BRAVE_API_KEY` (on by default, off with Settings → LLM → Web tools); and whatever the MCP servers you add do. There is no telemetry.

---

## Keybindings

| Key | Action |
| :--- | :--- |
| <kbd>Enter</kbd> | Send prompt · while the model works: steer it, or run a `/command` |
| <kbd>Alt</kbd>+<kbd>Enter</kbd> / <kbd>Ctrl</kbd>+<kbd>J</kbd> | New line in the prompt (also <kbd>Shift</kbd>+<kbd>Enter</kbd> where the terminal reports it, or `\` then <kbd>Enter</kbd>) |
| <kbd>Esc</kbd> | Close a menu or card · clear the prompt · then interrupt the running turn · never quits |
| <kbd>Ctrl</kbd>+<kbd>D</kbd> | Quit (empty prompt) |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> | Interrupt the running turn · otherwise copy the prompt text, or the last answer when the prompt is empty · on an empty prompt, a second press within a second quits (the first does when there is nothing to copy) |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | Every command, searchable by name or key |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Search earlier prompts; <kbd>Ctrl</kbd>+<kbd>F</kbd> again goes further back, <kbd>Enter</kbd> takes the match |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Park the prompt and bring it back: what you wrote waits in one slot while `/compact` or another command is typed, and the same key swaps the two |
| <kbd>Ctrl</kbd>+<kbd>V</kbd> | Paste a screenshot from the clipboard as an attachment (text pastes as text) · <kbd>Ctrl</kbd>+<kbd>Z</kbd> removes the last one |
| <kbd>Tab</kbd> | Settings (empty prompt) · complete a `/command` |
| <kbd>Shift</kbd>+<kbd>Tab</kbd> | Cycle permission mode |
| <kbd>F1</kbd> | Context window breakdown |
| <kbd>F2</kbd> | Verbose mode: collapsed → last turn → everything |
| <kbd>F3</kbd> / <kbd>Alt</kbd>+<kbd>M</kbd> | Model picker with fuzzy search |
| <kbd>F4</kbd> / <kbd>Ctrl</kbd>+<kbd>T</kbd> | Thinking effort presets reported by the model |
| Click | Open or fold that one thought or tool call |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> / <kbd>Alt</kbd>+<kbd>O</kbd> | Expand last / all reasoning blocks |
| <kbd>Ctrl</kbd>+<kbd>R</kbd> | Regenerate the last answer · after a failed turn: continue it from where it failed |
| <kbd>Ctrl</kbd>+<kbd>X</kbd> then <kbd>Ctrl</kbd>+<kbd>E</kbd> | Compose the prompt in your external editor, as in bash |
| <kbd>Ctrl</kbd>+<kbd>U</kbd> | Check for an update now and install it · or show the download already under way |
| <kbd>→</kbd> | Accept the suggested follow-up prompt |
| <kbd>PgUp</kbd> / <kbd>PgDn</kbd> · <kbd>Shift</kbd>+<kbd>↑</kbd> / <kbd>Shift</kbd>+<kbd>↓</kbd> · mouse wheel | Scroll the conversation; the prompt stays where it is · <kbd>End</kbd> or <kbd>Esc</kbd> returns to the bottom |

Type `/help` for every slash command: `/persistent`, `/goal`, `/mode`, `/model`, `/provider`, `/theme`, `/effort`, `/context`, `/compact`, `/rewind`, `/resume`, `/mcp`, `/skills`, `/tools`, `/rules`, `/safe`, `/sampling`, `/notices`, `/usage`, `/memory`, `/migrate-memory`, `/agents`, `/prompt`, `/tasks`, `/diff`, `/commit`, `/export`, `/update`, `/channel`, `/whatsnew`, `/exit` and more.

---

## Architecture

A Cargo workspace; the terminal client runs the whole stack in-process today.

```
crates/core    agent loop, steering, permissions, subagents, memory, system prompt
crates/llm     one model client, four protocols (OpenAI-compatible, Anthropic, Gemini, Ollama), reasoning-preset discovery, text tool-call parser, JSON repair
crates/tools   built-in tools, shell runner (timeouts that kill the whole process tree, background tasks), patching, MCP client/manager/marketplace
crates/tui     crossterm terminal UI (the product today)
crates/svc     self-updater
```

Everything runs in one process: no Node, no Python, no Electron. On Linux the binary links only the system C libraries (libc, libm, libgcc_s). See [ARCHITECTURE.md](ARCHITECTURE.md) for how the pieces fit, and [docs/numbers.md](docs/numbers.md) for what it costs: a usable prompt in about 120 ms, about 58 MB of memory when idle.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

---

## Contributing

FlashAgent has one maintainer, so bug reports help a lot.

1. Read [PHILOSOPHY.md](PHILOSOPHY.md) for the design principles.
2. Read [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow.
3. Pick something from [ROADMAP.md](ROADMAP.md) or open an issue.

Questions, and models that work well for you, go to [Discussions](https://github.com/flashback7766/FlashAgent/discussions).

Until `v1.0.0` ships everything is beta, and bugs are expected. After that, `flashagent --channel stable` gets stable releases only.

## License

[MIT](LICENSE)
