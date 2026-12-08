import { create } from "zustand";
import { api, parseError } from "../api/tauri";
import { reconcilePackageUpdateAfterUpgrade } from "../utils/semver";
import type {
  AppConfig,
  AppUpdateInfo,
  EnvironmentOverview,
  MirrorStatusOverview,
  NpmPackage,
  PackageUpdateInfo,
  PageId,
  RemoteNodeRelease,
  TaskEvent,
  TaskRecord,
} from "../types";

export interface ToastItem {
  id: string;
  kind: "success" | "error" | "info";
  title: string;
  detail?: string | null;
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
  appVersion: string | null;
  appUpdate: AppUpdateInfo | null;
  checkingAppUpdate: boolean;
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
  refreshEnvironment: (force?: boolean) => Promise<void>;
  loadPackages: (versionId: string) => Promise<void>;
  checkVersionUpdates: (versionId: string) => Promise<void>;
  checkAllUpdates: () => Promise<void>;
  loadMirrorStatus: () => Promise<void>;
  loadDiskSize: (versionId: string) => Promise<number | null>;
  loadRemoteReleases: (forceRefresh?: boolean, mirror?: string) => Promise<void>;
  saveConfig: (config: AppConfig) => Promise<void>;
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
  appVersion: null,
  appUpdate: null,
  checkingAppUpdate: false,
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

  initApp: async () => {
    try {
      const [cfg, version] = await Promise.all([
        api.getConfig().catch(() => null),
        api.getAppVersion().catch(() => null),
      ]);
      if (cfg) set({ config: cfg });
      if (version) set({ appVersion: version });
    } catch {
      // ignore fallback to default
    }
    await get().refreshEnvironment(true);
    void get().loadMirrorStatus();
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
      get().pushToast({
        kind: "error",
        title: "环境探测失败",
        detail: parsed.message,
      });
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
      get().pushToast({
        kind: "error",
        title: "加载全局包列表失败",
        detail: parsed.message,
      });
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
      if (!silent) {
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
  },

  handleTaskEvent: (event) => {
    switch (event.type) {
      case "started": {
        set((s) => {
          const shouldOpenDrawer =
            event.task.kind !== "updateApp" || !s.appUpdateModalOpen;
          if (s.tasks.some((t) => t.id === event.task.id)) {
            return {
              activeTaskId: event.task.id,
              drawerOpen: shouldOpenDrawer ? true : s.drawerOpen,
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
          const nextUpdates = { ...s.updatesByVersion };
          let nextRegistry = s.lastUpdateCheckRegistry;
          let nextChecking = s.checkingUpdatesFor;

          if (event.updateCheckResult) {
            for (const verRes of event.updateCheckResult.versions) {
              const freshMap: Record<string, PackageUpdateInfo> = {};
              for (const item of verRes.packages) {
                freshMap[item.name] = item;
              }
              // Full replacement guarantees any previously failed package that now succeeds has its error cleared
              nextUpdates[verRes.versionId] = freshMap;
            }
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
        if (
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
        if (cancelledTask?.kind !== "checkUpdates") {
          void get().refreshEnvironment(true);
        }
        break;
      }
    }
  },
}));
