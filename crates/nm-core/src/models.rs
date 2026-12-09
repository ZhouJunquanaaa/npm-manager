use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKind {
    Nvm,
    Fnm,
    Brew,
    System,
}

impl ProviderKind {
    pub fn priority(&self) -> u8 {
        match self {
            ProviderKind::Fnm => 10,
            ProviderKind::Nvm => 10,
            ProviderKind::Brew => 30,
            ProviderKind::System => 40,
        }
    }

    pub fn id_str(&self) -> &'static str {
        match self {
            ProviderKind::Nvm => "nvm",
            ProviderKind::Fnm => "fnm",
            ProviderKind::Brew => "brew",
            ProviderKind::System => "system",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeInstallMode {
    ExactSemver,
    MajorFormula,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub can_install_node: bool,
    pub can_uninstall_node: bool,
    pub can_set_default: bool,
    pub install_mode: NodeInstallMode,
    pub supports_mirror: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedProvider {
    pub id: String,
    pub kind: ProviderKind,
    pub display_name: String,
    pub root_dir: PathBuf,
    pub executable_path: Option<PathBuf>,
    pub is_primary: bool,
    pub version_count: usize,
    pub capabilities: ProviderCapabilities,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeVersion {
    pub id: String,
    pub provider_id: String,
    pub provider_kind: ProviderKind,
    pub version: String,
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub lts_name: Option<String>,
    pub is_default: bool,
    pub is_active: bool,
    pub formula_name: Option<String>,
    pub install_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub node_binary: PathBuf,
    pub npm_binary: Option<PathBuf>,
    pub npm_cli_js: Option<PathBuf>,
    pub global_node_modules: PathBuf,
    pub is_shared_global_prefix: bool,
    pub package_count: usize,
    pub total_package_count: usize,
    pub disk_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NpmPackage {
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub bins: Vec<String>,
    pub path: PathBuf,
    pub is_builtin: bool,
    pub is_symlink: bool,
    pub symlink_target: Option<PathBuf>,
    pub is_scoped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentOverview {
    pub os: String,
    pub arch: String,
    pub providers: Vec<DetectedProvider>,
    pub primary_provider_id: Option<String>,
    pub versions: Vec<NodeVersion>,
    pub active_node_path: Option<PathBuf>,
    pub active_node_version: Option<String>,
    pub npmrc_prefix_override: Option<PathBuf>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteNodeRelease {
    pub version: String,
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub date: String,
    pub lts: Option<String>,
    pub npm: Option<String>,
    pub v8: Option<String>,
    pub security: bool,
    pub available_for_platform: bool,
    pub is_installed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MigrationVersionStrategy {
    #[default]
    Latest,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MigrationMode {
    /// Install into target and keep packages in source.
    #[default]
    Copy,
    /// Install into target, and once confirmed succeeded, uninstall from source.
    Move,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPackageItem {
    pub name: String,
    pub source_version: String,
    pub target_version: Option<String>,
    pub is_builtin: bool,
    pub is_symlink: bool,
    pub symlink_target: Option<PathBuf>,
    pub recommended_selected: bool,
    pub skip_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPlan {
    pub source_version_id: String,
    pub target_version_id: String,
    pub source_label: String,
    pub target_label: String,
    pub items: Vec<MigrationPackageItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationSelectedPackage {
    pub name: String,
    pub source_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationRequest {
    pub source_version_id: String,
    pub target_version_id: String,
    pub packages: Vec<MigrationSelectedPackage>,
    pub strategy: MigrationVersionStrategy,
    #[serde(default)]
    pub mode: MigrationMode,
    pub registry: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MigrationItemStatus {
    Pending,
    Installing,
    RemovingSource,
    Success,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationItemResult {
    pub name: String,
    pub spec: String,
    pub status: MigrationItemStatus,
    #[serde(default)]
    pub source_removed: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub source_version_id: String,
    pub target_version_id: String,
    #[serde(default)]
    pub mode: MigrationMode,
    pub succeeded: Vec<String>,
    #[serde(default)]
    pub removed_from_source: Vec<String>,
    #[serde(default)]
    pub source_remove_failed: Vec<MigrationItemResult>,
    pub failed: Vec<MigrationItemResult>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallNodeRequest {
    pub provider_id: String,
    pub version: String,
    pub mirror: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub stream: LogStream,
    pub line: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ManagerInstallerKind {
    Fnm,
    Nvm,
    Brew,
}

impl ManagerInstallerKind {
    pub fn display_name(&self, os: &str) -> &'static str {
        match self {
            ManagerInstallerKind::Fnm => "fnm",
            ManagerInstallerKind::Nvm => {
                if os == "windows" {
                    "nvm-windows"
                } else {
                    "nvm"
                }
            }
            ManagerInstallerKind::Brew => "Homebrew",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagerInstallerOption {
    pub kind: ManagerInstallerKind,
    pub display_name: String,
    pub recommended: bool,
    pub supported_on_current_os: bool,
    pub requires_elevation: bool,
    pub summary: String,
    pub install_path_hint: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub node_mirror: String,
    pub npm_registry: Option<String>,
    pub custom_nvm_dir: Option<PathBuf>,
    pub custom_fnm_dir: Option<PathBuf>,
    pub custom_brew_prefix: Option<PathBuf>,
    pub default_migration_strategy: MigrationVersionStrategy,
    #[serde(default)]
    pub default_migration_mode: MigrationMode,
    pub theme: String,
    #[serde(default)]
    pub auto_update: AutoUpdateConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_auto_update_interval_minutes")]
    pub interval_minutes: u64,
    #[serde(default)]
    pub auto_upgrade: bool,
    #[serde(default)]
    pub skip_major: bool,
    #[serde(default)]
    pub include_builtin_npm: bool,
    #[serde(default)]
    pub excluded_packages: Vec<String>,
    #[serde(default)]
    pub target_version_ids: Vec<String>,
}

fn default_auto_update_interval_minutes() -> u64 {
    360
}

impl Default for AutoUpdateConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: default_auto_update_interval_minutes(),
            auto_upgrade: false,
            skip_major: false,
            include_builtin_npm: false,
            excluded_packages: Vec::new(),
            target_version_ids: Vec::new(),
        }
    }
}

impl AutoUpdateConfig {
    pub fn normalized(&self) -> Self {
        let mut excluded: Vec<String> = Vec::new();
        for raw in &self.excluded_packages {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && !excluded.iter().any(|x| x == trimmed) {
                excluded.push(trimmed.to_string());
            }
        }
        let mut targets: Vec<String> = Vec::new();
        for raw in &self.target_version_ids {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && !targets.iter().any(|x| x == trimmed) {
                targets.push(trimmed.to_string());
            }
        }
        Self {
            enabled: self.enabled,
            interval_minutes: self.interval_minutes.clamp(5, 43_200),
            auto_upgrade: self.auto_upgrade,
            skip_major: self.skip_major,
            include_builtin_npm: self.include_builtin_npm,
            excluded_packages: excluded,
            target_version_ids: targets,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutoUpdateRunTrigger {
    Scheduled,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateUpgradedItem {
    pub version_id: String,
    pub version_label: String,
    pub name: String,
    pub tag: String,
    pub from_version: String,
    pub to_version: Option<String>,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateSkippedItem {
    pub version_id: String,
    pub version_label: String,
    pub name: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateRunRecord {
    pub id: String,
    pub trigger: AutoUpdateRunTrigger,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub checked_versions: usize,
    pub checked_packages: usize,
    pub outdated_found: usize,
    pub auto_upgrade_enabled: bool,
    pub upgraded: Vec<AutoUpdateUpgradedItem>,
    pub failed: Vec<AutoUpdateUpgradedItem>,
    pub skipped: Vec<AutoUpdateSkippedItem>,
    pub error: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateStatus {
    pub config: AutoUpdateConfig,
    pub running: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_result: Option<AutoUpdateRunRecord>,
    pub latest_updates: Option<AllUpdatesCheckResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub has_update: bool,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub ready_to_restart: bool,
    #[serde(default = "default_hot_update_supported")]
    pub hot_update_supported: bool,
}

fn default_hot_update_supported() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeInfo {
    pub mode: String,
    pub version: String,
    pub auth_required: bool,
    pub host: Option<String>,
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MirrorTarget {
    Npm,
    Nvm,
    Fnm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorStatusItem {
    pub target: MirrorTarget,
    pub current_url: String,
    pub is_official_default: bool,
    pub source_description: String,
    pub config_path: Option<PathBuf>,
    pub detected_installed: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorStatusOverview {
    pub npm: MirrorStatusItem,
    pub nvm: MirrorStatusItem,
    pub fnm: MirrorStatusItem,
    pub shell_rc_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorLatencyResult {
    pub url: String,
    pub ok: bool,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateKind {
    UpToDate,
    Patch,
    Minor,
    Major,
    Prerelease,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageDistTag {
    pub tag: String,
    pub version: String,
    pub has_update: bool,
    pub update_kind: UpdateKind,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageUpdateInfo {
    pub name: String,
    pub current_version: String,
    pub latest_version: Option<String>,
    #[serde(default)]
    pub recommended_tag: Option<String>,
    #[serde(default)]
    pub dist_tags: Vec<PackageDistTag>,
    pub has_update: bool,
    pub update_kind: UpdateKind,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionUpdateCheckResult {
    pub version_id: String,
    pub version: String,
    pub provider_id: String,
    pub checked_count: usize,
    pub outdated_count: usize,
    pub packages: Vec<PackageUpdateInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllUpdatesCheckResult {
    pub total_checked: usize,
    pub total_outdated: usize,
    #[serde(default)]
    pub total_failed: usize,
    pub registry_used: String,
    pub versions: Vec<VersionUpdateCheckResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckItemProgress {
    pub version_ids: Vec<String>,
    pub package_name: String,
    pub latest_version: Option<String>,
    pub error: Option<String>,
    pub items_by_version: Vec<VersionPackageUpdateItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionPackageUpdateItem {
    pub version_id: String,
    pub info: PackageUpdateInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradePackageTarget {
    pub name: String,
    #[serde(default)]
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeTargetGroup {
    pub version_id: String,
    pub packages: Vec<UpgradePackageTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeItemResult {
    pub version_id: String,
    pub version_label: String,
    pub name: String,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub installed_version: Option<String>,
    pub status: MigrationItemStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeReport {
    pub succeeded: Vec<UpgradeItemResult>,
    pub failed: Vec<UpgradeItemResult>,
    pub cancelled: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            node_mirror: "https://nodejs.org/dist".to_string(),
            npm_registry: None,
            custom_nvm_dir: None,
            custom_fnm_dir: None,
            custom_brew_prefix: None,
            default_migration_strategy: MigrationVersionStrategy::Latest,
            default_migration_mode: MigrationMode::Copy,
            theme: "system".to_string(),
            auto_update: AutoUpdateConfig::default(),
        }
    }
}
