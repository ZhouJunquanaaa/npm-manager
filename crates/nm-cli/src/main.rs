mod server;
mod updater;

use clap::{Args, Parser, Subcommand};
use nm_core::auto_update::plan_auto_upgrades;
use nm_core::npm::updates;
use nm_core::{AutoUpdateConfig, CoreService, LogSink, LogStream, NodeVersion, UpgradePackageTarget};
use server::{run_web_server, WebServerConfig};
use std::process::ExitCode;
use tokio_util::sync::CancellationToken;

#[derive(Parser, Debug)]
#[command(
    name = "npm-manager",
    version,
    about = "Node.js 版本与全局 npm 包管理 CLI / Web 服务",
    long_about = "支持在 Linux 服务器无头环境中一键启动 Web 管理面板（npm-manager web --port 5039），并支持定时检查包更新与自动升级。"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// 启动 Web 管理端与后台定时自动更新服务（例如：npm-manager web --port 5039）
    Web(WebArgs),

    /// 查看当前探测到的 Node 版本管理器、Node 版本与定时更新配置
    Status(StatusArgs),

    /// 在终端直接检查全局 npm 包更新（展示最新通道与其他 dist-tags）
    Check(CheckArgs),

    /// 在终端执行一次检查并按规则自动升级过期的全局 npm 包
    Upgrade(UpgradeArgs),
}

#[derive(Args, Debug)]
struct WebArgs {
    /// 监听地址（默认 0.0.0.0，允许局域网/远程访问）
    #[arg(long, default_value = "0.0.0.0", env = "NPM_MANAGER_HOST")]
    host: String,

    /// 监听端口（默认 5039）
    #[arg(short = 'p', long, default_value_t = 5039, env = "NPM_MANAGER_PORT")]
    port: u16,

    /// 可选访问密码（设置后网页端和 API 需要验证 Token）
    #[arg(short = 't', long, env = "NPM_MANAGER_TOKEN")]
    token: Option<String>,

    /// 定时检查更新间隔（分钟，最小 5 分钟）；传入后自动启用定时调度
    #[arg(long, value_name = "MINUTES", env = "NPM_MANAGER_CHECK_INTERVAL")]
    interval: Option<u64>,

    /// 定时检查发现更新时自动升级包；传入后自动启用定时调度
    #[arg(long, env = "NPM_MANAGER_AUTO_UPGRADE")]
    auto_upgrade: bool,

    /// 自动升级时跳过大版本更新 (Major)
    #[arg(long, env = "NPM_MANAGER_SKIP_MAJOR")]
    skip_major: bool,

    /// 允许自动升级内置 npm（仅限 latest 稳定版）
    #[arg(long, env = "NPM_MANAGER_INCLUDE_NPM")]
    include_npm: bool,

    /// 排除不参与自动升级的包名（可重复传入或用逗号分隔）
    #[arg(long = "exclude", value_delimiter = ',')]
    exclude: Vec<String>,

    /// 启动 Web 服务后立即触发一次定时检查/自动升级
    #[arg(long)]
    run_now: bool,
}

