use crate::env::EnvContext;
use crate::error::{NmError, Result};
use crate::models::{
    MigrationItemResult, MigrationItemStatus, MigrationPackageItem, MigrationPlan,
    MigrationReport, MigrationRequest, MigrationVersionStrategy, NodeVersion,
};
use crate::npm::executor::install_global_packages;
use crate::npm::scanner::{is_builtin_package, scan_node_modules};
use crate::providers::LogSink;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct MigrationProgressUpdate {
    pub completed: usize,
    pub total: usize,
    pub current: MigrationItemResult,
}

pub fn plan_migration(source: &NodeVersion, target: &NodeVersion) -> MigrationPlan {
    let source_pkgs = scan_node_modules(&source.global_node_modules);
    let target_pkgs = scan_node_modules(&target.global_node_modules);

    let target_map: HashMap<String, String> = target_pkgs
        .into_iter()
        .map(|p| (p.name, p.version))
        .collect();

    let mut warnings = Vec::new();
    if source.id == target.id {
        warnings.push("源 Node 版本与目标 Node 版本相同，请选择不同的目标版本。".into());
    } else if same_directory(&source.global_node_modules, &target.global_node_modules) {
        warnings.push(
            "源版本与目标版本共享同一个全局 node_modules 目录，无需重复迁移全局包。".into(),
        );
    }

    let items = source_pkgs
        .into_iter()
        .map(|pkg| {
            let target_version = target_map.get(&pkg.name).cloned();
            let (recommended_selected, skip_reason) = if pkg.is_builtin {
                (
                    false,
                    Some("Node 内置包，目标版本已自带匹配版本".to_string()),
                )
            } else if pkg.is_symlink {
                (
                    false,
                    Some("本地符号链接 (npm link)，建议在本地源码目录手动重新链接".to_string()),
                )
            } else if let Some(ref tv) = target_version {
                (false, Some(format!("目标版本已安装 v{tv}")))
            } else {
                (true, None)
            };

            MigrationPackageItem {
                name: pkg.name,
                source_version: pkg.version,
                target_version,
                is_builtin: pkg.is_builtin,
                is_symlink: pkg.is_symlink,
                symlink_target: pkg.symlink_target,
                recommended_selected,
                skip_reason,
            }
        })
        .collect();

    MigrationPlan {
        source_version_id: source.id.clone(),
        target_version_id: target.id.clone(),
        source_label: format!("{} ({})", source.version, source.provider_id),
        target_label: format!("{} ({})", target.version, target.provider_id),
        items,
        warnings,
    }
}

pub fn format_migration_spec(
    name: &str,
    source_version: &str,
    strategy: MigrationVersionStrategy,
) -> String {
    match strategy {
        MigrationVersionStrategy::Latest => format!("{name}@latest"),
        MigrationVersionStrategy::Exact => {
            if source_version.is_empty() || source_version == "unknown" {
                format!("{name}@latest")
            } else {
                format!("{name}@{source_version}")
            }
        }
    }
}

pub async fn execute_migration<F>(
    target: &NodeVersion,
    req: &MigrationRequest,
    ctx: &EnvContext,
    log: &LogSink,
    on_progress: F,
    cancel: CancellationToken,
) -> Result<MigrationReport>
where
    F: Fn(MigrationProgressUpdate) + Send + Sync,
{
    let total = req.packages.len();
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    log.system(format!(
        "开始迁移 {} 个全局 npm 包到 Node {}（策略: {:?}）...",
        total, target.version, req.strategy
    ));

    for (idx, pkg) in req.packages.iter().enumerate() {
        if cancel.is_cancelled() {
            cancelled = true;
            log.system("迁移任务已取消，停止处理剩余包。");
            break;
        }

        if is_builtin_package(&pkg.name) {
            let item = MigrationItemResult {
                name: pkg.name.clone(),
                spec: pkg.name.clone(),
                status: MigrationItemStatus::Skipped,
                error: Some("已跳过受保护的内置包".into()),
            };
            on_progress(MigrationProgressUpdate {
                completed: idx + 1,
                total,
                current: item,
            });
            continue;
        }

        let spec = format_migration_spec(&pkg.name, &pkg.source_version, req.strategy);

        on_progress(MigrationProgressUpdate {
            completed: idx,
            total,
            current: MigrationItemResult {
                name: pkg.name.clone(),
                spec: spec.clone(),
                status: MigrationItemStatus::Installing,
                error: None,
            },
        });

        log.system(format!("[{}/{}] 正在安装 {} ...", idx + 1, total, spec));

        match install_global_packages(
            target,
            std::slice::from_ref(&spec),
            ctx,
            req.registry.as_deref(),
            log,
            cancel.clone(),
        )
        .await
        {
            Ok(()) => {
                succeeded.push(pkg.name.clone());
                log.system(format!("[{}/{}] {} 安装成功", idx + 1, total, spec));
                on_progress(MigrationProgressUpdate {
                    completed: idx + 1,
                    total,
                    current: MigrationItemResult {
                        name: pkg.name.clone(),
                        spec,
                        status: MigrationItemStatus::Success,
                        error: None,
                    },
                });
            }
            Err(NmError::Cancelled) => {
                cancelled = true;
                break;
            }
            Err(err) => {
                let err_msg = err.to_string();
                log.system(format!(
                    "[{}/{}] {} 安装失败: {}",
                    idx + 1,
                    total,
                    spec,
                    err_msg
                ));
                let item = MigrationItemResult {
                    name: pkg.name.clone(),
                    spec,
                    status: MigrationItemStatus::Failed,
                    error: Some(err_msg),
                };
                failed.push(item.clone());
                on_progress(MigrationProgressUpdate {
                    completed: idx + 1,
                    total,
                    current: item,
                });
            }
        }
    }

    log.system(format!(
        "迁移结束：成功 {} 个，失败 {} 个{}。",
        succeeded.len(),
        failed.len(),
        if cancelled { "（已取消）" } else { "" }
    ));

    Ok(MigrationReport {
        source_version_id: req.source_version_id.clone(),
        target_version_id: req.target_version_id.clone(),
        succeeded,
        failed,
        cancelled,
    })
}

fn same_directory(a: &std::path::Path, b: &std::path::Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}
