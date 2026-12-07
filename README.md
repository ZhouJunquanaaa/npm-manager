# Node & npm Manager

基于 **Rust + Tauri 2 + React** 构建的跨平台桌面端 Node.js 版本与全局 npm 包管理工具，支持 **macOS、Windows、Linux**。

## 核心功能

- **多来源自动探索与去重**：自动探测系统中安装的 `nvm`（同时支持 macOS/Linux `nvm-sh` 与 Windows `nvm-windows`）、`fnm`、`Homebrew`（含 `node` 与 `node@XX`）及系统自带 Node，通过真实路径规范化去重并自动判定主版本管理器。
- **极速全局 npm 包管理与一键更新**：Rust 直接文件系统扫描各版本隔离的全局 `node_modules`，支持 Scoped 包（`@scope/pkg`）、暴露 CLI 命令（`bin`）、`npm link` 符号链接标记与内置包（`npm`/`corepack`）保护；支持单版本与全版本并发去重检查更新、单包点击升级、当前版本及跨版本一键全部升级、安装与批量卸载。
- **npm / nvm / fnm 镜像源管理**：可视化查看并持久化修改 `npm`（`~/.npmrc`）、`nvm`（Shell `NVM_NODEJS_ORG_MIRROR` / Windows `settings.txt`）与 `fnm`（`FNM_NODE_DIST_MIRROR`）的镜像源，支持一键测速及全部切换国内镜像/恢复官方源。
- **远程版本目录与一键安装**：拉取官方 `nodejs.org` 或国内 `npmmirror` 镜像源发行列表（支持 LTS / 各主版本最新 / 安全更新筛选与本地缓存），一键调用主管理器安装并实时流式展示日志；支持勾选**安装完成后自动从旧版本迁移全局 npm 包**。
- **跨版本一键迁移全局 npm 包**：支持同管理器或跨来源（如系统 Node / Brew → `nvm`/`fnm`）迁移；提供差异预览、`@latest` / `@x.y.z` 版本策略切换、逐包隔离容错安装与失败包一键重试。
- **安全删除与任务中心**：删除 Node 版本前展示磁盘空间、默认/活跃警示与全局包数量并提供“先迁移再删除”快捷入口；底部任务中心支持实时终端日志、进度条与随时取消。

## 架构概览

```text
npm-manager/
├── crates/nm-core/     # 纯 Rust 核心引擎（零 GUI 依赖，可扩展 CLI/TUI）
├── src-tauri/          # Tauri 2 桌面端适配层（IPC 命令、后台任务锁与事件流）
├── src/                # React 19 + TypeScript + Tailwind CSS 前端界面
└── .github/workflows/  # macOS / Windows / Linux 跨平台测试与打包 CI
```

## 本地开发与构建

### 前置依赖

- Rust (`cargo` / `rustc`)
- Node.js & npm
- Linux 构建时需安装 Tauri 系统依赖：`libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf`

### 常用命令

```bash
# 安装前端依赖
npm install

# 启动 Tauri 开发模式
npm run tauri dev

# 运行 Rust 核心单元与集成测试
cargo test --workspace

# 构建跨平台桌面安装包（macOS .dmg，Windows .exe，Linux .deb）
npm run tauri build -- --bundles dmg   # macOS
npm run tauri build -- --bundles nsis  # Windows (.exe)
npm run tauri build -- --bundles deb   # Linux (.deb)
```

## 自动构建并发布三平台安装包到 GitHub Releases

仓库已内置 [.github/workflows/release.yml](.github/workflows/release.yml)，推送版本标签后会自动在 macOS（Apple Silicon + Intel）、Windows、Linux 原生环境构建 `.dmg`、`.exe`、`.deb` 并自动上传至 GitHub Releases：

```bash
git tag v0.1.0
git push origin main --tags
```

也可以在 GitHub 仓库的 **Actions → Release Installers (macOS / Windows / Linux) → Run workflow** 中手动触发构建发布。
