import { create } from "zustand";
import {
  api,
  clearStoredWebToken,
  fetchWebHealth,
  getStoredWebToken,
  isTauriRuntime,
  parseError,
  setStoredWebToken,
  verifyWebToken,
} from "../api/tauri";
import { reconcilePackageUpdateAfterUpgrade } from "../utils/semver";
import type {
  AllUpdatesCheckResult,
  AppConfig,
  AppUpdateInfo,
  AutoUpdateConfig,
  AutoUpdateRunRecord,
  AutoUpdateStatus,
  EnvironmentOverview,
  MirrorStatusOverview,
  NpmPackage,
  PackageUpdateInfo,
  PageId,
  RemoteNodeRelease,
  RuntimeInfo,
  TaskEvent,
  TaskRecord,
} from "../types";

export interface ToastItem {
  id: string;
  kind: "success" | "error" | "info";
  title: string;
  detail?: string | null;
}

export const DEFAULT_AUTO_UPDATE_CONFIG: AutoUpdateConfig = {
  enabled: false,
  intervalMinutes: 360,
  autoUpgrade: false,
  skipMajor: false,
  includeBuiltinNpm: false,
  excludedPackages: [],
  targetVersionIds: [],
};

function mergeCheckResultToMap(
  prev: Record<string, Record<string, PackageUpdateInfo>>,
  result: AllUpdatesCheckResult,
): Record<string, Record<string, PackageUpdateInfo>> {
  const next = { ...prev };
  for (const verRes of result.versions) {
    const freshMap: Record<string, PackageUpdateInfo> = {};
    for (const item of verRes.packages) {
      freshMap[item.name] = item;
    }
    next[verRes.versionId] = freshMap;
  }
  return next;
}

interface AppStoreState {
  activePage: PageId;
  overview: EnvironmentOverview | null;
  scanning: boolean;
  config: AppConfig;
  selectedProviderFilter: string; // "all" or provider.id
  selectedVersionId: string | null;
  packagesByVersion: Record<string, NpmPackage[]>;
  loadingPackagesFor: string | null;
  updatesByVersion: Record<string, Record<string, PackageUpdateInfo>>;
  checkingUpdatesFor: string | null; // versionId or "all"
  lastUpdateCheckRegistry: string | null;
  upgradingKeys: Record<string, string>; // `${versionId}:${pkgName}` -> active tag name
  mirrorStatus: MirrorStatusOverview | null;
  loadingMirrors: boolean;
  diskSizes: Record<string, number>;
  remoteReleases: RemoteNodeRelease[];
  loadingRemote: boolean;
  remoteError: string | null;
  tasks: TaskRecord[];
  activeTaskId: string | null;
  drawerOpen: boolean;
  installManagerModalOpen: boolean;
  runtimeInfo: RuntimeInfo | null;
  webAuthRequired: boolean;
  webAuthenticated: boolean;
  webAuthChecked: boolean;
  autoUpdateStatus: AutoUpdateStatus | null;
  autoUpdateHistory: AutoUpdateRunRecord[];
  loadingAutoUpdate: boolean;
  savingAutoUpdate: boolean;
  appVersion: string | null;
  appUpdate: AppUpdateInfo | null;
  checkingAppUpdate: boolean;
  restartingApp: boolean;
  appUpdateError: string | null;
  appUpdateModalOpen: boolean;
  appUpdateBannerDismissed: boolean;
  migrationPrefill: { sourceId?: string; targetId?: string } | null;
  toasts: ToastItem[];

  setActivePage: (page: PageId) => void;
  setSelectedProviderFilter: (filter: string) => void;
  setSelectedVersionId: (versionId: string | null) => void;
  setDrawerOpen: (open: boolean) => void;
  setInstallManagerModalOpen: (open: boolean) => void;
  setAppUpdateModalOpen: (open: boolean) => void;
  dismissAppUpdateBanner: () => void;
  setActiveTaskId: (taskId: string | null) => void;
  clearCompletedTasks: () => void;
  openPackagesForVersion: (versionId: string) => void;
  openMigrateForVersion: (sourceId?: string, targetId?: string) => void;
  clearMigrationPrefill: () => void;

