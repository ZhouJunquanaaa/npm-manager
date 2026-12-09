export type ProviderKind = "nvm" | "fnm" | "brew" | "system";

export type NodeInstallMode = "exactSemver" | "majorFormula" | "none";

export interface ProviderCapabilities {
  canInstallNode: boolean;
  canUninstallNode: boolean;
  canSetDefault: boolean;
  installMode: NodeInstallMode;
  supportsMirror: boolean;
}

export interface DetectedProvider {
  id: string;
  kind: ProviderKind;
  displayName: string;
  rootDir: string;
  executablePath: string | null;
  isPrimary: boolean;
  versionCount: number;
  capabilities: ProviderCapabilities;
  notes: string[];
}

export interface NodeVersion {
  id: string;
  providerId: string;
  providerKind: ProviderKind;
  version: string;
  major: number;
  minor: number;
  patch: number;
  ltsName: string | null;
  isDefault: boolean;
  isActive: boolean;
  formulaName: string | null;
  installDir: string;
  binDir: string;
  nodeBinary: string;
  npmBinary: string | null;
  npmCliJs: string | null;
  globalNodeModules: string;
  isSharedGlobalPrefix: boolean;
  packageCount: number;
  totalPackageCount: number;
  diskSizeBytes: number | null;
}

export interface NpmPackage {
  name: string;
  version: string;
  description: string | null;
  homepage: string | null;
  bins: string[];
  path: string;
  isBuiltin: boolean;
  isSymlink: boolean;
  symlinkTarget: string | null;
  isScoped: boolean;
}

export interface EnvironmentOverview {
  os: string;
  arch: string;
  providers: DetectedProvider[];
  primaryProviderId: string | null;
  versions: NodeVersion[];
  activeNodePath: string | null;
  activeNodeVersion: string | null;
  npmrcPrefixOverride: string | null;
  warnings: string[];
}

export interface RemoteNodeRelease {
  version: string;
  major: number;
  minor: number;
  patch: number;
  date: string;
  lts: string | null;
  npm: string | null;
  v8: string | null;
  security: boolean;
  availableForPlatform: boolean;
  isInstalled: boolean;
}

export type MigrationVersionStrategy = "latest" | "exact";

export type MigrationMode = "copy" | "move";

export interface MigrationPackageItem {
  name: string;
  sourceVersion: string;
  targetVersion: string | null;
  isBuiltin: boolean;
  isSymlink: boolean;
  symlinkTarget: string | null;
  recommendedSelected: boolean;
  skipReason: string | null;
}

export interface MigrationPlan {
  sourceVersionId: string;
  targetVersionId: string;
  sourceLabel: string;
  targetLabel: string;
  items: MigrationPackageItem[];
  warnings: string[];
}

export interface MigrationSelectedPackage {
  name: string;
  sourceVersion: string;
}

export interface MigrationRequest {
  sourceVersionId: string;
  targetVersionId: string;
  packages: MigrationSelectedPackage[];
  strategy: MigrationVersionStrategy;
  mode: MigrationMode;
  registry: string | null;
}

export type MigrationItemStatus =
  | "pending"
  | "installing"
  | "removingSource"
  | "success"
  | "failed"
  | "skipped";

export interface MigrationItemResult {
  name: string;
  spec: string;
  status: MigrationItemStatus;
  sourceRemoved: boolean;
  error: string | null;
}

export interface MigrationReport {
  sourceVersionId: string;
  targetVersionId: string;
  mode: MigrationMode;
  succeeded: string[];
  removedFromSource: string[];
  sourceRemoveFailed: MigrationItemResult[];
  failed: MigrationItemResult[];
  cancelled: boolean;
}

export type LogStream = "stdout" | "stderr" | "system";

export interface LogLine {
  stream: LogStream;
  line: string;
}

export interface ErrorPayload {
  code: string;
  message: string;
  hint: string | null;
}

export type TaskKind =
  | "installManager"
  | "installNode"
  | "uninstallNode"
  | "installPackages"
  | "uninstallPackages"
  | "migratePackages"
  | "upgradePackages"
  | "checkUpdates"
  | "autoUpdate"
  | "updateApp";

export interface AppUpdateInfo {
  currentVersion: string;
  hasUpdate: boolean;
  latestVersion: string | null;
  notes: string | null;
  pubDate: string | null;
  readyToRestart: boolean;
  hotUpdateSupported?: boolean;
}

export interface RuntimeInfo {
  mode: "desktop" | "web" | string;
  version: string;
  authRequired: boolean;
  host: string | null;
  port: number | null;
}

export type ManagerInstallerKind = "fnm" | "nvm" | "brew";

export interface ManagerInstallerOption {
  kind: ManagerInstallerKind;
  displayName: string;
  recommended: boolean;
  supportedOnCurrentOs: boolean;
  requiresElevation: boolean;
  summary: string;
  installPathHint: string;
  note: string | null;
}

export type TaskStatus = "running" | "completed" | "failed" | "cancelled";

export interface TaskSummary {
  id: string;
  kind: TaskKind;
  title: string;
  status: TaskStatus;
  createdAt: string;
  targetVersionId: string | null;
}

