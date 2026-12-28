# Installation

[FlashAgent](../README.md) · [All guides](README.md)

The [quick start](../README.md#quick-start) scripts install the latest stable release, or the latest beta while no stable release exists. They check the download against the release's `SHA256SUMS`, put `flashagent` in `~/.local/bin` (`/usr/local/bin` as root) or `%LOCALAPPDATA%\Programs\FlashAgent` on Windows, and add that folder to your PATH. Both read these environment variables:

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

Install [Rust 1.88 or later](https://rustup.rs) and run the following commands.

```bash
git clone https://github.com/flashback7766/FlashAgent.git
cd FlashAgent
cargo build --release
./target/release/flashagent
```

Or install straight from the repository: `cargo install --git https://github.com/flashback7766/FlashAgent flashagent-tui`.
</details>
