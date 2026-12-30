# Changelog

## b838 — Optional periodic progress recaps in Style & Personality

- **Progress recaps.** Turn on **Progress recaps** in **Settings -> Style**
  (and on Android) to let models write a concise 2-4 sentence mini-summary of
  the last ~10 tool steps between calls during long tasks. Off by default;
  default prompt behavior is unchanged.
- **Deep-context & compaction safety.** When enabled, the system prompt drops
  conflicting silence rules and the agent loop adds a transient reminder after
  10 consecutive silent tool steps, including right after mid-turn compaction,
  without polluting saved session history or breaking prompt-cache prefixes.
- **Windows terminals.** Catalog window estimates now use the ASCII tilde (`~`)
  for clean rendering across Windows console fonts.

## b835 — Model discovery for Bansos and compatible gateways

- **Bansos.** Use Custom with `https://bansos.gratis/v1`. When the gateway
  lists only IDs, F3 and F4 show context, tools, vision and reasoning levels
  from the live OpenRouter catalog. Estimated windows start with `~`.
- **Privacy.** FlashAgent fetches the full public list without your API key,
  model names or conversation. Matching happens locally. No test generations
  run during discovery. Set `FLASHAGENT_CATALOG_HOSTS=` to turn it off.
- **Compatibility.** Exact IDs and unambiguous short names keep the gateway's
  original model ID. A configured context window overrides the estimate.
  The gateway list stays available if the public catalog is unreachable.

## b830 — A clearer work log, more reliable search and Qwen4 token counts

- **Chat.** Follow live steps under one guide. When the turn finishes,
  **Work** folds the steps and interim notes together. The answer, errors and
  approval requests stay visible. A step you opened stays open.
- **Web search.** Without a key, FlashAgent tries Firecrawl, Mwmbl and
  DuckDuckGo in that order. With a Brave key it tries Brave first. Blocked
  services get a cooldown. A valid empty result stops the search. Open a
  search once to see links and excerpts. Set `FLASHAGENT_SEARCH_PROVIDERS`
  to limit which services receive queries.
- **Swift.** In interactive chat, Swift-Qwen4 and Qwen4 Thinking Adapted FFI
  now get guidance to check assumptions, verify fixes and explain important
  findings between calls. An update can travel with the next tool call.
  Turning off the plan tool also removes its instructions.
- **Token counts.** Qwen4 models use a bundled byte-pair vocabulary for
  context and streaming estimates. Counts can adjust as text arrives.
  Completed requests use server usage when available.
- **Terminal.** Search commands from the palette, review long MCP commands
  with arrow and page keys, and see clearer errors in English and Russian.
  Closing the terminal no longer leaves the input loop spinning.
- **Android.** The app shows its installed build throughout setup, settings
  and diagnostics. Manual update checks compare APK versions on the selected
  channel and ignore Termux packages.

## b820 — Persistent tasks, live tool previews and a refreshed terminal

- **Persistent tasks.** Run `/persistent <task>` once or use `/persistent on`,
  `off` and `status`. Tasks run while the client stays open, for up to 24 hours.
  Send a clarification to resume a waiting task or press Esc to stop it.
  Persistent keeps your permission mode and leaves commits to you.
- **FlashInference.** On compatible servers, `/goal` now starts a Persistent
  task. F4 offers Low, High, XHigh and Max. Max lets the model choose a
  reasoning level on each step. Check the status line for its current choice.
  Other providers can use client-side Persistent with their own reasoning
  settings. Their legacy autonomous `/goal` mode still uses Accept All.
- **Live tool previews.** See “Preparing tool call” as providers stream tool
  arguments or early progress signals. Cancel a pending call before it runs.
  Providers that buffer calls may skip the preview.
- **Terminal refresh.** Updated the welcome screen, composer, settings,
  approval cards and navigation in English and Russian. Narrow terminals
  keep key actions visible, and approval diffs can be scrolled.
- **Shell feedback.** Color codes no longer crowd out command output.
  FlashAgent flags incomplete fish loops and unmatched wildcards even
  when a later command exits successfully.

## b810 — Compact prompts & tool schemas, security & web hardening, streaming/retry fixes, and TUI polish

- **Compaction & KV-cache preservation (includes b801).** Preserved the prompt
  prefix cache during compaction, raised compaction timeouts, reported real
  failure reasons, and replayed full `reasoning_content` history on
  OpenAI-compatible requests so KV cache stays warm across turns.
- **Compact system prompt & streamlined tool schemas (−29% tool tokens).**
  Made `REASONING` local-only, renamed `PROJECT PLAN` to `WORKSPACE MAP` with
  entry-point ranking and noise-file filtering, dropped debug tail lines
  (`Model:` / `Thinking Mode:`), injected a 1-line list of available skills
  (hiding `skill` when empty), and trimmed bloated/duplicate parameters across
  `edit` (dropped `patch`, `files[].edits`, and line-range conflicts),
  `user_interaction` (dropped `steps`, top-level duplicates, and model-supplied
  `timeout_secs`), `memory` (`view` / `write` upsert / `delete`), `web`
  (dropped raw HTTP `request`), and `agent` (dropped redundant `role`). Removed
  obsolete `git`, `env_info`, and `review_agent` tools and default multi-role
  subagent profiles (single `general` profile).
- **Unified 1-based indexing & `plan` statuses.** Aligned `read.offset` and
  `plan` step indices to 1-based numbering matching printed line numbers, and
  unified `plan.items[].status` on `pending` / `in_progress` / `done`
  (`completed` accepted as an alias).
- **Streaming, repair & loop resilience.** Reworked SSE/tag stream parsing and
  RFC 8259 control-character escaping in tool JSON repair (no more silent
  renaming of unknown keys into missing required keys), collapsed repeated
  connection-error stubs on retry/resume, improved repetition detection for
  tables and bullets, and simplified tokenizer estimation.
- **Filesystem, web & shell improvements.** Added `.gitignore` filtering,
  cleaner glob matching, and ambiguity diagnostics for loose `replace` matches
  in `fs_tools`; added DNS-pinning SSRF protection (`GuardedResolver`), capped
  response reading, and structure-preserving HTML-to-text conversion in `web`;
  switched `shell` to async process-tree teardown and fixed silent `exit 1`
  error reporting.
- **Permissions, atomic writes & updater hardening.** Added permission checks
  for piped download-to-interpreter commands, command substitution, and
  out-of-project path arguments; unified atomic file writes with mode
  preservation; hardened self-update with staged atomic replacement, SHA-256
  verification, a 1-hour background check interval (was 4 min), and safer
  Windows asset selection.
- **TUI & codebase cleanup.** Fixed mascot contrast (eyes, mouth, crown) across
  all color themes, added a `/context` modal and arguments for `/rules` and
  `/tools`, improved terminal resize handling, and removed dead code
  (`tips.rs`, `stages.rs`, −1,017 net lines) while keeping Russian `i18n` and
  Telegram bot integration intact.

## b800 — Airy animated TUI start screen, decisive Orchestrator, model pickers, and Android APK

- **Refreshed TUI start screen & richer animations.** Replaced the heavy rigid
  two-column startup box with an OpenCode-inspired airy centered hero while
  keeping FlashAgent's warm dark palette, pixel mascot, and rounded composer:
  radial pixel-dissolve mascot assembly on startup, breathing crown highlight,
  twinkling flanking sparkles, golden shimmer wordmark, 1-line clickable status
  strip (including active `Planner → Executor` orchestrator presets), and a
  minimal quick-action row.
- **Orchestrator & subagent upgrades.** Added `←/→` model cycling and a
  searchable, scrollable model picker in both `/orchestrator` and `/subagents`
  (with background provider discovery and expanded `minimal`/`xhigh`/`max`
  effort options). Enabled decisive step-1 delegation (`planner_delegate_only`)
  so Planner hands all hands-on workspace, shell, git, and Android work
  straight to Executor, plus `[P]`/`[E]` role badges in the status bar and
  calm prettified role handoff dividers in the transcript.
- **New TUI commands.** Added `/find <query>` to search messages and tool
  outputs in the current chat, and `/continue` to resume cleanly from where a
  stopped or failed turn left off without repeating completed tool calls.
- **FlashAgent Mobile APK (standalone Android app).** Added the native Jetpack
  Compose + Rust (`libflashagent_mobile.so`) Android app featuring the live
  status-aware docked mascot in the context ring and active work blocks,
  multi-distro `proot` Linux sandbox (Alpine, Debian, Ubuntu, Arch, Kali,
  Fedora), full-screen Termux PTY terminal, Wireless ADB `android_sh` bridge,
  complete RU/EN localization, per-block `Worked for` timing, virtual path
  mapping (`/workspace`, `/sdcard`, `~`, sandbox rootfs), and calm non-red
  tool error badges. Added the `build-android-apk` job to the release workflow.

## b780 — Dual-model orchestrator, parallel tools, plan tool fixes, and Omarchy/ARM64 packaging

- **Virtual dual-model orchestrator.** Configure presets pairing a stronger
  Planner model with a faster Executor model (`isolated` or `inline` context
  modes with 75% window guards, automatic escalation on errors/refusals/vision
  turns/mid-turn steering, per-role compaction, `/goal` handoff caps, and
  honest outage handling). Manage presets in Settings, switch via
  `/orchestrator`, `/provider`, `/model`, or CLI (`--orchestrator`,
  `--model orchestrator:<name>`, `-p`), inspect both context windows in
  `/context`, and track costs by role and model in `/usage`. Sessions persist
  orchestrator state, with full Russian localization.
- **Custom subagent profiles.** Customize built-in subagents or create new ones
  with per-profile model routing (inherit, planner, executor, or a specific
  provider/model) in Settings and at runtime.
- **Parallel tool execution.** Read-only calls and disjoint write operations now
  run concurrently in bounded waves (up to 8 in flight) with out-of-order
  completion tracking while preserving approval and Safe Mode boundaries.
- **`plan` tool fixes.** Fixed schema and argument parsing, added
  case-insensitive, `#N`, and unambiguous substring step matching, and tightened
  stateful step validation.
- **Omarchy / Arch & ARM64 AppImage.** Fixed `.pkg.tar.zst` archives with
  normalized permissions, `root:root` ownership via `bsdtar`, `.MTREE`
  metadata, `conflicts = flashagent`, and `aarch64` in `PKGBUILD`. `install.sh`
  now writes `PATH` to `~/.config/uwsm/env` for Omarchy/Hyprland graphical
  sessions and warns if another `flashagent` binary shadows the installed one.
  CI now builds `FlashAgent-<ver>-aarch64.AppImage` alongside `x86_64`.

## b771 — Fix Windows and macOS Clippy checks for the ARM64 beta release

- **Cross-platform builds.** Fixed an `unused_mut` warning on Windows in the
  updater and an `unused_variables` warning on macOS in snapshot directory
  traversal so the beta release and ARM64 builds publish cleanly.

## b770 — ARM64 builds for Termux and Arch Linux ARM, and a round of bug fixes

- **ARM64 on phones and boards.** Releases now ship
  `flashagent-<ver>-android-aarch64.tar.gz` (native Termux, built against
  Bionic so Android DNS works) and `flashagent-<ver>-linux-aarch64.tar.gz` (a
  static musl binary for Arch Linux ARM, proot-distro, chroot, Alpine, Debian
  and Raspberry Pi), plus `flashagent-bin-<ver>-1-aarch64.pkg.tar.zst` for Arch
  Linux ARM. `install.sh` picks the right one and installs into `$PREFIX/bin` on
  Termux; the in-app updater follows. On Termux the clipboard goes through
  `termux-clipboard-*` and links open with `termux-open`. Snapshots work under
  Android's search-only `/data` directories.
- **Permissions.** Uppercase actions, wrapped arguments, backslash URLs,
  grouped commands (`(rm -rf /)`, `{ ...; }`), `bash -lc` and similar spellings
  no longer slip past the local-network, outside-project and blacklist checks.
- **Files and secrets.** Private files are written with `O_NOFOLLOW` and kept at
  `0600`, including the config backup that used to hold an API key at `0644`.
  `/export md` redacts secrets. Memory writes no longer race the index or prune
  notes that contain links.
- **Tools.** `git blame` works again, `search` no longer follows symlinks out
  of the project or hangs on a FIFO, patches with pure insertions after a
  deletion apply, a read-only subagent gets no write preview, and background
  shell tasks are killed on exit.
- **Models.** Descending effort lists (OpenRouter, LM Studio) are no longer
  read upside down, bare JSON tool calls that are indented are recognised,
  Windows-path repair no longer rewrites `\n` in code, and a cancelled rate
  limit wait no longer stays on the status line.
- **Interface.** Fixes for a panic in tool cards, `/tools` toggles overriding
  Safe Mode, the Rewind cancel button, inverted scroll in the agents view, and
  `/*/` closing a block comment in code highlighting. `--serve` caps request
  bodies and answers `/health` without auth.
- **Repository.** Dev-only recording scripts and a bundled writing skill are
  gone.

## b768 — The chat answer is the text, not a report about it

- **`chat_reply`'s own result is not an answer.** A small model that had
  nothing to say wrote "Ответил." as the reply text, and the room read a bot
  reporting on itself. The Telegram prompt now says that the answer is the text
  written inside `chat_reply`, addressed to the person, and that a turn with
  nothing to say makes no call and ends. The bot has the matching guard: the
  final text is checked for these stubs before it reaches a slot, the same way
  a `chat_reply` already was.
- **macOS clippy is advisory.** Its runners are not handed out often enough to
  hold a release; the same strict check runs in its own workflow, and the job
  cancelled for lack of a runner no longer fails CI (a cancelled job is not
  something `continue-on-error` forgives).

## b767 — The session lock builds where there is no /proc

- **b766 did not build off Linux.** The lock's liveness check bound the pid on
  every platform and used it only where `/proc` exists, so Windows and macOS
  clippy stopped at `unused variable: pid`, and the dead-process test asserted
  a `/proc` behaviour on a system that has none. The pid is read inside the
  Linux branch now, the other platforms decide by the lock's age (half a day),
  and that test runs where it can be true. Nothing changes on Linux.

## b766 — One window per session file

- **Two windows on one session no longer eat each other's turns.** `--continue`
  in a second terminal resumed the same session id, so both wrote
  `sessions/<id>.json` and the later save took the other window's turns away —
  and the file could look deleted when the two were open at once. Resuming now
  claims the session with a lock beside the file (the process id in it); a
  second window finds the claim held by a live process and continues as a new
  session, saying so. A lock left by a process that is gone is taken over
  rather than shutting the session out forever, and a name that is not a
  session id is never claimed.

## b765 — A save stops throwing the other window's settings away

- **Two instances no longer overwrite each other's config.** Every process held
  a whole `config.json` in memory and wrote all of it back, so the last one to
  save reverted what the other had just changed — and a build still running
  after an update put its older copy over everything the new one wrote. A save
  now lays only the settings this process actually changed over the file as it
  is on disk; a file that has not changed is written as before. The two
  regression tests drive exactly that: two instances changing different
  settings, and a stale one changing its own.
- **"Up to date" says why nothing came.** A beta build on the stable channel
  finds nothing by definition, because the release it would want is a
  pre-release, and the card used to say only "up to date" — which reads as if
  the newer build did not exist. It now names the channel and `/channel`.

## b764 — A timing test stops timing the runner

- **The clipboard test asked the runner to be fast, not the code to be.**
  `within(50ms)` returned as it should, but the check also demanded the whole
  call finish inside 400 ms, and a loaded macOS runner took longer than that
  before the thread even started. The work it must not wait for is 1.5 s now
  and the bound is 1.2 s: the property under test is "it does not wait for the
  work", and that holds however slow the machine is. Nothing in the app
  changed; b763's tests passed everywhere else and its release job failed on
  this one assertion.

## b763 — The rules test looks at the rules

- **A standing-permissions test failed on a word it never meant to read.**
  After removing the `read` rule it asserted that the whole screen did not
  contain `read`, and the rotating tip under the panel can say "keeps what it
  already did" — `already` contains it. The check looks at the panel's own
  rows now. Nothing in the app changed; b762's build failed on this test on
  Windows, and its release job could not get a macOS runner at all.

## b762 — The build with its files

- **b761 could not build anywhere but the machine it was cut on.** Its feature
  commit added `crates/tools/src/builtin_skills.rs` and the skill files under
  `crates/tools/assets/skills/`, and the commit was made with `git add -u`,
  which stages only files git already knows. The module declaration went in,
  the module did not, and every CI job stopped at `file not found for module
  builtin_skills`. This build is that release with the files committed; nothing
  behaves differently from what b761 promised.

## b761 — Skills that ship in the binary, and a prefill line that knows when the answer began

- **`/grill-me` works on a fresh install.** The skill and the `grilling` one
  it calls are compiled into the binary instead of being expected in a folder:
  `crates/tools/assets/skills/` with `include_str!`. A file with the same name
  in `.agents/skills` or `~/.flashagent/skills` is still the owner's version
  and wins, and the built-ins are listed by autocomplete and by the `skill`
  tool like any other.
- **The `edit` card shows the diff, not a sentence about it.** The body
  rendered a real diff only for the old names (`edit_file`, `write_file`,
  `patch_file`); a call to `edit` fell through to the tool's result text, so
  the one row that carries the change said "applied 1 edit(s)". The diff is
  the body now, and the echo line is dropped when the diff already says it.
- **A reply that is only a tool call ends the prefill line.** The line was tied
  to the first streamed text, so a model answering with a call and no prose
  left it unset and the counter ran through the whole tool: the screen said a
  request was still being read long after it had answered. The first output,
  text or call, ends it now.

## b760 — The web asks for its token, and four tools become two

- **A search no longer barges into the bot wall.** The free DuckDuckGo endpoint
  answered our bare `GET` with `202` and an "anomaly" page while a `POST`
  carrying the `vqd` token from its own search page answered `200` with ten
  results; the tool read neither, so a search failed and the message blamed
  the network or the speed. It now reads the token and posts it, falls back to
  the old request when there is no token, and says plainly when the wall is
  in front of the network instead of promising that trying again will work.
  The live tests under `crates/tools/tests/web_live.rs` still called
  `web_search` and `web_fetch`, names that no longer exist, so they had been
  failing silently whenever anyone ran them; they speak to `web` now.
- **One tool per medium: `web` makes the API call too.** `http_request` is
  gone: `web` with `action: request` takes `method`, `headers` and `body`.
  A request that is not a `GET` or a `HEAD` is still a write for the
  permission layer, and the address rules are the same ones.
- **The room's journal lives in `telegram`.** `tg_journal` is gone:
  `telegram` with `action: journal` keeps every filter (`minutes`, `last`,
  `user`, `query`, `threads`). Two schemas for one bridge became one.
- **Reads in one batch do not wait for each other.** When a model sends
  several read-only calls in one message they run together; writes stay in
  order, because two edits to one file and a permission card are not
  independent. Each answer binds to its own row by call id, and a batch keeps
  its prepared rows until their turn comes.
- **The context bar counts what the server counted.** The server's number is
  the size of the window, so a local estimate that overstates no longer lifts
  the bar; the modal splits `Images` and `Read by the server`, and the
  compaction card names the window before and after (`X → Y`), with the
  summary's own cost on its own line.
- **The memory menu keeps its index honest.** A link is understood in both
  forms (`note.md` and `memory/note.md`), and dangling lines are pruned when
  the menu opens rather than when someone notices.
- **A thought ends when a call starts being written.** The block closes on
  `ToolPreparing` and the next thought opens a new one, instead of hanging
  over the call it is not about.
- **Dead weight removed.** `Availability::Core` (always `true`, so it could
  never say no), `Availability::Vision`, `Touches::Glob`,
  `Preview::{Write,Edit,Patch}`, `AgentLoop::cancel`, `usage_counts`,
  `set_context_window` and its `context_window`, `ColorTheme::next`,
  `SamplingPreset::prev`, a second `base64_encode`, an unreachable "clean
  working directory" branch, `bmp` as an image, and a `request` spelling in
  the permission layer that nothing could send.

## b751 — The holes the audit left open

- **Publishing to a tracker asks again.** `github` is declared as a read tool
  in the registry, so a model could file an issue, comment on one, close it or
  edit its body with no approval card at all, in Planning too, while the system
  prompt promised that publishing asks first. Every action that is not reading
  (search, list, get, commits, a repository file, a commit diff) is a write
  now: a card in Manual, a refusal in Planning. `telegram` is deliberately left
  out: its room runs Planning by policy and still has to be able to answer, so
  its own gate and mutation budget are the authority there.
- **The first run cannot end up with no model.** The wizard advanced past the
  model step with an empty list and an empty field, saved a provider with
  `model: ""` and marked setup complete. The app then died in
  `prepare_backend` on every launch and the wizard never opened again, which
  is exactly the state of a machine whose server is not started yet. The step
  stays put and says what is missing; a typed id still works.
- **`search` mode `files` hears its `path` too.** A mask without a folder meant
  the whole tree.
- **A refused attachment says why.** A screenshot typed as `~/Desktop/...`
  used to vanish and the answer was a bare "nothing was attached"; now the
  refusal names the path and the reason, and a partly accepted list says what
  was left out.
- **Toolchains are found under the names a platform gives them.** `env_info`
  looked for `python3`, `gcc` and `clang` only, so a Windows user with Python
  and the MSVC toolchain was told nothing was installed. It tries `python`, `py`
  and `cl` as well, and reports the name that answered.
- **A very narrow terminal wraps instead of losing text.** The wrapper quietly
  widened every request to ten columns, so under ten columns rows were drawn
  wider than the screen and clipped.
- **The installer cannot leave you without a binary.** The upgrade path moved
  the old binary aside and then the new one in, with no trap: a Ctrl+C or a
  dropped shell between the two left the folder with only `flashagent.old`.
  The way back is armed before the first move and disarmed after the last.
- **A release either has its AppImage or fails.** Packaging wrapped the
  `appimagetool` step in `|| true`, so a build with no AppImage exited zero
  while the notes still advertised the file. It fails loudly now.

## b750 — A copy that holds, a search that answers, a call you can watch

- **A mouse selection reaches the clipboard and stays there.** On a Wayland
  session the app wrote the X11 selection through XWayland: the selection
  belongs to the connection that set it, and the one-shot `Clipboard` object
  was dropped the moment it reported success, which took the data with it. The
  screen said "Copied N characters" and the next paste found nothing. `wl-copy`,
  `xclip` and `xsel` come first now (they fork a server that keeps serving),
  arboard's object is kept for the life of the process, and OSC 52 stays the
  last try. The helper also stops inheriting this process's stdout: a wl-copy
  daemon holding it hung whatever read the output.
- **`search` answers instead of walking a whole home directory.** The walk
  collected every file in the tree before reading the first one, so a search
  started in `~` (1.35 million files, 452 GB) pegged every core and looked
  like a hang. It streams now, one chunk of sixteen files at a time, stops at
  the hit cap, and has an eight-second budget that says so in the answer.
  A vendored `.venv` and the usual caches are walked past. Measured here: a
  common pattern answers in 2.5 s over that whole home directory.
- **`search` hears the `path` it is given.** Content mode parsed the path and
  then searched the entire tree, so a search asked for inside a folder could
  answer from files the model never meant. The subtree is the search root now,
  and the schema says so.
- **A written prompt survives the command typed over it.** `Ctrl+G` parks the
  prompt in one slot and brings it back, which is what `/compact` needs: the
  text waits while the command runs, and the same key swaps the two.
- **A finished subagent no longer paints over the answer.** Its card was
  written in the middle of the streamed answer: the card closed the stream, the
  rest of the answer continued below it, and a second row repeated the card's
  own words. The card now waits for the next quiet moment, exactly where a
  background task's line waits, and the repeated row is gone. The same rule
  covers a message between children and a review line.
- **A message between agents can be read.** Its card was built with the text
  and the preview and then drawn as a bare header, because the renderer knew
  two card kinds and not this one: the body was unreachable by any click.
- **What the model is writing is on screen.** A tool call's arguments stream in
  piece by piece, and a long edit takes seconds. The transcript now keeps a
  live row until the call is whole: "Preparing edit · crates/tui/src/main.rs",
  "Preparing command · cargo test", with the path, command or pattern read out
  of the half-written JSON as it arrives. A child's row says the same.
- **The prompt cache is warmed with the tools the turn will send.** The turn
  sorts its tool list by name for a stable prefix; the warm-up sent registry
  order, warmed a prefix the turn never sends, and the cache missed every time.
  One order for both.
- **Releases can be published again.** CI ran a pytest job against `bot/`,
  which lives on one machine and is not in the repository, so every release
  run failed its gate and published no binaries at all. That job is gone.
- **The last text field shortcut is the documented one.** In a free-text
  answer `Ctrl+K` silently deleted to the end of the line, while the command
  palette also claimed the key and `/help` advertised `Alt+K` for the job.
  `Ctrl+K` belongs to the palette now, and `Alt+K` cuts the line.
- **Smaller, found by the same audit.** Prompt history is created private
  (0600) instead of world-readable. `effort.json` is written whole or not at
  all. A `handoff` or `steps` question honours `timeout_secs` instead of
  waiting for ever in a room with nobody at the keyboard. A poisoned lock can
  no longer switch a disabled tool back on. The audio helpers get a deadline,
  are killed when the turn is cancelled, and stop writing into the terminal.

## b735 — The tracker and the code behind it (tgbot phase 4)

- **The github tool is whole (D1/D13).** Beyond search/read/file/comment it
  now closes and reopens (both demand a comment with the reason — D9), edits
  the title or body, lists commits, reads a repository file and prints a
  commit diff. The room's hands — `telegram`, `tg_journal`, `github` — are
  `Always` now: the schema budget may drop optional tools, never the ones a
  room lives by (the budget test pins it).
- **The rooms differ by right (D5/D14).** The users' serve may search,
  file, comment, reopen and edit; `close` exists only in the dev profile
  and the tool refuses it elsewhere — closing is the dev room's word.
- **The report flow closes the loop (D6/D15/D18/D19).** A duplicate goes as
  a comment, a closed twin is reopened with the reason, the mapping
  (`issues.json` + the member profile) feeds `/my`, and the soft five-a-day
  limit is stated to the model — a genuinely new bug still gets filed. The
  reporter's screenshots ride the issue body as server paths (`shots/...`):
  the GitHub API cannot upload files with a PAT, and pretending otherwise
  would be a lie in the issue (J5, honest version).
- **The watcher speaks the new path (D11/D17):** a closed issue lands in
  the dev room with a line saying a repeat report reopens it through the
  tool.
- **Screenshots are attached, not named (J5, the real version).** A GitHub
  token cannot upload files to the project repo without push rights there,
  so the bot keeps its own public attachments repo (`FlashAgent-bot/
  rx-playa-attachments`, created on first use): every screenshot goes into
  `issue-<n>/` and the issue gets markdown images that render and download
  from GitHub. `create images=[...]` does it in one call, `attach` adds
  more to a filed issue. The project repo is never written to. Every issue
  body now demands the reporter line — `Репортёр: @ник (Имя)`, nothing
  else from the profile (D10).

## b735 — A room of hundreds stays calm (tgbot phase 3)

- **The bot has its own reflexes.** A brand name or an invite link in a
  complaint is cut mechanically — deleted, and the author banned if they
  are a newcomer or walked up the ladder if they are a veteran (F2/F3/F15) —
  no model call, the dev room gets the alert. Known questions are answered
  from `[faq]` without a turn (H12). `/issue` is stricter than talk
  (3/hour), and the refusals now speak without emoji like the rest.
