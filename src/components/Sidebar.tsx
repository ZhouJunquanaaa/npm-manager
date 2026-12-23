import {
  ArrowLeftRight,
  Download,
  Globe,
  HardDrive,
  Hexagon,
  Loader2,
  LogOut,
  Package,
  RefreshCw,
  RotateCw,
  Settings,
  Sparkles,
  Timer,
  Wrench,
} from "lucide-react";
import clsx from "clsx";
import { useAppStore } from "../store/useAppStore";
import type { PageId } from "../types";
import { osDisplayName, providerBadgeStyle } from "../utils/format";

const NAV_ITEMS: { id: PageId; label: string; icon: typeof HardDrive }[] = [
  { id: "versions", label: "Node 版本管理", icon: HardDrive },
  { id: "packages", label: "全局 npm 包", icon: Package },
  { id: "install", label: "获取与安装", icon: Download },
  { id: "migrate", label: "一键迁移包", icon: ArrowLeftRight },
  { id: "mirrors", label: "镜像源配置", icon: Globe },
  { id: "autoUpdate", label: "定时自动更新", icon: Timer },
  { id: "settings", label: "环境与设置", icon: Settings },
];

export function Sidebar() {
  const activePage = useAppStore((s) => s.activePage);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const overview = useAppStore((s) => s.overview);
  const scanning = useAppStore((s) => s.scanning);
  const refreshEnvironment = useAppStore((s) => s.refreshEnvironment);
  const updatesByVersion = useAppStore((s) => s.updatesByVersion);
  const tasks = useAppStore((s) => s.tasks);
  const setInstallManagerModalOpen = useAppStore(
    (s) => s.setInstallManagerModalOpen,
  );
  const appVersion = useAppStore((s) => s.appVersion);
  const appUpdate = useAppStore((s) => s.appUpdate);
  const checkingAppUpdate = useAppStore((s) => s.checkingAppUpdate);
  const checkAppUpdate = useAppStore((s) => s.checkAppUpdate);
  const setAppUpdateModalOpen = useAppStore((s) => s.setAppUpdateModalOpen);
  const restartForAppUpdate = useAppStore((s) => s.restartForAppUpdate);
  const restartingApp = useAppStore((s) => s.restartingApp);
  const autoUpdateStatus = useAppStore((s) => s.autoUpdateStatus);
  const runtimeInfo = useAppStore((s) => s.runtimeInfo);
  const webAuthRequired = useAppStore((s) => s.webAuthRequired);
  const logoutWebToken = useAppStore((s) => s.logoutWebToken);

  const hasNoManager =
    overview !== null &&
    overview.providers.length === 0 &&
    overview.versions.length === 0;
  const installingManager = tasks.some(
    (t) => t.kind === "installManager" && t.status === "running",
  );

  const totalOutdated = Object.values(updatesByVersion).reduce(
    (sum, verMap) =>
      sum + Object.values(verMap).filter((item) => item.hasUpdate).length,
    0,
  );

  const primaryProvider = overview?.providers.find((p) => p.isPrimary) ?? null;

  return (
    <aside className="w-60 shrink-0 flex flex-col border-r border-slate-200/80 dark:border-slate-800/90 bg-white/90 dark:bg-slate-900/90 select-none">
      {/* Brand header */}
      <div className="px-4 pt-5 pb-4 flex items-center gap-2.5 border-b border-slate-200/70 dark:border-slate-800/80">
        <div className="w-9 h-9 rounded-xl bg-gradient-to-br from-emerald-500 to-teal-600 flex items-center justify-center text-white shadow-sm shadow-emerald-600/20">
          <Hexagon className="w-5 h-5 stroke-[2.2]" />
        </div>
        <div className="min-w-0">
          <h1 className="text-sm font-semibold tracking-tight text-slate-900 dark:text-slate-100 truncate">
            Node &amp; npm Manager
          </h1>
          <p className="text-[11px] text-slate-500 dark:text-slate-400 truncate flex items-center gap-1.5">
            <span className="truncate">
              {overview
                ? `${osDisplayName(overview.os)} · ${overview.arch}`
                : "正在探测本地环境..."}
            </span>
            {runtimeInfo?.mode === "web" && (
              <span className="shrink-0 px-1.5 py-0.2 rounded text-[9px] font-semibold uppercase tracking-wide bg-sky-500/15 text-sky-700 dark:text-sky-300 border border-sky-500/30">
                Web
              </span>
            )}
          </p>
        </div>
      </div>

      {/* Auto-detected primary manager card */}
      <div className="px-3 pt-3">
        <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/90 dark:bg-slate-950/60 p-3">
          <div className="flex items-center justify-between gap-2 mb-1.5">
            <span className="text-[11px] font-medium uppercase tracking-wider text-slate-500 dark:text-slate-400">
              主版本管理器
            </span>
            <button
              type="button"
              onClick={() => void refreshEnvironment(true)}
              disabled={scanning}
              title="重新扫描本地环境"
              className="p-1 rounded-md text-slate-500 hover:text-emerald-600 hover:bg-slate-200/60 dark:hover:bg-slate-800 transition-colors disabled:opacity-50"
            >
              <RefreshCw className={clsx("w-3.5 h-3.5", scanning && "animate-spin")} />
            </button>
          </div>
          {primaryProvider ? (
            <div className="space-y-1.5">
              <div className="flex items-center gap-2">
                <span
                  className={clsx(
                    "inline-flex items-center px-2 py-0.5 text-xs font-medium rounded-md border",
                    providerBadgeStyle(primaryProvider.kind),
                  )}
                >
                  {primaryProvider.displayName}
                </span>
                <span className="text-xs text-slate-500 dark:text-slate-400">
                  {overview?.versions.length ?? 0} 个版本
                </span>
              </div>
              <p
                className="text-[11px] font-mono text-slate-500 dark:text-slate-400 truncate"
                title={primaryProvider.rootDir}
              >
                {primaryProvider.rootDir}
              </p>
            </div>
          ) : (
            <div className="space-y-2">
              <p className="text-xs text-slate-500 dark:text-slate-400">
                {scanning ? "扫描中..." : "未探测到管理器"}
              </p>
              {!scanning && hasNoManager && (
                <button
                  type="button"
                  disabled={installingManager}
                  onClick={() => setInstallManagerModalOpen(true)}
                  className="w-full inline-flex items-center justify-center gap-1.5 px-2.5 py-1.5 rounded-lg text-[11px] font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-2xs transition-colors disabled:opacity-60"
                >
                  {installingManager ? (
                    <Loader2 className="w-3 h-3 animate-spin" />
                  ) : (
                    <Wrench className="w-3 h-3" />
                  )}
                  {installingManager ? "安装中..." : "一键安装管理器"}
                </button>
              )}
            </div>
          )}
          {overview?.activeNodeVersion && (
            <div className="mt-2 pt-2 border-t border-slate-200/70 dark:border-slate-800/80 flex items-center justify-between text-[11px]">
              <span className="text-slate-500 dark:text-slate-400">当前生效</span>
              <span className="font-mono font-medium text-emerald-700 dark:text-emerald-400">
                {overview.activeNodeVersion}
              </span>
            </div>
          )}
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex-1 px-3 py-3 space-y-1 overflow-y-auto">
        {NAV_ITEMS.map((item) => {
          const Icon = item.icon;
          const active = activePage === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => setActivePage(item.id)}
              className={clsx(
                "w-full flex items-center gap-2.5 px-3 py-2.5 rounded-lg text-sm font-medium transition-all",
                active
                  ? "bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 shadow-xs"
                  : "text-slate-600 dark:text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-800/70 hover:text-slate-900 dark:hover:text-slate-100",
              )}
            >
              <Icon
                className={clsx(
                  "w-4 h-4 shrink-0",
                  active
                    ? "text-emerald-600 dark:text-emerald-400"
                    : "text-slate-400 dark:text-slate-500",
                )}
              />
              <span className="truncate flex-1 text-left">{item.label}</span>
              {item.id === "packages" && totalOutdated > 0 && (
                <span className="shrink-0 text-[10px] font-semibold px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-700 dark:text-amber-300">
                  {totalOutdated}
                </span>
              )}
              {item.id === "autoUpdate" && autoUpdateStatus?.running && (
                <Loader2 className="w-3 h-3 shrink-0 text-emerald-500 animate-spin" />
              )}
              {item.id === "autoUpdate" &&
                !autoUpdateStatus?.running &&
                autoUpdateStatus?.config.enabled && (
                  <span
                    title={
                      autoUpdateStatus.config.autoUpgrade
                        ? "定时自动升级已开启"
                        : "定时检查已开启"
                    }
                    className="shrink-0 w-2 h-2 rounded-full bg-emerald-500"
                  />
                )}
            </button>
          );
        })}
      </nav>

      {/* Discovered providers summary & app update footer */}
      <div className="px-4 py-3 border-t border-slate-200/70 dark:border-slate-800/80 space-y-2.5">
        {overview && overview.providers.length > 0 && (
          <div className="flex flex-wrap gap-1.5">
            {overview.providers.map((p) => (
              <span
                key={p.id}
                title={`${p.displayName} (${p.versionCount} 个版本)\n${p.rootDir}`}
                className={clsx(
                  "text-[10px] px-1.5 py-0.5 rounded border font-medium",
                  providerBadgeStyle(p.kind),
                )}
              >
                {p.displayName} ({p.versionCount})
              </span>
            ))}
          </div>
        )}

        <div className="flex items-center justify-between gap-2 pt-0.5">
          <div className="flex items-center gap-1.5">
            <span className="text-[11px] font-mono text-slate-400 dark:text-slate-500">
              {appVersion ? `v${appVersion}` : "v0.1.9"}
            </span>
            {runtimeInfo?.mode === "web" && webAuthRequired && (
              <button
                type="button"
                onClick={logoutWebToken}
                title="退出登录并清除本地访问密码"
                className="p-0.5 rounded text-slate-400 hover:text-rose-500 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors"
              >
                <LogOut className="w-3 h-3" />
              </button>
            )}
          </div>
          {appUpdate?.readyToRestart ? (
            <button
              type="button"
              disabled={restartingApp}
              onClick={() => void restartForAppUpdate()}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-emerald-600 hover:bg-emerald-700 text-white transition-colors disabled:opacity-60"
            >
              {restartingApp ? (
                <Loader2 className="w-3 h-3 animate-spin" />
              ) : (
                <RotateCw className="w-3 h-3" />
              )}
              {restartingApp ? "重启中" : "重启更新"}
            </button>
          ) : appUpdate?.hasUpdate ? (
            <button
              type="button"
              onClick={() => setAppUpdateModalOpen(true)}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 border border-emerald-500/30 hover:bg-emerald-500/25 transition-colors"
            >
              <Sparkles className="w-3 h-3" />
              新版本 v{appUpdate.latestVersion}
            </button>
          ) : (
            <button
              type="button"
              disabled={checkingAppUpdate}
              onClick={() => void checkAppUpdate(false)}
              className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] text-slate-500 hover:text-emerald-600 dark:text-slate-400 dark:hover:text-emerald-400 hover:bg-slate-100 dark:hover:bg-slate-800 transition-colors disabled:opacity-50"
            >
              {checkingAppUpdate ? (
                <Loader2 className="w-3 h-3 animate-spin" />
              ) : (
                <RefreshCw className="w-3 h-3" />
              )}
              {checkingAppUpdate ? "检查中" : "检查更新"}
            </button>
          )}
        </div>
      </div>
    </aside>
  );
}
