# Node & npm Manager

**English** | [简体中文](README.zh-CN.md)

A fast, cross-platform desktop application for managing local **Node.js versions** and **global npm packages**, built with **Rust + Tauri 2 + React 19 + TypeScript + Tailwind CSS**. Available for **macOS**, **Windows**, and **Linux**.

[![Latest Release](https://img.shields.io/github/v/release/ZhouJunquanaaa/npm-manager?style=flat-square&color=10b981)](https://github.com/ZhouJunquanaaa/npm-manager/releases/latest)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue?style=flat-square)](https://github.com/ZhouJunquanaaa/npm-manager/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-slate?style=flat-square)](Cargo.toml)

---

## Key Features

- **Multi-Source Auto-Discovery & Deduplication**
  Automatically detects local installations from `nvm` (both Unix `nvm-sh` and `nvm-windows`), `fnm`, `Homebrew` (`node` & `node@XX`), and System Node. Canonicalizes binary paths to eliminate duplicates, identifies the active/default versions, and determines the primary version manager.

- **One-Click Manager Setup (Zero-Environment Bootstrap)**
  If no Node runtime or version manager is detected on your machine (`system`, `nvm`, `fnm`, `Homebrew`), the app provides a guided one-click installer for **`fnm`** (recommended), **`nvm`**, or **`Homebrew`**. Strictly enforces **single-manager anti-conflict protection** on both UI and backend so multiple managers never clash in `PATH`.

- **Fast Global npm Package Management & Multi-Tag Update Detection**
  - Direct Rust filesystem scanning of each Node version's isolated global `node_modules`—supporting scoped packages (`@scope/pkg`), exposed CLI `bin` commands, and `npm link` symlinks. Only built-in `npm` itself is protected from uninstall (and can be upgraded strictly to `latest`); other packages such as `corepack` can be updated, migrated, or uninstalled freely.
  - Concurrent, deduplicated update checking across one or all Node versions with live streaming logs.
  - **Full `dist-tags` awareness**: inspects and displays all registry tags (`latest`, `next`, `rc`, `beta`, `alpha`, `canary`, and custom tags) with channel-aware prerelease tracking (e.g., an installed `2.0.0-alpha.3` tracks newer `alpha` releases automatically).
  - **Safe confirmation modal**: clicking any tag pill or upgrade action opens a confirmation dialog showing the version diff, tag switcher, and exact `npm install -g <pkg>@<tag>` command before executing. Also supports one-click single-version and cross-version bulk upgrades with per-package tag selection.

- **Cross-Version Global Package Migration (Copy & Move)**
  Migrate global packages between any two Node versions—even across different managers (e.g., System/Homebrew → `nvm`/`fnm`). Supports:
  - **Copy mode** (keep source packages) and **Move / Cut mode** (safely removes source packages only after target installation succeeds, with shared-prefix safety guards).
  - Version strategies (`@latest` vs exact `@x.y.z`), diff preview, one-click source/target swap, isolated fault-tolerant installation, and one-click retry for failed items.

- **Remote Node.js Release Browser & One-Click Install**
  Fetches Node.js release catalogs from official `nodejs.org` or regional mirrors (with LTS, latest-per-major, and security filters), installs directly via your primary manager with real-time logs, and optionally migrates global packages automatically right after installation.

- **System Mirror Manager (`npm` / `nvm` / `fnm`)**
  View and persistently configure mirrors for `npm` (`~/.npmrc`), `nvm` (shell rc `NVM_NODEJS_ORG_MIRROR` / Windows `settings.txt`), and `fnm` (`FNM_NODE_DIST_MIRROR`). Includes built-in latency probing and one-click switch all / reset to official defaults.

- **Linux Headless CLI & Built-in Web UI (`npm-manager web`)**
  Ships a single standalone binary with zero GUI/WebKit dependencies and the full React Web UI embedded directly inside. Drop `npm-manager` into `/usr/local/bin` and run `npm-manager web --port 5039` to manage your Linux server's Node versions and global npm packages from any browser (supports `--host`, optional `--token` password protection, and live SSE task streaming), plus terminal commands (`status`, `check`, `upgrade`).

- **Scheduled Update Checks & Auto-Upgrade**
  Built-in background scheduler (available in both Linux Web CLI and Desktop app) that periodically checks global npm packages and optionally auto-upgrades outdated packages. Configurable from the Web UI or CLI flags: custom interval, enable/disable auto-upgrade, skip breaking Major updates, exclude specific packages, target specific Node versions, optional built-in `npm@latest` auto-upgrade, and persistent run history with per-package version diffs.

- **Signed In-App Hot Updates & Auto Cache Cleanup**
  Powered by `tauri-plugin-updater` with Ed25519 signature verification. Automatically checks for new releases, downloads updates in-app with live progress & cancel support, applies them with a single restart—no manual reinstall wizard needed—and automatically cleans up leftover update installers and stale temp caches in the background on startup to save disk space.

- **Safe Uninstall & Live Task Center**
  Displays disk usage, active/default warnings, and package counts before deleting a Node version (with a quick "Migrate First" action). The collapsible Task Center streams real-time stdout/stderr logs, progress bars, and cancellation controls for all long-running tasks.

---

## Download

Pre-built installers are published on [GitHub Releases](https://github.com/ZhouJunquanaaa/npm-manager/releases/latest):

| Platform | Package | Notes |
| --- | --- | --- |
| **macOS (Apple Silicon)** | `*_aarch64.dmg` | Supports in-app hot updates |
| **macOS (Intel)** | `*_x64.dmg` | Supports in-app hot updates |
| **Windows (x64)** | `*_x64-setup.exe` | NSIS installer; supports silent in-app hot updates |
| **Linux (x64)** | `*.AppImage` / `*.deb` | `.AppImage` is recommended for seamless in-place hot updates without `sudo` |
| **Linux CLI + Web (x64 / ARM64)** | `npm-manager-cli-linux-*.tar.gz` | Standalone headless binary (no GTK/WebKit required), includes embedded Web UI & auto-upgrade daemon |

---

## Linux CLI & Web UI Quick Start

Install the standalone `npm-manager` binary into `/usr/local/bin`:

```bash
# Example for Linux x86_64 (use aarch64 for ARM64 servers)
curl -fsSL https://github.com/ZhouJunquanaaa/npm-manager/releases/latest/download/npm-manager-cli-linux-x86_64.tar.gz -o npm-manager.tar.gz
tar -xzf npm-manager.tar.gz
sudo install -m 755 npm-manager /usr/local/bin/npm-manager
rm -f npm-manager npm-manager.tar.gz
```

Start the Web UI on port `5039` (listens on `0.0.0.0` by default):

```bash
# Basic Web UI
npm-manager web --port 5039

# With optional access password + scheduled auto-upgrade every 6 hours (skipping Major bumps)
npm-manager web --port 5039 --token your-secret --interval 360 --auto-upgrade --skip-major

# Other useful terminal subcommands
npm-manager status
npm-manager check
npm-manager upgrade --skip-major --dry-run
```

### Optional `systemd` Service (Run in Background on Linux)

```ini
# ~/.config/systemd/user/npm-manager.service
[Unit]
Description=Node & npm Manager Web CLI
After=network.target

[Service]
ExecStart=/usr/local/bin/npm-manager web --port 5039 --interval 360 --auto-upgrade
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now npm-manager.service
```

---

## Architecture

```text
npm-manager/
├── crates/nm-core/     # Pure Rust core engine, shared service, task bus & auto-update scheduler
├── crates/nm-cli/      # Standalone CLI + Axum Web server with embedded frontend assets
├── src-tauri/          # Tauri 2 desktop layer (thin IPC adapter + Ed25519 hot updater)
├── src/                # React 19 + TypeScript + Tailwind CSS v4 frontend (Tauri + Web dual transport)
└── .github/workflows/  # Cross-platform CI, desktop installers & Linux CLI release workflow
```

---

## Local Development & Building

### Prerequisites

- **Rust** (`cargo` / `rustc`)
- **Node.js & npm**
- **Linux only** (Tauri system libraries):
  ```bash
  sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf
  ```

### Commands

```bash
# Install frontend dependencies
npm install

# Launch Tauri development mode
npm run tauri dev

# Run Rust workspace unit & integration tests
cargo test --workspace

# Type-check & build the frontend bundle
npm run build

# Build standalone CLI + Web binary (embeds dist/)
cargo build --release -p nm-cli
./target/release/npm-manager web --port 5039

# Build platform installers locally
npm run tauri build -- --bundles dmg       # macOS (.dmg)
npm run tauri build -- --bundles nsis      # Windows (.exe)
npm run tauri build -- --bundles appimage  # Linux (.AppImage)
npm run tauri build -- --bundles deb       # Linux (.deb)
```

---

## Automated Multi-Platform Releases

The repository includes [.github/workflows/release.yml](.github/workflows/release.yml). Pushing a version tag triggers native builds on macOS (Apple Silicon & Intel), Windows, and Linux, signs updater payloads with `TAURI_SIGNING_PRIVATE_KEY`, generates `latest.json`, and publishes all artifacts to GitHub Releases:

```bash
git tag v0.1.4
git push origin main --tags
```

You can also trigger a release manually from **GitHub Actions → Release Installers (macOS / Windows / Linux) → Run workflow**.

---

## License

[MIT](Cargo.toml)