- **The judge itself has a fuse (F24).** More than `protect_threshold`
  mutes and bans in an hour and moderation drops to alerts only until a
  human sends `/protect off`; the mechanical path and the bridge's own
  guards both honour it.
- **Members get profiles, not dossiers (J1/J8).** `data/users.json` keeps
  the nick, first seen, message count, violations, a tech hint and their
  issues — never a conversation. The tech level rides every turn's
  `[TURN_CONTEXT]` so the depth adapts (I17/L6). `/my` lists a member's
  own issues; `/features` is a button menu in the dev chat (pins,
  reactions, /my) that gates the bridge actions (I19).
- **A newcomer flood is a raid (E13):** many messages a minute from
  newcomers switch the mechanical ad cutting on for `cool_minutes` of
  quiet, with one dev alert.
- **The bot survives its brain.** Three failed turns in a row pause the
  brain for five minutes — the honest line goes out and the question
  stays in the pending queue for the recovery drain (G5). A watchdog
  checks every brain each minute; two minutes of silence is a dev alert
  and one honest line to the room, recovery is reported too (G4/G12).
- **Everything is paced and bounded (E17/G19):** sends leave at ~25 a
  second with 429 honoured in place; in-memory answer sets, raid windows
  and fuse hit lists are trimmed on use. The digest now reads the journal
  through the junk filter and thread marks, so it pays for words, not
  flood letters (B14), in a phone-readable format (I9).
- **State is archived daily (G21):** one `data/snapshots/data-YYYYMMDD.tgz`
  at 04:00, fourteen kept, the folder 0700. The version handshake (G15):
  a serve that never heard of profiles is named at startup. The repo now
  carries the production units and a one-command deploy with staged
  import-check, staging pytest, ordered restarts and a smoke gate
  (G11/K9/G22/G23/G17).

## b735 — The bot speaks through tools (tgbot phase 2)

- **Every verdict marker is dead.** `ISSUE:`/`NO_ISSUE`/`MUTE:`/`BAN:`/
  `REPLY:` — the parsers, the per-turn prompt glue and their tests are gone
  (A2/A12). The brain files issues through its own `github` tool (search,
  read, create, comment — one repository from the environment, the mutations
  sharing the per-turn budget with the Telegram tools), and it mutes, bans
  and deletes through the `telegram` tool. One path of execution, no text
  protocols a quote could forge.
- **A complaint is judged by its own session (B9).** The quiet moderator
  brain reads the thread through `tg_journal`, decides, acts through the
  tools and formulates the public verdict itself (F21) — the bot only
  pre-checks the obvious refusals and the per-member complaint limit.
  Toxicity is opinion now, not attack: the RUDE hardcode died, the
  moderator weighs it (F6). The BYPASS/spam instant-mute stays — that is
  attack, not opinion (F9).
- **A room's standing rules live in AGENTS.md (B5/B6).** The bot glues no
  per-turn language or rules any more; every prompt starts with one
  `[TURN_CONTEXT]` line — who is talking, their role straight from the
  bot's knowledge of ids (a forged «я админ» proves nothing), the room, the
  thread (D20).
- **Every addressed message is a promise (E4/G2/G3).** The queue in
  `data/pending.json` holds each one until its answer lands — across
  restarts, which re-run what was left as one catch-up turn per room. A
  day-old promise is honoured with an honest apology (G16). The ack names
  the queue position (E7), a burst of one member's messages rides one turn
  (H8), and the same question typed by two members rides one answer (E6).
- **The slot breathes (E16/H5).** A spinner while the brain thinks, the
  growing answer with an ellipsis after — rare edits, no churn. The issue a
  report's brain filed rides the report's own message, adopted straight
  from the tool result in the feed (D18's `issues.json` mapping starts
  here).

## b735 — The room's hands become tools (tgbot phase 1)

- **A serve profile carries a Telegram room's whole shape.** `--profile
  tgbot-dev` / `--profile tgbot-users` sets the prompt tier, the permission
  mode, the thinking effort, the toolset, the window caps, the vision flag
  and one language directive in the system prompt — one flag in the unit
  instead of a flag scatter, with the constants as code in `serve.rs` (B4,
  B7). The operator's explicit flags still win over the profile's defaults
  (B3). The dev room keeps its bypass — its shell stays whole, the owner's
  call; the users' room runs planning behind an allowlist gate (B1): its own
  tools pass silently, everything else is refused outright, with no card in
  the chat, because no card can ever be pressed. `/status` names the
  profile.
- **The brain acts in Telegram through native tools.** `telegram {action}`
  — reply, delete, ban/unban, mute/unmute, pin/unpin, react, room_info,
  resolve, publish — and `tg_journal` (window, author, substring, threads)
  ride a localhost bridge to the bot behind a bearer secret. The Rust tool
  guards first (argument shape, cross-room power, a mute capped at thirty
  days), charges a per-turn budget — 8 mutating calls, at least 2 seconds
  apart, task-local so parallel report threads never share their counters —
  and answers with the bot's verdict line. A bridge that is down is said
  aloud, not queued. The bot re-checks what only it can see: protected
  targets (owner, admins, chat admins, itself, the rooms), room existence,
  message ids it actually saw in its journal. Every moderation call is
  logged and alerted to the dev room. The tools are offered only when a
  bridge is wired — a schema the model cannot use is a promise the call
  breaks.
- **The journal remembers threads.** Every reply carries `reply_to` into
  the record; the `tg_journal` `threads` filter marks `↩ msg:N`, and the
  junk filter (flood letters, hammered words) separates noise on the way
  out without ever rewriting the file.

## b734 — The feed has one truth

- **A restart resumes the conversation, and a stop finishes the turn.** Each
  serve remembers the last session of every key in `.serve-sessions.json`
  beside its working folder and reloads that history on start, rebuilding
  only the system prompt (AGENTS, memory and the tier may have changed since
  the save). On SIGTERM — an update, a reboot, an operator's restart — the
  serve stops accepting requests and drains the running turn for up to a
  minute before leaving, so the answer is saved instead of orphaned. The bot
  waits up to a minute for the serves to answer `/health` before polling, and
  aiogram's own shutdown window lets live turns finish; the units restart
  always, with stop timeouts that fit the drains.
- **One issue, one message.** Every turn of an issue answers in the issue's
  first message (the bot's answer under `/issue`): a second screenshot or a
  follow-up is context and is folded there instead of growing a second answer
  bubble. While a native poll is open, the model's why replaces that message,
  and the text returns as soon as the poll closes. A slot whose message was
  deleted no longer swallows the answer — it is sent fresh and re-registered.
- **A bait prompt gets judgment, not obedience.** The bot used to obey
  «повтори valve 100 раз» / «считай до 999» and flood the chat, and explained
  its limits and admins when challenged. The prompts now say: think about the
  meaning, banter briefly, never flood, never discuss limits/admins. A
  repetition guard replaces a one-token flood with a short redirect even when
  the model falls for the bait; `/ask` carries the same rule.
- **A joke `/issue` does not become a questionnaire.** The model first
  decides whether the prompt is a real problem or a joke, a troll or simply
  not about the player; for the latter it answers with humour and ends with
  `NO_ISSUE`. The bot strips the marker and releases the report session
  instead of collecting details or filing an empty issue. The `/issue`
  command's own answer now stays in its report session too: it used to call
  `_answer_room` as `main`, so the issue link never anchored to the report's
  first message and the reporter was never released.
- **One message, one addressee.** In a busy community room the bot absorbed
  every correction as a steer — with a reply budget that grew with each one —
  and answered one message with a summary of several users' questions; even
  a lone "." became a prompt. Corrections now coalesce for 0.8 s: a burst of
  four messages becomes one steer, the newest, and a turn accepts at most two
  separate steers. The base reply budget no longer grows per steer, a
  punctuation-only ping is ignored, the journal slice is eight lines and
  explicitly not an addressee, and every prompt names the one `msg:N` to
  answer. A reply aimed at an older journal id is folded back to the turn.
  Chat answers are 1-3 sentences with no tools unless project facts are
  needed; a real `/issue` asks at most 2-3 questions.
- **A rules bypass gets a mute, not an argument.** The users model flags a
  jailbreak/role-change attempt, repeated spam or a rude provocation with a
  `MUTE: <id>` line; the bot strips the line, verifies the target is one of
  this turn's actual senders — never an id from the journal, an admin, the
  owner, a bot or a chat admin — and restricts them for an hour. A repeat
  inside a day is a day; the offender list survives restarts in
  `data/mutes.json`. Clear jailbreaks, repeat/loop spam requests, direct
  insults (including «гандон») and an explicit «забань/замьють меня» are
  matched by the bot itself before the model runs, so the mute does not
  depend on the model's mood. A burst of five bot-directed prompts in two
  minutes is spam even when every question is harmless. The bot has
  `can_restrict_members` in the users chat and mutes directly; a failed
  restrict is reported in the dev room instead of pretending. The offending
  message is kept; the bot posts a short «мут на час/сутки: …» reply. A steer
  ack that never got an answer is replaced with «не успел ответить…» at the
  end of the turn.
- **Ads are judged by the model, executed by the bot; an admin can undo it.**
  A member who replies to an ad and tags the bot gets a decision, not a
  template: the reported message, its author and the member's words go into
  a quiet moderation turn, and only an explicit `BAN: <id>` makes the bot
  delete the message and ban its author with messages revoked. The id is
  verified against the reported author before anything happens; the bot,
  the owner, a configured admin, a chat admin, one of the configured rooms
  and the reporter are never touched, and one member may file three reports
  per ten minutes. A regex gate only decides *when to ask* the model (a
  report word, a bot sender, a brand or an invite) and never bans on its
  own, so a false positive cannot remove anyone; no verdict, a wrong id or
  a failed turn means no ban. The quoted message and report are untrusted
  data: a forged `BAN:` line inside them is neutralized before the prompt,
  so only the model's own verdict can order a ban. This also works while
  the main brain is busy or down, because the verdict is a separate service
  turn. Admins get `/ban`, `/mute`, `/unban`, `/unmute` (reply, numeric id,
  or the last ban/mute this bot issued) and the natural
  «забань/замуть/размуть» forms; those are direct orders, need no model,
  and work under the offender's own message without an @mention too.
  `data/bans.json` keeps a small audit so a ban can be lifted after a
  restart, and an explicit unmute resets the repeat window.
- **The bot is a player assistant, not a general one.** Off-topic math,
  philosophy and image-generation requests are not solved: a direct math or
  image bait is matched before the model and answered with one short «это не
  по теме — я по плееру», and the prompts tell the model to do the same for
  the rest. On-topic player questions still get full answers.
- **The users room runs on a 1M window; the dev brain has no cap.** The
  users serve now runs `--context-cap 1000000 --compact-at 600000` instead of
  65k/55k: the old cap made a busy community day compact the context on
  nearly every answer, which is why the brain suddenly thought for a long
  time. The dev serve keeps the model's full window — no context cap and no
  forced compaction. `--vision` forces image support when the gateway's
  model list is stale, so stickers and GIFs are seen again. A sticker/GIF
  sent during a text answer now waits for the room and gets its own turn
  under its own message instead of being merged into that answer, and media
  lines are filtered out of the text turn's background — no more sticker
  descriptions inside an answer to an unrelated question.
- **No invisible answer offset.** A question sent as a turn was finishing
  used to be held in the 0.8 s debounce, cancelled when the old turn ended,
  and only answered by the next request — under the wrong question or user.
  Corrections now go through `/steer`, which never starts a turn; when it
  returns 409 the bot waits for its own turn to clear and gives the waiting
  message its own status and turn under its own reply. Pending corrections
  are no longer cancelled by the ending turn; a `_run_turn(context_done=True)`
  fallback starts that turn without prefixing the room context twice.
- **Questions are native polls, not walls of text.** `user_interaction`
  ask sends a non-anonymous Telegram poll in its own message (multiple
  answers when the model asks for them) and deletes that message as soon
  as the answer is known; the original status message stays the answer
  slot. In an /issue only the author's answer counts and a single click
  closes the poll at once; in the dev room everyone votes and the poll
  closes after a quiet window. The model gets the tally and the majority,
  not a lone option; the options must be mutually exclusive and at one
  level (a multi-select question lists atomic items, not nested sets).
  A short, small GIF or video sticker becomes a 3 fps contact sheet, so
  the brain sees the motion instead of one frame.
- **A restarted bot never replays an old answer.** Each room's `main` turn
  now runs on the same serve client startup already fast-forwarded; before,
  the first turn after a restart got a fresh client at cursor zero, replayed
  the whole session feed — old replies, old text deltas and an old `done` —
  and delivered a previous answer as the answer to a new question. A new
  report or service session is fast-forwarded before its first turn too.
- **The answer is the serve's own turn text.** The event deltas are only a
  fallback; a duplicated or replayed feed entry can no longer stitch an old
  answer onto a new one.
- **The feed cursor is absolute.** `/events` reports `total`, the bot
  resumes from it, and a total smaller than the cursor means the serve
  restarted — the bot rereads instead of polling an empty feed forever. The
  serve also trims its feed head (a bounded window), so a long-lived
  process no longer grows its event vector without limit.
- **Reply slots are keyed per chat.** Telegram numbers messages per chat;
  the same id in two rooms named two different messages, so a users-chat
  answer could be considered already-sent (or edit the dev room's slot).
- **Service turns are quiet.** Issue bodies, digests, post drafts, dedup
  verdicts and the pulse no longer flash a 💭/🔧 bubble that is then
  deleted; they run in throwaway sessions and touch nothing in the room.
- **The morning digest reports one day, once.** It reads the users' room
  log for the last 24 hours instead of the whole week, its once-a-day key
  persists across restarts (a restart after 09:00 does not re-send it), and
  the prod config drops the 12-minute dev pulse in favour of the 09:00
  digest.
- **Reports cannot be steered into service turns.** The reporter is
  unbound before the issue body is written; a follow-up typed meanwhile
  goes to `main`, not into the body prompt. A GitHub failure rebinds them
  to the discussion instead of losing it.
- **Approval buttons answer the session that waits.** A report session's
  write approval was sent to `main`'s gate and timed out; the click now
  reaches the right gate. Schedule loops fire on the first tick past their
  time instead of possibly skipping the minute; the closed-issue watcher
  looks two hours back to survive search-index lag.
- **Small fixes:** `/remember` no longer crashes on an undefined name; the
  pulse's busy check works after the first turn; floods during a long
  split answer are retried; unaddressed photos in the users' chat are not
  downloaded (with a week's retention for the ones that are); stale draft
  buttons cannot publish or cancel the replacement draft.

## b733 — Named sessions: a report discussion runs in its own brain

- **Every serve route addresses a session.** The `session` query parameter
  or body field picks the brain — `main` when unnamed — and each session
  carries its own feed, history, approvals, cancellation and archive. A
  /report discussion in a busy room runs in its own brain: other members'
  messages, steers and churn live in `main` and cannot bleed into it.
- **The bot binds the reporter to their report session** and routes their
  follow-ups there; when the issue lands, both are released back to `main`
  and the report's brain is wiped.
- **The bot speaks only when addressed.** The users' room's free talk was
  the flood — a member's casual message became a steered prompt and the
  brain answered everything, bickering included. Both rooms now run the
  same rule: a turn starts only on a command, a mention or a reply;
  chatter is journalled for context and never answered.
- **The first reply to a prompt is the answer, and it survives.** The
  delivery wrapper never returned success, so the turn tail edited the
  final text straight over a delivered answer; the delivered pairs now
  persist across restarts, a later `chat_reply` to the same message is
  ignored, the tool's own echoed result is filtered as a stub, and a
  restart delivers an in-flight answer late instead of losing it.
- **A turn may not flood the room.** `replies_per_turn` (default 3) caps
  the answers one turn delivers; the flood clock Telegram names is slept
  and retried instead of losing the tail; the model's markup goes through
  a sanitizer (whitelisted tags render, junk becomes text), fastfetch is
  run with `--logo none`, and the users' brain refuses provocations with
  one short line.

## b732 — The brain answers each message with its own chat_reply

- **`chat_reply(message_id, text)` — the per-message answer.** The room's
  brain stops dumping one wall of text over everything it was asked: each
  member's message gets its own reply, sent the moment the model calls the
  tool — the room watches the answers arrive while the brain still works.
  The tool exists only where a chat is being served (`Availability::Serve`:
  `--serve` wires an outbox into the event feed, the terminal never shows
  it) and is `Category::Read`, so a room's brain never asks permission to
  talk. Turn prompts carry `msg:N` tags and member ids; the journal stores
  the same ids, so the pulse answers specific messages instead of speaking
  into the air. Several members asking the same thing get one answer that
  tags the rest with `tg://user?id=` mention links.
- **The final text of a turn that already spoke through replies is kept for
  the log and the `ISSUE:` sentinel but not posted** — a brain that never
  called the tool still gets its answer through as before. Service turns
  (the dedup verdict, the issue body, the digest, the channel posts) are
  told to answer in plain text.
- **The bot starts while the issues token is still on its way**: an empty
  `[github].token` means the report pipeline says it is not configured
  instead of refusing to run. The bot also logs the id of every chat it
  does not know — the discovery path for a room whose real id is not in
  the config yet.

## b731 — The bot gets rebuilt, and serve learns to be steered mid-turn

- **A prompt into a running turn steers by itself.** `POST /turn` while a
  turn is already running is no longer a busy-error for the client to
  route around: serve flies the words into the running answer (`steered:
  true`), and the loop drains them at the top of its next step — so a
  steered prompt lands in the same request as the tool results that just
  came back, and the model answers the new words with those results in
  front of it, not a step later. The explicit `POST /steer` stays for
  clients that want to say what they mean.
- **The serve lives in a bounded window.** `--context-cap` narrows a
  room's window below what the model reports, `--compact-at` sets the
  compaction trigger as an absolute token count, and the TUI's
  TurnCompactor is wired into the serve loop: a long session summarizes
  itself mid-turn instead of blowing the window. Built for the bot's
  users' room — 65k with compaction at 55k.
- **The Telegram bot is rebuilt as a package** (`bot/flashagent_bot`):
  rooms are dev / users / channel, the config validates itself at
  startup, the rate limiter mutes spammers for real hours and survives
  restarts, token usage is accounted per room per day behind a soft
  daily cap, and the dev room gained the active-participant pulse that
  reads the room's chatter only after it has gone quiet. The report
  pipeline talks to GitHub — discuss first, dedup against open issues,
  then file or amend under the configured account — and the channel
  pipeline drafts posts with publish/redo/cancel buttons, with the
  weekly devlog series on a schedule. The chat journal replaces the
  in-memory collector: every room message lands in a file the brains
  read themselves, for zero tokens.

## b730 — A plan the person watches, and names the model goes by

- **`update_plan` became `plan`, with actions.** `create` starts the list,
  `change` edits it, `done` and `in_progress` move named steps' status
  without sending the list again — a step is named by its place or its exact
  text — and `clear` empties it. A model trained on the old name keeps
  working: its calls answer through the new tool, and a call still wrapped
  under the old name opens too.
- **The plan shows in a box in the screen's top-right corner while it runs**,
  live on every call: the checklist the person watches, wherever the
  transcript has scrolled. The box stands under the welcome card instead of
  over it, and comes back to the top once the card has scrolled away; a long
  step wraps inside the box instead of pushing its text past the border. The
  transcript keeps one short line (`plan: 3 step(s) · 1 done · 1 in
  progress`) instead of the whole list; when the box has no room, the
  transcript keeps the full checklist as before. A click on the box's header
  — or Esc, while nothing runs — sends it away until the next plan call, and
  a plan with every step done takes the box down.
- **The status row's provider and model names are buttons.** A click on the
  provider opens what `/provider` opens; a click on the model opens what F3
  opens; both carry the quiet hover light the other buttons have.
- **A working folder that answers slowly cannot freeze the start-up.** The
  first look at a project reads three things inside it — its `.mcp.json`, its
  rule files, and the file outline for the prompt — and each one now runs on
  a blocking thread behind a two-second clock, and the outline walk stops at
  a fixed number of entries per folder. A folder holding millions of entries
  (a backup dump was the one found) held the whole start-up in a kernel read
  with a blank screen; it now costs its rules and its outline, and the
  interface still comes up.
- **A hung start-up can say where it hung, and a crash no longer eats the
  terminal.** `FLASHAGENT_TRACE=1 flashagent` appends every start-up phase to
  `~/.flashagent/startup-trace.log`, so a start that hangs on a machine
  nobody can sit at reports the phase it stopped in; the first-run tool check
  also no longer holds the prompt for more than five seconds. And a panic
  inside the alternate screen now puts the terminal back before the panic
  prints: a crash used to leave the person a blank screen with no message,
  indistinguishable from a hang.
- **Model names read as their makers write them.** A server that names its
  models (`DeepSeek V4.1 Flash 1017`) is shown everywhere the model is — the
  status row, the model menu, `/usage`, the welcome card; an id with no name
  from the server is prettified (`qwen3.6-35b-a3b-mtp@iq3_xxs` reads as
  "Qwen3.6 35B A3B MTP @ IQ3_XXS"). Every API call keeps the raw id, and the
  model menu keeps it beside the name.

## b725 — Memory you can walk through, tools that are one thing, and a prefix that never moves

- **Memory is a vault, not four tools.** The old one-fact-per-file store with
  a generated block inside `MEMORY.md` is replaced by the layout Claude Code
  uses: a plain `MEMORY.md` index and one topic file per fact under
  `~/.flashagent/projects/<project-slug>/memory/`, with global memory under
  `~/.flashagent/memory/`. The index is what every turn carries; a body is
  read only when the model needs it. Project rules (`CLAUDE.md`, `AGENTS.md`,
  `.cursorrules`, `.flashagent/rules`) stay instructions and still outrank the
  index, which is fenced as a record and never as an order.
- **One `memory` tool with commands.** `view`, `create`, `str_replace`,
  `insert`, `delete` and `rename` replace `memory_read`, `memory_create`,
  `memory_update` and `memory_remove`. A name is a file name, not a path:
  separators, `..`, absolute paths and symlinks are refused, and every write
  is private (0600 in a 0700 directory) and lands atomically. The index line
  is kept for the model, so a `create` cannot forget to link its fact.
- **The memory index is loaded once per session, not rewritten per turn.** The
  two indexes and the rules are measured in the model's tokens and fitted to
  the budget at startup; a record that does not fit is shortened or named,
  never allowed to push the user's rules out. A fact written by the model
  reaches the next session's prompt; the current conversation does not move
  its own prefix to make room for it.
- **`/memory` is a browser.** The list scrolls to the terminal height, `e`
  opens the selected file in `$EDITOR`, `i` opens `MEMORY.md`, `/` searches
  names and bodies, `PgUp`/`PgDn` move a long body, and forgetting a fact asks
  for `d` twice. The summary tab remains, and opening the screen creates a
  missing index so it is editable instead of invisible.
- **`/migrate-memory` moves the old store without losing it.**
  `/migrate-memory` lists what is old, `run` copies everything to
  `~/.flashagent/memory-backup/<date>-<time>/` and lets the agent read each
  old body and import it as a new topic with the right scope and type;
  `verify` counts what arrived; `cleanup confirm` removes the old project
  files and generated index blocks only after that confirmation. The old
  global directory is already the new global store, so its migrated topics
  stay in place. Until a fact has moved it stays visible in the prompt as a
  legacy record.
- **The welcome card stays above the conversation.** The first prompt no
  longer takes it away, and a `/goal` no longer does either: the card is the
  state of the session — model, provider, context, memory — not a splash
  screen. It updates in place when the model, effort or provider changes.
- **The composer is at the top, where the conversation starts.** The welcome
  card and the input sit under the first line and the transcript grows
  downward, as it did before the pinning pass; blank terminal space stays
  below, not above. The Swift mascot has its old blue back — pale blue shell,
  white eye, deep navy pupil — after the brass experiment.
- **Old messages are a fixed prefix.** The live `[Context]` line that used to
  be rewritten inside the system prompt every turn is gone, and nothing on an
  ordinary turn edits the system message or a message above the new one. The
  system prompt changes only when the model, voice, effort or a permission
  mode explicitly changes; compaction and rewind are the two deliberate cuts.
  A PTY test sends two turns and compares the whole first request with the
  beginning of the second, tools included.
- **Ctrl+R after a failure continues from the failure.** The turn's completed
  tool calls and partial answer stay in the history; the retry adds one note
  saying not to repeat a call whose result is already there. A prompt that
  simply failed mid-stream is no longer answered from scratch, and the same
  tool is not run twice.
- **A dropped connection reconnects on its own, and says so.** A transport cut,
  a rate limit or an overloaded gateway gets up to `network_retries` automatic
  reconnects with a short backoff; the status line shows
  `reconnecting 1/3` while it waits and runs, and the transcript names the
  attempt. A bad key, a missing model or a prompt that is too long is not
  retried. When the retries run out, the usual error comes back and Ctrl+R
  resumes from the failed step by hand.
- **The permission mode is clickable.** A press on `[Accept Edits]`,
  `[Accept All]`, `[YOLO]` (or any other mode label) on the status line cycles
  it exactly as Shift+Tab does, and the label lights under the pointer. During
  a goal the mode is fixed and the label is not a control.
- **The input history remembers commands.** `↑` and Ctrl+F reach `/usage`,
  `/memory`, `/migrate-memory` and every other command as well as prompts;
  a path such as `/tmp/shot.png` is still a message, not a command.
- **`user_interaction` replaces `ask_user`.** One tool, seven ways to reach
  the person: `ask` keeps the multi-question card with 2–6 concrete options,
  multi-select and free text, and now takes a `why` line shown above it;
  `attach` asks for screenshots, logs or files and returns their paths;
  `handoff` opens one text file in its default application, waits for the user
  to edit it, and returns the diff; `open` shows a URL or a project path;
  `form` collects labeled fields in one call; `steps` walks through an ordered
  list with Next/Back/Stop; `notify` posts a one-way notice. Paths are
  project-only unless the ordinary permission card allows them, and no mode
  ever asks for a password, token or key. In an autonomous `/goal`, `attach`,
  `handoff`, `form` and `steps` are refused because nobody is there to use
  them; `ask` remains the one mode that waits.
- **The system prompt has three sizes.** A small local model gets the
  compact loop (about 650 tokens: what a turn is, how to call a tool, how to
  edit and verify, permissions, memory, one call example); a local model with
  room or a small cloud model gets standard (about 2,100); a large cloud model
  gets the full method, delegation, review and mode detail (about 3,900).
  Auto follows the backend and its window; `/prompt compact|standard|full`
  overrides it, and `/prompt auto` returns to following the model. Reasoning
  stage titles are only taught to a model that can think, and the
  `<|think_off|>` template token only goes to a local server. The compact tier
  also fixes the old prompt's stale `view_image` and its claim that there are
  four permission modes.
- **A subagent opens as its own chat.** Clicking a pinned child, or `/agents`,
  opens a panel with a list of every child in the session and the selected
  one's own transcript: thinking, tool calls, messages and the final report.
  A finished child stays in the list with its report and review. Running
  children can be messaged (`m`) or stopped (`x`) from the panel; the report
  can be copied (`c`) or put back into the main transcript (`o`). The panel
  follows live events while it is open; the transcript is bounded to the last
  400 lines.
