# FlashAgent Mobile (`b800`)

Standalone Android 9+ (API 28+) Jetpack Compose GUI backed directly by the FlashAgent Rust core (`flashagent-core`, `flashagent-llm`, `flashagent-tools`, `flashagent-tui`) via JNI.

No Termux, no PC bridge, no separate server required — the full agent loop, provider clients, tool calling, memory, rules, subagents, and Alpine Linux sandbox run directly inside the APK.

## Features

- **21 built-in provider presets + 4 protocols**: OpenAI-compatible, Anthropic, Gemini, and Ollama (cloud APIs & local LAN/on-device servers), with model discovery, server `display_name` / TUI `prettify_model_id` formatting, context window detection, and per-model reasoning effort presets.
- **Embedded Alpine Linux sandbox (`proot`)**: 1-tap Alpine minirootfs installation (`apk add`), bind-mounting the active project at `/workspace` and phone storage (`/storage/emulated/0`) at `/sdcard`, running with full permissions inside the sandbox.
- **Native Android shell (`android_sh`)**: separate `/system/bin/sh` tool alongside Alpine `run_shell`.
- **Full TUI feature parity**:
  - All 9 Settings sections (`Общие`, `Интерфейс`, `Модель и LLM`, `Инструменты`, `Стиль и характер`, `Цель (/goal)`, `Оркестратор`, `Субагенты`, `Обновления`) backed by `~/.flashagent/config.json`.
  - Slash commands: `/help`, `/model`, `/provider`, `/effort`, `/sandbox`, `/context`, `/usage`, `/diff`, `/memory`, `/rules`, `/tools`, `/tool-test`, `/agents`, `/export`, `/rewind`, `/compact`, `/safe`, `/verbose`, `/clear`, `/regenerate`, `/resume`, `/settings`.
  - Mid-flight steering while a response is streaming.
  - Read-only subagents (`researcher`, `reviewer`, `planner`).
- **Obsidian Precision UI**:
  - Custom Compose design system with Light, Dark, and pure `#000000` AMOLED themes + circular theme-reveal animation.
  - Full Markdown rendering: adaptive tables, syntax-highlighted code blocks, blockquotes, live reasoning timer, colored `git diff`, and circular context-fill indicator.
  - Inline workspace file viewer with syntax highlighting, interactive `~` folder browser, prompt editing/forking, and response speed (`t/s`) telemetry.
- **Android integration**:
  - Foreground service (`AgentForegroundService`) with live notification & one-tap Stop keeps long agent turns and Alpine commands alive when the screen turns off.
  - Share target (`ACTION_SEND`) for sending text, links, or images from any Android app directly into FlashAgent.
  - Encrypted local chat history (`AES-256-GCM` backed by Android Keystore in `noBackupFilesDir`).

## Build on Linux x86-64

Requirements: JDK 21, Android SDK platform 36, build tools 37.0.0, NDK 27.0.12077973, and Rust with `aarch64-linux-android` and `x86_64-linux-android` targets.

Run from the repository root:

```sh
# 1. Rust unit tests for the mobile engine
cd mobile/native && cargo test --locked --target-dir ../../target

# 2. Kotlin unit tests + optimized preview APK (arm64-v8a + x86_64)
cd ../
ANDROID_HOME=$HOME/android-sdk ./gradlew testDebugUnitTest assemblePreview

# 3. Install & launch on a connected device
adb -d install -r build/outputs/apk/preview/FlashAgentMobile-preview.apk
adb -d shell am start -n dev.flashagent.mobile.preview/dev.flashagent.mobile.MainActivity
```

Output APK: `mobile/build/outputs/apk/preview/FlashAgentMobile-preview.apk`.
