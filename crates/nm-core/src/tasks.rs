use crate::error::{ErrorPayload, NmError, Result};
use crate::models::{
    AllUpdatesCheckResult, AutoUpdateRunRecord, LogStream, MigrationItemResult, MigrationReport,
    UpdateCheckItemProgress, UpgradeItemResult, UpgradeReport,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const TASK_EVENT_NAME: &str = "task:event";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
    AutoUpdate,
    UpdateApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
        auto_update_record: Option<AutoUpdateRunRecord>,
    },
    #[serde(rename_all = "camelCase")]
    Failed { task_id: String, error: ErrorPayload },
    #[serde(rename_all = "camelCase")]
    Cancelled { task_id: String },
}

#[derive(Default)]
struct InnerTasks {
    tokens: HashMap<String, CancellationToken>,
    active_summaries: HashMap<String, TaskSummary>,
    locked_resources: HashSet<String>,
}

#[derive(Clone)]
pub struct TaskManager {
    inner: Arc<Mutex<InnerTasks>>,
    tx: broadcast::Sender<TaskEvent>,
}

impl Default for TaskManager {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub struct TaskHandle {
    pub summary: TaskSummary,
    pub cancel: CancellationToken,
    resources: Arc<Mutex<Vec<String>>>,
    finished: Arc<AtomicBool>,
    manager: TaskManager,
}

impl TaskHandle {
    fn publish(&self, event: TaskEvent) {
        let _ = self.manager.tx.send(event);
    }

    pub async fn acquire_extra_locks(&self, extra_keys: &[String]) -> Result<()> {
        let mut inner = self.manager.inner.lock().await;
        let mut held = self.resources.lock().await;
        for key in extra_keys {
            if held.contains(key) {
                continue;
            }
            if inner.locked_resources.contains(key) {
                return Err(NmError::Busy(format!(
                    "目标资源 ({key}) 正在执行其他任务，请等待完成或先取消该任务。"
                )));
            }
        }
        for key in extra_keys {
            if !held.contains(key) {
                inner.locked_resources.insert(key.clone());
                held.push(key.clone());
            }
        }
        Ok(())
    }

    pub fn emit_log(&self, stream: LogStream, line: impl Into<String>) {
        self.publish(TaskEvent::Log {
            task_id: self.summary.id.clone(),
            stream,
            line: line.into(),
        });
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
        self.publish(TaskEvent::Progress {
            task_id: self.summary.id.clone(),
            completed,
            total,
            label: label.into(),
            migration_item,
            upgrade_item,
            update_item: None,
        });
    }

    pub fn emit_update_progress(
        &self,
        completed: usize,
        total: usize,
        label: impl Into<String>,
        update_item: UpdateCheckItemProgress,
    ) {
        self.publish(TaskEvent::Progress {
            task_id: self.summary.id.clone(),
            completed,
            total,
            label: label.into(),
            migration_item: None,
            upgrade_item: None,
            update_item: Some(update_item),
        });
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
        self.finish_ok_with_all(message, migration_report, upgrade_report, None, None)
            .await;
    }

    pub async fn finish_ok_updates(
        &self,
        message: impl Into<String>,
        update_check_result: AllUpdatesCheckResult,
    ) {
        self.finish_ok_with_all(message, None, None, Some(update_check_result), None)
            .await;
    }

    pub async fn finish_ok_auto_update(
        &self,
        message: impl Into<String>,
        upgrade_report: Option<UpgradeReport>,
        update_check_result: Option<AllUpdatesCheckResult>,
        auto_update_record: AutoUpdateRunRecord,
    ) {
        self.finish_ok_with_all(
            message,
            None,
            upgrade_report,
            update_check_result,
            Some(auto_update_record),
        )
        .await;
    }

    async fn finish_ok_with_all(
        &self,
        message: impl Into<String>,
        migration_report: Option<MigrationReport>,
        upgrade_report: Option<UpgradeReport>,
        update_check_result: Option<AllUpdatesCheckResult>,
        auto_update_record: Option<AutoUpdateRunRecord>,
    ) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        let keys = self.resources.lock().await.clone();
        self.manager.release(&self.summary.id, &keys).await;
        self.publish(TaskEvent::Completed {
            task_id: self.summary.id.clone(),
            message: message.into(),
            migration_report,
            upgrade_report,
            update_check_result,
            auto_update_record,
        });
    }

    pub async fn finish_err(&self, err: NmError) {
        if self.finished.swap(true, Ordering::SeqCst) {
            return;
        }
        let keys = self.resources.lock().await.clone();
        self.manager.release(&self.summary.id, &keys).await;
        match err {
            NmError::Cancelled => {
                self.publish(TaskEvent::Cancelled {
                    task_id: self.summary.id.clone(),
                });
            }
            other => {
                self.publish(TaskEvent::Failed {
                    task_id: self.summary.id.clone(),
                    error: ErrorPayload::from(&other),
                });
            }
        }
    }
}

impl TaskManager {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(512);
        Self {
            inner: Arc::new(Mutex::new(InnerTasks::default())),
            tx,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<TaskEvent> {
        self.tx.subscribe()
    }

    pub async fn active_tasks(&self) -> Vec<TaskSummary> {
        let inner = self.inner.lock().await;
        inner.active_summaries.values().cloned().collect()
    }

    pub async fn begin(
        &self,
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
        inner.active_summaries.insert(id, summary.clone());

        let _ = self.tx.send(TaskEvent::Started {
            task: summary.clone(),
        });

        Ok(TaskHandle {
            summary,
            cancel,
            resources: Arc::new(Mutex::new(lock_keys)),
            finished: Arc::new(AtomicBool::new(false)),
            manager: self.clone(),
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
        inner.active_summaries.remove(task_id);
        for key in resources {
            inner.locked_resources.remove(key);
        }
    }
}