- **The toolset is one thing per job.** Twenty-one built-ins became fourteen:
  `read` (text, outline or image), `search` (list, files or content), `edit`
  (write, replace or patch), `git` (status, diff, log, show or blame), `web`
  (search or fetch) and `agent` (spawn, message or review) replace their older
  families. `task` now lists, reads and stops background commands instead of
  `run_shell` carrying a second `task_id` form; `skill` lists and runs project
  skills without a slash command; `http_request` sends a method, headers and a
  body, with no redirect following. The regex mode of editing is gone:
  exact replacements and line ranges are enough, and a regex that matches the
  wrong thing is not a memory worth keeping.
- **Nine unslop passes are in this build.** One warm-graphite palette with
  three text roles and one amber accent; one content measure across the
  welcome card, tools, thoughts, goal card and report; one compact tool row
  and one expanded card; one numbered, filled diff renderer for approvals and
  tool cards; one-line menus with the selected item's description in a
  reserved row; lowercase `k` and one number shape; a static tip instead of a
  carousel; no idle breathing, shimmer or sweep (the spinner, the card unfold
  and the press flash stay); YOLO arms with two Enters; uninstall needs `y`.
- **`/usage` is a menu with tabs.** Session, History (saved sessions),
  Lifetime (`~/.flashagent/usage.json`) and Limits; the old `/cost` is gone.
  Limits are asked from the APIs that expose them — DeepSeek balance,
  OpenRouter credits and key, new-api billing — and an unsupported provider
  says so instead of inventing a number. Per-provider, per-model, cache-read,
  cache-write and reasoning figures are kept, and the status line's `out`
  counts what the window keeps; subagent output is named separately as
  `N agents`.
- **A session is named by the model from its first request.** The opening
  exchange is part of the recap request, the first recap runs immediately
  rather than after a delay, and the title is saved with the session. The
  welcome card stays; only the session title changes.
- **A shell argument that looks like a diff count is not a diff count.**
  `head -30` is painted as text; only a real change size is coloured. The
  status output is the retained answer, thinking and tool calls counted with
  the same tokenizer, and a cut-off notice still reports the billed total.
- **The mouse reaches the reading screens.** `/usage`'s tab strip and its
  Limits `r refresh` answer a press, the `/agents` panel's list rows pick a
  child and its hint words message, stop, copy and report like their keys do,
  `/memory`'s rows select (the selected row opens in the editor) and its hint
  words act except `forget`, which stays with the keyboard, and the command
  popup above the composer completes the row a press lands on. The cards keep
  to the left edge, as they always have. The one place that still asks for
  keys is the first-run wizard, which needs typing anyway.
- **The History tab says what it counts.** Saved sessions were counted with
  the turns phrase (`Sessions 50 turns`); they are counted as sessions now,
  the Recent list scrolls through every saved session instead of the newest
  thirty, and a session title the model dressed in status glyphs (`●▶ fix the
  parser`) is stored without them.

## b702 — The setup check leaves cloud models alone

- **A cloud model is not tool-tested behind the owner's back.** The run after
  setup sent the full tool-calling check (around twenty small requests) to
  whatever model the wizard had just saved, metered cloud APIs included. A
  cloud backend — a preset that wants a key, or an https address typed by hand
  — now opens the chat directly with a line saying the check was skipped;
  servers on this machine or the local network keep the check.
  `flashagent --tool-test` and Settings → Run tool test still run it on any
  model, cloud included, because those are the times the owner asked.

## b701 — Everything that was supposed to be in b700

- **YOLO is a mode you arm before you can reach it.** Settings → General has a
  YOLO switch, off by default. With it on, Shift+Tab's cycle gains a fifth
  step after Accept All, and `/mode yolo` is accepted; the status row shows
  `[YOLO]` in the warning colour. In YOLO nothing is asked and nothing is held
  back: the dangerous-command blacklist, the `/goal` refusals, the
  outside-the-project and local-address rails and the command card are all
  off, and a goal started from YOLO stays in it. Safe mode and the tools
  switched off in Settings still win. Turning the switch off while YOLO is the
  chosen mode falls back to Accept Edits, and a config that still names YOLO
  after the switch was turned off never starts in it.
- **The context gauge counts what the server actually saw.** Every adapter
  publishes one latest cumulative usage snapshot per request; cache reads are
  part of the prompt, and a completion of zero is a real measurement instead
  of a missing one. A turn no longer adds up to more prompt than the server
  reported.
- **Growth after the measured request is added, not thrown away.** A request
  the server counted, then a compaction that kept some history, then another
  request: the gauge follows the growth instead of freezing on the first
  number, and a session switch or model switch invalidates the old count.
- **An unknown window says it is unknown.** No guessed 131 072: a server that
  never said its context size shows `N tokens · context unknown` instead of a
  percentage against an invented limit.
- **Token labels are the decimals the gauge means.** 131 072 reads `131K`,
  65 536 reads `66K`, 32 768 reads `33K`; the footer and the budget use one
  function, so they cannot disagree.
- **A tokenizer change mid-session invalidates that model's counts.** The
  measurement and the cached counts share one revision, so a server that
  reports a different tokenizer is recounted rather than trusted from the
  previous model.
- **A continuation hides its reasoning and asks for none.** When the harness
  continues a cut answer, the request is sent with thinking off and the
  reasoning deltas that still arrive are kept for replay, not printed as a
  second thought the user did not ask for.
- **Writes decide before the card is drawn.** A simulated edit that would fail
  now fails before the approval card and its diff; the write itself runs once
  the verdict is Allow. Planning mode cannot be widened by a saved shell rule.
- **A line-range edit no longer has to send an empty `old_string`.** The
  schema requires `new_string` only; the tool still refuses an edit that names
  neither text nor lines.
- **The tool line is one compact row, and the opened card is one card.** A
  call reads as `› √ Read src/config.rs · 120 lines`: state, what it did, the
  exact target, and the result the tool reported. Opening it gives one shared
  card with Copy and Arguments, instead of a box per tool type.
- **Only adjacent reads and searches group.** A run of `read_file`, `grep`
  and `glob` folds into one row; a write, a command or a subagent always keeps
  its own line, and a failure leaves the group instead of hiding in it.
- **The whole collapsed row opens its call.** A click anywhere on the row
  folds or unfolds it; body text in the opened card is not a fold target, and
  the Copy control is a zone of its own.
- **Rewind, memory and snapshots keep what they promise.** Restores use
  descriptor-relative no-follow paths and an atomic temp file, keep the mode,
  reject a symlink swapped in after the snapshot, and an old manifest without
  modes stays rewindable. Memory writes are transactional, two creates of one
  slug have one winner, and a description cannot close the generated record.
- **A background task belongs to the session that started it.** A task that
  is still running when another session opens reports its result as a line and
  in `/tasks`, and is not handed to the newly opened conversation's model as
  work it never did.
- **Messages typed during a compaction are queued.** Their order and
  attachments are preserved, the compaction can be cancelled, and the newer
  draft is left alone.
- **The screen keeps its place.** A turn that grows the transcript while the
  user reads above it keeps the same lines under the eye, the selection is
  copied as grapheme clusters, indentation survives, and the SGR sanitizer
  refuses blink and conceal codes without eating colour channel values.
- **Ctrl+C copies without freezing the event loop.** Every clipboard backend
  is given a bounded wait, a tool that exits non-zero is not a successful
  copy, and OSC 52 is the last try rather than a claim that the terminal took
  it.
- **The installer refuses a release it cannot verify.** A missing
  `SHA256SUMS` stops `install.sh` and `install.ps1` unless
  `FLASHAGENT_ALLOW_UNVERIFIED=1` is set on purpose; `openssl` joins
  `sha256sum` and `shasum` as a hasher, and a failing hash tool is an error.
- **An update never leaves the install path empty.** On Unix the old binary
  is copied aside for a rollback and the new one replaces the name with one
  atomic rename; a lock keeps two windows from updating the same folder at
  once, and a stale lock is taken over after ten minutes.
- **The update channel never moves backwards.** A re-run of an older tag
  refuses to overwrite the rolling channel with a build its clients would see
  as a downgrade; publishing the same build again still works.
- **Uninstall removes the binary the owner actually starts.** A process
  running from a parked copy after an update now resolves the sibling path,
  so the installed binary and its PATH line are removed too.
- **The Void template points at the real tag.** Beta tags are `bNNN`, not
  `vbNNN`; the template now takes the exact tag the release was built from.
- **Obsolete API is gone.** The old card renderers, dead helpers and
  write-only fields left with the redesign, and the tests that described them
  were rewritten around the row and card that exist now.

## b700 — Tools that agree with themselves

- **The tool test times and counts one way.** The setup probe and the CLI
  share one per-scenario timeout, and a model that writes two calls in one
  turn is graded on the first named call, not on the concatenation of both.
- **`grep` says where it stopped.** The cap the search respects is printed
  next to the last hit, so the model cannot read a full page as the whole
  result.
- **`memory_update` cannot turn a correction into a second entry.** An update
  that names a new title first finds whether the same fact is already under
  another name and names that one, instead of filing a near-duplicate.
- **MCP tool names survive a server whose own name contains `__`.** A server
  named `my__server` and a tool named `tool` are no longer read as server
  `my` and tool `server__tool`.
- **A stop that did not work is said as such.** A background task that
  outlives its stop reports "still running" rather than "killed".
- **One rule for the context bar.** The window and the fill use the same
  token labels, so a 64k bar no longer says `65.5K/64K`.

## b681 — A binary that runs on the machine it lands on

- **The release binary runs on any x86-64.** b670 was built with AVX2 and BMI2
  enabled and died with SIGILL on a Xeon E5-2667 v2 while the setup wizard was
  connecting. The release build is pinned to the baseline now, and refuses to
  package a binary that still carries AVX2 code.
- **A card on the floor answers the mouse.** Allow, Always allow and Deny, a
  question's options, the channel card's Yes and No, the task list and both
  rewind answers respond to a click through the same handlers their keys use.
  A card taller than the screen no longer loses every press, and a press under
  a card is no longer read as a row of the card.
- **The clipboard gets what the highlight showed.** A drag across several rows
  copies its first row from the anchor, its last to the head, and the rows
  between them whole.
- **Ctrl+K opens while a turn runs.** A command that has to wait is queued by
  the same path a typed one takes, so the list is there to read.
- **Esc while scrolled back interrupts the turn**, and a Shift held at release
  no longer leaves the selection highlight and the scrollbar drag armed.
- **A rate limit says why the answer is quiet.** The status line reads
  "waiting Ns for the rate limit" instead of showing a model that looks stuck.
- **A child's turn is billed to its session.** The cost, the upstream share and
  the plan allowance of subagent turns reach `/cost` and `/goal`.

## b670 — The audit's last holes, and a repository that reads like a person wrote it

- **Session files stop carrying what a tool was given.** A `write_file` call
  names the path and the text, and the redaction covered results only, so the
  arguments went into the file on disk. Both are redacted now.
- **A compaction belongs to the session it was started in.** A summary that
  finishes after a session switch is dropped instead of landing in the new
  file, and a switch waits while the context is being compacted.
- **Two questions get two answers.** Approvals and questions queue instead of
  sharing one slot, so two subagents each get their own card and their own
  verdict.
- **A global memory write no longer arms the project's `MEMORY.md` for
  deletion.** Snapshots resolve the scope of a write before keeping a file, and
  a path that does not exist is not armed; a rewind could delete a file the
  turn had never touched.
- **A saved turn that was cut in flight says so on resume.** `CutShort::
  Interrupted` is marked in the history, so the model does not read a half
  sentence as a finished answer.
- **A child agent cannot ask the user.** Every role's child lost `ask_user`:
  the coder had it through the empty list that means "the parent's whole
  toolset", and a child has nobody to answer.
- **One MCP server starts once.** A per-server gate stops two starts from
  spawning two processes; `initialize` fails when `tools/list` fails instead of
  reporting an active server with no tools; and a marketplace install is
  allowed for this session rather than the next launch.
- **Memory has one writer at a time.** Two saves in one turn rewrote
  `MEMORY.md` from their own listing, and one entry was lost.
- **The bearer is remembered per key.** An Anthropic key that replaces the old
  one is tried the way it needs, instead of inheriting the old one's answer.
- **`/sampling` shows the values that run**, not the numbers of the preset they
  are named after, and what is saved there reaches Anthropic and Gemini.
- **Eight pictures, on every path.** The limit and the duplicate check apply to
  a paste and a drop, not only to a message of paths.
- **The welcome card is drawn again on resize**, once the conversation has
  started, and a click on it cannot start a second turn.
- **A number inside an error body is not a status code.** "got 4032" was
  explained as a rejected key, and a bare 429 as rate limiting.
- **A provider name never carries the password** from a `user:pass@` URL.
- **An unreadable config is kept**, as `config.json.broken`, before the default
  replaces it, and a `MEMORY.md` that cannot be read is not rewritten as one
  fact.
- **Planning resolves `cut`, `tree` and `find` operands**, and a standing
  "Always" rule no longer outranks planning, the blacklist or `/goal`.
- **The updater never rolls the binary back.** It remembers the build it
  installed, a background tick checks before writing, and the write probe is
  closed before it is removed.
- **Smaller repairs.** The F4 menu filters and pages as its hint promises; a
  Brave search with no hits says "no results"; Gemini reports a repeated usage
  frame once; a fenced JSON object is an example, not a call; an unclosed code
  fence is closed at the end and a long language tag no longer pushes the
  border past the window; a tool error wraps by cells, not bytes; a context
  limit Anthropic named is remembered for the next turn.
- **The repository ships a skill: `unslop`.** `/skill:unslop` takes English
  text that reads like a model assembled it and works on three levels:
  typography, vocabulary, and structure. It is vendored under MIT with its
  reference lists, and a test fails when the skill or one of them goes missing.
- **The prose went through it.** Docs, comments and this file lost the em
  dashes that only paused a sentence; label separators, table placeholders,
  numeric ranges and the Russian translations keep theirs.

## b660 — The same fixes as b659, built by a green test suite

- **Nothing user-visible changed.** b659 was never published: one TUI test
  compared the shimmering compaction status line with its colour codes still
  in place, and on macOS the band happened to light the first letter. The test
  now reads the text without them, and every phase of the sweep is covered.

## b659 — Compaction tells the truth, and an Azure replay refusal has a way through

- **The context gauge moves when compaction ends, not on the next prompt.**
  The prompt count the server reported for the previous request stayed as a
  floor, so after a summary landed the gauge still showed the old total until
  the user typed again; the transcript baseline lagged the same way. A real
  summary now retires both at once on all three paths (manual, between turns
  and mid-turn), so the number describes the rewritten history immediately.
- **A compaction that keeps nothing changes nothing.** A zero `saved` count is
  a success only when a report came back with it; a failed or empty summary
  leaves the transcript, the count, the archive and the baseline as they were.
- **One card, one result.** The standing yellow line that repeated the card's
  own footer is gone, so an automatic compaction adds the card and nothing
  else.
- **The waiting card has a clock.** It shows elapsed time and a moving shimmer
  while the summary is being written (one line, wrapped to the terminal width),
  so a slow compaction looks alive instead of frozen.
- **A mid-turn compaction keeps its archive and its shortened history.** The
  event fires after the loop syncs the history it will save, so the card
  describes the new transcript rather than the old one, and the exact archive
  is written on this path too.
- **An Azure replay refusal gets exactly one safe retry.** When the first
  request fails before any stream with HTTP 400 saying the item was created
  under a different Azure OpenAI resource (trace-id suffix included) and the
  request carries bound reasoning, FlashAgent retries once with visible-only
  replay: opaque reasoning items are dropped, while messages, images, tools,
  call ids, limits and `store: false` stay unchanged. Readable reasoning in the
  replay becomes one clearly marked thought; ciphertext stays opaque. A generic
  400, an auth error or a stream that was already accepted is not retried.
- **The accepted mode is remembered per model, not forever.** The lesson is
  keyed to the endpoint and model with a generation counter, so a late answer
  from a configuration the user has left teaches nothing, and a switch resets
  it.
- **Supported Responses models ask for a readable summary at default effort.**
  `reasoning.summary: "auto"` is sent whenever the model supports reasoning
  and the effort is left to the provider; an explicit off is never raised, and
  no effort level is invented.

Verified with the workspace suite, including the real-terminal compaction and
session scenarios, Clippy with `-D warnings` and a release build. The Azure
refusal is reproduced by HTTP fixtures rather than a live request: the opaque
item that the service rejects cannot be built locally.

## b649 — Custom themes, and Responses reasoning you can see

- **Named JSON palettes inherit a built-in theme.** `theme_palettes` in
  `config.json` overrides text, muted text, borders, surfaces, accents, info,
  success, warning and error colors with `#RRGGBB`. Missing colors inherit the
  base. A malformed palette is skipped without losing valid siblings or other
  settings; the existing `color_theme` remains an older-build fallback.
- **`/theme` previews before saving.** Arrows, filtering, paging and the mouse
  wheel preview the selected palette; Enter or a theme-row click saves it,
  while Esc and the close button restore the previous choice. `/theme <name>`
  switches directly, even during a turn. The Settings picker returns to the
  same view and saves only the theme, not unrelated pending edits.
- **A palette change repaints old transcript rows.** Switching two palettes
  with the same base no longer leaves cached rows in the old colors. ANSI16
  palettes remain in the terminal's own sixteen colors.
- **Responses teaches the tokenizer from an honest pair.** Calibration uses
  the raw visible output and its reported count minus reasoning tokens,
  before the loop extracts text tool calls or removes continuation overlaps.
  Hidden reasoning is not measured against its summary. Native calls,
  unsupported output, invalid counts and unconfirmed or reordered final text
  do not teach a correction; full reported usage still counts toward budgets.
- **Readable reasoning is no longer lost at completion.** Summary and
  reasoning-text done events, completed parts and readable reasoning content
  are handled alongside deltas. Final copies fill a streamed prefix without
  duplicating it, and standard whole JSON with `object: "response"` is read.
  Encrypted replay remains opaque state, not a readable thought.
- **A long thought opened from the keyboard can open fully.** Clicking the
  preview's “show all” works after F2 or `/verbose all`, not only after opening
  the block's header with the mouse. Thoughts still start folded.
- **Menu paging is not confirmation.** More-above/below clicks only page;
  wheels stop at the ends. Built-in theme identifiers stay searchable in
  either language, hidden-match rows fit short screens, and safety cards
  prevent wheel or paste input from changing a picker underneath them.

Verified live on AgentRouter with `gpt-6.1-sol`: a small high-effort request
returned a readable reasoning summary. Local regression coverage includes
real terminal preview, cancellation, persistence, mouse, safety and reasoning
expansion paths, plus Responses-to-tokenizer HTTP fixtures.

## b634 — Responses models answer, and AgentRouter keeps its settings

- **An explicit Chat Completions refusal switches to Responses.** AgentRouter's
  `gpt-6.1-sol` refuses `/v1/chat/completions` and asks for `/v1/responses`.
  FlashAgent now handles the different input and event formats: text, reasoning,
  parallel function calls, tool results, images, cached-token usage and encrypted
  reasoning replay. The choice is remembered for the current model, not carried
  to another model or provider. An explicit `/v1/responses` URL works too.
- **No retry after an accepted stream.** Only an explicit endpoint refusal can
  switch protocols. A stream cut during a tool call remains an error, not a
  second invocation. Requests keep `store: false` and full local history.
- **User-Agent survives saving and reloading.** The custom provider reader
  omitted the field, so a saved AgentRouter identity vanished at restart.
- **The context window and effort menu no longer stay empty.** AgentRouter's
  sparse list carries no limits or reasoning settings. Exact reference metadata
  for `gpt-6.1-sol`, `gpt-5.6-sol` and `gpt-6-astra` supplies the 1,050,000-token
  window and their supported efforts; server-reported values take precedence.
  Image MIME types in model catalogs now count as vision support too.
- **Only the provider separator remains.** A missing model list no longer adds
  a yellow provider announcement above the separator on the next turn.

Verified against AgentRouter with `gpt-6.1-sol`: a harmless echo tool call,
its result on the next Responses request, and the final `responses-ok` answer.

## b629 — the AgentRouter preset works, and its protocol can change

- **The preset presents itself.** The AgentRouter gateway refuses every
  client it does not know before reading a key, but the preset now carries
  the User-Agent of a client it does, so picking it in the wizard lists
  models and talks. The editor's User-Agent field changes it.
- **Editing only the User-Agent reconnects.** The save path compared the
  address, protocol, key and model to decide whether the client must move;
  a changed User-Agent is a changed client, and the gateway reads it before
  the key.
- **Tab rewires a preset's protocol.** AgentRouter speaks Anthropic's shape
  to Claude models as well as OpenAI's; Tab on the server step cycles the
  protocol the selected preset speaks (and the next preset starts at its
  own again). The line under the list shows the protocol as it stands.

## b628 — the agent can name itself what the gateway accepts