export type TaskEvent =
  | { type: "started"; task: TaskSummary }
  | { type: "log"; taskId: string; stream: LogStream; line: string }
  | {
      type: "progress";
      taskId: string;
      completed: number;
      total: number;
      label: string;
      migrationItem: MigrationItemResult | null;
      upgradeItem: UpgradeItemResult | null;
      updateItem: UpdateCheckItemProgress | null;
    }
  | {
      type: "completed";
      taskId: string;
      message: string;
      migrationReport: MigrationReport | null;
      upgradeReport: UpgradeReport | null;
      updateCheckResult: AllUpdatesCheckResult | null;
      autoUpdateRecord?: AutoUpdateRunRecord | null;
    }
  | { type: "failed"; taskId: string; error: ErrorPayload }
  | { type: "cancelled"; taskId: string };

export interface AutoUpdateConfig {
  enabled: boolean;
  intervalMinutes: number;
  autoUpgrade: boolean;
  skipMajor: boolean;
  includeBuiltinNpm: boolean;
  excludedPackages: string[];
  targetVersionIds: string[];
}

export type AutoUpdateRunTrigger = "scheduled" | "manual";

export interface AutoUpdateUpgradedItem {
  versionId: string;
  versionLabel: string;
  name: string;
  tag: string;
  fromVersion: string;
  toVersion: string | null;
  success: boolean;
  error: string | null;
}

export interface AutoUpdateSkippedItem {
  versionId: string;
  versionLabel: string;
  name: string;
  currentVersion: string;
  latestVersion: string | null;
  reason: string;
}

export interface AutoUpdateRunRecord {
  id: string;
  trigger: AutoUpdateRunTrigger;
  startedAt: string;
  finishedAt: string;
  durationMs: number;
  checkedVersions: number;
  checkedPackages: number;
  outdatedFound: number;
  autoUpgradeEnabled: boolean;
  upgraded: AutoUpdateUpgradedItem[];
  failed: AutoUpdateUpgradedItem[];
  skipped: AutoUpdateSkippedItem[];
  error: string | null;
  summary: string;
}

export interface AutoUpdateStatus {
  config: AutoUpdateConfig;
  running: boolean;
  lastRunAt: string | null;
  nextRunAt: string | null;
  lastResult: AutoUpdateRunRecord | null;
  latestUpdates: AllUpdatesCheckResult | null;
}

export interface AppConfig {
  nodeMirror: string;
  npmRegistry: string | null;
  customNvmDir: string | null;
  customFnmDir: string | null;
  customBrewPrefix: string | null;
  defaultMigrationStrategy: MigrationVersionStrategy;
  defaultMigrationMode: MigrationMode;
  theme: "system" | "light" | "dark";
  autoUpdate?: AutoUpdateConfig;
}

export interface TaskRecord extends TaskSummary {
  logs: LogLine[];
  progress: {
    completed: number;
    total: number;
    label: string;
  } | null;
  migrationItems: Record<string, MigrationItemResult>;
  migrationReport: MigrationReport | null;
  upgradeReport: UpgradeReport | null;
  resultMessage: string | null;
  error: ErrorPayload | null;
}

export type MirrorTarget = "npm" | "nvm" | "fnm";

export interface MirrorStatusItem {
  target: MirrorTarget;
  currentUrl: string;
  isOfficialDefault: boolean;
  sourceDescription: string;
  configPath: string | null;
  detectedInstalled: boolean;
  note: string | null;
}

export interface MirrorStatusOverview {
  npm: MirrorStatusItem;
  nvm: MirrorStatusItem;
  fnm: MirrorStatusItem;
  shellRcPath: string | null;
}

export interface MirrorLatencyResult {
  url: string;
  ok: boolean;
  latencyMs: number | null;
  error: string | null;
}

export type UpdateKind =
  | "upToDate"
  | "patch"
  | "minor"
  | "major"
  | "prerelease"
  | "unknown";

export interface PackageDistTag {
  tag: string;
  version: string;
  hasUpdate: boolean;
  updateKind: UpdateKind;
  isCurrent: boolean;
}

export interface PackageUpdateInfo {
  name: string;
  currentVersion: string;
  latestVersion: string | null;
  recommendedTag: string | null;
  distTags: PackageDistTag[];
  hasUpdate: boolean;
  updateKind: UpdateKind;
  error: string | null;
}

export interface VersionUpdateCheckResult {
  versionId: string;
  version: string;
  providerId: string;
  checkedCount: number;
  outdatedCount: number;
  packages: PackageUpdateInfo[];
}

export interface AllUpdatesCheckResult {
  totalChecked: number;
  totalOutdated: number;
  totalFailed: number;
  registryUsed: string;
  versions: VersionUpdateCheckResult[];
}

export interface VersionPackageUpdateItem {
  versionId: string;
  info: PackageUpdateInfo;
}

export interface UpdateCheckItemProgress {
  versionIds: string[];
  packageName: string;
  latestVersion: string | null;
  error: string | null;
  itemsByVersion: VersionPackageUpdateItem[];
}

export interface UpgradePackageTarget {
  name: string;
  tag?: string | null;
}

export interface UpgradeTargetGroup {
  versionId: string;
  packages: UpgradePackageTarget[];
}

export interface UpgradeItemResult {
  versionId: string;
  versionLabel: string;
  name: string;
  tag: string | null;
  installedVersion: string | null;
  status: MigrationItemStatus;
  error: string | null;
}

export interface UpgradeReport {
  succeeded: UpgradeItemResult[];
  failed: UpgradeItemResult[];
  cancelled: boolean;
}

export type PageId =
  | "versions"
  | "packages"
  | "install"
  | "migrate"
  | "mirrors"
  | "autoUpdate"
  | "settings";
