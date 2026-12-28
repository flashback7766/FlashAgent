# Using the terminal

[FlashAgent](../README.md) · [All guides](README.md)

[Keyboard shortcuts](#keybindings) · [Permissions](#permissions) · [Persistent tasks](#persistent-tasks) · [Themes](#color-themes) · [Updates](#updates-and-privacy)

## Commands and shortcuts

Press **Ctrl+K** to search commands and project skills. Try `mode` to find the permission switch or `F3` to find the model picker. Use the arrows to move, Enter to choose and Esc to return to your draft. In the current source build, exact names rank first and Ctrl+U clears the palette search.

Use `/help` to browse commands without running them. Type `/` in the prompt for completions. Click **[Esc]** in a panel header to do the same thing as pressing Esc. Narrow panels may show **×** to leave room for the title. On a tool card, **×** folds just that step. Esc can interrupt a running turn.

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
| Click | Open or fold the work summary, a thought or a tool call |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> / <kbd>Alt</kbd>+<kbd>O</kbd> | Expand last / all reasoning blocks |
| <kbd>Ctrl</kbd>+<kbd>R</kbd> | Regenerate the last answer · after a failed turn: continue it from where it failed |
| <kbd>Ctrl</kbd>+<kbd>X</kbd> then <kbd>Ctrl</kbd>+<kbd>E</kbd> | Compose the prompt in your external editor, as in bash |
| <kbd>Ctrl</kbd>+<kbd>U</kbd> | Delete back to the start of the prompt line |
| <kbd>→</kbd> | Accept the suggested follow-up prompt |
| <kbd>PgUp</kbd> / <kbd>PgDn</kbd> · <kbd>Shift</kbd>+<kbd>↑</kbd> / <kbd>Shift</kbd>+<kbd>↓</kbd> · mouse wheel | Scroll the conversation; the prompt stays where it is · <kbd>End</kbd> or <kbd>Esc</kbd> returns to the bottom |

Type `/help` for every slash command: `/persistent`, `/goal`, `/mode`, `/model`, `/provider`, `/theme`, `/effort`, `/context`, `/compact`, `/rewind`, `/resume`, `/mcp`, `/skills`, `/tools`, `/rules`, `/safe`, `/sampling`, `/notices`, `/usage`, `/memory`, `/migrate-memory`, `/agents`, `/prompt`, `/tasks`, `/diff`, `/commit`, `/export`, `/update`, `/channel`, `/whatsnew`, `/exit` and more.

## Tools and subagents

Use `/tools` to see which tools are available. Select a row and press Space or Enter to toggle it. The list depends on your settings, the task, available skills and connected MCP servers.

| Tool | What it does |
| --- | --- |
| `read` | Read numbered text, file outlines, images or audio. A single call can read up to 20 text files. |
| `search` | List a folder, find files by glob or search their contents. |
| `edit` | Write a file or replace matching text. Review pending changes in the approval card when your mode requires it. |
| `run_shell` | Run a command in the workspace. Set `background: true` for servers and long builds. |
| `task` | List background commands, read their output or stop them. |
| `web` | [Search the web](providers.md#web-search) or read a page. The search row shows the number of results. Expand it for links and excerpts. |
| `user_interaction` | Ask for input with a choice or free text. |
| `plan` | Create or update a checklist and mark steps as done. |
| `memory` | Read, save or remove information across sessions. |
| `skill` | List installed skills or read a skill by name. |
| `agent` | Start or message a subagent. |

Use **Ctrl+V** to paste a screenshot, or drop an image file on the prompt to attach it.

**Subagents** inherit your permissions. Click a pinned agent or run `/agents` to inspect its live chat, message it, stop it or copy its report. You can also insert a report into the main conversation.

## Permissions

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

## Working through a task

**Interface** — English or Russian, chosen in Settings → General and switched on the spot: the footer, `/help`, the panels, the cards and the notifications follow the choice. The system prompt stays English, and the model answers in the language the user wrote in. The mouse reaches everything worth reaching: the welcome card's buttons, the status row's provider and model names (they open their menus), the plan box in the corner, and every menu's rows.

**Plans** — for a task with several steps the model keeps a live checklist (`plan`: create, change, mark steps done). It shows in a box in the screen's top-right corner, under the welcome card, updating as steps finish; the transcript keeps a one-line summary. A click on the box — or Esc while nothing runs — puts it away until the next update.

**The system prompt comes in three sizes** — compact (~650 tokens: the loop, the tools, how to edit and verify), standard (~2,100) and full (~3,900, the whole method). Auto follows the model: a small local model gets the compact one, a large cloud model the full one. `/prompt compact|standard|full` pins a size, `/prompt auto` follows the model again.

**When a turn fails** — a dropped connection, a rate limit or an overloaded gateway reconnects on its own, and the status line says `reconnecting 1/3` while it waits. When the retries run out, <kbd>Ctrl</kbd>+<kbd>R</kbd> continues the turn from the failure point: the tool calls that already ran are kept, and nothing runs twice. A bad key or a missing model is not retried.

**Following a turn** — While FlashAgent works, each tool gets a row with its action, target and result. Click a row to inspect the output, diff or arguments. Explanations between calls stay readable. Narrow windows give the path and result priority over timing. The test count comes from complete, successful `cargo test` summaries. A command that exits with code 0 on its own contributes no tests.

After a successful answer, click **Worked for…** to review the steps. A thin vertical line groups thoughts, tools and intermediate explanations. It ends above the final answer. If you opened a step while waiting, the list stays open at the end of the turn. Errors, refusals and requests for input remain visible even when the list is closed. If the model only thought before answering, its **Thought** row opens directly. A resumed session shows **Work** without a duration because the session file has no timings. Folding changes only the display and makes no model request.

**Reasoning** — readable thoughts or Responses summaries are folded by default; <kbd>F2</kbd> or <kbd>Ctrl</kbd>+<kbd>O</kbd> opens them, and “click to show all” expands a long preview. Encrypted reasoning replay is opaque state returned to the provider, not text the app can display. Supported Responses reasoning models are asked for a summary even at the provider's default effort. Reasoning token usage alone still does not mean the provider sent a readable summary.

## Persistent tasks

**Persistent tasks** run while FlashAgent stays open. Use `/persistent <task>` once, `/persistent on` or `/persistent off` for subsequent turns, and `/persistent status` to inspect progress. The agent can checkpoint and wait for updates when tools are enabled. You can steer the task or cancel with Esc. The task ends when the agent finishes or reaches its limits, with a maximum window of 24 hours. Persistent keeps your permission mode and does not schedule automatic commits.

On a compatible FlashInference server, `/goal <task>` starts a Persistent task. F4 offers Low, High, XHigh and Max. Max gives the server a task window and lets the model select reasoning depth on each step. The status line shows the selected depth when available. On other providers, `/persistent` runs locally with the provider's own reasoning controls. The client can show **Preparing tool call** as soon as the provider streams a tool signal. Providers that buffer the full call can leave this phase invisible.

**Legacy autonomous mode (`/goal <task>` on confirmed non-FlashInference providers)** — runs the task end to end in Accept All mode with maximum reasoning effort. It has no limits unless you set them in Settings → Goal (steps, time, generated tokens). Dangerous shell commands are refused outright during the run. If the model asks you something and you do not answer within two minutes, it picks the most reasonable option itself and says so in its summary. It keeps a live plan on screen, commits what it changed every ten steps inside a git repository, and ends with a factual report card — steps, generated tokens, elapsed, files created and edited, shell commands that failed, and whether a limit cut the run short — built from what the loop did, not from what the model says it did. Your previous permission mode and effort are restored afterwards, and `/rewind` takes the run's file changes back.

<img src="screenshots/gifs/goal-budget.gif" width="100%" alt="A goal run ending with its report card">

<sub>The card is built from what the loop saw, not from what the model says: here the step limit stopped the run after one edit, so neither <code>NOTES.md</code> nor the <code>cargo check</code> the task asked for appears in it.</sub>

## Sessions, memory and MCP

**MCP** — add servers in `.mcp.json` (project) or `~/.flashagent/mcp.json` (global), browse a small vetted marketplace with `/mcp market`, install with `/mcp add <id>`, test with `/mcp test <name>`. Check the command before allowing a project server to start.

If the command is longer than the screen, use **↑/↓** to scroll one line, **PgUp/PgDn** to move a page, or **Home/End** to jump to either end. The choices stay in view. In normal mode, **1** or **Enter** approves the command and remembers it. **2** allows it once. In safe mode, **1**, **2** and **Enter** all allow a single launch. **3** declines this server. **Esc** skips the remaining servers.

Mark a server or individual tools `read_only` in your own config to skip tool approval. A server's own tool names and `readOnlyHint` cannot bypass the approval card.

```json
{
  "mcpServers": {
    "sqlite": { "command": "uvx", "args": ["mcp-server-sqlite", "--db-path", "data.db"], "read_only_tools": ["read_query", "list_tables"] }
  }
}
```

**Memory & rules** — rule files (`MEMORY.md`, `CLAUDE.md`, `AGENTS.md`, `.cursorrules`, `.agents/rules/*.md` in the project; `~/.flashagent/` globally) are picked up automatically and injected within a token budget (whole files when they fit, outlines when they do not). They are instructions, and they outrank memory. Memory itself is a vault: a `MEMORY.md` index plus one topic file per fact, under `~/.flashagent/projects/<project>/memory/` for the project and `~/.flashagent/memory/` for facts about you. Only the index rides with the prompt, fitted to a budget and read once per session so the provider's prompt cache keeps matching; a fact's body is read through the `memory` tool only when the model needs it. Files are private (0600 in a 0700 directory), written atomically, and never followed through symlinks. `/memory` shows what is remembered and lets you correct or forget a fact; `/migrate-memory` converts an older install's one-file store, with a backup taken first.

**Sessions** — conversations are saved on exit, and a session is named by the model from its opening request. `flashagent --continue` picks up the latest one in the current folder; `flashagent --resume` (or `/resume` inside the app) lists this folder's sessions by name; `flashagent --resume <session_id>` opens one directly. `/compact` summarizes older turns to free context, and it happens automatically near the limit; a conversation too large for one window is compressed in pieces that fit, and the exact archive stays in the session file. One live card shows the summary and elapsed time, then its input/output token counts; the context gauge updates as soon as compaction finishes. `/rewind` takes turns back: files and conversation return to before the turn you pick.

## Color themes

`/theme` opens a searchable picker with live preview. Move with the arrows, page keys or mouse wheel. Press **Enter** or click a theme to save it. Press **Esc** or click **[Esc]** in the header to restore the previous theme. `/theme <name>` switches directly, including while the model is answering. Settings → UI → Color theme opens the same picker and returns to Settings; selecting a theme saves only that choice, not other pending settings.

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

## Updates and privacy

**Updates** — installed in the background: a new release is downloaded, verified against the release checksums and installed on its own, and the status line tells you to restart once it is in. `/update` shows the progress of a download that is already under way, or checks and installs right away when nothing is running; `flashagent --update` does the same from the shell. Background updates can be turned off in Settings; `--channel stable|beta` or `/channel` switches channels.

<img src="screenshots/gifs/update-progress.gif" width="100%" alt="/update checking, downloading and installing an update">

**What leaves your machine**

- Your selected model provider receives the conversation, including tool results.
- Update checks contact GitHub Releases. Turn them off in Settings → Updates → Auto-update.
- With **Web tools** enabled, page requests go to the requested sites. Searches try Firecrawl, Mwmbl and DuckDuckGo in order. Brave goes first if configured. Each successive service receives the query only on failure. See [how to restrict search providers](providers.md#web-search).
- MCP servers you add can make their own network requests.

FlashAgent sends no telemetry.