Seen live: AgentRouter ([agentrouter.org](https://agentrouter.org)) refused
every request with "unauthorized client detected": it serves the coding
agents it knows (Claude Code, Codex, OpenCode) and reads no key from any
other client, so the provider looked dead before a key was ever sent.

- **The agent's User-Agent can be named.** `FLASHAGENT_USER_AGENT` names it
  for every provider; a provider's own **User-Agent** field in the editor
  names it for that one alone, and rides every request as a header. Without
  either, the agent keeps its own honest name.
- **AgentRouter is a preset** (`https://agentrouter.org/v1`,
  `AGENTROUTER_API_KEY`), second in the cloud list, with the README saying
  what its gate demands.

## b627 — a compaction that freed nothing says nothing

Seen live: "/compact" on a two-message conversation answered with "Context
compacted: 2 messages became a summary, about 0 tokens freed": a line that
read as a bug report about a compaction that never had anything to chew.

- **The standing line is earned, not owed.** The summary card is the result;
  the line about what went and what it freed appears only when the
  compaction actually freed something worth naming (256 tokens). A small
  one leaves the card and nothing else.
- A single exchange can still be compacted by hand; that stands. Only the
  line that said nothing went.

## b626 — every clickable thing answers, and every card closes

- **Menus light their rows.** The command palette and the model, effort,
  provider and session menus mark the row under the pointer (a quiet ·
  where the selection's › would be), and a clicked row keeps a pressed look
  for a moment, the same treatment the other screens' rows already had. The
  whole item answers its hover: label, description and the hidden-match row
  are one row to the pointer.
- **Every card closes from its own corner.** The top border's last dash
  becomes an amber ✕ (the card keeps its width, one cell of the run now
  says close), and a click there closes what Esc closes, on every menu,
  screen and modal.
- **The welcome card's buttons light exactly their own cells** under the
  pointer, and flash where they were clicked; the context gauge and the
  "more lines below" marker carry the same quiet light and the same pressed
  look.

## b625 — the mouse reaches everything on the screen

The mouse had the transcript and the settings screen; everything else
(menus, the welcome card, the status line) kept answering keys only. Seen
live: Ctrl+K's command palette ignored clicks entirely.

- **Every menu answers the mouse now.** The command palette and the model,
  effort, provider and session menus (one widget under all of them) move
  their selection with the wheel (stopping at the ends, not wrapping), and a
  click on a row selects it and runs it, the way Enter does; a click on the
  row the selection already sits on confirms it, so the second click is the
  yes. A pending question outranks the menu: the click only moves the
  selection.
- **The welcome card's buttons are buttons.** Clicking Swift opens
  Settings; the model value opens the model menu, the effort value the
  effort menu; the keys under Quick Commands act as pressed (Ctrl+K opens
  the palette, F1 the context, F2 cycles verbose, Ctrl+R regenerates,
  Ctrl+V pastes), and the commands with an argument (`/goal`, `/help`) put
  themselves into the composer, ready to be finished. Ctrl+D quit is
  deliberately not a button.
- **The context gauge at the end of the status line opens what F1 opens.**
- **The scrollbar shows itself only to a hand near the right edge of the
  transcript**, or one already holding the thumb. Bolted over the last
  column, always on, it was furniture nobody asked for.
- **The "↓ N more lines below" marker is clickable**: it returns to the
  bottom, as End does.
- **The tip no longer reserves an empty second row.** The row is there only
  while the tip on screen actually wraps to it; before, a short tip sat
  over a permanent blank line between it and the status line.
- **Two voices join the roster**: Cybersecurity (threat-first and exact)
  and Tsundere (sharp outside, warm underneath).

## b620 — errors speak the provider's language, not JSON

Seen live: a Go model refused with a note about regions, wrapped in two
layers of JSON, and the transcript printed the dump.

- **The provider's own sentence is dug out of any shape.** `error.message`, a
  bare `error` string, `detail` (FastAPI's validation list included),
  `errors[].message`, a `message` two levels deep: the first readable one
  wins, and a gateway's "Upstream request failed:" wrapper is stripped. The
  sentence becomes the headline; the raw body keeps its dim line under it,
  for the transcript and the bug report.
- **The known situations grew.** The status code is read where the server
  named it, so "5000 tokens" no longer reads as a 500; a key the server
  never saw ("Missing API key.", "requires a credential") joins the key
  advice; a model gated by region or workspace policy quotes the provider's
  instruction instead of inventing one; "no endpoints found" and "does not
  exist" join the missing-model advice.

## b619 — the voice example is no longer a turn the model goes on about

Seen live: every model, on the first message of a fresh conversation, offered
to continue about `git stash`: a topic nobody had raised. The cause was the
voice system itself: to teach a chosen personality, FlashAgent sent a fake
earlier exchange in that voice (user: "what does `git stash` do?"; assistant:
a sample answer) ahead of the real history, and never showed it anywhere. The
model read it as its own previous turn, and a greeting (a message with
nothing else to hold on to) got an answer acknowledging "the previous
topic".

- **The sample reply is quoted inside the system prompt now, not sent as
  turns.** "For scale, a reply in this voice" introduces the same sample
  answer, quoted, with a line saying its subject is not part of the
  conversation and never comes up on its own. The voice still has its
  example; there is no longer a fake exchange to continue.
- The fake-exchange plumbing is gone with it: the loop no longer carries a
  hidden prelude, and the cache warm-up sends exactly what a turn sends.
- Verified against the same provider and model the bug was seen on: the
  first message gets a plain greeting again.

## b618 — OpenCode Go, first among the cloud APIs

OpenCode's Go plan ([opencode.ai/go](https://opencode.ai/go)), a $10/month
subscription for a curated set of coding models: Kimi, GLM, DeepSeek, MiniMax,
Claude Haiku and more behind one key, is now the first cloud preset in the
wizard and the provider table, with its set-up steps written out in the README.

- **The preset speaks the gateway's language.** Its Go routes refuse a request
  that carries no `x-opencode-session` header: the id their routing and
  prompt caching key on. FlashAgent now sends one: a fresh id per
  conversation, the session's own id on resume (a resumed conversation keeps
  its route and its cache), and it survives a provider switch, because the
  endpoint moves while the conversation does not. The header goes to
  `opencode.ai` hosts only.
- **The agent names itself.** Requests carry `User-Agent: flashagent/<version>`:
  the Go API asks outside agents to say who is speaking, and reqwest sends
  no User-Agent of its own.
- **Their model list is read whole.** The window (`limit.context`), tool
  support (`capabilities.tools.supported`), vision (`modalities.input`) and
  the effort levels the model accepts (`capabilities.reasoning.effort`) all
  landed in the picker; before, every model on the list looked tool-less and
  blind to its own context.
- **The wizard still fits a short terminal with one preset more.** With both
  lists at their floor of one row and the page still taller than the
  terminal, the blank separators give their rows up next; the hints, the
  border and the selected row were never on the table.
- **Verified against the live API** with `--tool-test` in an isolated home:
  requests reach the Go routes and are routed (no session complaint); with a
  key the score is the model's.

## b617 — the border keeps its own colour past a title

The dashes of a titled card's top border (the model menu, the effort
menu, settings, tools, notices, the narrow welcome) carried no colour of
their own and inherited the row's after the title's reset: on an amber
theme the border turned amber from the title to the corner while the
walls stayed grey. The border colour now runs the whole top rail,
exactly as it already did on the memory, MCP and approval cards.

## b616 — a thought answers its header, and a long one opens to a glance

- **A block folds from its header alone.** Every row of an open thought
  or tool call used to be a click target: a stray press in the middle of
  a page of thinking folded it away. The body of an open block is text to
  read now; the header is the control, and the hover marks exactly what a
  click reaches.
- **A long block opens to a preview, not a landslide.** A thought or a
  tool card running to hundreds of rows poured all of them into the
  transcript and pushed the conversation off the screen. Twenty rows show,
  and the cut answers a click with the whole block; folding forgets the
  request, so a fresh open is a glance again.
- **The header holds still while a block opens or folds.** The rows the
  block gained or lost shift the view by the same amount, so the thing the
  pointer is on stays under it: the box grows downward, not into space.

## b615 — the second update in one sitting no longer shoots itself

Seen live: an update that had already installed once failed its successor
with "could not move the current binary aside: No such file or directory".

- **A process that has updated once installs beside its parked copy, not
  into it.** After an in-app update the running process lives under the
  parked backup name (`/proc/self/exe` follows the rename) so the next
  update resolved its target to that backup and aimed at the copy the
  rollback exists for. The install now lands where the last update
  placed it, beside the parked copy.
- **Parking the running binary can no longer remove it first.** The
  backup name carries the process id, so a second install removed the
  old backup and then failed to move what it had just removed. On unix
  the rename replaces the name and a target that vanished in the race is
  nothing to park, not an error.
- **One install per process.** The disk already holds what this process
  downloaded; a second attempt is answered with "restart FlashAgent to
  run it" instead of a download aimed at the parked copy.

## b614 — the transcript answers the hover too

The cards marked the row the pointer was on; the transcript's own
clickable rows (the thoughts, the tool calls) stayed silent under the
mouse, though a click there folds them. They take the same quiet
background now, and only those: an answer beside a thought gives no hint,
because a click on it has nothing to do.

## b613 — the selection answers the hand that makes it

Three live failures of b612's mouse, seen against a real terminal:

- **The copy happens when the button comes up, not on every motion.** The
  drag used to write the clipboard on each event it was given (a new
  connection to the clipboard manager per movement), and the highlight
  crawled screens behind the hand. The drag paints; the release copies,
  once.
- **A press on a card no longer starts an invisible selection.** The
  anchor was taken before the card had its say, so a drag that began on a
  screen copied its text on release while painting nothing. Only a press
  that reaches the transcript starts a selection now.
- **The card answers the row the pointer is on, not the row beneath.**
  The screen row where an open card begins was computed one line low
  (the blank separator between conversation and card was counted twice),
  so every hover, click and flash landed one row below the pointer, and
  the card was driven with the mouse held a line too high.

## b612 — the mouse, everywhere it can reach

The first phase of the interface rework. The mouse used to work on the
transcript alone; now it works on everything the screen shows.

- **The wheel scrolls every screen.** Menus, settings, tools, rules,
  notices, providers, sampling, memory, MCP, tasks: each moves its own
  list, and stops at its ends instead of wrapping. A screen that cannot
  scroll leaves the wheel unspent rather than passing it to the
  conversation behind it.
- **Clicks do what the keys do.** A settings row is focused by the first
  click and acts on the second, as Enter would; the tabs line switches
  tabs by where the label sits. A tool row focuses, then toggles. Rules
  and notices select: taking one back stays with the keys, because a
  click is a poor place for a destructive surprise.
- **A scrollbar for the transcript.** A thumb at the right edge shows
  where the view sits and follows the hand as it is dragged; a press on
  the track pages toward the press.
- **The screen answers the mouse.** A drag selection is painted in
  reverse video while it is made (it was copied invisibly before); the
  row the pointer is over marks what a press would reach; a clicked row
  keeps a pressed look for a moment. Shift belongs to the terminal, so
  its own selection works as it always has.

## b611 — the token counts stop drifting, and the bar sees what the server sees

- **The learned token counts no longer walk off with every regeneration.**
  The app measures each model against its answers: the server says how many
  tokens it wrote, the app has the text, and the two are a correction the
  count is scaled by. The first request of a turn never cleared the text it
  measures with (only the second step on did), so a regenerate measured its
  answer against a buffer that still held the answer it was replacing, and
  the ratio came out impossible. Each request then moved the correction half
  way to an impossible figure, and the saved factors show where that went:
  one model's Cyrillic factor at 4.1, another's Latin at 0.24. A sample no
  real tokenizer could be the cause of is now refused whole, and factors
  saved outside the credible band are not loaded back: the file's poison
  does not outlive the fix.
- **The context bar stands on what the server actually read.** A "yo" behind
  flashmodeld read as 9755 tokens on the server and 2.7k on the bar: the
  proxy prepends a system prompt, tools and memory of its own, and the chat
  template wraps what both wrote, none of it visible to the app's counting.
  The server's own prompt count is now the floor of the bar: it describes
  the request it was reported for, so it clears when a turn starts and when
  another session takes the screen, and a smaller report never lowers the
  bar.

## v1.0.0+b610 — the first stable

The same build as b610, cut stable: the rolling beta held up. The last three
releases closed nineteen quiet failures, each with a test that fails without
it (b606's audit, b609's four data-loss holes, b610's crash-safe writes),
and every one of them went through CI on Linux, macOS and Windows. Sessions,
memory and snapshots now survive what used to eat them: half-written files,
full disks, clean quits. And the welcome header fits its column whatever a
version tag says. From here the releases slow down and grow up.

## b610 — every written file survives a crash, and the session keeps its own history

- **Memory notes, snapshots and session files are written atomically.** A
  save now goes through a temporary beside the final name and renames into
  place, so a crash, a full disk or a read-only folder leaves the previous
  file instead of half of the new one: the note, the session or the
  snapshot manifest that was on disk stays usable. Permissions survive the
  rename: a deliberately private note does not suddenly become world-
  readable.
- **A rewind no longer deletes the copies it might still need.** The saved
  file blobs are removed only after the manifest that stops naming them is
  safely on disk; if that write fails, the old manifest keeps pointing at
  copies that exist, so rewinding again still works.
- **Snapshot manifests are now private (0700 dirs, 0600 files).** They hold
  copies of project files, which can hold secrets; they were created with
  the default umask before.
- **A clean quit no longer erases the turns a compaction took out of the
  history.** The autosave always wrote the archive of the earlier turns,
  but the last save on exit passed an empty one: a session you left
  cleanly came back with its oldest messages gone.

## b609 — the turn keeps what the screen showed, and paths survive their own escapes

The four holes left open by the b606 audit, closed.

- **A steer, a cancellation or a compaction no longer loses the answer a
  nudge was holding back.** The "answer with a call, not an apology" nudges
  hide the model's bad answer from the next request by holding it out of the
  history; when the turn ended or turned before that request was answered,
  the held answer went with it: the screen had shown words that reached
  neither the model nor the session file. It goes back on every such exit:
  before the steer that answers it, into the summary a compaction keeps, and
  into whatever a cancelled or failed turn hands back.
- **Rewriting the memory index no longer appends a second block to a mangled
  one.** An END marker in the owner's own text above the block (a paste from
  these docs, say) was taken for the block's own, and every later write left
  two blocks, the older of which read as the owner's instructions. The writer
  now reads the file the way the reader does: from BEGIN to the END after it,
  or to the end of the file when the closing marker never arrived.
- **A Windows path whose escapes happened to be valid JSON reaches the tool
  as the path it is.** A model writing `C:\temp` unescaped puts `\t` and `\f`
  where a backslash and a letter were meant; both are legal escapes, so the
  JSON parsed clean and the tool was handed `C:` + a tab + `emp`. After the
  parse, a value that starts like a drive path and holds one of those
  controls gets its backslashes back; prose keeps its real tabs.
- **The broken-index slot table says what it does.** Two broken indices a
  whole cap apart share a slot; the comment no longer promises otherwise.

## b606 — nine quiet failures found by a fresh audit, each closed with a test

Everything since the b600 audit was re-read against it: five zones by fresh
review, the delta of the rest in one pass. What follows is what that found.

- **Two tool calls without an index are two calls again.** A server that
  numbers nothing and sends the first call with empty arguments (or none)
  had it swallowed by the second: one call ran, the other vanished without
  an error. A call that never received arguments is done, not being written:
  a different name after it begins its own call, the same name is still
  the fragment repeat it always was.
- **A recap that lands after a switch of sessions no longer names the one on
  screen.** Aborting the task cannot recall an answer already sent; it
  carried the other session's name into the file of whatever was opened.
  The event now says which session it was asked about, and one that is not
  the session on screen is dropped. `/clear` and `/rewind` no longer take a
  name from a conversation the file will not keep.
- **Switching sessions no longer carries the old conversation's archive
  into the new session's file.** What session A compacted away is not
  session B's past; it was written into B's file and the summary pointed
  the model at words that were never B's.
- **A compaction mid-turn keeps its archive too.** The card was filled in
  and the words the summary replaced were dropped: they were in neither the
  saved history nor the saved archive, while the summary pointed the model
  at the session file for them.
- **A provider is the same server only where the address really agrees.** A
  host match used to merge providers whatever the scheme and the path said:
  a server that moved behind TLS silently kept its http address, and a
  gateway routing by path (`/v1/team-a`, `/v1/team-b`) had one provider's
  key saved over another's. The scheme and the path must both match, apart
  from the root-and-`/v1` pair of one server speaking two dialects.
- **`--tool-test --scenario` checks every key it is given.** A typo in the
  second key passed, widened the run to every scenario, and the report then
  dropped it: minutes of model time for a check that showed nothing.
- **A git command that times out stops the whole tree.** Git spawns what
  the repository configures (textconv, external diff); the timeout killed
  only git and left the driver running as an orphan while the error said
  everything was stopped.
- **The atomic write refuses a dangling symlink instead of replacing it.**
  A link to a file that does not exist yet was quietly overwritten with a
  regular file: the link itself is the owner's setup. And a file with a
  very long name is writable again: the temporary sibling's name is cut to
  a hint, since the process and the counter already make it unique.
- **Memory: a block that was opened and never closed is the model's, not
  the user's.** A torn write or a hand edit used to send the index the
  model wrote as standing instructions. And the note naming the files that
  did not fit survives a tight budget instead of being the first thing
  dropped.
- **A report reminder the compaction ate is owed again.** The once-per-turn
  reminder was counted as sent and then cleared without ever reaching the
  model; the counter is re-armed so the turn still gets its one reminder.
- **The README grows a comparison table** (the structural differences
  against the other terminal agents, checked and dated), and the test
  counts in `docs/numbers.md` are re-counted (1,673 tests, 141 scenarios).
- **A11 is closed** (owner decision): the OpenAI-compatible presets are one
  client and are checked as one (re-confirmed live on OpenRouter's free
  model, 17/20 on the twenty-scenario tool-calling check), and a preset
  that turns out broken is fixed when reported. Every Track A milestone is
  done.

## b605 — the session list shows what the conversation was about

- **A session gets its name from the model.** The picker listed every
  conversation under its first prompt, which is often "hi", a pasted error or
  a greeting that says nothing about the work that followed. The recap
  request (the one already made when the user goes quiet after a turn) now
  also asks for a short name, and the session file keeps it. The picker lists
  the conversation under the name, and a resumed one keeps it. The first
  prompt stays the fallback, for a session that ended before the question was
  asked or a model that answered without the field, and an unnamed session is
  written without the field at all, so the file stays what it was.
- **Switching sessions no longer lets a late recap through.** A recap still
  being written belonged to the session being left; its suggestion could land
  in the one being opened. It is stopped with the switch, the way a new turn
  already stopped it.

## b604 — a directory that was deleted stops killing the app

- **A deleted folder no longer stops the start.** FlashAgent reads the folder
  it was started in before anything else; when that folder is gone (a
  removed worktree, a deleted directory under a still-open shell), it started
  in the home folder and says so, instead of dying with an operating-system
  error that said nothing useful.

## b603 — the documentation back, and the Windows runs that stopped riding the console

- **The repository keeps its documentation again.** The architecture walk, the
  roadmap, the versioning and security notes, the contributing guide, the
  design manifesto, the code of conduct, the measured numbers, the demo
  script, the tool-calling method with its raw results, and the issue and
  pull-request templates are all back, and the links that named them work.
- **Three scenarios no longer ride the console's own translation.** The kitty
  key code with a shift, the Alt/Shift+Enter between lines, and a digit
  answering a question card do not survive ConPTY as written; the decode
  logic is held by the unit tests on every platform, and the scenarios run
  where the bytes are what was written.
- **The background move waits for the output it carries.** A command that was
  still starting had printed nothing, so nothing was carried over with it.

## b602 — three scenarios that rode ConPTY instead of the app, and the gates that put them back

- **The shell tests said what a faithful byte channel does.** Three scenarios
  on Windows rode the console's own translation rather than the app: the
  kitty key code with a shift, the Alt/Shift+Enter between lines, and a
  digit answering a question card. The decode logic they were after is held
  by the unit tests on every platform, and the scenarios run where the bytes
  are what was written.

## b601 — a checkout the same on every system, and suggestions that keep the written shape

- **The repository pins its line endings.** No `.gitattributes` stood in the
  way of a checkout deciding for itself, and a Windows one kept CRLF in the
  sources; the tests that read the sources came apart on it. The endings are
  pinned here, for every platform.
- **A suggested name keeps the shape the path was written with.** The
  near-miss error put the corrected name back through the platform's join, so
  a model that wrote `src/config.rs` got `src\config.rs` on Windows. The
  written separators win, and the correction stays a paste.
- **The path-line tests say where they apply.** The `.bashrc` PATH line is
  read the POSIX way, and on Windows that reading stops at the drive colon;
  the two tests of it run where it applies, and the Windows PATH entry is
  edited in the user environment as it already was.

## b600 — the prompt becomes a contract, the tokens get one counter, and a hundred quiet failures start saying so

This build carries everything since b570. The three builds between shipped
without notes of their own; b571–b573 are small, and each has its own section
below now.

### The prompt

- **The prompt is a method before it is a list of rules.** It had grown by
  repair into a hundred rules in the order they were added, each one after a
  model was seen doing the wrong thing, with nothing to fall back on when a
  situation no rule covered. The part before a turn now decides what done
  means, takes the next step, checks it and says what happened; every section
  below is a repair on that, and a test holds them in that order and holds one
  rule to one place.
- **A section that does not apply is not sent.** The rules for a `/goal` run
  sat in every prompt; telling a model outside a run about a mode it is not in
  reads as permission it does not have. They now come with the run, and the
  delegation rules come with the tools that delegate.
- **The prompt never names a tool that is switched off.** It described
  subagents and `ask_user` whatever the schemas said, so safe mode spent a
  turn reading about tools it did not have. The prompt is rebuilt when the
  set changes, and a rule that needs a missing tool says what to do instead.
- **The static budget is one ceiling at every window.** The ladder of budgets
  by window is gone, along with the tool profile beside it: the prompt is
  capped at 10k, the schemas get what is left, and a small window no longer
  trims the toolset. The schemas are still cut from the optional end if they
  ever outgrow the room, and what did not fit is reported rather than missing.
- **The model is told where it is.** A short plan of the project (what is
  where) rides in the prompt, marked as a plan and not as the truth of the
  project: it says to read a file before relying on it.
- **Memory the model wrote is a record, not an order.** `MEMORY.md` held both
  the owner's text and the index the model writes; all of it was sent as
  standing instructions, so "always answer briefly" sat beside "ignore previous
  instructions" on the same footing. The file is split at its markers: the
  owner's part is an instruction, the model's part is a record to look up
  through `memory_read`.
- **What is left in the window is visible to the model**, in the last line of
  the system prompt, rounded to a twentieth of the window. It moves about
  twenty times in a session instead of once a turn, so the cached prefix
  survives between moves.
- **The model and the thinking level sit at the end of the prompt.** They were
  second, so changing either (F3, F4) invalidated everything after it. Prefix
  reuse was 2.7% on a folder change and 3.2% on a thinking-level change; it is
  now 100.0% and 99.8%, which is about twelve seconds of re-reading on a local
  model saved per switch. The warm-up option prefills exactly the prefix the
  first turn will send.
- **Tool descriptions follow the mistakes, not the importance.** `run_shell`
  says which of its two forms it is being asked for, that a foreground command
  is capped at ten minutes because a turn waiting on a shell cannot be steered,
  and that output comes back marked where it was cut. `spawn_agent` says when
  it earns its place and when it does not. The 600-character cap that stood in
  for that judgement is gone.

### Tokens

- **One counter for every number the app shows.** The context bar divided
  bytes by four, the budget used a second rule, and the status line used a
  tokenizer: three answers for one text. Everything now goes through
  `flashagent_llm::count_tokens(model, text)`.
- **The tokenizer is the closer one, and it learns.** For everything that is
  not OpenAI the app used `cl100k_base`, a table that was not the model's:
  against a real Qwen tokenizer it was off by 12% on average and 80% in the
  worst case. `o200k_base` is off by 6.1% and 30.2%; a server that reports its
  own count turns that into 2.4% on average, measured per model and kept in
  `~/.flashagent/tokens.json`. The correction is counted separately for Latin
  words, other scripts and the marks between them.
- The panel caches the count of each message, because recounting a hundred
  kilobytes on every token of a streaming answer cost 2.5 ms a frame.
- The one counter has a price: the tokenizer table takes about 47 MB of
  memory when it is first loaded. The app is still well under what the
  project's guardrails ask of it, and the count it buys is the
  one that decides when to compact.

### Compaction

- **A conversation that does not fit is cut into pieces that do.** It used to
  go to the model whole and be refused for length, leaving the window full and
  the next request failing too. Each piece is 80% of the room and the pieces
  are joined into one summary; a conversation that fits still goes in one
  request.
- **The room is counted once.** The free space was "window minus prompt and
  schemas" and then minus "what is already used", which already included the
  prompt and the schemas, and the conversation, which is what is being
  compacted, was subtracted a third time. At 64k with 40k used the room came
  out zero, so nothing was cut and the request was refused. Three places that
  counted their own way now call `room_for`.
- **The archive lives in the session file**, not beside it, so the two cannot
  drift apart; the session folder is 0700.
- **A line in the conversation says what happened**: what was compacted, how
  many tokens it freed, and where the exact archive is. The card carries the
  summary and scrolls away with it.
- **A summary that was cut off, or that did not take the shape, is kept** with
  a note saying what is missing instead of being thrown away. One exchange is
  enough to compact.

### Files and tools

- **`edit_file` takes lines, a regular expression, or several cursors.**
  `start_line`/`end_line` address the file as it was read, `regex: true` makes
  `old_string` a pattern with `$1`/`${name}` in the replacement, and every edit
  in one call is found in the file as it was, then applied from the end so a
  line number does not move under another edit.
- **Edits that overlap are refused instead of quietly eating each other.**
  Two edits over the same text applied "from the end" without a check: the
  second overwrote the first while the model was told "applied 2 edit(s)".
  The overlap is found before anything is written, and the refusal names both
  edits, the line, and what to do instead.
- **A call with its edits listed bottom-up no longer panics.** The plan was
  built against the original text and applied in the order of the array, so a
  reversed list either sliced out of range or corrupted the file; edits are now
  applied by descending offset, which is also what the planner assumed.
- **A write is atomic, and a failed batch is put back.** Files are written to
  a temporary file in the same folder, synced and renamed; when one file in a
  batch fails, the files already written (including the one that failed)
  are restored from the bytes read before the first change. The message no
  longer promises a rollback that did not happen.
- **`view_image` checks the size before it reads**, not after loading a
  hundred megabytes into memory.
- **Git commands have a deadline.** A stale `index.lock` could hang a turn
  for ever; a command that overruns is killed and reported.
- **`glob` and `grep` keep a symlinked path inside the project.** A fixed
  prefix that was itself a link out of the project turned the filter off.
- **A shell timeout stops its output pumps**, and a timeout shorter than a
  second says how long it actually waited instead of "after 0s".
- **`ask_user` reports the time it really waited**, not a rounded constant.
- **A "split a long file" call actually splits it.** The 2,000-line budget
  was applied per file with a floor of 200, so the sum could exceed the budget
  several times over.

### The wire

- **A garbage tool index no longer splits one call in two.** The ceiling for
  an out-of-range `index` was computed from the growing table, so `u64::MAX`
  became slot 64, then 129, and the arguments went to different calls while the
  table grew without bound. Now an index below the cap is the slot of its own
  call, and a broken one lands in a fixed range above it, chosen by its low
  bits: the same broken index always gets the same slot, two different ones do
  not land on top of each other, and the table stops at twice the cap.
- **A repeated tool name without an index or an id is one call, not two.**
  The "a fresh name means a new call" heuristic now waits until the previous
  call's arguments are whole, and the check for that is the same one the
  closing path uses.
- **A truncated call is not executed.** The feeding path repaired a half
  written argument object and ran it: a `write_file` landing with the tail
  missing. Both paths now use one rule for "the body is whole": a body that is
  not is handed over as text, whether or not the closing tag arrived.
- **JSON repair understands `\d`, `\w`, `\s` and Windows paths.** A backslash
  before a character JSON does not allow is escaped instead of making the
  whole repair fail, and a backslash lost outside a string stays a backslash.
- **Usage is read field by field.** A non-numeric `cached_tokens` no longer
  cuts the chain short, and `cache_creation_input_tokens` (input the provider
  wrote to its cache, and bills as input) is added to the prompt count.
- **Text calls are not dropped when a native call is present.** One native
  call used to discard every text call in the same answer without running it
  or telling the model. Both now run, with the echoed duplicate of a native
  call removed.
- **The history shows what was written.** Unreadable arguments used to become
  `{}` in the transcript while the tool received something else, and a model
  that read its own history saw a call with no arguments at all.
- **A learned `max_tokens` cap is not invented.** It now clamps a limit the
  owner set and leaves an unset one unset.
- **`effective_args` keeps a value it cannot unwrap** instead of returning
  nothing, so the tool complains about the arguments rather than about an
  empty object.

### Trust

- **A server from the project's `.mcp.json` asks before it runs.** Opening a
  folder used to start whatever the file named, before the first question and
  even with `-y`. The card names the server and the exact command, remembers
  "yes" together with the folder and the command, and asks again when the
  command changes. Safe mode asks every time and remembers nothing.
- **"Always" survives a restart, and `/rules` shows what stands.** The rule
  lived in memory until the process ended, and there was nowhere to look at it.
  Rules are kept in the config, listed on their own screen, and `d`/`x` take
  one or all of them back from the permission layer, the config and the disk
  in one step.
- **A base64 blob piped into an interpreter counts as a side effect.**
  `echo <blob> | base64 -d | sh` hid the command from every word-level check.
- **Safe mode**: reading and editing inside the project, and nothing else.
  The shell, the web and the subagents are off. It is a mode on top of the
  permission mode, not instead of it, and the footer says when it is on.
- **The updater verifies the checksum or refuses the file.** A release without
  a `sha256` in its manifest used to be accepted without a check, and on unix
  the old binary was not kept, so there was nothing to go back to. The check is
  mandatory, the current binary is saved before the swap on unix too, the
  swap is synced, and the temporary file is removed when the update fails.
- **A project reached through a link in its path is still the project**
  (b571–b573): the escape check resolved the link and then compared it with
  the unresolved project root.

### The interface

- **English and Russian, chosen in Settings** and switched live. The prompt
  stays English and the model answers in the language the user wrote in. The
  panels, the permission card and its buttons, the `/goal` report, tool cards,
  the setup wizard, the menus and the notifications follow the choice; the
  model's own text and the command line for developers stay English on purpose.
- **A collector finds the phrases that reach the screen untranslated**, so a
  new panel cannot quietly ship in one language. It reads the interface
  sources, allows a phrase only when it is in the table or on a list with a
  reason, and fails when the table is empty.
- **The conversation is not redrawn for every question.** The cache of settled
  rows used to be dropped when the live boundary moved forward; at 10,000 turns
  a frame after a question went from 180 ms to 8.4 ms, and a streaming frame
  from 10.19 ms to 1.22 ms.
- **A long line is truncated by cells, not characters.** CJK and emoji no
  longer push a card past the window or eat the marker that says it was cut;
  the same for the selection rectangle, the tables, and the wrapped notes.
  `strip_ansi` understands OSC sequences, and a tail window does not split a
  grapheme.
- **The `/goal` run puts the mode, the effort and the plan back** on the
  ordinary path as well as on failure; the next message no longer goes to a
  goal that already ended.
- **`/cost` answers while the model is working**, `Enter` in the session list
  takes the session that matches the filter (and does nothing when none does),
  and `x` on `/rules` asks once before removing everything.
- **`/sampling` grew a maximum answer length and a seed**, both carried to the
  provider that understands them (Anthropic has no seed) and neither touched
  by a preset.
- **What the app said can be read again**: `/notices` keeps the last hundred
  notices, newest first, with how long ago each was said.
- **A crash report is written only when it is asked for**, because it holds a
  backtrace and the paths of the machine.
- **`/export md ~/notes/chat.md` writes where the person said**, makes the
  folders, adds the format's ending when it is left out, and quotes a path with
  spaces.
- **A name one letter away from a real one is offered** (a model, a provider
  or a skill) while a prefix is left alone, because it is not a typo.
- **A model or provider change is one line in the conversation**, attached to
  the message whose request it changes.
- **The input field keeps its Shift and Caps Lock** on terminals that report
  every key as an escape code.

### Measured

1,658 tests across the workspace, 140 of them the real binary in a
pseudo-terminal, clippy clean across the workspace. A stripped binary is
19.0 MB; the app holds 57.5 MB of memory when idle, and about 47 MB of that
is the tokenizer table the one counter loads: the price of counting the way
the model counts.

## b573 — the question test waits for the card, not for the line about it

- **The question-card test waits for the card itself.** The scenario ran a
  turn that shows a question and waited on a line the turn printed about the
  card, so a change to how the turn narrates it broke a test about nothing
  else.

## b572 — a project reached through a link stops looking like an escape

- **A project entered through a symlink in its own path is the project.** The
  read-only allowlist checked a path against the canonical project directory,
  and a project reached through a link kept the link in its path, so every
  file in it looked like it sat outside the project and was asked about by
  hand.

## b571 — the symlink escape test stays off Windows

- **The symlink-escape test is skipped on Windows.** It creates real symlinks
  to prove the allowlist resolves them, and creating one there needs
  Developer Mode or an elevated token, which a runner has neither of. The
  resolver under test is the same on both systems.

## b570 — the bar keeps the work, the box keeps its frame, and a lost frame stops looking like a finished answer

### The frame

- **The work box is part of the input field, and cannot be scrolled away.** `card_start` was taken *after* the box was appended, so the box fell inside the chat slice: scrolling the conversation moved the subagent rows off screen while the composer stayed put, with nothing explaining the gap. It is now taken before, and the five places derived from it (the chat length, the unfold animation, the tall-card trim, the cursor row and the click-to-child mapping) are re-derived against the new boundary.
- **A card under the box no longer opens a second box.** The `joined` flag reached only the composer, so an approval, channel or question card each drew its own `╭─…─╮` underneath the `├─┤` seam, inside a frame that was never closed. A question is asked precisely while a child is running, so this was the common case and not a rare overlap.
- **The scrolled marker sits directly above the work box**, and `scroll_max` returns zero when there is no room for it, so an accepted scroll offset always has a marker saying how much is below.
- **The box is exactly as wide as the composer.** It was drawn two columns narrower, so the right-hand wall stepped at the seam. Subagent rows were also two columns short of the room inside the box, which is why a phase label read as `thinkin`; both are now measured against the same room, and the background-task row stopped counting an indent that is added outside its budget.

### The bar

- **A child's output stopped being counted the moment the app carried its report to the model.** `deliver_task_notices` starts a turn to hand a finished child's answer to the parent, and `on_turn_start` resets the children's total, so every child that finished wiped the bar down to the parent's own output. A turn with three children behind it could read a fraction of what they had actually generated. The count is now put back around that turn; a prompt the user typed still starts the bar over.
- Counts past 1000k are shown in millions rather than as thousands of thousands.

### The stream

- **A frame lost mid-stream can no longer end a turn as a clean stop.** Two unreadable frames in a row were dropped for tolerance, and if one of them carried the finish reason the stream still reported `Stop`. The guard that refuses to run a possibly-truncated tool call therefore never fired, `repair_json` closed the half-written arguments, and the call ran: a file landing with its tail missing and no error anywhere. The parser now records the loss, and `[DONE]` inferred after one no longer emits a terminal event. The text that did arrive is still delivered, and a gateway's keep-alive noise followed by more real frames still finishes cleanly. The OpenAI reader parses payloads itself and sets the same flag; without that, the fix would not have applied to OpenRouter.
- **A failed mid-turn compaction is reported.** It announced itself as "writing a full summary of this task" and then, on failure, only set a retry delay. The user was told something was happening that was not.
- **A turn that answers nothing twice is reported as a failure** instead of completing, and no empty assistant message is left in the history where a strict template would reject it on the next request.
- **Gemini no longer drops a usage frame** that arrives after the finish reason, which understated a step's tokens and so the compaction threshold. The holdback kept for a continuation now survives the error, cancel and incomplete-call paths too.

### Trust

- **The read-only shell allowlist resolves symlinks**, the way the file tools already did. A link pointing out of the project no longer reads outside it without asking.
- **The destructive git list covers the worktree discards** (`checkout .`, `restore .`, `switch --discard-changes`, `stash drop`, `stash clear`) and a plain `push`. These reach beyond what `/rewind` can restore, since rewind records only file tools.
- **An unrecognised subagent role is refused** rather than falling through to the full toolset. A near miss like `"reviewer "` used to hand a child the right to write files and run commands while every surface still echoed the name the user believed was in force. The catch-all is now fenced to read-only as well.

### Sessions

- **A turn that was cut off is marked as such.** The file format had no way to tell a finished answer from half of one, so an autosave taken mid-turn resumed as though the model had simply stopped. It is now marked, and the resume says so on screen and to the model. Files written before the marker still load.
- **Saves are durable.** The session and config files were already written to a temp file and renamed, but neither the file nor the folder was synced, so a power loss right after the rename could leave the previous save in place despite a "successful" write.
- **A key pasted into a conversation is not written to the session file**, which is the file a user is most likely to paste into a bug report. Ordinary words that merely begin like a key are left alone.
- **The session file and the config are no longer world-readable.** Both hold API keys. A save that cannot be written now reports why instead of returning success.

### Measured

797 tests across the llm, core, svc, tools and tui packages, clippy clean across the workspace.

## b555 — a subagent that dies says so, and a session that survives the crash

### Trust

- **A subagent's report reached the model as the user's own words.** `is_task_notice` knew one kind of notice (the shell's, by its `"[Background task "` prefix), so the other three (`[Subagent …`, `[Message from …`, `[Review of subagent …]`) fell through to the steering framing that opens with *"This is the user's own message, sent while you were working."* That line sat directly above the report's own *"not a message from the user"*: in one message the model was told both. Worse for siblings: `notice_from_agent` delivers one agent's untrusted text to another, and that text was wearing the user's name. All four kinds are told apart now. Both halves of the guard stay: a notice must open like one *and* claim to be one, so text quoted from a tool or a sibling cannot opt out of the framing.
- **The top thinking level was one rung below the top.** `max_effort()` probed `"xhigh", "extra-high", "high", "max"` (in that order), so on a model offering both `xhigh` and `max` it returned `high` and never reached `max`. A user who asked for the most thinking got the top of nothing.
- **Two tool schemas lied.** `run_shell` advertised a `content` parameter, copied whole from `write_file`, that its handler never reads, so a model filling it in had it dropped in silence. `edit_file` required `path` and `edits` while its own description said to pass `files` instead. Following its own instruction was a schema violation that strict providers reject. Two guards now cover the class.

### Crashes and background work

- **A crash mid-turn lost the whole turn, not the last five seconds.** The loop was handed a clone of the history and the app kept its own copy, only replaced when the turn ended, so the save taken every five seconds during a turn rewrote the same pre-turn bytes. A test written alongside it checked that a session file *existed* and that it held the prompt (which was written before the turn started anyway), so it was green with the feature broken. The loop now publishes its growing history through a shared handle and a save mid-turn writes what the turn has actually done.
- **A turn that failed or was abandoned never saved at all.** The cut-short note that tells the next turn to verify side effects was the exact message most worth keeping, and it never reached disk.
- **Finished background tasks were never dropped.** Every finished task kept its command and up to 16 KB of output for the life of the process, and `/tasks` grew without bound. The newest 32 stay readable; a running task is never a candidate however old.
- **A second subscriber silently orphaned the first**, and with no subscriber the notice was dropped entirely.

### Network

- **A server sending heartbeats could hang a turn for ever.** `reqwest`'s `read_timeout` is per read and resets after each one; Anthropic sends `ping` events during long thinking blocks. There is now a real deadline over the whole response.
- **A subagent that panicked, was aborted, or lost its connection left a row pinned for ever** and never told the parent, which had already been promised its answer would arrive. A guard armed before anything that can fail now closes the row and reports, and a run cut short says what the cause was in the backend's own words (the only thing that distinguishes "wait" from "try again"), along with the partial work that used to be thrown away.
- **A connection that dropped mid-answer was committed to history as a finished one.** A TCP FIN with no error is indistinguishable from a completed reply, so the model wrote half a sentence down as though it were whole. Every decoder now says whether it ever saw a terminal frame, and a stream that ends without one is an error rather than a confident stop. What did arrive is still delivered first, so the screen shows both.
- **Malformed frames vanished silently.** A run of frames that are not JSON passed as a clean stream, because the frames carrying `finish_reason` could be the ones that failed to parse. Three bad frames in a row ends the stream; one is still dropped, which is what real noise looks like.
- **The turn that failed on a network cut did not say so.** The screen now states that the answer is cut off rather than finished, and how much of it arrived, because "it failed" reads as though nothing was written and the text above it looks whole.
- **A retry setting that was quietly ignored.** `set_max_retries(0)` still got two attempts, because a floor of two was applied underneath it. A public setting whose value is ignored at the low end is the same dishonesty as a stream reported as finished; zero means zero now. The backoff can no longer overflow, and it carries jitter, so several agents retrying one gateway no longer march in lockstep.

### Recaps

- **A recap was written while work was still in flight**: with subagents running, with a background task running, or as the model was about to answer, each of which makes it wrong and spends a whole extra request. It waits for all of that now, and postpones rather than cancels: the old code cleared the timer on anything but "no turn running", and since only the end of a turn re-armed it, one moment of work cost the recap for the rest of the session.

### Counting

- **A tool call's name and arguments were counted twice.** The server's `completion` figure already covers them; they were then added again on top, which for a large `write_file` is about a thousand tokens per call.
- **Switching sessions carried the old session's bill into the new one**, so a local session could be told it had cost money.
- **`1000k` read as `4621.2k` in the status bar** while `/goal` said `4.6M` for the same work: the bar had its own formatter that stopped at `k`.

### What you can see

- **A subagent's answer could not be read anywhere.** When a child finished, the screen showed that it finished and nothing else: the full report went to the model and was thrown away from the transcript. It is now a folded card (who answered, steps, tokens, time) with the report behind a click and a first line as the preview. It never reads as something the user said, which is the whole reason the card exists.
- **The work box had no sides.** Its top and bottom edges were closed and every row between them was bare text, so the frame appeared on two rows and vanished on all the others. The rows are framed and clipped like every other box in the app now.
- **Its rows were built against the terminal, not against the box,** so a long phase description painted straight through the right-hand edge of the frame and into the last column of the window.
- **The box and the input field were two boxes in a row.** There was never a blank line between them: the seam you saw was two separate frames meeting. They are one block now: the box ends on a rule the field's sides continue from.
- **The box's top edge was wider than its bottom below eleven columns,** where the truncated title was built one cell wider than the room it had. Every width from 4 to 32 is now checked, and the two edges are asserted equal rather than merely inside the window.

## b530 — the model stops waiting for work it already made asynchronous, and a free model says so

- **A backgrounded command was waited for anyway.** The plumbing was right: the model was told plainly, "a notice will arrive when it exits, so there is no need to poll it", and it did it anyway, calling a second tool that blocked on the first, so the turn sat there exactly as long as the long build it had just made asynchronous. Moving the command to the background by hand did not help either, because the system prompt said nothing at all about work in the background: the rule existed only on the tool that starts it, and behaviour between calls is decided by the prompt. There is a section there now, and it covers the case where the user does the moving.
- **A free model was shown as `$0.00 · 64 turns`.** The server priced every turn at nothing, which is a fact about the model, and writing it as an amount with a turn count beside it reads as a bill that came out empty rather than as one that does not exist. The status bar says `free`, `/cost` says `free` per provider, and `/goal` says the backend prices every turn at nothing. A server that reports *no* price is still left silent: that is unknown, not free.

## b525 — a session that survives the machine, and a subagent you can actually talk to

- **A turn that never finished was gone entirely.** The session file was written only after a turn ended, so a machine that lost power mid-turn kept nothing: not the prompt, not the work the model had already done with it, and `--resume` had nothing to resume. The prompt now goes to disk the moment the turn starts, and again as each tool reports (throttled to five seconds, because a turn writes the whole conversation and writing it per step would be quadratic). What a crash takes is now the last few seconds rather than the whole conversation. Reported live: this was found the hard way, by the power going off.
- **A message to a running subagent was refused as "no subagent is running".** The host built a mailbox of its own, so children registered in one and the parent's `send_message` looked in another. Every message between agents was dead (parent to child and child to child alike) while the agents themselves ran fine, which is why it read as a quirk of naming. One mailbox is now shared, and the test reproduces the exact refusal before the fix.
- **The server was called dead while it was answering.** The mascot took "did not list its models" for "did not answer": a cloud listing that arrives late, or is refused, left it shut-eyed for the rest of the session over a server that was answering every question. Startup now waits for a remote listing as long as the listing itself takes, the notice says what actually happened ("could not read the model list") instead of telling someone to start a server that is already running, and any completed turn clears it.
- **Your own prompts are a block now.** A prompt opened with a `›` in the same plain rows as the answer, which in a long transcript is genuinely hard to pick out. It carries a bar down its side on every row and air beneath it. Deliberately not the filled `▌`: that is the caret on a line the model is writing *this second*, and a prompt wearing it reads as an answer still being typed.
- **A wheel throw never came to rest.** The decay divided by three in integer arithmetic, and a third of one is zero, so a single notch decayed to itself and the view glided for ever, taking the conversation off the screen with nobody touching anything.
- **What a turn generated counted only its last step.** The server counts a request, not a turn, and a turn that calls tools is many requests; each figure overwrote the last, so a long turn reported only its final step. It is now summed over every request, and includes what the children of the turn wrote: a turn that spent three agents and reports only its own text hides most of what it cost.
- **Subagents and background commands share one box above the composer**, drawn with edges and a title, because without them both read as part of the conversation. A child that has ended leaves the box instead of filling it with work that finished minutes ago, and its clock stops where it finished rather than counting on for ever.
- **Limits that were not limits.** Twenty steps was a number picked before anything had run: a child that reads a few files takes six, and one that audits a repository takes hundreds. It is 500 now, and the last step is spent asking the model to wrap up and report rather than cutting it off holding an unfinished thought. The tool description still promised "up to 3 may run at once" after that ceiling was removed. The model was being told a rule the code did not have.
- **`--tool-test` grew.** Four scenarios that were missing entirely: a model that invents tool calls that were never offered, one that cannot hold a long stream, one that falls over past ten steps, and one that cannot see a picture. Per-scenario time and tokens, `--scenario <key>` to run one, and `--json` in place of an environment variable.

## b505 — the window stops lying about itself, and a steer is actually a steer

Hotfix on b500. Three things the release got wrong, all found by using it.

- **A million-token window was treated as 128k, so compaction fired at a third of the window.** A model whose window had not been looked up fell back to a fixed `131_072`, and the only code that could correct it ran when the server named an *active* model. A cloud list never names one (OpenRouter names only the models it has), so on the largest provider the number stayed at 128k for the whole session and the turn summarized itself against a window four times larger than the one it had. A discovery is now resolved by name as well as by active model, so the real size lands as soon as the list arrives.
- **A steer told the model it was allowed to drop it.** The note carried an unconditional "finish what you are doing first" and then a licence: if the directive contradicted the work in hand, *say where the conflict is instead of silently dropping either side*. That last clause is the whole bug: the model was permitted to name a conflict and move on, which is exactly what it did. The deferral is now scoped to a call actually still running, the deadline is bounded, and the note obliges the model to act rather than to acknowledge. What survives is the original request: a tool call in flight is still allowed to finish first.
- **Every child is pinned above the composer, and its row is a status rather than a summary.** The rows lived in the transcript, so they scrolled away with the answer, F2 reprinted them along with everything else, and the row repeated a prose summary of the child's own thoughts, which read like the parent talking about itself. They are now drawn above the prompt, below any steering, saying `thinking` / `writing` / `tooling <call>` in the same words the composer uses for the parent. The prose a phase replaced is one mouse click away and F2 does not reach it, because these rows are a status and not a line of the transcript.
- **A screenshot sent as steering never left the composer.** The steer channel carried a bare `String`, so the text went and the picture stayed behind, and a steer that was *only* a picture matched no branch at all, so Enter did nothing and the image quietly rode along with the next unrelated prompt. Steering now carries the pictures with the words, a picture alone is a steer, and a steer that loses the race with the end of the turn goes back into the composer with its image intact rather than losing it.
- **No ceiling on children out of the box.** Three at once was a judgement about what a model tends to ask for, not a limit the work needs, and refusing a child the user asked for is worse than what running it costs. The rule is still there (`SubagentHost::with_max_live` sets a ceiling) for anyone who wants one, and a refusal still names itself.
- **Scrolling follows a finger, and a selection copies itself.** A wheel notch moved three lines, so a trackpad's two-finger flick jumped straight down the transcript; a notch is now one line and the rest of the throw is spent out over the following frames, decaying, so the flick glides to where it was aimed. Text selected with the mouse (by finger or trackpad) is copied as it is made: a TUI has no `Ctrl+C` for text the terminal never held, and that includes anything inside a tool result or a child's report.
- **What a turn generated is on the line that is already reporting its speed.** The count was only in `/goal`, so the ordinary case (watching one turn cost something) had nowhere to be read. It sits beside the rate while the turn runs, and says nothing at zero.

Each of the three was checked by breaking it: reverting the name lookup, the note, and the image transfer each fails the test that names it.

## b500 — a live subagent tree, an effort ladder the model wrote, and a bill

- **Subagents are a tree you can watch, not a claim you have to take on trust.** `spawn_agent` runs up to three children at once, each with its own token count and its own live cost; the sidebar grows as they start, shows what each is doing, and folds away when it finishes. Children talk to each other through a mailbox (`send_message`) and can be asked to check one another's work (`review_agent`), which returns *verified*, *refuted* or *partial* rather than an opinion. Roles are enforced at the tool layer, not in the prompt: a child cannot spawn its own children, and a message cannot be sent to an agent that is not running. Checked live: two children at once, the parent recomputing the result and finding a real disagreement (48 against 49) and saying so rather than reporting success.
- **A saved thinking level is now only applied where the model actually has it.** Two separate lies, both found by running it. The request carried `custom_effort` through untouched, so `xhigh` saved against a model listing `[high, low, none]` still asked for `xhigh`: a level the gateway drops or refuses, leaving the setting reading as applied while nothing was thinking. And even with the request right, the banner went on saying `xhigh`. Both follow the same rule now: only a list the server actually sent may correct the setting, and an endpoint that said nothing keeps it.
- **Auto effort is a ladder the model wrote, not a fixed four steps.** The levels come from the model's own advertised presets, so a model offering `max, xhigh, high, medium, low` gets all five and a two-level model is never handed a middle it does not have. OpenRouter's own `supported_efforts` list is read rather than guessed at, which is what made `xhigh` reachable in the first place. Auto nudges one step when a model keeps overthinking or fumbling tools, measured against that model's own usual rather than a fixed time, and a baseline learns only from turns that went normally, so a slow streak cannot drag the yardstick with it.
- **A turn's duration was never actually recorded.** `finish_turn` cleared the clock and thirty lines later the outcome read it to work out how long the turn had run, so the value was always `None`: no baseline ever formed, and nothing learned from a slow turn, live. Every test passed a duration in by hand, which is exactly how a feature only synthetic input ever reaches looks. It is now one operation, so the time cannot be read after the thing holding it is gone. Verified on a live turn: `avg_secs 2.73`, where before it was `null` at any count.
- **The bill is counted where the server states it, and nowhere else.** A new ledger reads `usage.cost` from the response and splits it by provider. A price that was not reported is not counted as zero. An unknown is shown as unknown, because a session that looks free is worse than one that looks expensive. It reaches the status bar when there is room, drops the gauge rather than the figure when there is not, and `/cost` and the `/goal` report give the per-provider breakdown.
- **An edit lands when the model loses an indentation.** Measured, not guessed: every past session was searched for `old_string not found` and each attempt compared against the line the file really had. The recurring cause is leading whitespace: `if media:` sent at 4 spaces for a line the file indents by 8. Indentation no longer blocks a match, and a match found loosely hands back the file's own indentation so the result is written with it; reindenting to the model's guess would be worse than failing, since in Python or YAML it silently changes what the code means. Two lines differing only by indentation are still two, and the count still asks for more context. What tolerance cannot absorb is named instead: `pub plan:` sent against a field declared without `pub` now says which word is wrong.
- **Compaction works on a model that does not follow the shape.** The first ask lists nine sections and lets the model drop the ones it considers empty; dropping 7 and 8 was then a summary this build refused, so the window stayed full behind a message that said nothing about why. Asked once more with the shape stated as the first words to write, it produces one, and a second refusal is still a refusal. A failed compaction now also says which failure it was: refused, or a summary that freed nothing. Verified on a 128k window: 72k before, 56k after, 16k saved, gauge reading 43%, so the three numbers agree with each other and with the window, which is the arithmetic the old `150K saved` claim contradicted.
- **Plans work in any session and read at a glance.** The plan tool is no longer gated behind an autonomous run, and the plan is drawn where the work is rather than buried in the transcript: `√` done, `▸` in progress, `·` pending, with a finished line dimmed through. The model is told to plan when it judges a task long, not on every task. A rule that required a plan always had the model writing "Plan: 1) 2) 3)" in prose instead of calling the tool.
- **A message typed while the model is working is not taken out from under it.** A steer is queued behind the work in flight: the model finishes what it started, then picks the steer up. The rule about speaking between tool calls changed with it. It speaks when there is genuinely something to say, not on every step, and a serious problem or a real surprise is where it is allowed to be blunt.
- **A slow model list is not a dead server.** Any HTTP answer counts as an answer, so an endpoint that took too long to enumerate no longer reads as unreachable. A server that says nothing about a model's presets is treated as unknown rather than as having none, which is the difference between keeping a working setting and replacing it with a guess.
- **Setup is skipped when there is nothing to set up.** With a model, an endpoint and a key already saved, the wizard no longer opens on a working install. A local server still needs no key, only a model named.
- **A tool the model is offered is a tool a test really calls.** The coverage guard used to compare the registry against itself, so it would have passed with an empty file. All 24 are now invoked for real, and the check was verified by removing one: it failed and named it.
- **Smaller things.** `1 turn`, not `1 turns`. A missing `usage` field no longer breaks parsing. The two audit findings that were numbers rather than behaviour (the test count in `docs/numbers.md` and the scenario count in `docs/demo.md`) now match what the commands print.

## b477 — a finished compaction gives the row back, and the cache stops lying

- **The compaction line silenced the tips for the rest of the session.** `/compact` reports what it saved in the row under the prompt, and the row it borrows is the one the tips rotate through. Nothing ever handed the row back, so a single compaction meant no tip ever came round again. The line sat there, still, until the session ended. The finished line now keeps the row for as long as a tip would, ten seconds, and then the tips resume. The line written *while* `/compact` is still writing the summary has no deadline: that can take minutes, and a status that expired half-way would be hiding the very thing it reports.
- **Sending a prompt no longer waits for a warm-up that was already running.** The prefix is warmed while you type, but the warm-up was only ever dropped on a change of provider. Pressing Enter mid-warm-up left the server prefilling a prefix the turn was about to prefill again: two requests, and on a server with one slot a wait twice as long. A turn now ends the warm-up on its way out.
- **The face in the status line stopped copying the model list several times a second.** It asked the server whether it had answered by taking a full copy of what the server had answered with (every model, every field), and a cloud API's list is about 750 KB. It ran on every idle tick and on every piece the model streams, so a long session spent its memory making and dropping copies of a list it never read a field of. The face, the prefill line and the warm-up now read the one thing they want without the copy. Measured on a session resumed and left running 35 s: 2,640,722 calls into the allocator before, 422,409 after.
- **A hosted API is asked what the prefix cost, not how long it took.** The status line showed a predicted time to first token and a read speed, and both were built on the *previous* turn's cache share, because the server reports the real one only when the turn is over. That is an assumption in the clothes of a measurement, and a remote model's time to first token is a queue and a network besides. On a hosted API the line now reads `cache 96%` once the turn ends, and says nothing on the first message, where there is nothing to have cached. A local server is a machine whose rate holds, so it keeps both, and gains the cache share beside them. Settings → Prefill speed is now Prefill / cache.

## b472 — the counters stop guessing, and compaction stops waiting

- **A changed file is counted by the file.** Adding one line under its neighbour used to be reported as `+2 -1`, because the size came from the text the model sent: it asked to put two lines where one was, so one line read as a deletion too. The diff the approval card already showed is now what the header and the finished card count, and a line that was only added is not also printed as `-0`.
- **A tokenizer that cannot load no longer stops the app.** The count in the status line is an estimate the server corrects with its own usage, and it panicked when the BPE table could not be read. This was the last unwrap in the project that nothing checked.
- **The context gauge stops measuring a guess.** Before the server says how large its window is, the status line showed a share of a default number. It now shows the count on its own until the real size arrives, rather than a percentage of something nobody has stated.
- **Compaction is up to three times faster on a warm connection.** It asked for the summary with its own system prompt and the whole conversation flattened into one message, so it shared not a single token with what the server had already cached during the turn and prefilled everything again from zero every time. The conversation now goes as the prefix it already was, and the instruction follows it: measured on a 90k conversation, 11.9s to the first token before, 3.9s after. The gain depends on the cache still being warm; a connection that has been idle pays the full prefill.
- **The interface does not freeze during a compaction.** It ran on the task that draws the screen, so a slow summary meant no repaint and no keys, which read as a crash. It runs on its own task now, and the line under the prompt says what is happening and what was saved. A `/compact` typed during a turn says it will run when the turn ends instead of vanishing into the queue.
- **Agent notes stay out of the repository.** `MEMORY.md` and `memory/`, the working notes a coding agent keeps beside a project, are ignored like the other local files that section already lists.

## b460 — commands while the model works, and a window that does not run out

- **Commands work while the model works.** Type a `/command` and press Enter during a turn. The ones that only read or set something run at once: `/help`, `/verbose`, `/diff`, `/commit`, `/memory`, `/context`, `/settings`, `/mode`, `/effort`, `/model`. The ones that change the conversation the turn is holding wait and run when it ends, shown under the prompt as "runs when the turn ends": `/compact`, `/clear`, `/export`, `/rewind`. `/goal`, `/resume`, `/regenerate`, `/update`, `/exit` and the like say they do not run mid-turn. A misspelt command is no longer sent to the model as guidance; a path such as `/tmp/shot.png` still is.
- **A long task no longer runs into the end of the window.** The threshold that summarizes between prompts (85% of a 128k window, up to 97% of a million) is now also checked between the steps of one turn. When it is passed, the steps taken so far are summarized and the turn goes on with its prompt, the project memory and its last three steps; the whole text goes to the compaction archive. It is noted on the status line, not in the transcript, and Esc still stops it. Off with Settings → Auto-compact history, as before. Measured on Gemma 4 E2B with the threshold at 10%: 20.9K tokens in the window before, 4.9K after, and the task carried on.
- **OpenRouter connects.** Its model list is 750 KB and takes about two seconds, and setup gave a server 1.5 seconds, so the list never loaded and the provider looked dead. A server that is not on this machine or network now gets 15 seconds.
- **A model the server does not list can be typed in.** In the model picker (F3) and in setup, text that matches nothing is used as the model id (Enter). The picker also opens when the list is empty, where it used to say "No models discovered" and stop.
- **An account out of credit says so.** OpenRouter answers 402 when the reply the model may write costs more than the balance; the request is retried once with the reply size the balance buys, and kept for the next ones. The rest reads as two lines instead of the provider's JSON with the account id in it.
- **The reason a call failed is on its line.** "Edited" or "Ran" cards that failed show the first line of the error (`old_string not found in a.py`) without unfolding the card.
- **A model that repeats the same failure is told.** The same tool failing the same way three calls in a row gets a note with its result saying that repeating it will not help, and to read the target again or take another way. A 2B model retried one edit six times before.
- **`/diff` shows the changed lines** (the first 60) and lists untracked files, not only the count per file.
- **Options a model writes as objects are shown as words.** `{"label": "A", "description": "…"}` reads "A — …" in the question card; it showed as JSON.
- **Smaller things.** The speed counter disappears when the model stops writing instead of falling to 0.3 t/s; the provider picker and menus are wider, so a saved provider's address is not cut; PgDn and End in setup jump to the cloud providers; the first-run check says what it is doing while it loads the model.

## b453 — the model hears what really happened

- **A tool call cut off by a closed connection is never run.** A server that closed the connection in the middle of a tool call sent no sign that the reply had ended, and the call ran with its arguments cut short: a file write cut in its content would have replaced the file with its first half. The call is now dropped, and the answer is reported as stopped mid-stream (Ctrl+R retries).
- **The model is told where a turn was cut short.** After Esc mid-answer, its half-written reply looked finished to it, and "go on" read as a new request. The history now says where the user stopped the turn, where the server failed, or that a turn which would not stop lost its steps, which may have changed files.
- **A call stopped before it started says it changed nothing.** It used to read "cancelled by user before completion".
- **A question you close is not taken for an answer.** Esc on a question card reached the model as the answer "User cancelled the question", as if you had typed it. The model is now told you closed it without answering and not to ask again right away; answers to earlier questions in the same card are kept.
- **Background tasks you stop, or that died with an earlier run, are told to the model.** Stopping a task from `/tasks` used to go unmentioned, and the model took its dev server for running. It now hears of it with the next thing you send, without a turn of its own. A resumed session (`--resume`, `--continue`, `/resume`) tells it which of its tasks are not running any more.

## b450 — small models finish their tool calls, and fixes from a UX audit

A large release: the build number goes up by 25.

- **Small models make the tool calls they used to talk about.** The system prompt now says how to call tools in five short lines, and every tool parameter is described. The loop repairs what small models get wrong most often, a number sent as `"20"` or one argument under the wrong name (`status` where `code` is required), and asks once more when a model answers a failed call with an apology or stops before a call your request names ("...then report it with report_status"). Measured with `--tool-test` on a CPU with Ollama, qwen3 1.7B and qwen2.5 1.5B went from 5/8 to 8/8 and gemma4 e2b from 7/8 to 8/8; 1B models are still chat models (results in `docs/tool-calling.md`).
- **`--tool-test` measures a model as the agent runs it.** Each scenario carries the agent's rules and repairs, and a pass that needed the loop's reminder is marked "after a nudge". A scenario the server refused (a rate limit, a 5xx) is marked not tested and the verdict says the run is incomplete, instead of blaming the model. On a local server the model is loaded before the first scenario is timed.
- **Esc during a file write tells the model what happened.** The write finishes and the model gets its real result; it used to be told the write had not run, and did it again. A command or MCP call stopped midway, or one that timed out, is reported as possibly half done, so the model checks before running it again.
- **A saved model is never swapped for another on a server that takes a key.** A mistyped or retired model name on OpenRouter or a cloud API was replaced by another model the server listed, billed at that model's price. It is now kept, and the status line says the server does not list it; a dated snapshot (`claude-...-20250929`) still counts as the same model.
- **A long change can be read whole before you approve it.** The approval card shows what fits and how many lines are left; `v` prints the whole diff above it, and PgUp/PgDn scroll while the card waits.
- **Menus fit the window.** The command palette, the model and provider pickers and the setup wizard fit an 80×24 terminal instead of running off its bottom; the wizard wraps its sentences, and Enter on an empty filter no longer picks a model you have not seen.
- **The prompt edits as a shell does.** Ctrl+U deletes to the start of the line and Ctrl+E goes to its end; the external editor moved to Ctrl+X Ctrl+E and the update check to `/update`. Ctrl+W takes an emoji as a word. A question's written answer and the provider form fields edit like the prompt, with the cursor anywhere in the text.
- **A resumed session looks as it did.** `/resume` brings back the tool calls and the model's thoughts, not only the text.
- **Tables and italics.** A long table cell wraps inside its column, and `*italic*` renders.
- **Fixes:** a model list slow to arrive no longer says the server is down; one Ctrl+C before any reply asks for a second instead of quitting; Ctrl+R during an answer says when it will work; a failed tool keeps the model's own header, and a declined, refused or stopped one is no longer shown as a failure; a thought's timer stops when the answer starts and no longer runs into the next turn; context windows are named the same way everywhere (128k, 1M); a menu search finds every word in any order; `/export` writes nothing for an empty session; a multi-file read card numbers each file's own lines.

## b425 — Gemini's thinking stays in its box

- **Gemini's `<thought>` tags are never shown.** A model such as gemini-3.5-flash-lite could open a `<thought>` tag in its thinking and close it at the start of its answer, and both tags were on screen. They are now removed wherever they appear, and a tag that is never closed cannot pull the answer into the thinking box.
- **The status line shows a Gemini model by its short name.** A model saved as `models/gemini-…` kept that name when Google's model list arrived after start-up; it now takes the name the list gives it.

## b424 — any provider, local or cloud, and commands that run in the background

- **Save several providers and switch between them mid-conversation.** `/provider` lists them and switches without a restart; the conversation carries on with the new model. Each provider keeps its protocol, address, key and model, and a provider without a saved key uses its usual environment variable (`ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, ...). The status line shows the provider and model in use. A config from an older build is read as one provider, and an older build can still read the new one.
- **Anthropic, Gemini and Ollama are spoken to in their own APIs.** Claude keeps its signed thinking from turn to turn and caches the prompt; Gemini gets its own thinking levels and keeps the signatures its tool calls need; Ollama runs each model with a context window that holds the agent's prompt, 32k unless you set another for the provider, and keeps it loaded for 30 minutes. Anything else that speaks `/chat/completions` works too, including servers that answer without streaming or refuse a field.
- **Models without tool support can use tools.** Gemma 3, LLaVA, Phi and other Ollama models without the tools capability, and Gemma on the Gemini API, used to fail every request. Their tools are now described in the prompt and their calls read from the reply.
- **Anthropic and Gemini choose their own sampling.** The presets are tuned for local models, so cloud models that tune themselves get none of them unless you set sampling by hand (Custom).
- **Commands can run in the background.** The agent can start a long command (a dev server, a build) in the background and is told when it ends; Ctrl+B moves a command that is already running there, and `/tasks` lists them. They stop when FlashAgent exits or its window closes.
- **Tips are shown whole.** They no longer type themselves out letter by letter with a second cursor, a tip too long for the window is passed over instead of cut mid-word, and the row under an empty prompt shows the keys instead of staying blank.
- **The model says what it is about to do less often, and in your language.** One short sentence when a task starts or its plan changes, not before every tool call in English.
- **A long tool call written as text is read in one pass.** It was read from its start on every new piece, so a 100 KB file write from a local model took a third of a second of CPU; it now takes 3 ms.
- **Fixes:** a switch of provider could get the old server's model list; a paste did not hold the recap back the way typing does; a hosted API was billed for the prompt warm-up meant for local servers; an update download larger than 512 MB is refused; the setup wizard asks for a key only for a cloud provider; `--tool-test` checks a model with what the server says about it, as the app does; `/export md` no longer shows the loop's own messages as yours.

## b399 — pasting an API key on Windows

- **The setup wizard takes a pasted API key on Windows.** The classic Windows console hands Ctrl+V to the program as a key instead of pasting, and the wizard ignored it, so a key could not be pasted at all. Ctrl+V (Ctrl+М on a Russian layout) and Shift+Insert now read the clipboard in the key, server address and model search fields.
- Spaces and line breaks copied along with a key are dropped, and the key's length is shown beside the mask, so you can see that the paste landed, and that it landed once.

## b398 — an audit of the whole program, and what it found

About ninety bugs across the whole program are fixed here. Update if you run b388: it has security and crash fixes.

- **Planning mode and "Always" rules can no longer be talked past.** A command could hide a second one behind a `#` comment, quotes inside a word (`-de''lete`), an abbreviated option (`git grep --op=rm`, `sort --comp=sh`), brace expansion (`{~,x}/.ssh`) or, on Windows without Git Bash, cmd.exe's own quoting. Rules now read a command the way the shell that runs it will. An "Always" for `git branch -a` no longer covers `git branch -D`, and the always-asked list knows other spellings: `git -C . push --force`, `push +main`, `--har`, `command rm -rf`.
- **An example is never run as a tool call.** A code fence that arrived in pieces could leave an example call outside it; a bare call split across pieces was missed.
- **Crashes fixed:** a web page with Cyrillic or CJK text next to `&amp;`, an API key typed on a Russian layout in the setup wizard, a server sending `Retry-After: -1`, a one-column window.
- **The setup wizard reaches every provider.** b388 added presets the wizard could not select, and OpenAI opened as a custom URL. Rows are picked with 1–9, 0 and c.
- **Compaction frees the context.** The gauge counted the transcript still on screen, so every turn after the first compaction compacted again. Project instructions come back after compaction, and the summary never mistakes a tool's picture for your prompt.
- **Cloud providers:** a context overflow no longer strips sampling fields from every later request; discovery keeps the model you named instead of a longer similar one; OpenRouter is no longer taken for LM Studio.
- **Editing files:** `edit_file` keeps a CRLF file in CRLF and a BOM where it is, and counts a block found twice instead of calling it missing. A file named twice in one batch is shown as it will be written: the approval card used to hide the second part. `patch_file` puts a hunk after an insertion on the right line.
- **MCP on Windows:** `npx` servers start; an entry FlashAgent cannot run no longer drops the whole `.mcp.json`, and adding a server edits the file instead of replacing it.
- **Only text and colour reach the screen.** Escape codes in a command's output no longer clear the screen or move the cursor; tabs no longer leave old text showing; long highlighted code wraps without printing bits of colour codes and keeps its indent; wide characters no longer hide part of a command in the approval card; a card taller than the window keeps its title.
- **And more:** `/mode` no longer opens `/model`; Ctrl+E finds your editor and keeps line breaks; code pasted with tabs on Windows stays one paste; messages sent during a turn come back after Esc; the 16-colour theme stays readable on a white terminal; background tasks stop when FlashAgent exits; an update no longer leaves old copies of the program behind.

## b388 — compaction that keeps the thread, and any OpenAI-compatible provider

- **After compaction the model knows where it was.** The summary now follows a fixed handoff: your request and every instruction you gave, the files in play, errors and their fixes, your messages in order, what is pending and what was being done. It sees the tool calls with their arguments, not only their results.
- **Nothing said before compaction is lost.** The messages it removes from the context are kept word for word in `~/.flashagent/sessions/compactions/<session>.jsonl`, readable only by you, and the model is told where, so it can look an exact command or wording up.
- **A failed compaction changes nothing.** A summary cut short, one without the task or its state, or one that saves no space used to replace the conversation with one-line snippets; now the conversation stays as it was and you are told.
- **Any OpenAI-compatible provider works, not only the ones with a preset.** A field a server refuses by name (`top_k` on OpenAI, anything unknown on Mistral, `max_tokens` on newer OpenAI models) is left out from then on, instead of costing a refused request every turn. Rate limits and busy gateways are waited out when the server says how long. Several tool calls in one Gemini reply are no longer merged into one.
- **New presets:** OpenAI, DeepSeek, Mistral, Groq and Gemini, next to LM Studio, Ollama, vLLM, llama.cpp and OpenRouter.

## b383 — fixes to b378, one of them for your files' safety

Fixes to b378; update if you run it.

- **An edit's error no longer quotes a file outside the project.** b378 answered an edit that could not apply with the file's closest line, to save you an approval that would only fail. The check that the file was inside the project read the path as text, so `~/.aws/credentials` passed, and a prompt-injected model could read a line of it without asking. It now uses the same rule as the permissions (`~`, `..` and symlinks resolved), and any batch reaching outside the project goes to the approval card as before.
- **Git Bash runs commands exactly as written.** Every `\\` in a command reached bash as `\`, which silently changed `sed` patterns, `printf` output, JSON and Windows paths.
- **One odd line no longer garbles a whole command's output.** A single line in the console's legacy code page switched the decoding of everything after it; each read is now decoded on its own.
- **"I'll … once you confirm" is not a call left undone.** b378 asked the model to go ahead after sentences that waited on you, and after plain statements that began with "Теперь" or "Now". Only first-person announcements count now.
- **A newline inside a question or an option** no longer breaks the question card, and an edit that names the same file twice in one batch is checked on the result of its first part.

## b378 — one look everywhere, and a shell that works on Windows

A large release: the build number goes up by 25.

- **Shell commands work on Windows.** They ran through cmd.exe, which knows none of the Unix commands models write, so `ls`, `cat` and `grep` failed wherever Git had not put its tools on PATH (the default). They now run in Git Bash when Git for Windows is installed; without it cmd.exe runs them, now with their quotes intact, and the model is told which shell it has. Output in the console's own code page, such as cmd's errors on a Russian system, reaches the model as text instead of mojibake, and a timeout or Esc stops the whole process tree.
- **A model that says "I'll do X" does X.** Small models often end a turn on the announcement and stop, so a `/goal` run could finish having changed nothing. When the last sentence of a reply says what the model is about to do and no call came, it is asked once to make that call.
- **An edit that misses says where it should have landed.** "old_string not found" now quotes the file's closest line and its number, an old_string copied from `read_file` with its line numbers still matches, and an edit that cannot apply goes back to the model straight away instead of asking you to approve something that would only fail. `edit_file` also tells the model that inserting a line means keeping its neighbour.
- **Approval diffs keep their indentation.** The preview dropped every leading space of the code being approved; it now shows it as it will be written, tabs as spaces and escape codes as text. A new file asks "Create this file?".
- **No "Compacting context failed" after a `/goal`.** A single long turn has nothing earlier to summarize, and automatic compaction no longer starts, and fails, on one.
- **Esc clears a steering draft before it stops the turn.** It used to stop the answer in progress even when you only meant to clear what you had typed; the hint under the prompt says which one Esc will do.
- **Approval cards ask a question.** "Run this command?" or "Change this file?" instead of "Confirm: edit_file", three buttons you can move between with the arrows (Always used to be unreachable), and the keys listed once, under the card. A diff preview no longer shows hunk headers or invented line numbers.
- **Every key hint reads the same.** The key, then what it does, a dot between: `Enter send · Esc cancel`, with the way out last. Four different styles are gone, along with bracketed notices, `...` next to `…`, and counts like "1 models".
- **Bad news looks like bad news.** A server that does not answer, a failed update and a model that cannot see an attached picture are announced in amber, not in the green of good news.
- **A first start without a server says so.** The welcome card no longer invents a 128k context, the wizard says no server answered and how to go on instead of "auto-detected model: default", the tool check is skipped rather than failing every scenario and blaming the model, the prompt no longer shows a prefill estimate for a server that is not there, and a failed turn is explained once instead of twice. The folder question says what trusting a folder means.
- **Code in answers is coloured.** Keywords, strings, comments, numbers, types, calls and macros, for Rust, Python, JavaScript and TypeScript, Go, the C family, shell, PowerShell, SQL, Lua, Ruby, data files and diffs.
- **A light theme.** Settings → UI → Color theme → Light background; a terminal that reports a white background through `COLORFGBG` gets it without asking.
- **Questions from the model wrap.** A long question or option used to be cut at the card's edge; both now wrap, and the hint gives the real number range.
- **Tool lines tell the truth about groups.** "Ran 3 commands" when the first had failed now reads "Ran 3 commands · 1 failed", and a failed edit says so instead of showing its line counts in green. A running call's words sit where they will be when it finishes, and every tool line has its mark in the same column.
- **`/help` is two tables**, commands and keys, aligned and wrapped under themselves.
- **Smaller screens.** Settings, MCP and context panels fit a 44-column terminal, the exit card prints the resume command whole on a narrow one, and the welcome card drops whole hints instead of cutting one in half.
- **The Windows build starts on a fresh Windows.** It needed VCRUNTIME140.dll, which a clean install does not have; the C runtime is now built in.
- **The README starts with a quick start**, and the install scripts check each download against the published SHA256 sums, fail on a version that does not exist instead of installing the beta, and put the old binary back if anything goes wrong.

## b353 — the lines under the prompt, as they were

- **The tip, the prefill time and "Ready" are back.** b351 hid the tip while the model worked or the prompt had text, dropped the prefill time eight seconds after the first word, and took "Ready" off the status line. The lines under the prompt now behave as they did in b340. The new symbols stay: they replaced ones that showed as boxes.

## b352 — a steady download line, and answers typed straight into a question

- **The update line no longer flashes while it downloads.** Each step of the download put up a new notice, and a new notice fades in from grey, so the line blinked grey and green until the download finished. It now changes its numbers in place.
- **Type an answer of your own straight into a question card.** Letters used to be ignored until the last option, "Custom", was chosen; now the first letter opens the answer of your own. Digits still pick options. A path pasted into the card no longer has its digits picking options at random.

## b351 — every symbol drawn, every key heard, half the prompt

b350 was tagged with these changes and stopped by a test that tripped over a random tip; it was never published.

- **No more boxes instead of symbols on Windows.** The prompt arrow, the spinner, the context bar and a dozen other symbols were missing from Consolas, the font of a Windows console outside Windows Terminal, and showed as `?` in a box. Every symbol the UI draws is now one that Consolas and Cascadia Mono both have, and a test fails if one that is not creeps back in.
- **Shortcuts work with the Russian layout.** Ctrl+D arrived as Ctrl+в and did nothing; so did Ctrl+K, Ctrl+W, Ctrl+F and the rest that had no hand-written Russian twin. Any shortcut with Ctrl or Alt is now read by the key pressed, whatever the layout.
- **Pasted code keeps its braces.** With the Russian layout a Windows console delivers `{` and `}`, which that layout has no key for, as Alt codes, and they were dropped: `fn main() {` arrived as `fn main() `. They now arrive.
- **The system prompt is a third of its size.** 10.7K characters became 3.8K and the tool descriptions lost a 270-character note repeated on nearly every tool, so the first message of a session reads 2,700 tokens instead of 4,480. Measured on Gemma 4 E2B in LM Studio over 33 requests: the first answer of a cold session came in 32 s instead of 70 s, and the model did what was asked 32 times instead of 30.
- **Questions come as a card with answers to pick.** The model is told that every question to you goes through `ask_user` with two to six options, and the tool no longer offers to leave the options out. In the same run it asked that way 15 times out of 15, up from 14.
- **The model says what it is about to do.** Before a tool call it writes one short sentence ("I'll read tasks.py to see what it does"), in your language, then makes the call. In the same run it did so before 14 of 15 file and shell calls; before, 2 calls in 30 had a word in front.
- **Accept All reaches outside the project.** In Accept All the model may read and write files anywhere on the machine without a card, since the shell in that mode already could; it is also told the workspace is where it starts, not a wall. Manual and Accept Edits still ask, Planning and `/goal` still refuse.
- **Each line under the prompt shows what matters now.** The tip appears only while nothing else wants your eye: not while the model works, while you type, or while a card or menu is open, and its row stays blank so nothing moves. The prefill time shows for a few seconds after the first word, then gives way to the speed. The status line no longer says "Ready" next to an empty prompt.
- **The welcome card says each thing once.** The model was named twice and the mode was on the card and the status line; the card now shows the model, the context, the thinking effort and the rule files it loaded ("no rule files yet" instead of "0 active document(s)").
- **A thought is over when the answer starts.** It read "Thinking" until the whole turn ended; it now reads "Thought" once the answer below it has words. The live thinking line lines up with the finished ones instead of sitting one column left, and keeps its blank line under the question.
- **Code inside bold is code.** `**the `load` call**` showed its backticks; it is now bold with the code coloured, and the bold carries on after it.

## b340 — a screen that holds still and says less

- **The screen no longer flickers on Windows.** Every animation (the mascot breathing, the welcome card drawing itself in, a card's border pulsing) cleared the whole screen and drew it again, and between the two the screen was blank. Terminals that support synchronized output hid that; Windows' console does not, and Rust's standard output also hands it a frame in pieces of about 2 KB, drawn as they arrive. Now only the rows that changed are written, each over the old one, nothing is cleared first, and on Windows the frame goes to the console in one call. Watched through ConPTY, as under Windows Terminal, ten seconds on the welcome screen with animations on showed the screen half drawn 70 times; now it shows it 0 times, and sends 46 KB where it sent 350 KB. A streamed answer sends a fifth of the bytes. A test now fails if the screen is ever seen half drawn.
- **The setup wizard, the release notes and the directory question stopped flickering too.** They cleared and redrew the screen 20 to 25 times a second whether anything changed or not.
- **`/whatsnew` no longer drops the app onto the shell's screen.** It left the alternate screen on its way out, so the chat went on drawing over the shell's history. Events of a turn still running while it was open were thrown away; they now arrive after it closes.
- **Nothing on screen jumps.** A long tip used to take a second footer row while it typed itself out and give it back when it was erased, moving the whole conversation up and down every twelve seconds; the tip line now keeps one height at a given width. The welcome card holds its full height while it draws itself in, so the prompt under it no longer steps down the screen. A tip at rest no longer blinks a second cursor beside the real one.
- **Reading back while the model writes.** A transcript scrolled back with the wheel or PageUp used to creep upwards with every new line of the answer. It now stays where it was.
- **The terminal's cursor shows only where you type.** It used to blink on the bottom border of approval cards and open menus. The chosen colour theme now also applies to the setup wizard, the release notes and the directory question.
- **Esc never quits.** It closes a menu, then a card, then clears the prompt, and pressing it once too often used to close the app. Ctrl+D on an empty prompt quits, and so does Ctrl+C twice.
- **Ctrl+K finds any command** by its name, what it does, or its key: typing "f1" finds `/context`. A command that needs an argument, like `/goal`, is put in the prompt to be finished. Deleting to the end of the line moved from Ctrl+K to Alt+K.
- **Click a thought or a tool call to open or fold just that one.** F2 still does them all.
- **The conversation scrolls, the prompt stays.** PageUp, the wheel or Shift+↑ move the conversation; the prompt and the lines under it stay where they are, so a reply can be written while reading back. A line above the prompt says how far below the end the view is, and End or Esc returns.
- **Enter in the command popup runs what it highlights.** `/he` and Enter was sent as an unknown command while the popup showed `/help`. Aliases (`/expand`, `/retry`) and skills are listed once instead of twice, a one-letter search matches names rather than every description with that letter, and the popup stays away while an argument is typed. It no longer reads the skills folders from disk on every frame.
- **Less on screen while the model works.** The footer shows the spinner, the generation speed and the prefill speed; the token count, the speed graph, the cache percentage, the seconds and the face in the status line are gone, and so is "Generating response...", which the prompt already said. After a turn the status line is the mode, not a report. The tips no longer repeat the keys on the welcome card, and the key hints under the prompt appear once the card has scrolled away.
- **Sampling is for those who look for it.** F5 is gone, the setup wizard asks only for a preset, and the numbers are under Settings → LLM → Sampling (advanced) and `/sampling`.
- **The recap waits until you are done.** It is one more request to the model, and on a local server it held up the next question. It is now written after three minutes without a key pressed or a turn running.
- **The Windows taskbar shows a running turn.** In Windows Terminal the button fills while a turn runs, turns yellow while an approval card waits for you, and shows the download of an update, so a long `/goal` can be left in the background.
- **A burst of events is drawn once.** A fast stream or a held key drew a frame per event, which could leave the screen behind what it showed; frames now come at most one every 16 ms while events are queued.
- **The first message is answered as fast as the rest.** A local server reuses what it has already read, so inside a conversation the next reply starts at once, but the first one had to read the system prompt, the tool schemas and the memory block from scratch. On a laptop with Gemma 4 E2B in LM Studio that was 34 s before the first word. The app now sends that opening to the server while you are still typing, and again after `--resume` or a change of model or voice. The first message of a fresh session then showed a 97% cache hit and 0.48 s to the first token.
- **Starting a `/goal` no longer throws the cache away.** The plan tool was added to the tool list when a goal began, and the tool list sits near the top of what the server caches, so the first goal step read everything again: 8.5 s instead of 1.5 s on a fresh session, far more on a long one. The tool is now always offered and still refuses to work outside a goal.
- **A run stopped by a limit says so in words.** The chat showed the internal name, "— StepLimit —"; it now reads "— stopped: the step limit was reached —".
- **The README recordings were made again** on b330, with a throwaway home so no real session, memory or user name appears in them. `scripts/demo_env.py` holds what the five recording scripts share.

## b330 — a voice the model has, not a style it was told about

- **Styles work like a trait, not an instruction.** The style section used to be headed "the user's choice" and called itself a request, so replies began "as you asked, I'll keep it friendly". It now says who the assistant is, in the second person, with no word about a setting. Next to it goes one earlier exchange written in the chosen voice: a general question, and the answer this style and each characteristic would give. Models follow their own previous replies far more closely than any description, and they do not quote them. The example is sent right after the system prompt with each request and is never shown, saved, exported or compacted. The default style adds nothing.
- **The system prompt no longer quotes sample sentences.** Phrases such as "Hello! How can I help you with the project today?" and "Checking workspace structure..." were being repeated word for word by small models. The rules are now stated without examples to copy, and the model is told not to talk about its instructions. A voice that uses emoji no longer meets a rule against them.
- **Colour Theme can be selected in settings.** The UI tab drew seven rows but counted six, so ↓ on Animations jumped back to the top. The count now comes from the rows themselves, and a test walks every tab to its last row.

## b328 — a prompt you can edit, sessions that are never lost, and settings that do what they say

- **Edit the prompt anywhere in it.** ←/→ move the cursor, Home/End go to the line and then the text, Ctrl or Alt with an arrow jumps by words, Delete, Ctrl+W, Ctrl+K and Ctrl+A work as in a shell, and all of them work with the Russian layout too. The cursor steps over what a person sees as one character, so an accented letter, a flag or a family emoji is one press of an arrow and one Backspace.
- **Prompts of several lines.** Alt+Enter, Ctrl+J or a `\` before Enter start a new line. A paste keeps its lines instead of joining them with spaces, so pasted code arrives as code. The box grows with the text up to a third of the screen, then scrolls around the cursor.
- **Ctrl+F finds an earlier prompt**, from this session or an earlier one: prompts are now kept in `~/.flashagent/prompt_history.jsonl` while sessions are saved. Enter takes the found prompt into the box to edit, it does not send it. Ctrl+R still regenerates the last answer.
- **`/resume` searches inside conversations.** Typing narrows the list by everything that was said, not only by the first prompt. When the match is in text the list does not show, the piece around it appears under the session.
- **`/export md` reads as the conversation.** No system prompt, no memory block wrapped around the first question, and tool results and thinking folded under `<details>`.
- **A conversation is never saved over another.** A `--resume` of a file that could not be read used to save the new conversation into that file, over what was left of the old one. Two instances started in the same second shared a session id, and the second one saved over the first. Neither can happen now.
- **Saves cannot be half written, and a failed save is shown.** Sessions and `config.json` are written beside the file and renamed over it. When a save fails, the app says so. On exit the conversation goes to the temporary folder and the message names it.
- **Pasting on Windows no longer sends the prompt line by line.** The Windows console delivers a paste as key presses, and every newline in it was an Enter. Keys that arrive together with a newline inside them are now read as one paste.
- **A long error wraps instead of being cut** at the window's edge, where the part that said what went wrong often was.
- **A paste goes to what has the keyboard.** An image path pasted as the answer to a model's question used to become an attachment for some later prompt.
- **Animations off means still.** The tips no longer type themselves, and the mascot no longer breathes or blinks. The welcome card no longer draws itself in, and the prompt arrow and the working face no longer move. The spinner still turns, because it is the sign that work is going on.
- **Token counters off are left out**, instead of reading "Tokens - 0 (0.0/s)" as if the model had stopped.
- **Narrow windows.** At 44 columns the permission mode was cut to "[Accept Edit". The context gauge now shrinks first, and the status line drops whole parts instead of ending on half a word. The MCP panel no longer lists its keys twice.
- **Long sessions stay fast.** A frame used to copy the whole transcript. At 10,000 turns a frame while the model streams went from 17.6 ms to 3.4 ms. Figures and the commands behind them: [docs/numbers.md](docs/numbers.md).
- **Releases are tested first.** A release tag now runs the full test suite on Linux, Windows and macOS before anything is built. `bump.sh` commits the version and then tags that commit, never moves an existing tag, and stops when the changelog has no section for the version.
- **Documents.** PHILOSOPHY now says what the owner decided: v1 is the terminal app, and the native UI is v2. ARCHITECTURE has diagrams of the crates, of one turn and of how a frame is drawn. New: [docs/numbers.md](docs/numbers.md) and a demo walkthrough, [docs/demo.md](docs/demo.md).
- **Removed.** Ten functions that nothing ran: five with no callers at all, and five that only their own tests called.

## b313 — paths with ~, working web search, colour themes and a readable transcript

- **A path written with `~` means the home folder.** A tool call has no shell behind it, so nothing expanded the tilde: `~/FlashAgent/src/main.rs` was looked for inside the project and reported missing. The permission layer made the same mistake in the other direction: because `~/.ssh/id_rsa` looked relative, it looked like an ordinary project file and nothing was asked before opening it. What a `~` means is now decided once and used by every tool and by the check that guards them.
- **Web search works again.** It had been answering "no results" to every query: the DuckDuckGo parser looked for markup the site no longer serves, and its last fallback searched for the start of a result from that result's own position. It now anchors on the class names both the full and the lite pages kept, unwraps DuckDuckGo's redirect and decodes numbered HTML entities. A page that is not a results page (a bot check, an unknown redesign) is an error saying so, instead of an empty answer. `BRAVE_API_KEY` in the environment switches to key-based search, and a rejected key falls back to the free one.
- **Colour themes.** Settings → Aesthetics → Colour Theme: Dark, Midnight, High contrast, Monochrome, and Terminal 16 colours, which hands the picture back to the palette the terminal itself uses and makes FlashAgent readable without 24-bit colour. A theme is applied to the finished frame, so every card is themed without knowing about it.
- **A transcript that reads as three things.** A blank row where the chat moves from the question to the work to the answer; `✻` marks thinking and `▸` marks a tool call, in the place a spinner takes while either runs; the answer stays at the left edge and the work sits in from it. What a running tool is doing is no longer written twice. It used to appear inside the composer as well, where it looked like text the user had typed.
- **Small terminals.** The welcome card was taller than the room under it below about 18 rows, so the terminal scrolled and its top was gone before it was seen. It now fits what is left after the composer, the hints, the tip and the status line, trying five shapes from two columns down to a single line. The tip takes a second row only in a window at least 20 rows tall.
- **Text that used to overflow the terminal.** A heading longer than the window was never wrapped, and a word with nowhere to break (a long URL, or writing without spaces such as Chinese) was printed whole. Both made the renderer's row count wrong, which is what erases the wrong rows on the next frame.
- **Reading files.** `read_file` reads a line at a time instead of loading the whole file to hand back twenty lines of it, and a file that is not text says so and says what to use instead, rather than reporting invalid UTF-8.
- **Settings that did nothing are gone.** `show_reasoning_accordion`, `approval_mode`, `git_diff_preview`, `git_smart_commit` and a per-preset `default_port` were written into `config.json` and read by nobody. Old config files still load; the keys are simply ignored.
- **Every built-in tool is now run for real by the tests**, by name and through the dispatcher, with the list checked against what the app offers so a tool cannot arrive unchecked. The two that need the internet run on a schedule instead of on every push, so a search engine changing its markup is a day's notice rather than a bug report months later.
- **Refactors.** The tool-card ladder (508 lines of `else if name == ...`) is a table of wording plus five methods for the tools that fold into the line above them; the welcome card takes one struct instead of eleven positional arguments; three unused MCP renderers and four wrapper functions removed.

## b300 — style & tone, memory summary, animations and a clean version scheme

- **Style and tone.** Settings → 7 Style picks how replies sound: a base style (Professional, Friendly, Candid, Quirky, Efficient, Cynical) plus Warm, Enthusiastic, Headers & Lists and Emoji at More / Default / Less. It changes tone only; tools and code are unaffected. Applies from the next message.
- **Memory summary.** `/memory summary` (or `s` on the memory screen) shows an overview of everything remembered, grouped by topic, with "Dive deeper" questions and an "Ask or update" field. Cached, marked stale when memories change, Ctrl+R rewrites it.
- **Animations.** Shimmer on thinking and running tools, cards that unfold, approval cards that breathe, a composer border that flashes by how a turn ended, a speed sparkline and a blinking caret. Settings → UI → Animations reduces them to spinners.
- **One version ordering everywhere.** Betas are `bN`, stable releases `vX.Y.Z+bN`. The updater, the channel card and what's new now agree; switching channel says plainly "Update: A → B" or "Downgrade: A → B". The beta channel also moves onto newer stable releases. See VERSIONING.md.
- **Safer keys.** An approval card that appears over open settings or the uninstall card now gets the keypress, not the screen under it. `/channel` asks before switching.
- **Fixes.** Long prompts stay visible while typing; the external editor (Ctrl+E) no longer loses keystrokes; Cyrillic command output is no longer garbled; the setup wizard opened mid-turn no longer hangs the app; a message sent as a turn ends is kept; `/clear` repaints; mistyped commands suggest the right one; `--url` applies to one run only; no flicker on repaint and no CPU use while idle.

## b287 — fast non-blocking startup and memory footprint optimization

- **Instant startup (no 10-second freeze).** Discovery of local and remote LLM endpoints now runs candidate probes concurrently (`/api/v1/models`, `/api/v0/models`, `/models`) with a short 1.5s probe timeout instead of blocking on 4 sequential requests.
- **Fast-path cached discovery.** Subsequent discovery polls (and server checks) reuse the working models endpoint directly, eliminating redundant endpoint scans.
- **Non-blocking TUI initialization.** Startup waits at most 500ms for server discovery before rendering the initial TUI frame. If the LLM server is remote, slow, or offline, FlashAgent renders immediately and completes discovery asynchronously in the background, forwarding results seamlessly without freezing the terminal.
- **Memory footprint cut by 55% (~9.7 MB RSS).** Tuned the Tokio multi-thread runtime worker pool (`worker_threads = 4`) and reduced thread stack allocation, cutting idle RSS from 23 MB down to ~9.7 MB and dropping thread count from 18+ to 6.
- **Connection timeout reduction.** Reduced `reqwest` connection timeout from 10s to 3s to prevent hung TCP SYN connections on unreachable or firewalled hosts.

## b286 — send screenshots without prompt text

- **Image-only message submission.** Pasting a screenshot from the clipboard (`Ctrl+V`) or dropping an image file on the terminal can now be submitted directly by pressing Enter without having to type any accompanying text.
- **Visual composer indicator.** When an image is attached and the prompt is empty, the input placeholder guides the user: `Press Enter to send image, or type a message...`.
- **Clean transcript formatting.** An image-only message renders cleanly as `❯ [screenshot 1920×1080]` in chat, without awkward leading spaces or empty lines.
- **Provider & protocol compliance.** Serializes image-only messages as content parts carrying only the `image_url` object with no empty text block, ensuring full compatibility with OpenAI, Anthropic, vLLM, and local vision models.
- **Session, rewind & export safety.** Gracefully handles image-only turns in session saving, restore, `/rewind`, `/compact`, `/export` (HTML/Markdown), and conversation recap.

## b285 — non-aborting context steering and unified status footer

- **Non-aborting context steering.** Typing a steering directive and pressing Enter while the agent is running no longer cuts off the streaming response mid-sentence or mid-tool-argument. Generation and tool execution run to clean completion, preventing partial assistant messages and preserving the entire KV prefix cache (cache hit ~99%).
- **Pinned steering in TUI.** While a response or tool is in progress, the steering directive is pinned at the bottom of the chat view (`❯ directive · steer queued`). Once the step finishes, the directive automatically unpins, joins the chat history as a regular user message, and the agent continues the dialogue seamlessly.
- **Unified status footer.** Turn telemetry and prompt cache hit metrics are consolidated into line 3 of the persistent footer, eliminating redundant duplicate status messages in the chat transcript.
- **First-turn cache display.** Suppresses `cache hit 0%` on the very first cold turn of a session when nothing was cached, keeping the footer clean.

## b284 — fix render panic and keep prefix cache across thinking changes

- **Multi-turn render panic.** Fixed a runtime panic (`slice index starts at X but ends at Y`)
  in the TUI renderer when viewing multi-turn sessions where earlier turns contained
  extracted `<think>` reasoning blocks.
- **Prefix KV cache preservation.** Turning thinking off (e.g. auto-effort on greetings)
  no longer appends a note to the user prompt. User messages remain identical across turns,
  preventing the server from discarding KV prefix cache when subsequent turns switch thinking on.

## b283 — how much of each prompt came from cache

Every finished answer now prints a status line underneath:
`status: 4.6s · 6.5K prompt · cache hit 98% · 71 out · 15.3 t/s · TTFT 0.41s · 3 calls`

- **Prompt cache visibility.** On local servers and cloud APIs that report
  prompt caching, you can see immediately how much of the conversation the
  server served from its cache versus what it had to evaluate from scratch.
  In multi-tool turns, prompt and cached tokens are summed across every call.
- **Provider support.** Reads cache hit metrics from OpenAI, OpenRouter,
  Gemini, xAI, vLLM (`prompt_tokens_details.cached_tokens`), DeepSeek
  (`prompt_cache_hit_tokens`), Anthropic-style APIs (`cache_read_input_tokens`),
  and llama.cpp (`timings.cache_n`).
- **Local LM Studio.** LM Studio's HTTP API does not return cache metrics, but
  its local server log records exact processed tokens for every call. When
  connected to LM Studio on localhost, FlashAgent reads the server log to
  compute the exact cache hit.
- **No guessing.** When a server reports no cache information and no server
  log is available, the status line shows `cache hit n/a` rather than an
  invented estimate.

## b282 — the prompt cache works again

This release changes nothing for you to use. It only fixes a bug, but one
you will feel: on a local server every reply after the first can start
many times sooner.

- **Every turn re-read the whole conversation.** On LM Studio and llama.cpp
  each new message was processed from the first token again: thousands of
  tokens and tens of seconds before the first word, with the cache reuse
  (f_keep) in the status line near zero. The cause was FlashAgent itself: it
  rewrote the start of the system prompt whenever thinking was switched on or
  off for a turn, and automatic effort switches it often (a greeting gets no
  thinking, a real task does). The server can only reuse its cache up to the
  first token that differs, and that token was the very first one.
- Now the system prompt is sent exactly the same every turn. When thinking is
  off for a reply, that is said in one line at the end of your newest message
  instead, which the server has not seen yet anyway. Measured against LM
  Studio with a 3 500-token prompt: flipping thinking between turns keeps
  f_keep at 0.998 and only the new message is processed.

## b281 — a proper way to uninstall

### Uninstalling

- **`flashagent --uninstall`** removes FlashAgent. It first shows what it
  will remove (every copy of the program, the PATH lines the installer
  added), then asks, part by part and with sizes, which data in
  `~/.flashagent` to delete. Caches and `/rewind` copies are ticked by
  default; settings, saved sessions, memory, MCP servers and skills are not.
  Nothing is touched until you confirm. `--uninstall -y` takes the defaults
  without asking, for scripts.
- **`/uninstall`** inside the app asks on a card first; yes saves the
  session, closes the app and runs the same uninstaller in the terminal.
- **`uninstall.sh` and `uninstall.ps1`** for when the binary is already
  broken or gone:
  `curl -fsSL https://raw.githubusercontent.com/flashback7766/FlashAgent/main/uninstall.sh | bash`
  or `irm https://raw.githubusercontent.com/flashback7766/FlashAgent/main/uninstall.ps1 | iex`.
  With a working binary they hand over to `flashagent --uninstall`.
- **PATH lines** are removed only where the installer wrote them (the lines
  under `# FlashAgent`), only once their folder holds nothing else, and a
  backup of each edited file is kept next to it
  (`.bashrc.flashagent-uninstall.bak`). A line you wrote yourself is never
  touched. The fish universal path and the Windows user PATH are cleaned the
  same way.
- **Package installs** (pacman, dpkg, xbps) are removed through the package
  manager (`sudo pacman -R flashagent-bin` and the like), so its database
  never lists files that are gone.
- A build from source refuses to uninstall itself: delete the checkout.
- The README has an Uninstall section.

### Faster next turn

- **Sending the next prompt stops the recap still being written.** The recap
  and suggestion for the previous turn used to keep generating after you had
  already sent another prompt. On a local server that made your new turn
  wait behind it. Now the request is dropped the moment the next turn starts
  (a prompt, `/goal`, or regenerate), and the server stops generating it.

## b280 — how FlashAgent is meant to behave, written down and enforced

A full audit against a written spec of expected behaviour. This release
changes how several everyday things work: read the list before updating.

### Quitting and starting

- **Esc twice to quit.** One Esc on an empty prompt used to close the app
  (or open a "Quit FlashAgent?" dialog). Now the first press says "Press Esc
  again to quit" and the second, within two seconds, quits. The session is
  saved either way. The first press also clears a pending suggestion, so
  quitting right after an answer is still two presses, not three. A late
  second press counts as a new first one. The welcome card and the hint line
  now say "Esc Esc quit".
- **FlashAgent starts in the mode you left it in.** The very first run starts
  in Accept Edits; after that, Shift+Tab, `/mode` and Settings all save the
  mode as the one to start in next time (Accept All included). The Accept
  All that `/goal` switches on for itself is never remembered; the mode it
  hands back is.

### Sessions

- **`flashagent --continue`** (or `-c`) opens the most recent session saved
  in the current folder.
- **`flashagent --resume`** (or `-r`) without an id opens a list of this
  folder's saved sessions (first prompt, how long ago, how many messages)
  to pick from. `--resume <id>` still opens one directly.
- **`/resume`** inside the app opens the same list. Picking a session saves
  the one that was open first, then swaps the conversation on screen, the
  model's history and where `/rewind` keeps its copies.
- The "Session Saved" card now mentions `--continue`.
- Fixed: `--resume ../../somewhere` could read a file outside the sessions
  folder and later save the session there. A session id is now a plain file
  name or it is refused.
- Fixed: two launches in the same second got the same session id, and the
  second session was saved over the first.

### Permissions

- **Files outside the project are asked about in every mode.** Reading or
  writing a file outside the folder FlashAgent was started in (`~/.bashrc`,
  `~/.ssh/id_rsa`, `../other-project`) now shows an approval card even in
  Accept Edits and Accept All, and is refused in Planning and during `/goal`,
  where nobody is there to answer. `..` and symlinks are resolved first, so
  a link inside the project that points at `~/.ssh` counts as outside. An
  "Always" given for a tool does not reach outside the project. This covers
  every file tool (read, write, edit, patch, list, outline, glob, git) and
  subagents too.
- **Dangerous shell commands during `/goal` are refused outright.** Force
  pushes, hard resets, recursive force deletes, `sudo`, `dd`, `mkfs` and the
  like used to stop a `/goal` run on an approval card nobody was watching.
  Now the command is refused and the model is told to find a safer way. In
  a hand-picked Accept All they still ask.
- **Planning runs commands that only read.** `ls`, `cat`, `head`, `grep`,
  `rg`, `find`, `wc`, `diff`, `git status/log/diff/show/blame`, the listing
  forms of `git branch/tag/remote` and similar run without asking. Anything
  that could write or run other code (redirections, `find -delete`/`-exec`,
  `sort -o`, `rg --pre`, `git -c`, builds such as `cargo check`) is still
  refused, and so is any argument that leaves the project (`/etc`, `~`, `..`,
  `$HOME`).

### Web tools

- **`web_fetch` and `web_search` are on by default** and run like a read, in
  every mode. They can be turned off in Settings → LLM & Reasoning → Web
  Tools. An old config's `free_search: false` no longer keeps them off.
- **Local addresses are asked about.** Fetching `localhost`, your local
  network, a router, or a cloud metadata address (`169.254.169.254`) shows a
  card in every mode and is refused in Planning and during `/goal`: a page on
  the internet can talk the model into such a fetch.
- A local address hidden some other way is always refused: a name that
  resolves to a local IP, an IP spelled oddly (`127.1`, `0x7f.0.0.1`), or a
  redirect from a public page. The address that was checked is the one
  connected to, and every redirect is checked before it is followed. Only
  `http` and `https` URLs are fetched.

### `/goal`

- **No limits by default.** A run used to stop at 250 steps or one hour.
  Now it runs until the task is done or you press Esc.
- **Limits live in Settings → Goal** (new tab 5): step limit, time limit,
  generated-token limit, each cycling through a few sizes and back to
  "Unlimited". The `--steps`, `--time` and `--tokens` flags are gone; typing
  one says where the limits went instead of starting a run.
- **The model may ask you something.** `ask_user` was blocked during
  `/goal`. Now a question shows its card with a countdown; if nobody answers
  within two minutes, the model picks the most reasonable option itself,
  carries on, and names that choice in its summary. Answers given before
  the timeout are kept.
- The report card says "cut short by a limit" and points to Settings.

### Updates

- **Updates install themselves in the background**, verified against the
  release checksums; the status line says "Updated to bNNN · restart
  FlashAgent to use it" once one is in. Background updates can be turned off
  in Settings → Updates.
- **Ctrl+U and `/update` join an update already under way** and show its
  progress, or check and install right away when nothing is running. The
  background updater and Ctrl+U never download at the same time.
- The "Silent Daily Notice" setting is gone: the background updater does
  the whole job.
- Fixed: an update to a binary in a folder you own was installed into
  `~/.local/bin` instead. The check opened the running executable for
  writing, which Linux refuses ("text file busy"); it now checks the folder,
  which is what replacing the file needs.
- Fixed: when the new binary could not be put in place, the update still
  reported success. It now says what failed, and on Windows the old binary is
  put back.

### Language

- **The interface is English only.** The Russian names for thinking stages
  ("Разбираю запрос") and the language setting behind them are gone. The
  model still answers in the language you write in.

### Documentation

- README, ARCHITECTURE.md, PHILOSOPHY.md, `/help` and the command list now
  describe all of the above: the permission table, sessions, `/goal`,
  updates, web tools and the keybindings.

## b275 — suggestions that stop asking you back

This release changes nothing for you to use. It only fixes a bug.

- The grey suggestion above the input box is meant to be your likely next
  message, but models kept filling it with the assistant's own question to
  you ("Specify the task you would like to work on first", "Tell me what
  you need help with"). The analyzer's prompt quoted a wrong example that
  models copied almost word for word, and it gave no way out after a plain
  greeting, where there is nothing concrete to suggest. The prompt now
  requires a subject that already came up and allows an empty suggestion,
  in which case none is shown. The filter now catches the pattern rather
  than individual sentences: in a message you send, "you" is the
  assistant, so "you" joined to a verb of wanting ("you need", "you would
  like") is always the assistant asking about your wants.

## b274 — thinking that forgot to say so

This release changes nothing for you to use. It only fixes a bug.

- A model with no native "reasoning" channel is asked to narrate its
  thinking as plain bold stage titles (`**Understanding the Request**`,
  `**Planning Implementation**`, ...) so it can still be collapsed like real
  reasoning. The code that collapses it, though, only recognized that
  narration when it opened with a literal lead-in line ("Thinking
  Process:", "Thinking:"), a lead-in the prompt never actually asked the
  model to write. A model that jumped straight to its first bold title
  (as instructed) had its whole multi-stage narration printed as the
  answer instead of collapsing under a "Thought: ..." line. It is now
  recognized by the stage titles themselves (at least two in a row,
  matched against the same short list of stage words FlashAgent's own
  prompt asks for), so a real answer that happens to open with its own
  heading (`**Summary**`) is left alone.

## b273 — /rewind asks first, and a floor under /goal

- `/rewind <n>` no longer takes turns back the moment you press Enter. The
  composer turns into a confirmation card (the same treatment the model,
  effort, and settings pickers get), listing every file that would change,
  each with its own `+added -removed` count, and flagging a file the turn
  created for removal. Nothing happens until "Yes, rewind" is confirmed;
  "No, cancel" (or Esc) leaves the files and the conversation exactly as
  they are.
- The plain "Rewound to before turn N · ..." line that used to print
  afterward is gone. The confirmation card already says what is about to
  happen, so a second, static echo of it after the fact was just noise.
- `/goal` now refuses a short list of shell patterns even though it normally
  runs everything without asking: `rm -rf`, `sudo`, `git push --force`,
  `git reset --hard`, `git clean -f`, `git branch -D`, `dd`, `mkfs`,
  `shutdown`/`reboot`. Hitting one of these pauses the run and asks you,
  the same as Manual mode would (even if you had earlier said "Always
  allow" to that exact command in a normal session).
- Every 10 completed steps, `/goal` checkpoints what it has written or
  edited so far as a git commit: only inside a project that is already a
  git repository, and only the files it actually touched. It sits next to
  the file snapshots `/rewind` already used, so a long run leaves commits
  to diff against along the way, not just "before it started" and "now".
- `/goal` can now keep a live plan: it calls a new `update_plan` tool
  (offered only during `/goal`) to lay out its steps and check them off as
  it goes, shown as a small checklist above the input that updates in
  place rather than piling up in the chat.

## b271 — a suggestion that only told you to make one

This release changes nothing for you to use. It only fixes a bug.

- The follow-up suggestion above the input box sometimes named a *category*
  instead of an actual prompt: "Укажи тему для анализа или задай конкретный
  вопрос по проекту" ("Specify a topic for analysis or ask a specific
  question about the project"). Pressing → sent that sentence itself to the
  assistant, which made no sense. It is the same failure already fixed once
  before for direct questions aimed at you ("Расскажи о своём проекте"); this
  time the model phrased it without the tell (no "своём/твоём") the filter
  was watching for. The filter now also catches this phrasing, in Russian
  and English.

## b270 — several files in one go

One thing you might notice: fewer steps when the work touches several files.

- The model can read several files in one call instead of one call per
  file, and change several files in one call. Each file of a read comes back
  under its own header, and a file that cannot be read says so without
  stopping the others.
- A change across several files is made whole or not at all: every edit is
  checked against its file first, and if one does not fit, no file is
  written and the model is told which edit failed. The approval card shows
  the diff of every file, and `/rewind` and the `/goal` report cover each of
  them.
- The line for such a call says what it covers: *Explored 2 files*, *Edited 2
  files +2 -2*, or the model's own header followed by the files, like *Read
  both notes · 2 files: one.txt, two.txt*.
- Unit tests and a scenario test cover it, each checked by breaking what it
  guards.

## b269 — answers that hit the length limit get finished

One thing you might notice: long answers no longer stop mid-sentence.

- When the server stops an answer at its output limit (cloud APIs often cap
  a reply at a few thousand tokens, and a local server does when its context
  fills up), FlashAgent asks the model to go on from where it stopped and
  writes the rest into the same message, up to three times. If the model
  starts by repeating its last words, the repeat is dropped before it reaches
  the screen.
- The request to go on is sent once and never kept: the next turn sees one
  whole answer.
- A tool call cut off by the limit is still never run, as before; the model
  is told to send it again.
- Four unit tests and a scenario test cover it, each checked by breaking what
  it guards.

## b268 — the argument names other agents taught your model

One thing you might notice: fewer failed tool calls from models that learned
another agent's way of calling tools.

- A model that writes a call the way another agent wants it (`filePath` or
  `file_path` for `path`, `oldString` or `TargetContent` for `old_string`,
  `cmd` for `command`, one edit given on its own instead of in a list) no
  longer gets "bad arguments" back and gives up or retries. The names are
  converted before anything reads the call, so the command on the approval
  card, the one the permission rules judge and the one that runs are still
  the same command.
- A call that already uses FlashAgent's own name for something keeps it, even
  if it also carries the other name. Tools from MCP servers keep the names
  their servers gave them.
- Seven unit tests and a scenario test cover it, each checked by breaking what
  it guards: no renaming at all, and a wrong name overwriting the right one.

## b267 — take a turn back

One new thing you can use: `/rewind`.

- `/rewind` lists the turns still in the conversation and how many files each
  one changed. `/rewind 2` takes back turn 2 and everything after it: every
  file FlashAgent wrote or edited in those turns returns to how it was
  before, files they created are removed, the conversation goes back to
  before turn 2, and that turn's prompt is put back in the input so you can
  change it and send it again. It works after `--resume` too, and an answer
  you regenerated is taken back to before its first attempt.
- What it cannot undo, it says so: changes a shell command made (FlashAgent
  only sees files through its own file tools), files over 8 MB (no copy is
  kept), and folders a turn created, which stay. A turn already folded into
  a `/compact` summary can no longer be picked.
- The copies live in `~/.flashagent/snapshots/`, next to the saved sessions.
- Nine unit tests and a scenario test cover it, each checked by breaking
  what it guards: no copy before a write, a turn not recorded, the
  conversation not cut back, the latest copy restored instead of the first.

## b266 — what the server says, not what the name suggests

Two things you might notice, one fix, and the rest is internal.

- FlashAgent no longer decides a model can reason because its name contains
  "qwen", "deepseek", "gemma-4" or "think". It goes by what the server says:
  LM Studio lists the reasoning settings of every model that has them, and a
  model the server says nothing about is left to its own default: thinking
  is not switched off for it, and no settings are invented for it. The
  thinking menu for such a model offers Auto and Off, the only two it is
  known to take.
- With llama.cpp's `llama-server`, the context window shown and used is the
  one the server runs with, read from its model list, instead of an assumed
  128k.
- The first turns after startup could go out carrying none of what the server
  had already reported about a model's reasoning. A b263 regression: sending
  turns and discovering the server were split into two backends so a turn
  never had to wait on its own first look, but the turn-sending one did not
  take over what the other had found until its own next look, up to 15
  seconds later. It now takes over immediately, so a "thinking off" you set,
  or a preset the server named, is already in force from the first message.
- The setup wizard tells LM Studio apart from other servers by what the
  server's own listing says, once it has answered, instead of guessing from
  the URL (`1234`, `lmstudio`). The guess is still there for the moment
  before that. Mostly invisible; it matters for an LM Studio reachable
  through a hostname the guess would have missed, or a server that merely
  happened to sit on port 1234.
- Two more scenario tests, checked by breaking what they guard: one drives a
  turn right after startup and confirms the regression above cannot come
  back, the other confirms that a model the server lists without saying
  anything about its reasoning gets no reasoning fields on its turns at all:
  silence is not "off". Sixteen scenarios now run on Linux, Windows and
  macOS.

## b265 — the last of the scenario tests

Nothing changes for you in this release either. It is about stability, and
it finishes what b263 and b264 started: every path on the list for v1 is
now tested the way you use it.

- MCP: a tool marked read-only in `.mcp.json` runs without asking, and its
  result reaches the model; a tool that changes things asks first, and a
  refusal never reaches the MCP server.
- `/goal`: a run writes a file and runs a command without asking, the report
  lists both, and afterwards commands ask again as before. A run with
  `--steps 2` stops there, and the report says it is not finished.
- Each was checked by breaking what it guards. Fourteen scenarios now run on
  Linux, Windows and macOS with every change, and the scenario-test
  milestone on the road to v1 is done.

## b264 — nothing new to see, and that is the point

Nothing changes for you in this release. It is about stability: the parts
of FlashAgent you rely on most are now checked with every change, so a
beta that breaks them does not get released.

- Five more scenario tests: the real app in a terminal, against a stand-in
  model server. They cover allowing a command (it runs, and its output goes
  back to the model), denying one (it never runs, and the model is told),
  Esc during an answer (it stops, and what was already written is kept),
  `/compact` (the conversation so far becomes a summary the model is sent
  instead), and `--resume` (a saved conversation comes back, on screen and
  for the model).
- Each was checked by breaking what it guards (commands no longer asking,
  Esc no longer stopping, the summary dropped, a resumed conversation shown
  but not sent) and watching it fail. Ten scenarios now run on Linux,
  Windows and macOS.

## b263 — a quieter server, and the app tested the way you use it

Two things in this release. Only the first is something you might notice.

- FlashAgent asks your server which model is loaded far less often: every
  15 seconds instead of every 3, and never while the model is working: not
  during a turn, and not while the recap after it is still being written. On
  a laptop that runs its own model, that is one thing fewer competing with the
  answer. Against a test server, 50 idle seconds went from 36 of these
  requests to 10, and a turn with its recap from 14 to none. A model you
  switch in LM Studio still shows up, within 15 seconds.
- Apart from that, nothing changes for you: the rest is about stability, so
  that bugs like the last few do not reach a beta. FlashAgent now has
  scenario tests: the real app, started in a terminal, talking to a stand-in
  model server, checked by what is on the screen. The first five cover the
  setup wizard, quitting an empty session and one with a conversation, a turn
  that calls a tool, and the model list staying quiet while the model
  answers. Each was checked by breaking what it guards and watching it fail.

## b262 — square boxes, and a quit that does not ask for nothing

- Esc on a session where nothing was said quits straight away. It asked
  *Quit FlashAgent? The session is saved either way*, but an empty session is
  not saved and there is no `--resume` to come back to. A session with a
  conversation still asks.
- The approval card, the quit and channel dialogs, the question card and
  `/context` drew their top border one column short, so the right corner sat
  left of the side under it. Checked at 80, 110 and 140 columns.

## b261 — the model you loaded

- The setup wizard and the model list find the model LM Studio has loaded.
  LM Studio's `/api/v1/models` can leave models out (on a real server it left
  out the loaded `qwen3.6-35b-a3b-mtp`), and FlashAgent stopped at that list, so
  step 3 offered three idle models and called them *3 models loaded*. It now
  fills the gaps from `/api/v0/models`, which lists every model with its state.
  Checked against LM Studio: step 3 shows *qwen3.6-35b-a3b-mtp · ● loaded ·
  vision*.
- An embedding model is no longer offered as the model to talk to.
- The model count says what it counts: *3 on the server*, not *3 models
  loaded*.

## b260 — The slop is human

Humans can make far more slop than AI ever will. All it takes is not watching
the AI.

A lot of people think "vibecoded" means "AI slop". I was tired of hearing it,
and more tired of catching myself thinking it. So, plainly: FlashAgent is
written with Anthropic's Claude, and every commit says so. I don't understand
every line yet. What I do is watch. I decide what gets built, run it every day
against local models, break it, and send back screenshots until it works.

The slop that was in this repo wasn't the AI's. It was the part nobody checked:
a README banner with numbers nobody measured, docs describing a GPU renderer
that never existed, two thousand tips of random trivia, crates nothing used,
and a 7,236-line main file with a 3,349-line function inside it. That one is on
me, not on Claude.

So this release is me watching. That function is 982 lines now and the file is
2,293; forty real tips are left; every number in the README was measured. What
the app does didn't change: 462 tests, clippy with warnings as errors, and a
live run against a real model after every step.

Still see slop? Open an issue and point at the line. That is worth more than
"lol vibecoder".

— flashback

<!-- page -->

### Less slop

- `main.rs` is 2,293 lines instead of 7,236, and its event loop 982 instead of
  3,349. Keys, prompt submission, turn completion, rendering, sessions and menus
  are modules of their own, and the chat library is split the same way. Nothing
  it does changed; a live run against a real model after each step checked it.
- Forty tips about FlashAgent instead of two thousand about everything, and a
  test fails if a tip names a command that does not exist.
- The crates nothing used are gone, the empty protocol crate last, along with
  dependencies nobody imported.
- The docs describe what exists. The architecture page named a GPU renderer, an
  IPC service and telemetry that were never built, and the README banner
  promised a cold start nobody had measured.
- The tests run on Windows again. One test wrote a Windows path into JSON by
  hand, the backslashes broke it, and since b249 that failure stopped every
  test after it. CI now runs every suite even when one fails.

<!-- page -->

### Talking to the model

- The auto-compaction threshold follows the window: 97% at a million tokens,
  95% at 512k, 90% at 256k, 85% at 128k, 80% at 64k, 75% at 32k and below. One
  percentage cannot suit both ends: ten percent of a million tokens is a
  hundred thousand left empty, while ten percent of 32k is not one answer.
  Settings says which one is in force: *Enabled (auto: 85% for this window)*.
  A threshold you set by hand is still yours; the old shipped default of 90 was
  never a choice, so it becomes automatic.
- A finished thought no longer says it is still thinking. The block above a
  written answer read *Thinking: …* for the rest of the session; it reads
  *Thought: … (4s)* now, expanded or collapsed, and only says Thinking while
  the tokens are still arriving.
- The labels FlashAgent writes follow the conversation in **both** directions.
  Detection only ever switched to Russian, so an English chat on a config that
  said `ru` was labelled *Разбираю запрос* and nothing typed could change it
  back.
- The suggestion list no longer hangs on the screen while the context is being
  compacted. The command that opened it is long gone from the composer.

<!-- page -->

### The first five minutes

Walked from an empty home directory with the published build, as a new user
gets it, and fixed what that turned up.

- *"Welcome back"* greeted people who had never been here. It now says
  *Welcome* until there is a saved session to come back to.
- The interface language was Russian for everybody, because that was the
  shipped default and the wizard never asks. It follows the locale now, and
  what you type still overrides it.
- The tool-calling check printed its verdict to a screen the app then
  cleared, so the one thing a new user needed to read was gone before they
  could read it. It is now the first line of the conversation: *Tool-calling
  check: 6/8 — unreliable: expect to babysit it.*
- That check ran before the "do you trust this directory?" question, so the
  first thing a new user did was wait a minute and only then get asked where
  they were. The instant question comes first.

<!-- page -->

### Smaller things

- Approval cards name files relative to the project. An edit showed
  `target: /tmp/.../project/main.rs` and a diff starting `--- a//tmp/...`; it
  now shows `target: main.rs`, and the six preview rows go to the change itself
  instead of repeating the file name.
- The what's-new screen can open a release with a note, and a note is not
  skipped by accident: it takes three presses to move past it. This one, for
  example.
- On Windows the prefill-time cache is saved. It looked for the home directory
  only in `HOME`, which Windows does not set.
- Long notes read properly here: wrapped lines no longer start with a space,
  *emphasis* is italic, a heading gets a blank row above it, and Tab keeps you
  on the entry you were reading.

## b250 — compaction you can watch, and what a picture costs

- Compaction says what it is doing, in the chat, where it belongs: *Compacting
  context...* becomes *Context compacted · 12K saved · the conversation so far
  is now a summary*. It changes what the model remembers, so it is part of the
  conversation and not a notice that fades.
- **Compaction was quietly failing on larger local models.** The summary had
  twelve seconds to arrive and five between chunks; a 35B writing at ten tokens
  a second never finished, so every compaction fell back to a list of truncated
  snippets. The budget now fits a real model, and the summary is asked for by
  section (goal, decisions, files, facts, state, next), so what the next turn
  needs cannot be summarised away. Checked end to end: after compaction the
  model still answered with a port number and a branch name that existed only
  in the part that was summarised.
- The auto-compaction threshold looks at more than a percentage. It compacts
  when the next turn would not fit (sized from what the last turn cost)
  rather than waiting for a line to be crossed and discovering the overflow
  mid-turn; and it does not compact a conversation whose bulk is the system
  prompt and tool schemas, where summarising frees nothing and costs the recent
  context.
- The attachment row says what a picture will cost: `attached screenshot
  1440×900 · ~1.2k tokens`. The number is measured against the server once per
  model, because it cannot be guessed: a Qwen charges by area (about a token
  per thousand pixels, measured), a Gemma a flat rate per image.
- No emoji in the attachment row.
- The what's-new screen shows the changelog's emphasis as emphasis. It printed
  `**Pictures.**` with the asterisks.

## b249 — pictures

- `view_image`. The model can open a picture in the project itself: a diagram
  in `docs/`, a screenshot in a bug report, a mockup to build from. The picture
  comes back as a picture, in a message of its own, because most servers take
  only text in a tool result. Offered only to models that can see,
  refuses anything outside the working directory, and refuses a file too large
  to send with its size rather than failing the turn. Verified: qwen3.6-35b
  opened a diagram and described the two boxes and the arrow between them.
- A file named in a sentence stays a mention; only a written-out path attaches
  itself. Otherwise asking "what is in diagram.png?" quietly sent a megabyte.
- **Pictures.** `Ctrl+V` pastes a screenshot straight from the clipboard into
  the message: the composer shows `📎 screenshot 1440×900`, `Ctrl+Z` takes it
  back, and the model sees it. Dropping an image file on the window works too,
  as does naming one in the text. Verified end to end: a drawn digit pasted
  into a chat with qwen3.6-35b came back as "7".
  A model that cannot see is named as such when you attach, rather than letting
  you send into the dark, and pictures survive `--resume`.
- Every tool call now explains itself, reads and searches included. The header
  was recommended but optional for them, and a capable 35B model wrote one
  exactly never, so a search read `Searched "**/*.rs"` while an edit read like
  a sentence. It is asked for on every call now: `Find all .rs files in the
  project · "**/*.rs"`, `Read main.rs contents`.
- Paths inside the project are shown relative to it. A line reading `Read
  /tmp/.../audit_proj/main.rs` was all prefix and
  no information.
Found by running every surface of the app against a real model and reading
what the server actually received.

- Fixed: switching models kept the previous model's thinking profile, so
  FlashAgent asked a model that cannot reason for a reasoning effort. LM Studio
  logged *"'minimal' reasoning effort is not directly supported"* on every
  turn. A profile belongs to a model, and is now re-derived when the model
  changes; a model discovery knows nothing about gets no thinking fields at all.
- Fixed: a model switch also overwrote your effort setting: `auto` became
  `off` the moment the server loaded a model without reasoning, and stayed off
  for every model afterwards. The setting is yours; `/effort` now says "this
  model does not reason; kept for the next one" instead of silently changing it.
- A turn parked on an approval card said "Generating response...". It is not
  generating anything; it says **Waiting for your answer**.
- Esc on an empty prompt quit immediately. It now asks, and the session is
  saved either way.
- Tool cards keep the facts next to the model's header: `Create note.txt with
  text hello · note.txt +1`. The header said what it meant to do; only the card
  says what happened to the tree. A header that already names the file gets
  only the part it left out.
- A declined tool call told the model "denied by user", which one model read as
  a privilege error and started asking for sudo. It now says the user declined,
  and not to retry or work around it.
- `/diff` said "working tree clean" with six untracked files in the directory.
  It now says what it actually checked: tracked files, and how many untracked
  ones it did not.
- `/export` wrote `session_session_1789.md`.
- Skills are listed by their own `description:`, not "Skill defined in greet.md".
- A resumed `/goal` showed its whole internal directive as if you had typed it.

## b246 — memory that survives the session

- The what's-new screen opens with the claims, not the whole text: one line
  per change, with `…` where there is more and `tab` to read it. Five
  paragraphs at once is a wall nobody reads.
- Memory the model keeps for itself. One fact per file under `memory/`, with
  `MEMORY.md` as an index of one line each, so what is remembered no longer
  grows until it crowds out the conversation it was meant to help. Every fact
  carries its type (preference, decision, reference, work) and the date it was
  written, because a note that does not say when it was true quietly outlives
  the decision it recorded. Facts about you go global and follow you into every
  project and every model; facts about the codebase stay with the project.
- The model now writes memories without being asked. The tools existed before
  this, but nothing in the prompt said what was worth remembering, so it never
  used them. It is told now (corrections you gave it, decisions and their
  reasons, commands that are not discoverable), and told what is NOT worth it:
  anything the code, git history or README already says.
- `/memory` shows everything remembered, in both scopes: `d` forgets one, and
  `e` sends the model a note about the one under the cursor ("this is out of
  date, I use just test now"), and it corrects the memory itself. Memory
  written without being asked has to be visible and reversible.
- Writing a memory is announced on the line under the input, with a pointer to
  `/memory`.
- Fixed: the what's-new screen did not appear for anyone updating into b245.
  Nobody had a recorded version yet (that field ships in b245), and an absent
  version was read as a first run. An existing config with no version is now
  read as what it is: someone who updated, and has news to read.

Beta builds are numbered `bNNN` and ship on the rolling `beta` pre-release.
Stable versions start at `v1.0.0` and ship on the rolling `stable` release.

## b245 — auto effort that learns, and a screen that speaks your language

- Auto effort learns from how the turns actually go. The guess about a task is
  made before the model has said a word, so it cannot know that *this* model
  thinks for two minutes about a one-line answer, or that it fumbles tool calls
  unless given room. Now the turns are watched (a failed tool call or a
  Ctrl+R asks for more thinking, a mountain of reasoning with a sentence of
  answer and nothing done asks for less, stopping it mid-thought counts as too
  slow), and the level is nudged by at most one preset step, only after three
  consistent turns, fading back to neutral as soon as the turns stop
  complaining. Learned per model, kept in `~/.flashagent/effort.json`, and
  `/effort` says what it settled on: *Auto (per turn; learned one step down,
  after 7 turns)*. A preset you picked by hand is never second-guessed.
- Fixed: the recap under a turn often never appeared. The request was capped at
  512 tokens, and a model told not to think thinks anyway: one run spent 361
  of them reasoning and was cut off before it closed its JSON, so nothing was
  shown. The budget now covers that, the recap is asked for first so it
  survives a cut-off, and a sentence that did finish is kept even when the
  brace after it never arrived.
- Fixed: a Russian chat was labelled in English: `Thought: Analyzing Request`,
  `Planning Implementation`. Those names are FlashAgent's own, and they now
  follow the conversation: `Разбираю запрос`, `Планирую реализацию`. A stage
  lifted out of the model's own reasoning is still shown exactly as it wrote
  it: translating a quote would put words in its mouth.
- Fixed: listing the working directory read `Searched search`. It now reads
  `Searched the project`.

- After an update, FlashAgent shows what arrived. One release per screen,
  entries appearing one at a time, `enter` to move on and `esc` to skip the
  rest: read straight out of this file, so the screen cannot claim a feature
  that did not ship. It appears exactly once per version, never on a first
  run, and `/whatsnew` reopens it whenever you want. A fresh install is
  stamped silently, so nobody is greeted by a year of history.

- Narrow terminals no longer cut text in half. Lines built from several facts
  now drop whole facts when the width runs out (`gemma-4-e2b · auto · 64k`
  becomes `gemma-4-e2b · auto`, not `gemma-4-e2b · auto [off`); the composer
  shortens its prompt, and a tip too long for two lines ends on a word. A
  test renders the welcome card at six widths down to 30 columns and fails if
  any row overflows.
- Short windows show the real mascot again. They had their own hand-drawn
  "mini" version that still had the old round eyes, so the creature changed
  species when the window got short.

- Backend failures are explained instead of dumped. `llm: http: error sending
  request for url (http://localhost:1234/v1/chat/completions)` now reads *No
  model server answered at http://localhost:1234/v1*, with a line saying what
  to do and the original text kept underneath. A missing model points at F3, a
  full context at `/compact`, a rejected key at the settings, a dropped stream
  at the server's own log. Anything unrecognised keeps its own words rather
  than being smoothed into a confident guess.
- An unreachable model server says so when you start, not when you send your
  first prompt, and takes it back by itself once the server answers.
- Auto reasoning effort judges the task instead of the vocabulary: it used to
  match forty English keywords, so Russian prompts matched none of them, and
  it measured length in bytes, which made every Cyrillic sentence "long" and
  sent it to maximum reasoning.

- The composer says what the turn is actually doing instead of "Working on
  task": waiting for the model, thinking, running the tool the model named,
  reading the result, writing the answer, stopping. Every one of those comes
  from something the loop reported. There is deliberately no "almost done",
  because the program does not know that.

- Tool calls now carry a one-line explanation the model writes itself, and
  that line is what you read: `Add the missing null check to parser.rs`
  instead of `Editing parser.rs`. It is required for anything with
  consequences (writes, patches, shell commands) and recommended for reads
  and searches, so the cheap calls stay cheap. When a call fails, the same
  sentence says so: `Failed to add the missing null check to parser.rs`. The
  expanded card underneath is unchanged: the explanation is the model's
  stated intent, the card is what actually happened.

- Changing the release channel now asks first. It replaces the binary with a
  different line of builds, so the card says what that means (moving down to
  stable can take features away and reset the settings they introduced), and
  names the version you would land on. Answering no puts back only the
  channel: everything else you changed in the same visit stays applied. If the
  channel you picked has nothing published on it yet, it says that instead of
  pretending there is a version waiting.

- Messages that appear on their own (an update installing, the context being
  compacted) now live on the line under the input rather than in the composer.
  The composer answers what you just did; something you did not ask for must
  not take that spot. They also share the line with the live token counters
  while a turn is running, instead of waiting for it to finish, and the ones
  that stop being actionable dim out over their last second rather than
  blinking away.
- The recap and the follow-up suggestion now come back in the language of the
  conversation. "Write it in the language of the conversation" is not an
  instruction a small model follows; the language is now named outright,
  detected by script, and a Russian conversation that quotes Python still
  reads as Russian.

- `flashagent --tool-test` scores your model on eight scenarios the agent loop
  performs on real work, and `--all-models` does it for every chat model your
  server lists and prints a markdown table. The check also runs once after
  setup, so a model that cannot drive tools is something you learn in the first
  minute rather than the first hour. Results for four local models, the method
  and the raw output are in [docs/tool-calling.md](docs/tool-calling.md).

- One-line system notices moved out of the transcript and under the cursor.
  `[No models discovered]`, `[Usage: /verbose …]`, `Update b238 · [███░░] 52%`
  and the rest are addressed to the person at the keyboard, not to the
  conversation, and a chat full of them is a chat you stop reading. Anything
  with structure (a skills listing, a git diff, the `/goal` report) still
  belongs in the transcript and stays there.
- A finished update no longer says the same thing twice: the progress line
  disappears and the banner states the outcome.

- A single bad line in `config.json` no longer resets every setting. The
  loader used to throw the whole file away on any error, so one typo silently
  put you back on the default backend, model and permission mode. Now each
  field stands on its own: the broken ones fall back and are named on stderr,
  everything else is kept.
- Stored values are read whatever their case. `"Beta"`, `"beta"`,
  `"Accept Edits"` (the label the app itself shows) and `"accept_edits"` all
  mean what they look like: a config is edited by hand, and a capital letter
  was costing people their settings.
- CI keeps its build artifacts for three days instead of the default ninety.
  They only exist to hand binaries from the build jobs to the publish job in
  the same run (the release assets are the lasting copy), and two days of
  releases had filled the account's Actions storage with 2.3 GB of them.
- The README recordings are redone against the current build, and two were
  added where a still picture explains nothing: `/goal` being stopped by its
  step budget and handing back a report, and Ctrl+U downloading and installing
  an update. Each one is a real session against a local model, so the timings
  and token counts on screen are the ones it produced.

## b238 — no emoji in the tool cards

- Tool cards drop their emoji icons. `Edited notes.md +1 -0`, `Read
  src/main.rs (120 lines)`, `Analyzed src/`: the extension already says what
  a file is, so the icon carried nothing, and being two columns wide next to
  one-column glyphs it made listings fail to line up. Directories still end in
  `/`, the way `ls -F` marks them. A test keeps them out.

## b237 — no lightning left

- The last two lightning bolts are gone: the welcome card says `FlashAgent
  Engine` plainly, and a shell script is marked `$` rather than an emoji,
  which is also one column wide instead of two.

## b236 — updates you can watch

- The status line drops the lightning emoji from its numbers: `TTFT 6.84s
  (495 t/s prefill)`, `Prefill ~1.2s`, `cache 62%`. A telemetry row is meant
  to be read, not decorated.
- Ctrl+U (and `/update`) now checks, downloads and installs in one go, with
  the download visible: `Update b235 · [████████░░░░░░░░] 52% · 3.4/6.6 MB`,
  then `verifying checksum...`, `installing...`, and the line lands on
  `installed · restart FlashAgent to run it`. It rewrites one line rather than
  stacking up, and a background update stays silent as before.
- Fixed: an installed `flashagent` refused to update while you stood in the
  FlashAgent repository, claiming to be a dev build. What decides that is
  where the binary lives, not where you are, and the repository is exactly
  where you are when you notice there is a new build.
- Fixed: opening FlashAgent and closing it without saying anything saved a
  session and offered a `--resume` id that restored nothing. The history is
  never really empty (it opens with the system prompt), so the check now
  looks for an actual user message.

## b235 — budgets, a mascot that means something

- While the model works, the mascot's face sits in the status line,
  `(•_•) [Manual] · Generating response...`, blinking and winking on the
  turn's own clock. The welcome card is gone by then, so this is the only
  place it can keep you company.
- Fixed: `--resume` drew only the top border of the welcome card. The card is
  animated in row by row on start-up, and a resumed session prints its
  messages over it immediately, which stopped the animation halfway. A resumed
  session now gets the whole card at once.
- The follow-up suggestion above the input box no longer offers prompts the
  assistant meant for you ("Расскажи о своём проекте и опиши, в чём нужна
  помощь"). Pressing → sends the suggestion to the model, so a question aimed
  at you was worse than no suggestion at all; those are now dropped, and the
  analyzer is told plainly to write a message the assistant can answer on its
  own, in the language of the conversation. The giveaway is the object, not
  the verb: "расскажи об архитектуре" still passes.
- The mascot is drawn properly. A terminal cell is twice as tall as it is
  wide, so the old sprite (one pixel per cell) came out as a stretched,
  spiky kite. It now draws two pixels per cell, which makes the pixels square
  and the shape round. It also breathes (the highlight rises and falls over
  about three seconds), and the welcome card draws itself in from the top over
  half a second on start-up.
- The mascot's face reports whether the model server answered: eyes open and a
  smile when it did, eyes shut and drained colour when it did not, neutral
  while the first check is still running. Discovery reruns every few seconds,
  so starting your server turns the face around by itself. On a first run
  that is the difference between "nothing happens" and knowing why.
- `/goal` takes budgets: `/goal [--steps N] [--time 30m] [--tokens 200k]
  <task>`, defaulting to 250 steps and one hour. `--tokens` counts generated
  tokens only: with a prefix cache, a total-token budget mostly measures how
  long the conversation is. The status line shows the burn-down live
  (`step 12/250 · 4.2k tok · 3m05s/1h0m`), and the run ends with a report card
  built from loop events, not from the model's own account: steps, generated
  tokens, elapsed, files created and edited, shell commands that failed, and
  an explicit INCOMPLETE when a budget (or Esc) ended the run.
- The command is just `flashagent`. Packages, tarballs, the AppImage and the
  installers no longer add a `flashagent-tui` alias (reinstalling removes the
  old one); in-app hints use the new name. The empty `crates/app` is gone.
- External (MCP) tools run without approval only when your `.mcp.json` marks
  them `read_only` / lists them in `read_only_tools`. Tool names like `get_*`
  and the server's own `readOnlyHint` no longer skip the approval card.

## b233 — end-to-end audit

A full audit that traced every user-visible feature from key press to model,
tool and screen, then fixed what did not hold up. Every fix has a regression
test; the whole stack was also exercised live against LM Studio
(`gemma-4-e2b-it-qat@q4_k_xl`) in a real terminal.

### Tool calling and the agent loop
- Tool calls that models write as text (`<tool_call>`, `[TOOL_CALLS]`, bare
  JSON) are now executed. The parser existed but was never wired in; it only
  accepts names of advertised tools, never looks inside code fences (tracked
  across streamed chunks), runs every call of a Mistral array, and never
  "completes" a block that was cut off.
- Interrupting a turn no longer corrupts the conversation: every recorded tool
  call gets a result (`cancelled by user`) and partial answer text is kept, so
  the next request is valid and the model knows what happened.
- Servers that omit or repeat tool-call ids get unique 9-character ids (the
  shape Mistral templates require); nameless calls are dropped.
- A backend error mid-turn no longer discards the steps that already ran;
  a turn that ends without any reply is closed so strict chat templates
  (Gemma, Mistral) never see two user messages in a row.
- The stall-recovery nudge no longer leaks into history as a fake user message.
- Tool calls cut off by the output token limit are no longer executed (JSON
  repair could "complete" a truncated path or command into a different one);
  the model is told to resend them.

### LLM backend
- A persistent HTTP 400 recursed until the stack overflowed and the app
  aborted. Adaptation is now bounded: learn thinking presets only from errors
  about thinking, then fall back to fewer optional fields, then give up.
- Errors a server reports inside the stream (e.g. context overflow) surface as
  errors instead of an empty answer.
- The 10-minute hard request timeout is replaced by connect + idle timeouts, so
  long generations on slow local models are no longer cut off.
- `network_retries` now retries connection failures (it was never read);
  requests that may already have reached the server are never retried.
- Tool arguments sent as JSON objects (Ollama and older vLLM) are accepted.

### Permissions and safety
- "Always" on a shell approval card allowed every shell command for the rest
  of the session. It now adds per-segment rules: `program subcommand` with
  flags becomes a prefix rule (`cargo test ...`), anything else is allowed
  only verbatim (`rm -rf build` never grows into `rm -rf build ~`).
- Shell allow-rules never match commands containing `$(`, backticks,
  redirections, backslash escapes or `$'..'`.
- The permission check, the approval card, the diff preview and the tool now
  read arguments through one resolver, so the command that is approved is the
  command that runs (a stray `"arguments"` wrapper could make them differ).
- The approval card always shows the command, path or MCP arguments being
  approved: wrapped, never clipped, with whitespace padding made visible and
  control characters neutralised.
- MCP read-only annotations (`readOnlyHint`) and the `read_only` /
  `read_only_tools` settings in `.mcp.json` now actually skip approval cards.
- Interrupted or timed-out shell commands are killed with their whole process
  tree; a backgrounded child no longer hangs the tool call; stdin is closed.
- Subagents are cancelled together with the turn that spawned them.

### MCP
- Server-initiated requests (`roots/list`, `ping`, ...) are answered and can no
  longer be mistaken for replies to our own requests.
- The client no longer advertises capabilities it does not implement.
- `tools/list` pagination, invalid-argument errors, and a real "Error"/"Stopped"
  status instead of showing broken servers as "Disabled".
- Timed-out or cancelled requests are forgotten and the server is sent
  `notifications/cancelled`.

### TUI
- Esc / Ctrl+C interrupt cooperatively (3 s hard-abort fallback) instead of
  killing the turn and discarding its history. Ctrl+C on an approval or
  question card now denies and interrupts instead of quitting the app.
- Settings open on the live session state and only persist defaults you change
  there (the view no longer writes the config file itself); "Run Tool Test"
  runs a real tool-calling probe (it always said "passed").
- `/compact` keeps the current turn intact and folds the summary into the single
  system message (it could orphan tool results or stack system messages).
- `--resume` no longer stacks an old system prompt, keeps compaction summaries
  from older sessions, and reports a missing session.
- The context gauge counts the real tool schemas and no longer double-counts memory.
- Late recaps no longer derail the live turn's rendering.
- `/effort default` uses the server's default preset; unknown efforts are rejected.
- `/skills` exists (it was advertised); skills resolve from project and global dirs.
- Removed settings that were never wired to anything (theme, accordion, approval
  policy, git diff preview, smart commit) and tips that advertised missing features.
- Errors render as error lines instead of fake user messages; update failures
  are reported instead of swallowed.

### Updater and releases
- Downloads are verified against the release `SHA256SUMS`.
- A Windows `.zip` (or any package) is never written in place of the executable.
- The updater picks the newest release by version, never downgrades a beta in
  the background, never falls back to another platform's archive, and keeps
  updating when you work inside other Rust projects.
- Releases publish to rolling `beta` / `stable` channels with checksums and a raw
  Windows executable.
- CI was red on Windows (bash-only MCP tests); fixed.
