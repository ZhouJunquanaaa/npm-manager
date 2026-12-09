import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppConfig,
  AppUpdateInfo,
  AutoUpdateConfig,
  AutoUpdateRunRecord,
  AutoUpdateStatus,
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
  RuntimeInfo,
  TaskEvent,
  TaskSummary,
  UpgradeTargetGroup,
} from "../types";

const WEB_TOKEN_STORAGE_KEY = "npm-manager:web-token";

type UnauthorizedListener = () => void;
const unauthorizedListeners = new Set<UnauthorizedListener>();

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getStoredWebToken(): string | null {
  try {
    const val = window.localStorage.getItem(WEB_TOKEN_STORAGE_KEY);
    return val && val.trim().length > 0 ? val.trim() : null;
  } catch {
    return null;
  }
}

export function setStoredWebToken(token: string): void {
  try {
    window.localStorage.setItem(WEB_TOKEN_STORAGE_KEY, token.trim());
  } catch {
    // ignore storage quota errors
  }
}

export function clearStoredWebToken(): void {
  try {
    window.localStorage.removeItem(WEB_TOKEN_STORAGE_KEY);
  } catch {
    // ignore
  }
}

export function subscribeUnauthorized(cb: UnauthorizedListener): () => void {
  unauthorizedListeners.add(cb);
  return () => {
    unauthorizedListeners.delete(cb);
  };
}

function notifyUnauthorized() {
  for (const cb of unauthorizedListeners) {
    cb();
  }
}

export interface WebHealthInfo {
  ok: boolean;
  mode: string;
  version: string;
  authRequired: boolean;
}

export async function fetchWebHealth(): Promise<WebHealthInfo> {
  const res = await fetch("/api/health", { cache: "no-store" });
  if (!res.ok) {
    throw new Error(`服务不可用 (HTTP ${res.status})`);
  }
  return (await res.json()) as WebHealthInfo;
}

export async function verifyWebToken(token: string): Promise<boolean> {
  const res = await fetch("/api/auth/verify", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ token }),
  });
  return res.ok;
}