  pushToast: (toast: Omit<ToastItem, "id">) => void;
  dismissToast: (id: string) => void;

  initApp: () => Promise<void>;
  loginWebToken: (token: string) => Promise<string | null>;
  logoutWebToken: () => void;
  handleUnauthorized: () => void;
  refreshEnvironment: (force?: boolean) => Promise<void>;
  loadPackages: (versionId: string) => Promise<void>;
  checkVersionUpdates: (versionId: string) => Promise<void>;
  checkAllUpdates: () => Promise<void>;
  loadMirrorStatus: () => Promise<void>;
  loadDiskSize: (versionId: string) => Promise<number | null>;
  loadRemoteReleases: (forceRefresh?: boolean, mirror?: string) => Promise<void>;
  saveConfig: (config: AppConfig) => Promise<void>;
  loadAutoUpdateState: () => Promise<void>;
  saveAutoUpdateConfig: (config: AutoUpdateConfig) => Promise<boolean>;
  triggerAutoUpdateNow: () => Promise<void>;
  clearAutoUpdateHistory: () => Promise<void>;
  checkAppUpdate: (silent?: boolean) => Promise<void>;
  startAppHotUpdate: () => Promise<void>;
  restartForAppUpdate: () => Promise<void>;
  handleTaskEvent: (event: TaskEvent) => void;
}

const DEFAULT_CONFIG: AppConfig = {
  nodeMirror: "https://nodejs.org/dist",
  npmRegistry: null,
  customNvmDir: null,
  customFnmDir: null,
  customBrewPrefix: null,
  defaultMigrationStrategy: "latest",
  defaultMigrationMode: "copy",
  theme: "system",
  autoUpdate: DEFAULT_AUTO_UPDATE_CONFIG,
};

