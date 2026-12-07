use chrono::{DateTime, Utc};
use nm_core::{
    AllUpdatesCheckResult, ErrorPayload, LogStream, MigrationItemResult, MigrationReport, NmError,
    Result, UpdateCheckItemProgress, UpgradeItemResult, UpgradeReport,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const TASK_EVENT_NAME: &str = "task:event";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    InstallManager,
    InstallNode,
    UninstallNode,
    InstallPackages,
    UninstallPackages,
    MigratePackages,
    UpgradePackages,
    CheckUpdates,
    UpdateApp,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSummary {
    pub id: String,
    pub kind: TaskKind,
    pub title: String,
    pub status: TaskStatus,
    pub created_at: DateTime<Utc>,
    pub target_version_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TaskEvent {
    #[serde(rename_all = "camelCase")]
    Started { task: TaskSummary },
    #[serde(rename_all = "camelCase")]
    Log {
        task_id: String,
        stream: LogStream,
        line: String,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        task_id: String,
        completed: usize,
        total: usize,
        label: String,
        migration_item: Option<MigrationItemResult>,
        upgrade_item: Option<UpgradeItemResult>,
        update_item: Option<UpdateCheckItemProgress>,
    },
    #[serde(rename_all = "camelCase")]
    Completed {
        task_id: String,
        message: String,
        migration_report: Option<MigrationReport>,
        upgrade_report: Option<UpgradeReport>,
        update_check_result: Option<AllUpdatesCheckResult>,
    },
    #[serde(rename_all = "camelCase")]
    Failed { task_id: String, error: ErrorPayload },
    #[serde(rename_all = "camelCase")]
    Cancelled { task_id: String },
}

#[derive(Default)]
struct InnerTasks {
    tokens: HashMap<String, CancellationToken>,
    locked_resources: HashSet<String>,
}

#[derive(Clone, Default)]
pub struct TaskManager {
    inner: Arc<Mutex<InnerTasks>>,
}

#[derive(Clone)]
pub struct TaskHandle {
    pub summary: TaskSummary,
    pub cancel: CancellationToken,
    resources: Arc<Vec<String>>,
    finished: Arc<AtomicBool>,
    manager: TaskManager,
    app: AppHandle,
}

impl TaskHandle {
    pub fn emit_log(&self, stream: LogStream, line: impl Into<String>) {
        let _ = self.app.emit(
            TASK_EVENT_NAME,
            TaskEvent::Log {
                task_id: self.summary.id.clone(),
                stream,
                line: line.into(),
            },
        );
    }

    pub fn emit_progress(
        &self,
        completed: usize,
        total: usize,
        label: impl Into<String>,
        migration_item: Option<MigrationItemResult>,
    ) {
        self.emit_progress_full(completed, total, label, migration_item, None);
    }

    pub fn emit_progress_full(
        &self,
        completed: usize,
        total: usize,
        label: impl Into<String>,
        migration_item: Option<MigrationItemResult>,
        upgrade_item: Option<UpgradeItemResult>,
    ) {
        let _ = self.app.emit(
            TASK_EVENT_NAME,
            TaskEvent::Progress {
                task_id: self.summary.id.clone(),
                completed,
                total,
                label: label.into(),
                migration_item,
                upgrade_item,
                update_item: None,
            },
        );
    }

    pub fn emit_update_progress(
        &self,
        completed: usize,
        total: usize,
        label: impl Into<String>,
        update_item: UpdateCheckItemProgress,
    ) {
        let _ = self.app.emit(
            TASK_EVENT_NAME,
            TaskEvent::Progress {
                task_id: self.summary.id.clone(),
                completed,
                total,
                label: label.into(),
                migration_item: None,
                upgrade_item: None,
                update_item: Some(update_item),
            },
        );
    }

    pub async fn finish_ok(
        &self,
        message: impl Into<String>,
        migration_report: Option<MigrationReport>,
    ) {
        self.finish_ok_full(message, migration_report, None).await;
    }

    pub async fn finish_ok_full(
        &self,
        message: impl Into<String>,
        migration_report: Option<MigrationReport>,
        upgrade_report: Option<UpgradeReport>,
    ) {
        self.finish_ok_with_all(message, migration_report, upgrade_report, None)
            .await;
    }

    pub async fn finish_ok_updates(
        &self,
        message: impl Into<String>,
        update_check_result: AllUpdatesCheckResult,
    ) {
        self.finish_ok_with_all(message, None, None, Some(update_check_result))
            .await;
    }

    async fn finish_ok_with_all(
        &self,
        message: impl Into<String>,
        migration_report: Option<MigrationReport>,
        upgrade_report: Option<UpgradeReport>,
        update_check_result: Option<AllUpdatesCheckResult>,
    ) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        self.manager
            .release(&self.summary.id, &self.resources)
            .await;
        let _ = self.app.emit(
            TASK_EVENT_NAME,
            TaskEvent::Completed {
                task_id: self.summary.id.clone(),
                message: message.into(),
                migration_report,
                upgrade_report,
                update_check_result,
            },
        );
    }

    pub async fn finish_err(&self, err: NmError) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        self.manager
            .release(&self.summary.id, &self.resources)
            .await;
        match err {
            NmError::Cancelled => {
                let _ = self.app.emit(
                    TASK_EVENT_NAME,
                    TaskEvent::Cancelled {
                        task_id: self.summary.id.clone(),
                    },
                );
            }
            other => {
                let _ = self.app.emit(
                    TASK_EVENT_NAME,
                    TaskEvent::Failed {
                        task_id: self.summary.id.clone(),
                        error: ErrorPayload::from(&other),
                    },
                );
            }
        }
    }
}

impl TaskManager {
    pub async fn begin(
        &self,
        app: AppHandle,
        kind: TaskKind,
        title: impl Into<String>,
        target_version_id: Option<String>,
        lock_keys: Vec<String>,
    ) -> Result<TaskHandle> {
        let mut inner = self.inner.lock().await;
        for key in &lock_keys {
            if inner.locked_resources.contains(key) {
                return Err(NmError::Busy(format!(
                    "目标资源 ({key}) 正在执行其他任务，请等待完成或先取消该任务。"
                )));
            }
        }
        for key in &lock_keys {
            inner.locked_resources.insert(key.clone());
        }

        let id = Uuid::new_v4().to_string();
        let cancel = CancellationToken::new();
        inner.tokens.insert(id.clone(), cancel.clone());

        let summary = TaskSummary {
            id: id.clone(),
            kind,
            title: title.into(),
            status: TaskStatus::Running,
            created_at: Utc::now(),
            target_version_id,
        };

        let _ = app.emit(
            TASK_EVENT_NAME,
            TaskEvent::Started {
                task: summary.clone(),
            },
        );

        Ok(TaskHandle {
            summary,
            cancel,
            resources: Arc::new(lock_keys),
            finished: Arc::new(AtomicBool::new(false)),
            manager: self.clone(),
            app,
        })
    }

    pub async fn cancel(&self, task_id: &str) -> bool {
        let inner = self.inner.lock().await;
        if let Some(token) = inner.tokens.get(task_id) {
            token.cancel();
            true
        } else {
            false
        }
    }

    async fn release(&self, task_id: &str, resources: &[String]) {
        let mut inner = self.inner.lock().await;
        inner.tokens.remove(task_id);
        for key in resources {
            inner.locked_resources.remove(key);
        }
    }
}