async function callBackend<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  if (isTauriRuntime()) {
    return invoke<T>(command, args);
  }

  const headers: Record<string, string> = {
    "Content-Type": "application/json",
  };
  const token = getStoredWebToken();
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }

  const res = await fetch(`/api/rpc/${encodeURIComponent(command)}`, {
    method: "POST",
    headers,
    body: JSON.stringify(args ?? {}),
  });

  if (res.status === 401) {
    notifyUnauthorized();
    let payload: ErrorPayload = {
      code: "UNAUTHORIZED",
      message: "访问未授权，请输入正确的访问密码 (Token)",
      hint: null,
    };
    try {
      payload = (await res.json()) as ErrorPayload;
    } catch {
      // keep default
    }
    throw payload;
  }

  if (!res.ok) {
    let payload: ErrorPayload = {
      code: "HTTP_ERROR",
      message: `请求失败 (HTTP ${res.status})`,
      hint: null,
    };
    try {
      const parsed = (await res.json()) as Partial<ErrorPayload>;
      if (parsed && typeof parsed.message === "string") {
        payload = {
          code: parsed.code ?? "HTTP_ERROR",
          message: parsed.message,
          hint: parsed.hint ?? null,
        };
      }
    } catch {
      // keep fallback
    }
    throw payload;
  }

  const text = await res.text();
  if (!text) {
    return undefined as T;
  }
  return JSON.parse(text) as T;
}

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
    callBackend<EnvironmentOverview>("scan_environment", { force }),

  listPackages: (versionId: string) =>
    callBackend<NpmPackage[]>("list_packages", { versionId }),

  getVersionDiskSize: (versionId: string) =>
    callBackend<number>("get_version_disk_size", { versionId }),

  getRemoteReleases: (forceRefresh = false, mirror?: string) =>
    callBackend<RemoteNodeRelease[]>("get_remote_releases", {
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
    callBackend<TaskSummary>("install_node_version", {
      providerId: params.providerId,
      version: params.version,
      mirror: params.mirror ?? null,
      migrateFromVersionId: params.migrateFromVersionId ?? null,
      migrationStrategy: params.migrationStrategy ?? null,
      migrationMode: params.migrationMode ?? null,
    }),

  uninstallNodeVersion: (versionId: string) =>
    callBackend<TaskSummary>("uninstall_node_version", { versionId }),

  setDefaultNodeVersion: (versionId: string) =>
    callBackend<EnvironmentOverview>("set_default_node_version", { versionId }),

  installGlobalPackages: (
    versionId: string,
    specs: string[],
    registry?: string | null,
  ) =>
    callBackend<TaskSummary>("install_global_packages", {
      versionId,
      specs,
      registry: registry ?? null,
    }),

  uninstallGlobalPackages: (versionId: string, names: string[]) =>
    callBackend<TaskSummary>("uninstall_global_packages", { versionId, names }),

  planMigration: (sourceVersionId: string, targetVersionId: string) =>
    callBackend<MigrationPlan>("plan_migration", {
      sourceVersionId,
      targetVersionId,
    }),

  startMigration: (request: MigrationRequest) =>
    callBackend<TaskSummary>("start_migration", { request }),

  cancelTask: (taskId: string) =>
    callBackend<boolean>("cancel_task", { taskId }),

  getConfig: () => callBackend<AppConfig>("get_config"),

  updateConfig: (config: AppConfig) =>
    callBackend<AppConfig>("update_config", { config }),

  getMirrorStatus: () => callBackend<MirrorStatusOverview>("get_mirror_status"),

  setMirror: (target: MirrorTarget, url: string) =>
    callBackend<MirrorStatusOverview>("set_mirror", { target, url }),

  applyMirrorPresetAll: (npmUrl: string, nodeUrl: string) =>
    callBackend<MirrorStatusOverview>("apply_mirror_preset_all", {
      npmUrl,
      nodeUrl,
    }),

  probeMirrors: (urls: string[]) =>
    callBackend<MirrorLatencyResult[]>("probe_mirrors", { urls }),

  checkPackageUpdates: (versionId?: string | null, registry?: string | null) =>
    callBackend<TaskSummary>("check_package_updates", {
      versionId: versionId ?? null,
      registry: registry ?? null,
    }),

  upgradePackages: (targets: UpgradeTargetGroup[], registry?: string | null) =>
    callBackend<TaskSummary>("upgrade_packages", {
      targets,
      registry: registry ?? null,
    }),

  getManagerInstallerOptions: () =>
    callBackend<ManagerInstallerOption[]>("get_manager_installer_options"),

  installNodeManager: (manager: ManagerInstallerKind) =>
    callBackend<TaskSummary>("install_node_manager", { manager }),

  getAutoUpdateStatus: () =>
    callBackend<AutoUpdateStatus>("get_auto_update_status"),

  updateAutoUpdateConfig: (config: AutoUpdateConfig) =>
    callBackend<AutoUpdateStatus>("update_auto_update_config", { config }),

  getAutoUpdateHistory: () =>
    callBackend<AutoUpdateRunRecord[]>("get_auto_update_history"),

  clearAutoUpdateHistory: () =>
    callBackend<void>("clear_auto_update_history"),

  triggerAutoUpdateNow: () =>
    callBackend<TaskSummary>("trigger_auto_update_now"),

  getRuntimeInfo: () => callBackend<RuntimeInfo>("get_runtime_info"),

  getAppVersion: () => callBackend<string>("get_app_version"),

  checkAppUpdate: () => callBackend<AppUpdateInfo>("check_app_update"),

  installAppUpdate: () => callBackend<TaskSummary>("install_app_update"),

  restartApp: () => callBackend<void>("restart_app"),

  listenTaskEvents: async (
    handler: (event: TaskEvent) => void,
  ): Promise<UnlistenFn> => {
    if (isTauriRuntime()) {
      return listen<TaskEvent>("task:event", (ev) => handler(ev.payload));
    }

    const token = getStoredWebToken();
    const url = token
      ? `/api/events?token=${encodeURIComponent(token)}`
      : "/api/events";
    const es = new EventSource(url);

    const onTask = (ev: MessageEvent) => {
      try {
        const parsed = JSON.parse(ev.data) as TaskEvent;
        handler(parsed);
      } catch {
        // ignore malformed event frames
      }
    };
    es.addEventListener("task", onTask);

    return () => {
      es.removeEventListener("task", onTask);
      es.close();
    };
  },
};