export const useAppStore = create<AppStoreState>((set, get) => ({
  activePage: "versions",
  overview: null,
  scanning: false,
  config: DEFAULT_CONFIG,
  selectedProviderFilter: "all",
  selectedVersionId: null,
  packagesByVersion: {},
  loadingPackagesFor: null,
  updatesByVersion: {},
  checkingUpdatesFor: null,
  lastUpdateCheckRegistry: null,
  upgradingKeys: {},
  mirrorStatus: null,
  loadingMirrors: false,
  diskSizes: {},
  remoteReleases: [],
  loadingRemote: false,
  remoteError: null,
  tasks: [],
  activeTaskId: null,
  drawerOpen: false,
  installManagerModalOpen: false,
  runtimeInfo: null,
  webAuthRequired: false,
  webAuthenticated: isTauriRuntime(),
  webAuthChecked: isTauriRuntime(),
  autoUpdateStatus: null,
  autoUpdateHistory: [],
  loadingAutoUpdate: false,
  savingAutoUpdate: false,
  appVersion: null,
  appUpdate: null,
  checkingAppUpdate: false,
  restartingApp: false,
  appUpdateError: null,
  appUpdateModalOpen: false,
  appUpdateBannerDismissed: false,
  migrationPrefill: null,
  toasts: [],

  setActivePage: (page) => set({ activePage: page }),
  setSelectedProviderFilter: (filter) => set({ selectedProviderFilter: filter }),
  setSelectedVersionId: (versionId) => set({ selectedVersionId: versionId }),
  setDrawerOpen: (open) => set({ drawerOpen: open }),
  setInstallManagerModalOpen: (open) => set({ installManagerModalOpen: open }),
  setAppUpdateModalOpen: (open) => set({ appUpdateModalOpen: open }),
  dismissAppUpdateBanner: () => set({ appUpdateBannerDismissed: true }),
  setActiveTaskId: (taskId) => set({ activeTaskId: taskId }),

  clearCompletedTasks: () =>
    set((s) => {
      const remaining = s.tasks.filter((t) => t.status === "running");
      return {
        tasks: remaining,
        activeTaskId:
          remaining.find((t) => t.id === s.activeTaskId)?.id ??
          remaining[0]?.id ??
          null,
      };
    }),

  openPackagesForVersion: (versionId) => {
    set({ selectedVersionId: versionId, activePage: "packages" });
    void get().loadPackages(versionId);
  },

  openMigrateForVersion: (sourceId, targetId) => {
    set({
      migrationPrefill: { sourceId, targetId },
      activePage: "migrate",
    });
  },

  clearMigrationPrefill: () => set({ migrationPrefill: null }),

  pushToast: (toast) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    set((s) => ({ toasts: [...s.toasts.slice(-3), { ...toast, id }] }));
    setTimeout(() => {
      get().dismissToast(id);
    }, 5200);
  },

  dismissToast: (id) =>
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  handleUnauthorized: () => {
    if (isTauriRuntime()) return;
    clearStoredWebToken();
    set({
      webAuthRequired: true,
      webAuthenticated: false,
      webAuthChecked: true,
    });
  },

  loginWebToken: async (token: string) => {
    const trimmed = token.trim();
    if (!trimmed) {
      return "请输入访问密码 (Token)";
    }
    try {
      const ok = await verifyWebToken(trimmed);
      if (!ok) {
        return "访问密码错误，请检查启动服务端时设置的 --token";
      }
      setStoredWebToken(trimmed);
      set({
        webAuthRequired: true,
        webAuthenticated: true,
        webAuthChecked: true,
      });
      await get().initApp();
      return null;
    } catch (err) {
      return parseError(err).message;
    }
  },

  logoutWebToken: () => {
    clearStoredWebToken();
    set({
      webAuthenticated: false,
      overview: null,
      packagesByVersion: {},
      updatesByVersion: {},
    });
  },

  initApp: async () => {
    if (!isTauriRuntime()) {
      try {
        const health = await fetchWebHealth();
        if (health.authRequired) {
          const stored = getStoredWebToken();
          if (!stored) {
            set({
              appVersion: health.version,
              webAuthRequired: true,
              webAuthenticated: false,
              webAuthChecked: true,
            });
            return;
          }
          const valid = await verifyWebToken(stored);
          if (!valid) {
            clearStoredWebToken();
            set({
              appVersion: health.version,
              webAuthRequired: true,
              webAuthenticated: false,
              webAuthChecked: true,
            });
            return;
          }
        }
        set({
          appVersion: health.version,
          webAuthRequired: health.authRequired,
          webAuthenticated: true,
          webAuthChecked: true,
        });
      } catch {
        set({
          webAuthRequired: false,
          webAuthenticated: true,
          webAuthChecked: true,
        });
      }
    }

    try {
      const [cfg, version, runtimeInfo] = await Promise.all([
        api.getConfig().catch(() => null),
        api.getAppVersion().catch(() => null),
        api.getRuntimeInfo().catch(() => null),
      ]);
      if (cfg) set({ config: cfg });
      if (version) set({ appVersion: version });
      if (runtimeInfo) set({ runtimeInfo });
    } catch {
      // ignore fallback to default
    }
    await get().refreshEnvironment(true);
    void get().loadMirrorStatus();
    void get().loadAutoUpdateState();
    void get().checkAppUpdate(true);
  },

  refreshEnvironment: async (force = true) => {
    set({ scanning: true });
    try {
      const overview = await api.scanEnvironment(force);
      const currentSelected = get().selectedVersionId;
      const validSelected =
        currentSelected && overview.versions.some((v) => v.id === currentSelected)
          ? currentSelected
          : overview.versions.find((v) => v.isActive)?.id ??
            overview.versions.find((v) => v.isDefault)?.id ??
            overview.versions[0]?.id ??
            null;

      set({
        overview,
        selectedVersionId: validSelected,
        scanning: false,
      });

      // Refresh currently open package list if applicable
      if (validSelected && get().activePage === "packages") {
        void get().loadPackages(validSelected);
      }
    } catch (err) {
      const parsed = parseError(err);
      set({ scanning: false });
      if (parsed.code !== "UNAUTHORIZED") {
        get().pushToast({
          kind: "error",
          title: "环境探测失败",
          detail: parsed.message,
        });
      }
    }
  },

  loadPackages: async (versionId) => {
    set({ loadingPackagesFor: versionId });
    try {
      const pkgs = await api.listPackages(versionId);
      set((s) => ({
        packagesByVersion: { ...s.packagesByVersion, [versionId]: pkgs },
        loadingPackagesFor:
          s.loadingPackagesFor === versionId ? null : s.loadingPackagesFor,
      }));
    } catch (err) {
      const parsed = parseError(err);
      set((s) => ({
        loadingPackagesFor:
          s.loadingPackagesFor === versionId ? null : s.loadingPackagesFor,
      }));
      if (parsed.code !== "UNAUTHORIZED") {
        get().pushToast({
          kind: "error",
          title: "加载全局包列表失败",
          detail: parsed.message,
        });
      }
    }
  },

  checkVersionUpdates: async (versionId) => {
    // Clear stale results (including previous red failure badges) for this version before re-checking
    set((s) => {
      const nextUpdates = { ...s.updatesByVersion };
      delete nextUpdates[versionId];
      return {
        updatesByVersion: nextUpdates,
        checkingUpdatesFor: versionId,
      };
    });
    try {
      await api.checkPackageUpdates(versionId, get().config.npmRegistry);
    } catch (err) {
      const parsed = parseError(err);
      set({ checkingUpdatesFor: null });
      get().pushToast({
        kind: "error",
        title: "启动检查更新失败",
        detail: parsed.message,
      });
    }
  },

  checkAllUpdates: async () => {
    // Clear all stale results (including previous red failure badges) before full re-check
    set({
      updatesByVersion: {},
      checkingUpdatesFor: "all",
    });
    try {
      await api.checkPackageUpdates(null, get().config.npmRegistry);
    } catch (err) {
      const parsed = parseError(err);
      set({ checkingUpdatesFor: null });
      get().pushToast({
        kind: "error",
        title: "启动全局检查更新失败",
        detail: parsed.message,
      });
    }
  },

  loadMirrorStatus: async () => {
    set({ loadingMirrors: true });
    try {
      const status = await api.getMirrorStatus();
      set({ mirrorStatus: status, loadingMirrors: false });
    } catch {
      set({ loadingMirrors: false });
    }
  },

  loadDiskSize: async (versionId) => {
    const existing = get().diskSizes[versionId];
    if (existing !== undefined) return existing;
    try {
      const bytes = await api.getVersionDiskSize(versionId);
      set((s) => ({ diskSizes: { ...s.diskSizes, [versionId]: bytes } }));
      return bytes;
    } catch {
      return null;
    }
  },

  loadRemoteReleases: async (forceRefresh = false, mirror) => {
    set({ loadingRemote: true, remoteError: null });
    try {
      const list = await api.getRemoteReleases(forceRefresh, mirror);
      set({ remoteReleases: list, loadingRemote: false });
    } catch (err) {
      const parsed = parseError(err);
      set({
        loadingRemote: false,
        remoteError: `${parsed.message}${parsed.hint ? `（${parsed.hint}）` : ""}`,
      });
    }
  },

  saveConfig: async (nextConfig) => {
    try {
      const saved = await api.updateConfig(nextConfig);
      set({ config: saved });
      get().pushToast({
        kind: "success",
        title: "设置已保存",
        detail: "新的镜像源与路径配置已生效",
      });
      await get().refreshEnvironment(true);
    } catch (err) {
      const parsed = parseError(err);
      get().pushToast({
        kind: "error",
        title: "保存设置失败",
        detail: parsed.message,
      });
    }
  },

  loadAutoUpdateState: async () => {
    set({ loadingAutoUpdate: true });
    try {
      const [status, history] = await Promise.all([
        api.getAutoUpdateStatus(),
        api.getAutoUpdateHistory(),
      ]);
      set((s) => {
        const shouldHydrateUpdates =
          status.latestUpdates && Object.keys(s.updatesByVersion).length === 0;
        return {
          autoUpdateStatus: status,
          autoUpdateHistory: history,
          loadingAutoUpdate: false,
          config: { ...s.config, autoUpdate: status.config },
          updatesByVersion: shouldHydrateUpdates
            ? mergeCheckResultToMap(s.updatesByVersion, status.latestUpdates!)
            : s.updatesByVersion,
          lastUpdateCheckRegistry:
            shouldHydrateUpdates && status.latestUpdates
              ? status.latestUpdates.registryUsed
              : s.lastUpdateCheckRegistry,
        };
      });
    } catch {
      set({ loadingAutoUpdate: false });
    }
  },

  saveAutoUpdateConfig: async (autoCfg) => {
    set({ savingAutoUpdate: true });
    try {
      const updated = await api.updateAutoUpdateConfig(autoCfg);
      set((s) => ({
        autoUpdateStatus: updated,
        savingAutoUpdate: false,
        config: { ...s.config, autoUpdate: updated.config },
      }));
      get().pushToast({
        kind: "success",
        title: "定时自动更新配置已保存",
        detail: updated.config.enabled
          ? `每 ${updated.config.intervalMinutes} 分钟检查一次（${updated.config.autoUpgrade ? "自动升级" : "仅检查通知"}）`
          : "已关闭后台定时检查",
      });
      return true;
    } catch (err) {
      const parsed = parseError(err);
      set({ savingAutoUpdate: false });
      get().pushToast({
        kind: "error",
        title: "保存定时配置失败",
        detail: parsed.message,
      });
      return false;
    }
  },

  triggerAutoUpdateNow: async () => {
    try {
      await api.triggerAutoUpdateNow();
      set({ drawerOpen: true });
    } catch (err) {
      const parsed = parseError(err);
      get().pushToast({
        kind: "error",
        title: "触发检查/自动升级失败",
        detail: parsed.message,
      });
    }
  },

  clearAutoUpdateHistory: async () => {
    try {
      await api.clearAutoUpdateHistory();
      set((s) => ({
        autoUpdateHistory: [],
        autoUpdateStatus: s.autoUpdateStatus
          ? { ...s.autoUpdateStatus, lastResult: null }
          : null,
      }));
      get().pushToast({
        kind: "success",
        title: "已清空自动更新历史记录",
      });
    } catch (err) {
      const parsed = parseError(err);
      get().pushToast({
        kind: "error",
        title: "清空历史记录失败",
        detail: parsed.message,
      });
    }
  },

  checkAppUpdate: async (silent = false) => {
    if (get().checkingAppUpdate) return;
    set({ checkingAppUpdate: true, appUpdateError: null });
    try {
      const info = await api.checkAppUpdate();
      set({
        appVersion: info.currentVersion,
        appUpdate: info,
        checkingAppUpdate: false,
        appUpdateBannerDismissed: info.hasUpdate
          ? false
          : get().appUpdateBannerDismissed,
      });
      if (!silent) {
        if (info.hasUpdate) {
          set({ appUpdateModalOpen: true });
        } else {
          get().pushToast({
            kind: "success",
            title: `当前已是最新版本 (v${info.currentVersion})`,
          });
        }
      }
    } catch (err) {
      const parsed = parseError(err);
      set({
        checkingAppUpdate: false,
        appUpdateError: silent ? null : parsed.message,
      });
      if (!silent && parsed.code !== "UNAUTHORIZED") {
        get().pushToast({
          kind: "error",
          title: "检查软件更新失败",
          detail: parsed.message,
        });
      }
    }
  },

  startAppHotUpdate: async () => {
    set({ appUpdateError: null });
    try {
      await api.installAppUpdate();
    } catch (err) {
      const parsed = parseError(err);
      set({ appUpdateError: parsed.message });
      get().pushToast({
        kind: "error",
        title: parsed.message,
        detail: parsed.hint,
      });
    }
  },

  restartForAppUpdate: async () => {
    if (get().restartingApp) return;

    if (isTauriRuntime()) {
      try {
        await api.restartApp();
      } catch (err) {
        const parsed = parseError(err);
        get().pushToast({
          kind: "error",
          title: "重启应用失败",
          detail: parsed.message,
        });
      }
      return;
    }

    // Web CLI mode: trigger in-place exec restart on server, then poll /api/health until the
    // new version comes back online and reload the browser tab.
    const previousVersion = get().appVersion;
    const expectedVersion = get().appUpdate?.latestVersion ?? null;
    set({ restartingApp: true });
    get().pushToast({
      kind: "info",
      title: "正在重启 npm-manager 服务...",
      detail: "服务重启完成后页面将自动刷新至新版本",
    });

    try {
      await api.restartApp();
    } catch (err) {
      const parsed = parseError(err);
      // Only abort if server explicitly rejected restart (e.g. 400/403/500),
      // ignore transient network errors caused by the server shutting down.
      if (parsed.code && parsed.code !== "ERROR") {
        set({ restartingApp: false });
        get().pushToast({
          kind: "error",
          title: "重启服务失败",
          detail: parsed.message,
        });
        return;
      }
    }

    const wait = (ms: number) =>
      new Promise<void>((resolve) => window.setTimeout(resolve, ms));

    // Give the old process time to close the socket and exec the new binary
    await wait(1100);
    let sawDisconnect = false;
    const startedAt = Date.now();
    const maxWaitMs = 35_000;

    while (Date.now() - startedAt < maxWaitMs) {
      try {
        const health = await fetchWebHealth();
        if (health.ok) {
          const versionChanged =
            (expectedVersion && health.version === expectedVersion) ||
            (previousVersion && health.version !== previousVersion);
          if (versionChanged || sawDisconnect || Date.now() - startedAt > 5000) {
            window.location.reload();
            return;
          }
        }
      } catch {
        sawDisconnect = true;
      }
      await wait(800);
    }

    set({ restartingApp: false });
    get().pushToast({
      kind: "info",
      title: "等待服务重连超时",
      detail: "新版本可能仍在启动中，请稍后手动刷新页面确认。",
    });
  },

  handleTaskEvent: (event) => {
    switch (event.type) {
      case "started": {
        set((s) => {
          const shouldOpenDrawer =
            (event.task.kind !== "updateApp" || !s.appUpdateModalOpen) &&
            event.task.kind !== "autoUpdate";
          const nextAutoStatus =
            event.task.kind === "autoUpdate" && s.autoUpdateStatus
              ? { ...s.autoUpdateStatus, running: true }
              : s.autoUpdateStatus;

          if (s.tasks.some((t) => t.id === event.task.id)) {
            return {
              activeTaskId: event.task.id,
              drawerOpen: shouldOpenDrawer ? true : s.drawerOpen,
              autoUpdateStatus: nextAutoStatus,
            };
          }
          const record: TaskRecord = {
            ...event.task,
            logs: [],
            progress: null,
            migrationItems: {},
            migrationReport: null,
            upgradeReport: null,
            resultMessage: null,
            error: null,
          };
          return {
            tasks: [record, ...s.tasks.slice(0, 29)],
            activeTaskId: record.id,
            drawerOpen: shouldOpenDrawer ? true : s.drawerOpen,
            autoUpdateStatus: nextAutoStatus,
          };
        });
        break;
      }

      case "log": {
        set((s) => ({
          tasks: s.tasks.map((t) =>
            t.id === event.taskId
              ? {
                  ...t,
                  logs: [
                    ...t.logs.slice(-499),
                    { stream: event.stream, line: event.line },
                  ],
                }
              : t,
          ),
        }));
        break;
      }

      case "progress": {
        set((s) => {
          const nextUpgrading = { ...s.upgradingKeys };
          const nextUpdates = { ...s.updatesByVersion };
          let nextPackagesByVersion = s.packagesByVersion;

          if (event.upgradeItem) {
            const key = `${event.upgradeItem.versionId}:${event.upgradeItem.name}`;
            if (event.upgradeItem.status === "installing") {
              nextUpgrading[key] = event.upgradeItem.tag || "latest";
            } else {
              delete nextUpgrading[key];
              if (event.upgradeItem.status === "success") {
                const verMap = nextUpdates[event.upgradeItem.versionId];
                if (verMap && verMap[event.upgradeItem.name]) {
                  const prev = verMap[event.upgradeItem.name];
                  nextUpdates[event.upgradeItem.versionId] = {
                    ...verMap,
                    [event.upgradeItem.name]:
                      reconcilePackageUpdateAfterUpgrade(
                        prev,
                        event.upgradeItem.installedVersion,
                        event.upgradeItem.tag,
                      ),
                  };
                }
                if (event.upgradeItem.installedVersion) {
                  const prevPkgs =
                    s.packagesByVersion[event.upgradeItem.versionId];
                  if (prevPkgs) {
                    nextPackagesByVersion = {
                      ...s.packagesByVersion,
                      [event.upgradeItem.versionId]: prevPkgs.map((p) =>
                        p.name === event.upgradeItem!.name
                          ? {
                              ...p,
                              version: event.upgradeItem!.installedVersion!,
                            }
                          : p,
                      ),
                    };
                  }
                }
              }
            }
          }

          if (event.updateItem) {
            for (const entry of event.updateItem.itemsByVersion) {
              const prevVerMap = nextUpdates[entry.versionId] ?? {};
              nextUpdates[entry.versionId] = {
                ...prevVerMap,
                [entry.info.name]: entry.info,
              };
            }
          }

          return {
            upgradingKeys: nextUpgrading,
            updatesByVersion: nextUpdates,
            packagesByVersion: nextPackagesByVersion,
            tasks: s.tasks.map((t) => {
              if (t.id !== event.taskId) return t;
              const nextItems = { ...t.migrationItems };
              if (event.migrationItem) {
                nextItems[event.migrationItem.name] = event.migrationItem;
              }
              return {
                ...t,
                progress: {
                  completed: event.completed,
                  total: event.total,
                  label: event.label,
                },
                migrationItems: nextItems,
              };
            }),
          };
        });
        break;
      }

      case "completed": {
        const finishedTask = get().tasks.find((t) => t.id === event.taskId);
        const targetVersionId = finishedTask?.targetVersionId;
        const upgradedVersionIds = new Set<string>();
        if (event.upgradeReport) {
          for (const item of event.upgradeReport.succeeded) {
            upgradedVersionIds.add(item.versionId);
          }
        }
        set((s) => {
          let nextUpdates = s.updatesByVersion;
          let nextRegistry = s.lastUpdateCheckRegistry;
          let nextChecking = s.checkingUpdatesFor;

          if (event.updateCheckResult) {
            nextUpdates = mergeCheckResultToMap(
              s.updatesByVersion,
              event.updateCheckResult,
            );
            nextRegistry = event.updateCheckResult.registryUsed;
            nextChecking = null;
          } else if (finishedTask?.kind === "checkUpdates") {
            nextChecking = null;
          }

          return {
            upgradingKeys: {},
            updatesByVersion: nextUpdates,
            lastUpdateCheckRegistry: nextRegistry,
            checkingUpdatesFor: nextChecking,
            tasks: s.tasks.map((t) =>
              t.id === event.taskId
                ? {
                    ...t,
                    status: "completed",
                    resultMessage: event.message,
                    migrationReport: event.migrationReport,
                    upgradeReport: event.upgradeReport,
                  }
                : t,
            ),
          };
        });
        const hasOtherTagUpdates =
          event.updateCheckResult?.versions.some((v) =>
            v.packages.some(
              (p) => !p.hasUpdate && p.distTags.some((t) => t.hasUpdate),
            ),
          ) ?? false;
        get().pushToast({
          kind:
            event.updateCheckResult &&
            (event.updateCheckResult.totalOutdated > 0 || hasOtherTagUpdates)
              ? "info"
              : "success",
          title:
            finishedTask?.kind === "checkUpdates"
              ? "检查更新完成"
              : finishedTask?.kind === "autoUpdate"
                ? "定时自动更新完成"
                : finishedTask?.kind === "installManager"
                  ? "版本管理器安装完成"
                  : finishedTask?.kind === "updateApp"
                    ? "热更新已就绪"
                    : "任务完成",
          detail: event.message,
        });

        if (finishedTask?.kind === "updateApp") {
          set((s) => ({
            appUpdate: s.appUpdate
              ? { ...s.appUpdate, hasUpdate: true, readyToRestart: true }
              : {
                  currentVersion: s.appVersion ?? "",
                  hasUpdate: true,
                  latestVersion: null,
                  notes: null,
                  pubDate: null,
                  readyToRestart: true,
                },
            appUpdateModalOpen: true,
            appUpdateBannerDismissed: false,
          }));
        } else if (finishedTask?.kind === "installManager") {
          set({ installManagerModalOpen: false });
          void get().refreshEnvironment(true);
          void get().loadMirrorStatus();
        } else if (finishedTask?.kind === "autoUpdate") {
          void get().loadAutoUpdateState();
          if (upgradedVersionIds.size > 0) {
            void get().refreshEnvironment(true);
            for (const vid of upgradedVersionIds) {
              void get().loadPackages(vid);
            }
          }
        } else if (finishedTask?.kind !== "checkUpdates") {
          void get().refreshEnvironment(true);
          if (targetVersionId) {
            void get().loadPackages(targetVersionId);
          }
          if (event.migrationReport) {
            void get().loadPackages(event.migrationReport.sourceVersionId);
            void get().loadPackages(event.migrationReport.targetVersionId);
          }
          for (const vid of upgradedVersionIds) {
            void get().loadPackages(vid);
          }
          if (get().remoteReleases.length > 0) {
            void get().loadRemoteReleases(false);
          }
        }
        break;
      }

      case "failed": {
        const failedTask = get().tasks.find((t) => t.id === event.taskId);
        set((s) => ({
          upgradingKeys: {},
          checkingUpdatesFor:
            failedTask?.kind === "checkUpdates" ? null : s.checkingUpdatesFor,
          appUpdateError:
            failedTask?.kind === "updateApp"
              ? event.error.message
              : s.appUpdateError,
          tasks: s.tasks.map((t) =>
            t.id === event.taskId
              ? {
                  ...t,
                  status: "failed",
                  error: event.error,
                }
              : t,
          ),
        }));
        get().pushToast({
          kind: "error",
          title: event.error.message,
          detail: event.error.hint,
        });
        if (failedTask?.kind === "autoUpdate") {
          void get().loadAutoUpdateState();
        } else if (
          failedTask?.kind !== "checkUpdates" &&
          failedTask?.kind !== "updateApp"
        ) {
          void get().refreshEnvironment(true);
        }
        break;
      }

      case "cancelled": {
        const cancelledTask = get().tasks.find((t) => t.id === event.taskId);
        set((s) => ({
          upgradingKeys: {},
          checkingUpdatesFor:
            cancelledTask?.kind === "checkUpdates"
              ? null
              : s.checkingUpdatesFor,
          tasks: s.tasks.map((t) =>
            t.id === event.taskId ? { ...t, status: "cancelled" } : t,
          ),
        }));
        get().pushToast({
          kind: "info",
          title: "任务已取消",
        });
        if (cancelledTask?.kind === "autoUpdate") {
          void get().loadAutoUpdateState();
        } else if (cancelledTask?.kind !== "checkUpdates") {
          void get().refreshEnvironment(true);
        }
        break;
      }
    }
  },
}));
