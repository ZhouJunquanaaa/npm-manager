use crate::env::EnvContext;
use crate::error::{NmError, Result};
use crate::models::{
    MigrationItemResult, MigrationItemStatus, MigrationMode, MigrationPackageItem, MigrationPlan,
    MigrationReport, MigrationRequest, MigrationVersionStrategy, NodeVersion,
};
use crate::npm::executor::{install_global_packages, uninstall_global_packages};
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

pub fn should_remove_source_package(
    mode: MigrationMode,
    source: &NodeVersion,
    target: &NodeVersion,
    pkg_name: &str,
) -> bool {
    mode == MigrationMode::Move
        && source.id != target.id
        && !same_directory(&source.global_node_modules, &target.global_node_modules)
        && !is_builtin_package(pkg_name)
}

pub async fn execute_migration<F>(
    source: &NodeVersion,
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
    let mut removed_from_source = Vec::new();
    let mut source_remove_failed = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    let mode_label = match req.mode {
        MigrationMode::Copy => "复制（保留源包）",
        MigrationMode::Move => "剪切（安装成功后清理源包）",
    };

    log.system(format!(
        "开始从 Node {} 迁移 {} 个全局 npm 包到 Node {}（模式: {}，版本策略: {:?}）...",
        source.version, total, target.version, mode_label, req.strategy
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
                source_removed: false,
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
                source_removed: false,
                error: None,
            },
        });

        log.system(format!(
            "[{}/{}] 正在目标版本 {} 安装 {} ...",
            idx + 1,
            total,
            target.version,
            spec
        ));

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
                log.system(format!("[{}/{}] {} 目标安装成功", idx + 1, total, spec));

                // In Move (cut) mode, only uninstall from source AFTER target install succeeded.
                let mut source_removed = false;
                let mut cleanup_error: Option<String> = None;

                if should_remove_source_package(req.mode, source, target, &pkg.name) {
                    on_progress(MigrationProgressUpdate {
                        completed: idx,
                        total,
                        current: MigrationItemResult {
                            name: pkg.name.clone(),
                            spec: spec.clone(),
                            status: MigrationItemStatus::RemovingSource,
                            source_removed: false,
                            error: None,
                        },
                    });

                    log.system(format!(
                        "[{}/{}] 剪切模式：正在从源版本 {} 卸载 {} ...",
                        idx + 1,
                        total,
                        source.version,
                        pkg.name
                    ));

                    match uninstall_global_packages(
                        source,
                        std::slice::from_ref(&pkg.name),
                        ctx,
                        log,
                        cancel.clone(),
                    )
                    .await
                    {
                        Ok(()) => {
                            source_removed = true;
                            removed_from_source.push(pkg.name.clone());
                            log.system(format!(
                                "[{}/{}] {} 已从源版本 {} 清理完成",
                                idx + 1,
                                total,
                                pkg.name,
                                source.version
                            ));
                        }
                        Err(NmError::Cancelled) => {
                            cancelled = true;
                            on_progress(MigrationProgressUpdate {
                                completed: idx + 1,
                                total,
                                current: MigrationItemResult {
                                    name: pkg.name.clone(),
                                    spec: spec.clone(),
                                    status: MigrationItemStatus::Success,
                                    source_removed: false,
                                    error: Some("目标已安装，源版本卸载被取消".into()),
                                },
                            });
                            break;
                        }
                        Err(err) => {
                            let msg = format!("目标已安装，但源版本清理失败: {err}");
                            log.system(format!("[{}/{}] {}", idx + 1, total, msg));
                            cleanup_error = Some(msg.clone());
                            source_remove_failed.push(MigrationItemResult {
                                name: pkg.name.clone(),
                                spec: spec.clone(),
                                status: MigrationItemStatus::Success,
                                source_removed: false,
                                error: Some(msg),
                            });
                        }
                    }
                }

                on_progress(MigrationProgressUpdate {
                    completed: idx + 1,
                    total,
                    current: MigrationItemResult {
                        name: pkg.name.clone(),
                        spec,
                        status: MigrationItemStatus::Success,
                        source_removed,
                        error: cleanup_error,
                    },
                });
            }
            Err(NmError::Cancelled) => {
                cancelled = true;
                break;
            }
            Err(err) => {
                let err_msg = err.to_string();
                let preserve_note = if req.mode == MigrationMode::Move {
                    "（已自动保留源版本原包）"
                } else {
                    ""
                };
                log.system(format!(
                    "[{}/{}] {} 安装失败{}: {}",
                    idx + 1,
                    total,
                    spec,
                    preserve_note,
                    err_msg
                ));
                let item = MigrationItemResult {
                    name: pkg.name.clone(),
                    spec,
                    status: MigrationItemStatus::Failed,
                    source_removed: false,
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

    let summary_tail = if req.mode == MigrationMode::Move {
        format!(
            "，已清理源包 {} 个{}",
            removed_from_source.len(),
            if source_remove_failed.is_empty() {
                String::new()
            } else {
                format!("（源清理失败 {} 个）", source_remove_failed.len())
            }
        )
    } else {
        String::new()
    };

    log.system(format!(
        "迁移结束：成功 {} 个，失败 {} 个{}{}。",
        succeeded.len(),
        failed.len(),
        summary_tail,
        if cancelled { "（已取消）" } else { "" }
    ));

    Ok(MigrationReport {
        source_version_id: req.source_version_id.clone(),
        target_version_id: req.target_version_id.clone(),
        mode: req.mode,
        succeeded,
        removed_from_source,
        source_remove_failed,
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