#[derive(Args, Debug)]
struct StatusArgs {
    /// 以 JSON 格式输出
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct CheckArgs {
    /// 仅检查匹配的 Node 版本（按版本 ID 或版本号如 v22.14.0 过滤）
    #[arg(long = "node-version", short = 'n')]
    node_version: Option<String>,

    /// 临时指定 npm Registry 地址
    #[arg(long)]
    registry: Option<String>,

    /// 以 JSON 格式输出
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UpgradeArgs {
    /// 仅升级匹配的 Node 版本（按版本 ID 或版本号过滤）
    #[arg(long = "node-version", short = 'n')]
    node_version: Option<String>,

    /// 临时指定 npm Registry 地址
    #[arg(long)]
    registry: Option<String>,

    /// 跳过大版本更新 (Major)
    #[arg(long)]
    skip_major: bool,

    /// 允许升级内置 npm（仅限 latest）
    #[arg(long)]
    include_npm: bool,

    /// 排除不升级的包名（可重复传入或用逗号分隔）
    #[arg(long = "exclude", value_delimiter = ',')]
    exclude: Vec<String>,

    /// 仅预览待升级列表，不实际执行 npm install
    #[arg(long)]
    dry_run: bool,
}

fn filter_versions_by_cli(versions: &[NodeVersion], filter: Option<&str>) -> Vec<NodeVersion> {
    let Some(raw) = filter.map(str::trim).filter(|s| !s.is_empty()) else {
        return versions.to_vec();
    };
    let clean = raw.trim_start_matches(['v', 'V']);
    versions
        .iter()
        .filter(|v| {
            v.id == raw
                || v.version == raw
                || v.version.trim_start_matches(['v', 'V']) == clean
        })
        .cloned()
        .collect()
}

fn stdout_sink() -> LogSink {
    LogSink::new(|line| match line.stream {
        LogStream::Stderr => eprintln!("{}", line.line),
        LogStream::Stdout | LogStream::System => println!("{}", line.line),
    })
}

async fn run_status(service: &CoreService, args: StatusArgs) -> Result<(), String> {
    let (_, overview) = service.resolve_overview(true).await;
    let auto_status = service.get_auto_update_status().await;

    if args.json {
        let out = serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "overview": overview,
            "autoUpdate": auto_status,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!(
        "npm-manager v{} ({} / {})",
        env!("CARGO_PKG_VERSION"),
        overview.os,
        overview.arch
    );
    println!("主管理器: {}", overview.primary_provider_id.as_deref().unwrap_or("无"));
    if let Some(active) = &overview.active_node_version {
        println!("当前生效: {active}");
    }

    println!("\n已探测到的版本管理器 ({}):", overview.providers.len());
    for p in &overview.providers {
        println!(
            "  - {} ({} 个版本) [{}]",
            p.display_name,
            p.version_count,
            p.root_dir.display()
        );
    }

    println!("\n已安装的 Node 版本 ({}):", overview.versions.len());
    for v in &overview.versions {
        let flags = [
            v.is_active.then_some("活跃"),
            v.is_default.then_some("默认"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        let flag_str = if flags.is_empty() {
            String::new()
        } else {
            format!(" [{flags}]")
        };
        println!(
            "  - {} ({}) · {} 个全局包{}  id={}",
            v.version, v.provider_id, v.package_count, flag_str, v.id
        );
    }

    let ac = &auto_status.config;
    println!("\n定时自动更新配置:");
    println!(
        "  状态: {} | 周期: 每 {} 分钟 | 自动升级: {} | 跳过 Major: {} | 内置 npm: {}",
        if ac.enabled { "已开启" } else { "未开启" },
        ac.interval_minutes,
        if ac.auto_upgrade { "开启" } else { "关闭" },
        if ac.skip_major { "是" } else { "否" },
        if ac.include_builtin_npm { "是" } else { "否" },
    );
    if !ac.excluded_packages.is_empty() {
        println!("  排除包: {}", ac.excluded_packages.join(", "));
    }
    Ok(())
}

async fn run_check(service: &CoreService, args: CheckArgs) -> Result<(), String> {
    let (ctx, overview) = service.resolve_overview(true).await;
    let versions = filter_versions_by_cli(&overview.versions, args.node_version.as_deref());
    if versions.is_empty() {
        return Err("未找到匹配的本地 Node 版本。".to_string());
    }

    let cfg = service.get_config().await;
    let reg = args.registry.or(cfg.npm_registry);
    let sink = if args.json {
        LogSink::new(|_| {})
    } else {
        stdout_sink()
    };

    let res = updates::check_updates_for_versions(
        &versions,
        &ctx,
        reg.as_deref(),
        &sink,
        |_| {},
        CancellationToken::new(),
    )
    .await
    .map_err(|e| e.to_string())?;

    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&res).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!("\nRegistry: {}", res.registry_used);
    for ver in &res.versions {
        println!(
            "\nNode {} ({}) — 已检查 {} 个包，{} 个可升级:",
            ver.version, ver.provider_id, ver.checked_count, ver.outdated_count
        );
        for pkg in &ver.packages {
            if let Some(err) = &pkg.error {
                println!("  [失败] {} ({}) — {}", pkg.name, pkg.current_version, err);
                continue;
            }
            let other_tags: Vec<String> = pkg
                .dist_tags
                .iter()
                .filter(|t| t.tag != "latest" && t.has_update)
                .map(|t| format!("{}@{}", t.tag, t.version))
                .collect();
            let extra = if other_tags.is_empty() {
                String::new()
            } else {
                format!(" [其他 tag: {}]", other_tags.join(", "))
            };
            if pkg.has_update {
                let rec = pkg.recommended_tag.as_deref().unwrap_or("latest");
                let target_ver = pkg
                    .dist_tags
                    .iter()
                    .find(|t| t.tag == rec)
                    .map(|t| t.version.as_str())
                    .or(pkg.latest_version.as_deref())
                    .unwrap_or("?");
                println!(
                    "  [可更新] {}  {} -> {} (@{}){}",
                    pkg.name, pkg.current_version, target_ver, rec, extra
                );
            } else if !other_tags.is_empty() {
                println!(
                    "  [通道最新] {} ({}){}",
                    pkg.name, pkg.current_version, extra
                );
            }
        }
    }
    Ok(())
}

async fn run_upgrade(service: &CoreService, args: UpgradeArgs) -> Result<(), String> {
    let (ctx, overview) = service.resolve_overview(true).await;
    let versions = filter_versions_by_cli(&overview.versions, args.node_version.as_deref());
    if versions.is_empty() {
        return Err("未找到匹配的本地 Node 版本。".to_string());
    }

    let app_cfg = service.get_config().await;
    let reg = args.registry.or(app_cfg.npm_registry);
    let sink = stdout_sink();

    let check_res = updates::check_updates_for_versions(
        &versions,
        &ctx,
        reg.as_deref(),
        &sink,
        |_| {},
        CancellationToken::new(),
    )
    .await
    .map_err(|e| e.to_string())?;

    let plan_cfg = AutoUpdateConfig {
        enabled: true,
        interval_minutes: app_cfg.auto_update.interval_minutes,
        auto_upgrade: true,
        skip_major: args.skip_major,
        include_builtin_npm: args.include_npm,
        excluded_packages: args.exclude,
        target_version_ids: Vec::new(),
    }
    .normalized();

    let (groups, skipped) = plan_auto_upgrades(&check_res, &plan_cfg);

    if !skipped.is_empty() {
        println!("\n按规则跳过的包 ({}):", skipped.len());
        for s in &skipped {
            println!(
                "  - [{}] {} ({}) -> {} ({})",
                s.version_label,
                s.name,
                s.current_version,
                s.latest_version.as_deref().unwrap_or("?"),
                s.reason
            );
        }
    }

    if groups.is_empty() {
        println!("\n没有需要升级的全局 npm 包。");
        return Ok(());
    }

    let mut targets: Vec<(NodeVersion, Vec<UpgradePackageTarget>)> = Vec::new();
    for g in groups {
        if let Some(node) = versions.iter().find(|v| v.id == g.version_id).cloned() {
            targets.push((node, g.packages));
        }
    }

    if args.dry_run {
        println!("\n[Dry Run] 将升级以下全局包:");
        for (node, pkgs) in &targets {
            for p in pkgs {
                println!(
                    "  - [{}] {}@{}",
                    node.version,
                    p.name,
                    p.tag.as_deref().unwrap_or("latest")
                );
            }
        }
        return Ok(());
    }

    let report = updates::execute_upgrades(
        &targets,
        &ctx,
        reg.as_deref(),
        &sink,
        |_| {},
        CancellationToken::new(),
    )
    .await
    .map_err(|e| e.to_string())?;

    println!(
        "\n升级结束：成功 {} 个，失败 {} 个。",
        report.succeeded.len(),
        report.failed.len()
    );
    if !report.failed.is_empty() {
        return Err(format!("有 {} 个包升级失败", report.failed.len()));
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "nm_core=info,nm_cli=info".into()),
        )
        .init();

    let cli = Cli::parse();
    let service = CoreService::new();

    match cli.command {
        Commands::Web(args) => {
            let has_sched_flags = args.interval.is_some()
                || args.auto_upgrade
                || args.skip_major
                || args.include_npm
                || !args.exclude.is_empty();

            if has_sched_flags {
                service
                    .apply_runtime_auto_update_overrides(
                        args.interval,
                        args.auto_upgrade.then_some(true),
                        args.skip_major.then_some(true),
                        args.include_npm.then_some(true),
                        (!args.exclude.is_empty()).then_some(args.exclude),
                        args.interval.is_some() || args.auto_upgrade,
                    )
                    .await;
            }

            let web_cfg = WebServerConfig {
                host: args.host,
                port: args.port,
                auth_token: args.token,
            };

            if let Err(err) = run_web_server(service, web_cfg, args.run_now).await {
                eprintln!("错误: {err}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Commands::Status(args) => match run_status(&service, args).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("错误: {err}");
                ExitCode::FAILURE
            }
        },
        Commands::Check(args) => match run_check(&service, args).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("错误: {err}");
                ExitCode::FAILURE
            }
        },
        Commands::Upgrade(args) => match run_upgrade(&service, args).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("错误: {err}");
                ExitCode::FAILURE
            }
        },
    }
}
