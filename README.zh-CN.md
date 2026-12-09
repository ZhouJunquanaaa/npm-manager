# Node & npm Manager

[English](README.md) | **简体中文**

基于 **Rust + Tauri 2 + React 19 + TypeScript + Tailwind CSS** 构建的跨平台桌面端 **Node.js 版本与全局 npm 包管理工具**，支持 **macOS、Windows、Linux**。

[![Latest Release](https://img.shields.io/github/v/release/ZhouJunquanaaa/npm-manager?style=flat-square&color=10b981)](https://github.com/ZhouJunquanaaa/npm-manager/releases/latest)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue?style=flat-square)](https://github.com/ZhouJunquanaaa/npm-manager/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-slate?style=flat-square)](Cargo.toml)

---

## 核心功能

- **多来源自动探索与去重**
  自动探测本机安装的 `nvm`（同时支持 macOS/Linux `nvm-sh` 与 Windows `nvm-windows`）、`fnm`、`Homebrew`（含 `node` 与 `node@XX`）及系统自带 Node，通过真实路径规范化去重并自动识别当前生效/默认版本与主版本管理器。

- **零环境单管理器一键安装（防冲突保护）**
  当本机未检测到任何 Node 环境或版本管理器（系统 Node、`nvm`、`fnm`、`Homebrew` 均不存在）时，提供向导式一键安装 **`fnm`**（推荐）、**`nvm`** 或 **`Homebrew`**；前后端双重强制仅允许安装 1 个管理器，避免多管理器 `PATH` 冲突。

- **极速全局 npm 包管理与多 Tag 更新检测**
  - Rust 直接文件系统扫描各版本隔离的全局 `node_modules`，支持 Scoped 包（`@scope/pkg`）、暴露 CLI 命令（`bin`）与 `npm link` 符号链接标记；仅内置 `npm` 本身禁止卸载（支持检查更新且仅允许升级至 `latest` 最新稳定版），`corepack` 等其他包均可自由检查更新、切换 tag、升级、迁移与卸载。
  - 支持单版本与全版本并发去重检查更新，任务中心实时流式输出日志。
  - **完整 `dist-tags` 展示与通道感知**：完整解析并展示包在 Registry 上发布的全部标签（如 `latest`、`next`、`rc`、`beta`、`alpha`、`canary` 及自定义标签）；若当前安装的是预发布版（如 `2.0.0-alpha.3`），会自动追踪对应 `alpha` 通道的新版本。
  - **安全二次确认弹窗**：点击任意 tag 徽标、下拉标签菜单或升级按钮都会先弹出确认弹窗，清晰展示版本变化、目标 tag 切换及即将执行的 `npm install -g <pkg>@<tag>` 命令，防止误触直接更新；同时支持当前版本及跨版本一键批量升级（批量弹窗中亦可按包切换目标 tag）。

- **跨版本一键迁移全局 npm 包（复制 / 剪切双模式）**
  支持同管理器或跨来源（如系统 Node / Brew → `nvm`/`fnm`）迁移；提供**复制模式**（保留源版本包）与**剪切模式**（目标安装确认成功后才安全卸载源包，并自动跳过共享全局目录防误删）；支持差异预览、`@latest` / `@x.y.z` 策略切换、一键互换源/目标版本及失败包一键重试。

- **远程版本目录与一键安装**
  拉取官方 `nodejs.org` 或国内镜像源发行列表（支持 LTS / 各主版本最新 / 安全更新筛选与本地缓存），一键调用主管理器安装并实时流式展示日志；支持勾选**安装完成后自动从旧版本迁移全局 npm 包**。

- **npm / nvm / fnm 系统镜像源管理**
  可视化查看并持久化修改 `npm`（`~/.npmrc`）、`nvm`（Shell `NVM_NODEJS_ORG_MIRROR` / Windows `settings.txt`）与 `fnm`（`FNM_NODE_DIST_MIRROR`）的镜像源，支持一键测速及全部切换国内镜像 / 恢复官方源。

- **Linux 无头 CLI 与内置网页端（`npm-manager web`）**
  提供零 GUI/WebKit 依赖的单文件可执行程序 `npm-manager`，完整内嵌前端页面资源。放入 `/usr/local/bin` 后执行 `npm-manager web --port 5039` 即可在浏览器远程管理服务器上的 Node 版本与全局 npm 包（默认监听 `0.0.0.0`，支持 `--token` 访问密码保护与 SSE 实时任务流），同时提供 `status`、`check`、`upgrade` 终端子命令。

- **定时检查包更新与自动升级**
  Web CLI 服务端与桌面端均内置后台定时调度器，可在网页端或 CLI 启动参数中配置：自定义检查周期、开启/关闭发现更新自动升级、跳过大版本更新（Major）、排除特定包、限定作用的 Node 版本、是否自动升级内置 `npm@latest`，并持久化保存最近 50 次执行历史与升级前后版本详情。

- **软件内 Ed25519 签名热更新与启动自动清理缓存**
  基于 `tauri-plugin-updater` 实现自动检查更新与签名校验，应用内实时展示下载进度并支持随时取消，下载完成后一键重启即可生效，无需手动重装；每次启动后会在后台自动清理残留的历史更新安装包（含 Windows NSIS 临时安装目录）与过期缓存，节省磁盘空间。

- **安全删除与底部任务中心**
  删除 Node 版本前展示磁盘空间、默认/活跃警示与全局包数量并提供“先迁移再删除”快捷入口；底部任务中心支持实时终端日志、进度条与随时取消。

---

## 下载安装

前往 [GitHub Releases](https://github.com/ZhouJunquanaaa/npm-manager/releases/latest) 下载对应平台安装包：

| 平台 | 安装包 | 说明 |
| --- | --- | --- |
| **macOS (Apple Silicon)** | `*_aarch64.dmg` | 支持软件内热更新 |
| **macOS (Intel)** | `*_x64.dmg` | 支持软件内热更新 |
| **Windows (x64)** | `*_x64-setup.exe` | NSIS 安装包，支持静默热更新 |
| **Linux (x64)** | `*.AppImage` / `*.deb` | 推荐使用 `.AppImage`，免 `sudo` 直接支持原地热更新 |
| **Linux CLI + 网页端 (x64 / ARM64)** | `npm-manager-cli-linux-*.tar.gz` | 单文件无头二进制（免 GTK/WebKit 依赖），内嵌完整网页端与后台定时自动升级 |

---

## Linux CLI 与网页端快速使用

下载并安装 `npm-manager` 到 `/usr/local/bin`：

```bash
# 以 Linux x86_64 为例（ARM64 服务器请改为 aarch64）
curl -fsSL https://github.com/ZhouJunquanaaa/npm-manager/releases/latest/download/npm-manager-cli-linux-x86_64.tar.gz -o npm-manager.tar.gz
tar -xzf npm-manager.tar.gz
sudo install -m 755 npm-manager /usr/local/bin/npm-manager
rm -f npm-manager npm-manager.tar.gz
```

一键启动网页端（默认监听 `0.0.0.0:5039`）：

```bash
# 基础启动
npm-manager web --port 5039

# 开启访问密码保护 + 每 6 小时定时检查并自动升级（跳过大版本 Major 更新）
npm-manager web --port 5039 --token your-secret --interval 360 --auto-upgrade --skip-major

# 常用终端子命令
npm-manager status
npm-manager check
npm-manager upgrade --skip-major --dry-run
```

### 可选：`systemd` 后台常驻服务示例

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

## 架构概览

```text
npm-manager/
├── crates/nm-core/     # 纯 Rust 核心引擎、共享服务层、广播任务中心与定时自动更新调度器
├── crates/nm-cli/      # 独立 CLI 与 Axum Web 服务（单文件内嵌前端静态资源）
├── src-tauri/          # Tauri 2 桌面端薄适配层（IPC 桥接与 Ed25519 热更新）
├── src/                # React 19 + TypeScript + Tailwind CSS v4 前端（兼容桌面端与网页端）
└── .github/workflows/  # 跨平台测试、三端桌面安装包与 Linux CLI 发布流水线
```

---

## 本地开发与构建

### 前置依赖

- **Rust**（`cargo` / `rustc`）
- **Node.js & npm**
- **Linux 构建依赖**：
  ```bash
  sudo apt-get install -y libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf
  ```

### 常用命令

```bash
# 安装前端依赖
npm install

# 启动 Tauri 开发模式
npm run tauri dev

# 运行 Rust 核心单元与集成测试
cargo test --workspace

# 前端类型检查与生产构建
npm run build

# 构建单文件 CLI + Web 二进制（自动内嵌 dist/ 静态资源）
cargo build --release -p nm-cli
./target/release/npm-manager web --port 5039

# 构建跨平台桌面安装包
npm run tauri build -- --bundles dmg       # macOS (.dmg)
npm run tauri build -- --bundles nsis      # Windows (.exe)
npm run tauri build -- --bundles appimage  # Linux (.AppImage)
npm run tauri build -- --bundles deb       # Linux (.deb)
```

---

## 自动构建并发布三平台安装包

仓库已内置 [.github/workflows/release.yml](.github/workflows/release.yml)，推送版本标签后会自动在 macOS（Apple Silicon + Intel）、Windows、Linux 原生环境构建安装包并使用 `TAURI_SIGNING_PRIVATE_KEY` 签名生成 `latest.json`，自动上传至 GitHub Releases：

```bash
git tag v0.1.4
git push origin main --tags
```

也可以在 GitHub 仓库的 **Actions → Release Installers (macOS / Windows / Linux) → Run workflow** 中手动触发构建发布。

---

## 开源协议

[MIT](Cargo.toml)
