<div align="center">

<img src="docs/mascot.svg" width="128" height="96" alt="FlashAgent mascot">

# FlashAgent

**A terminal coding agent for local models and cloud APIs.**<br>
Read a codebase, review edits and run tests in one Rust application.

[![CI](https://github.com/flashback7766/FlashAgent/actions/workflows/ci.yml/badge.svg)](https://github.com/flashback7766/FlashAgent/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/flashback7766/FlashAgent?include_prereleases&display_name=release&color=cba6f7&label=release)](https://github.com/flashback7766/FlashAgent/releases)
[![License](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20Termux-89b4fa.svg)](https://github.com/flashback7766/FlashAgent/releases)

[Quick start](#quick-start) · [Providers](docs/providers.md) · [Keyboard shortcuts](docs/terminal.md#keybindings) · [Documentation](docs/README.md)

<img src="docs/screenshots/gifs/hero-chat.gif" width="100%" alt="A FlashAgent session in the terminal">

</div>

**Stable v1.0.0** · **Beta b835** · [Release channels](VERSIONING.md)

## Quick start

Install FlashAgent using the command for your platform or [download a release](https://github.com/flashback7766/FlashAgent/releases).

**Linux and Termux**

```bash
curl -fsSL https://raw.githubusercontent.com/flashback7766/FlashAgent/main/install.sh | bash
```

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/flashback7766/FlashAgent/main/install.ps1 | iex
```

Run `flashagent` in your project directory. The setup wizard can connect to a running local server such as LM Studio, Ollama, llama.cpp or FlashInference. You can also choose a cloud provider. Reopen the wizard with `flashagent --setup`.

[Installation options and source builds](docs/installation.md) · [Provider addresses and API keys](docs/providers.md)

## Your first session

Try asking **“Where does this project parse command-line arguments? Show me the files and the tests that cover them.”** Switch to Planning mode first if you want the agent to leave your files untouched.

| Task | In the terminal |
| --- | --- |
| Find a command or browse shortcuts | Ctrl+K or `/help` |
| Switch provider, model or reasoning effort | `/provider`, F3 or F4 |
| Review what the agent can change | `/mode` and `/rules` |
| Check context usage and inspect changes | F1 and `/diff` |
| Steer a running task | Type a follow-up and press Enter |
| Return to a saved chat | `/resume` or `flashagent --continue` |

**Check your model.** Run `flashagent --tool-test` to see which tool calls it can complete. [Read the test method](docs/tool-calling.md) or [compare recorded runs](docs/evaluation.md).

**Long tasks on beta.** Use `/persistent <task>` to keep working with your current permissions while the client stays open. Check progress with `/persistent status`. With providers other than FlashInference, the legacy `/goal` command can switch to Accept All and commit changes automatically. [Check the differences before starting a task](docs/terminal.md#persistent-tasks).

[Watch the terminal walkthrough](docs/walkthrough.md) · [Permissions](docs/terminal.md#permissions) · [Updates and privacy](docs/terminal.md#updates-and-privacy)

## Development

The desktop client runs in a single process. The Rust workspace contains the [agent loop](crates/core), [model clients](crates/llm), [tools](crates/tools), [terminal UI](crates/tui) and [updater](crates/svc). The [Android client](mobile/README.md) has its own build instructions.

With Rust 1.88 or newer, run the workspace checks from the repository root.

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

[Contributing](CONTRIBUTING.md) · [Architecture](ARCHITECTURE.md) · [Design principles](PHILOSOPHY.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
