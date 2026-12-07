import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppConfig,
  AppUpdateInfo,
  EnvironmentOverview,
  ErrorPayload,
  ManagerInstallerKind,
  ManagerInstallerOption,
  MigrationMode,
  MigrationPlan,
  MigrationRequest,
  MigrationVersionStrategy,
  MirrorLatencyResult,
  MirrorStatusOverview,
  MirrorTarget,
  NpmPackage,
  RemoteNodeRelease,
  TaskEvent,
  TaskSummary,
  UpgradeTargetGroup,
} from "../types";

export function parseError(err: unknown): ErrorPayload {
  if (err && typeof err === "object" && "message" in err && "code" in err) {
    const e = err as Partial<ErrorPayload>;
    return {
      code: e.code ?? "UNKNOWN",
      message: e.message ?? "操作失败",
      hint: e.hint ?? null,
    };
  }
  if (err instanceof Error) {
    return { code: "ERROR", message: err.message, hint: null };
  }
  return { code: "ERROR", message: String(err), hint: null };
}

export const api = {
  scanEnvironment: (force = true) =>
    invoke<EnvironmentOverview>("scan_environment", { force }),

  listPackages: (versionId: string) =>
    invoke<NpmPackage[]>("list_packages", { versionId }),

  getVersionDiskSize: (versionId: string) =>
    invoke<number>("get_version_disk_size", { versionId }),

  getRemoteReleases: (forceRefresh = false, mirror?: string) =>
    invoke<RemoteNodeRelease[]>("get_remote_releases", {
      forceRefresh,
      mirror: mirror ?? null,
    }),

  installNodeVersion: (params: {
    providerId: string;
    version: string;
    mirror?: string | null;
    migrateFromVersionId?: string | null;
    migrationStrategy?: MigrationVersionStrategy | null;
    migrationMode?: MigrationMode | null;
  }) =>
    invoke<TaskSummary>("install_node_version", {
      providerId: params.providerId,
      version: params.version,
      mirror: params.mirror ?? null,
      migrateFromVersionId: params.migrateFromVersionId ?? null,
      migrationStrategy: params.migrationStrategy ?? null,
      migrationMode: params.migrationMode ?? null,
    }),

  uninstallNodeVersion: (versionId: string) =>
    invoke<TaskSummary>("uninstall_node_version", { versionId }),

  setDefaultNodeVersion: (versionId: string) =>
    invoke<EnvironmentOverview>("set_default_node_version", { versionId }),

  installGlobalPackages: (
    versionId: string,
    specs: string[],
    registry?: string | null,
  ) =>
    invoke<TaskSummary>("install_global_packages", {
      versionId,
      specs,
      registry: registry ?? null,
    }),

  uninstallGlobalPackages: (versionId: string, names: string[]) =>
    invoke<TaskSummary>("uninstall_global_packages", { versionId, names }),

  planMigration: (sourceVersionId: string, targetVersionId: string) =>
    invoke<MigrationPlan>("plan_migration", {
      sourceVersionId,
      targetVersionId,
    }),

  startMigration: (request: MigrationRequest) =>
    invoke<TaskSummary>("start_migration", { request }),

  cancelTask: (taskId: string) => invoke<boolean>("cancel_task", { taskId }),

  getConfig: () => invoke<AppConfig>("get_config"),

  updateConfig: (config: AppConfig) =>
    invoke<AppConfig>("update_config", { config }),

  getMirrorStatus: () => invoke<MirrorStatusOverview>("get_mirror_status"),

  setMirror: (target: MirrorTarget, url: string) =>
    invoke<MirrorStatusOverview>("set_mirror", { target, url }),

  applyMirrorPresetAll: (npmUrl: string, nodeUrl: string) =>
    invoke<MirrorStatusOverview>("apply_mirror_preset_all", {
      npmUrl,
      nodeUrl,
    }),

  probeMirrors: (urls: string[]) =>
    invoke<MirrorLatencyResult[]>("probe_mirrors", { urls }),

  checkPackageUpdates: (versionId?: string | null, registry?: string | null) =>
    invoke<TaskSummary>("check_package_updates", {
      versionId: versionId ?? null,
      registry: registry ?? null,
    }),

  upgradePackages: (targets: UpgradeTargetGroup[], registry?: string | null) =>
    invoke<TaskSummary>("upgrade_packages", {
      targets,
      registry: registry ?? null,
    }),

  getManagerInstallerOptions: () =>
    invoke<ManagerInstallerOption[]>("get_manager_installer_options"),

  installNodeManager: (manager: ManagerInstallerKind) =>
    invoke<TaskSummary>("install_node_manager", { manager }),

  getAppVersion: () => invoke<string>("get_app_version"),

  checkAppUpdate: () => invoke<AppUpdateInfo>("check_app_update"),

  installAppUpdate: () => invoke<TaskSummary>("install_app_update"),

  restartApp: () => invoke<void>("restart_app"),

  listenTaskEvents: (handler: (event: TaskEvent) => void): Promise<UnlistenFn> =>
    listen<TaskEvent>("task:event", (ev) => handler(ev.payload)),
};
