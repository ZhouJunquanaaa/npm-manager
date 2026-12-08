import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowLeftRight,
  ArrowUpCircle,
  CheckCircle2,
  Download,
  HardDrive,
  Loader2,
  Package,
  RefreshCw,
  Sparkles,
  Star,
  Trash2,
  Wrench,
} from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { DeleteNodeModal } from "../components/DeleteNodeModal";
import {
  UpgradeAllModal,
  type UpgradeGroupDisplay,
} from "../components/UpgradeAllModal";
import { useAppStore } from "../store/useAppStore";
import type { NodeVersion } from "../types";
import { formatBytes, providerBadgeStyle } from "../utils/format";

export function VersionsPage() {
  const overview = useAppStore((s) => s.overview);
  const scanning = useAppStore((s) => s.scanning);
  const selectedProviderFilter = useAppStore((s) => s.selectedProviderFilter);
  const setSelectedProviderFilter = useAppStore(
    (s) => s.setSelectedProviderFilter,
  );
  const refreshEnvironment = useAppStore((s) => s.refreshEnvironment);
  const openPackagesForVersion = useAppStore((s) => s.openPackagesForVersion);
  const openMigrateForVersion = useAppStore((s) => s.openMigrateForVersion);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const diskSizes = useAppStore((s) => s.diskSizes);
  const loadDiskSize = useAppStore((s) => s.loadDiskSize);
  const updatesByVersion = useAppStore((s) => s.updatesByVersion);
  const checkingUpdatesFor = useAppStore((s) => s.checkingUpdatesFor);
  const checkAllUpdates = useAppStore((s) => s.checkAllUpdates);
  const tasks = useAppStore((s) => s.tasks);
  const setInstallManagerModalOpen = useAppStore(
    (s) => s.setInstallManagerModalOpen,
  );
  const pushToast = useAppStore((s) => s.pushToast);

  const hasNoManager =
    overview !== null &&
    overview.providers.length === 0 &&
    overview.versions.length === 0;
  const installingManager = tasks.some(
    (t) => t.kind === "installManager" && t.status === "running",
  );

  const [deletingVersion, setDeletingVersion] = useState<NodeVersion | null>(
    null,
  );
  const [settingDefaultId, setSettingDefaultId] = useState<string | null>(null);
  const [upgradeAllOpen, setUpgradeAllOpen] = useState(false);

  const allOutdatedGroups = useMemo<UpgradeGroupDisplay[]>(() => {
    if (!overview) return [];
    const groups: UpgradeGroupDisplay[] = [];
    for (const ver of overview.versions) {
      const map = updatesByVersion[ver.id];
      if (!map) continue;
      const outdated = Object.values(map).filter((u) => u.hasUpdate);
      if (outdated.length > 0) {
        groups.push({
          versionId: ver.id,
          versionLabel: ver.version,
          providerId: ver.providerId,
          packages: outdated,
        });
      }
    }
    return groups;
  }, [overview, updatesByVersion]);

  const totalOutdatedAll = useMemo(
    () => allOutdatedGroups.reduce((sum, g) => sum + g.packages.length, 0),
    [allOutdatedGroups],
  );

  const filteredVersions = useMemo(() => {
    if (!overview) return [];
    if (selectedProviderFilter === "all") return overview.versions;
    return overview.versions.filter(
      (v) => v.providerId === selectedProviderFilter,
    );
  }, [overview, selectedProviderFilter]);

  // Lazily compute disk size for visible versions without blocking initial load
  useEffect(() => {
    for (const v of filteredVersions.slice(0, 12)) {
      if (diskSizes[v.id] === undefined) {
        void loadDiskSize(v.id);
      }
    }
  }, [filteredVersions, diskSizes, loadDiskSize]);

  const totalUserPackages = useMemo(
    () =>
      overview?.versions.reduce((sum, v) => sum + v.packageCount, 0) ?? 0,
    [overview],
  );

  const handleSetDefault = async (version: NodeVersion) => {
    setSettingDefaultId(version.id);
    try {
      await api.setDefaultNodeVersion(version.id);
      pushToast({
        kind: "success",
        title: `已将 ${version.version} 设为默认版本`,
        detail: "新开终端会话将自动使用该默认版本",
      });
      await refreshEnvironment(true);
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: parsed.message,
        detail: parsed.hint,
      });
    } finally {
      setSettingDefaultId(null);
    }
  };

  return (
    <div className="h-full overflow-y-auto p-6 space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h2 className="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
            Node 版本管理
          </h2>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
            自动探索本地 nvm、fnm、Homebrew 与系统 Node 环境，统一管理版本与全局包
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => void refreshEnvironment(true)}
            disabled={scanning}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors disabled:opacity-50"
          >
            <RefreshCw className={clsx("w-3.5 h-3.5", scanning && "animate-spin")} />
            重新扫描
          </button>
          <button
            type="button"
            onClick={() => void checkAllUpdates()}
            disabled={
              checkingUpdatesFor !== null ||
              (overview?.versions.length ?? 0) === 0
            }
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:border-emerald-500/50 hover:text-emerald-700 dark:hover:text-emerald-300 transition-colors disabled:opacity-50"
          >
            {checkingUpdatesFor === "all" ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-500" />
            ) : (
              <Sparkles className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
            )}
            {checkingUpdatesFor === "all" ? "检查更新中..." : "一键检查全部更新"}
          </button>
          {totalOutdatedAll > 0 && (
            <button
              type="button"
              onClick={() => setUpgradeAllOpen(true)}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-semibold bg-amber-500 hover:bg-amber-600 text-white shadow-xs transition-colors"
            >
              <ArrowUpCircle className="w-3.5 h-3.5" />
              一键全部升级 ({totalOutdatedAll})
            </button>
          )}
          <button
            type="button"
            onClick={() => setActivePage("migrate")}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors"
          >
            <ArrowLeftRight className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
            一键迁移包
          </button>
          {hasNoManager ? (
            <button
              type="button"
              disabled={installingManager}
              onClick={() => setInstallManagerModalOpen(true)}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-60"
            >
              {installingManager ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Wrench className="w-3.5 h-3.5" />
              )}
              {installingManager ? "正在安装管理器..." : "一键安装管理器"}
            </button>
          ) : (
            <button
              type="button"
              onClick={() => setActivePage("install")}
              className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-medium bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors"
            >
              <Download className="w-3.5 h-3.5" />
              安装新版本
            </button>
          )}
        </div>
      </div>

      {/* Warnings */}
      {overview && overview.warnings.length > 0 && (
        <div className="space-y-2">
          {overview.warnings.map((w, idx) => (
            <div
              key={idx}
              className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-4 py-3 flex items-start gap-2.5 text-xs text-amber-800 dark:text-amber-300"
            >
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400" />
              <span>{w}</span>
            </div>
          ))}
        </div>
      )}

      {/* Summary KPI cards */}
      <div className="grid grid-cols-2 lg:grid-cols-4 gap-3.5">
        <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
          <p className="text-[11px] font-medium text-slate-500 dark:text-slate-400">
            已识别来源
          </p>
          <p className="text-2xl font-bold text-slate-900 dark:text-slate-100 mt-1">
            {overview?.providers.length ?? 0}
          </p>
          <p className="text-[11px] text-slate-500 dark:text-slate-400 mt-1 truncate">
            主管理器：
            {overview?.providers.find((p) => p.isPrimary)?.displayName ?? "无"}
          </p>
        </div>

        <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
          <p className="text-[11px] font-medium text-slate-500 dark:text-slate-400">
            已安装 Node 版本
          </p>
          <p className="text-2xl font-bold text-slate-900 dark:text-slate-100 mt-1">
            {overview?.versions.length ?? 0}
          </p>
          <p className="text-[11px] text-slate-500 dark:text-slate-400 mt-1">
            跨来源自动去重统计
          </p>
        </div>

        <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
          <p className="text-[11px] font-medium text-slate-500 dark:text-slate-400">
            全局 npm 用户包
          </p>
          <p className="text-2xl font-bold text-slate-900 dark:text-slate-100 mt-1">
            {totalUserPackages}
          </p>
          <p className="text-[11px] text-slate-500 dark:text-slate-400 mt-1">
            不含内置受保护的 npm
          </p>
        </div>

        <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
          <p className="text-[11px] font-medium text-slate-500 dark:text-slate-400">
            当前活跃版本
          </p>
          <p className="text-2xl font-bold font-mono text-emerald-600 dark:text-emerald-400 mt-1 truncate">
            {overview?.activeNodeVersion ?? "—"}
          </p>
          <p
            className="text-[11px] font-mono text-slate-500 dark:text-slate-400 mt-1 truncate"
            title={overview?.activeNodePath ?? undefined}
          >
            {overview?.activeNodePath ?? "未检测到 PATH 中的 node"}
          </p>
        </div>
      </div>

      {/* Provider filter tabs */}
      {overview && overview.providers.length > 0 && (
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => setSelectedProviderFilter("all")}
            className={clsx(
              "px-3 py-1.5 rounded-lg text-xs font-medium transition-colors border",
              selectedProviderFilter === "all"
                ? "bg-slate-900 text-white border-slate-900 dark:bg-slate-100 dark:text-slate-900 dark:border-slate-100"
                : "bg-white dark:bg-slate-900 text-slate-600 dark:text-slate-300 border-slate-200 dark:border-slate-800 hover:bg-slate-50 dark:hover:bg-slate-800",
            )}
          >
            全部 ({overview.versions.length})
          </button>
          {overview.providers.map((p) => (
            <button
              key={p.id}
              type="button"
              onClick={() => setSelectedProviderFilter(p.id)}
              className={clsx(
                "px-3 py-1.5 rounded-lg text-xs font-medium transition-colors border flex items-center gap-1.5",
                selectedProviderFilter === p.id
                  ? "bg-emerald-600 text-white border-emerald-600"
                  : "bg-white dark:bg-slate-900 text-slate-600 dark:text-slate-300 border-slate-200 dark:border-slate-800 hover:bg-slate-50 dark:hover:bg-slate-800",
              )}
            >
              <span>{p.displayName}</span>
              <span className="opacity-75">({p.versionCount})</span>
              {p.isPrimary && (
                <span className="text-[10px] px-1.5 py-0.2 rounded bg-white/20">
                  主
                </span>
              )}
            </button>
          ))}
        </div>
      )}

      {/* Version cards */}
      {filteredVersions.length === 0 ? (
        !scanning && hasNoManager ? (
          <div className="rounded-2xl border border-dashed border-emerald-500/40 bg-emerald-500/5 dark:bg-emerald-950/20 p-10 text-center space-y-3.5">
            <div className="w-12 h-12 rounded-2xl bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 flex items-center justify-center mx-auto">
              <Wrench className="w-6 h-6" />
            </div>
            <div className="space-y-1">
              <p className="text-base font-semibold text-slate-900 dark:text-slate-100">
                本机未检测到任何 Node 环境或版本管理器
              </p>
              <p className="text-xs text-slate-600 dark:text-slate-400 max-w-lg mx-auto leading-relaxed">
                系统默认 Node、nvm、fnm 与 Homebrew 均未检测到。你可以直接一键安装其中一个版本管理器（
                <b>仅允许安装 1 个</b>，避免多管理器 PATH 冲突），安装完成后即可管理任意 Node 版本。
              </p>
            </div>
            <div className="flex flex-wrap items-center justify-center gap-2.5 pt-1">
              <button
                type="button"
                disabled={installingManager}
                onClick={() => setInstallManagerModalOpen(true)}
                className="inline-flex items-center gap-1.5 px-4 py-2.5 rounded-xl text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-60"
              >
                {installingManager ? (
                  <Loader2 className="w-4 h-4 animate-spin" />
                ) : (
                  <Download className="w-4 h-4" />
                )}
                {installingManager
                  ? "正在安装管理器，请查看底部任务日志..."
                  : "一键选择并安装 Node 管理器"}
              </button>
              <button
                type="button"
                onClick={() => setActivePage("settings")}
                className="inline-flex items-center gap-1.5 px-3.5 py-2.5 rounded-xl text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors"
              >
                手动指定已有路径
              </button>
            </div>
          </div>
        ) : (
          <div className="rounded-2xl border border-dashed border-slate-300 dark:border-slate-700 bg-white/60 dark:bg-slate-900/40 p-12 text-center space-y-3">
            <HardDrive className="w-10 h-10 text-slate-300 dark:text-slate-600 mx-auto" />
            <p className="text-sm font-medium text-slate-700 dark:text-slate-300">
              {scanning ? "正在扫描本地 Node 版本..." : "当前来源下暂无已安装的 Node 版本"}
            </p>
            <p className="text-xs text-slate-500 dark:text-slate-400">
              你可以前往“获取与安装”一键下载最新 LTS 版本，或在“环境与设置”中检查路径配置。
            </p>
            {!scanning && (
              <button
                type="button"
                onClick={() => setActivePage("install")}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-medium bg-emerald-600 hover:bg-emerald-700 text-white transition-colors"
              >
                <Download className="w-3.5 h-3.5" />
                浏览可安装的 Node 版本
              </button>
            )}
          </div>
        )
      ) : (
        <div className="space-y-3">
          {filteredVersions.map((ver) => {
            const provider = overview?.providers.find(
              (p) => p.id === ver.providerId,
            );
            const canDelete = provider?.capabilities.canUninstallNode ?? false;
            const canSetDefault = provider?.capabilities.canSetDefault ?? false;

            return (
              <div
                key={ver.id}
                className={clsx(
                  "rounded-2xl border bg-white dark:bg-slate-900 p-4 transition-all hover:shadow-sm flex flex-col md:flex-row md:items-center justify-between gap-4",
                  ver.isActive
                    ? "border-emerald-500/50 ring-1 ring-emerald-500/20"
                    : "border-slate-200/85 dark:border-slate-800",
                )}
              >
                <div className="min-w-0 space-y-1.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-base font-bold font-mono text-slate-900 dark:text-slate-100">
                      {ver.version}
                    </span>

                    <span
                      className={clsx(
                        "text-[11px] px-2 py-0.5 rounded-md border font-medium",
                        providerBadgeStyle(ver.providerKind),
                      )}
                    >
                      {provider?.displayName ?? ver.providerId}
                      {ver.formulaName ? ` · ${ver.formulaName}` : ""}
                    </span>

                    {ver.ltsName && (
                      <span className="text-[11px] px-2 py-0.5 rounded-md bg-teal-500/12 text-teal-700 dark:text-teal-300 border border-teal-500/25 font-medium">
                        LTS · {ver.ltsName}
                      </span>
                    )}

                    {ver.isActive && (
                      <span className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-md bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 font-medium">
                        <CheckCircle2 className="w-3 h-3" />
                        当前生效
                      </span>
                    )}

                    {ver.isDefault && (
                      <span className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-md bg-indigo-500/12 text-indigo-700 dark:text-indigo-300 font-medium">
                        <Star className="w-3 h-3 fill-current" />
                        默认
                      </span>
                    )}

                    {ver.isSharedGlobalPrefix && (
                      <span
                        title="此版本使用共享全局目录，安装/卸载包会影响共享该前缀的其他版本"
                        className="text-[11px] px-2 py-0.5 rounded-md bg-amber-500/12 text-amber-700 dark:text-amber-300 border border-amber-500/25"
                      >
                        共享全局目录
                      </span>
                    )}

                    {(() => {
                      const verUpdates = Object.values(
                        updatesByVersion[ver.id] ?? {},
                      );
                      const verOutdated = verUpdates.filter(
                        (u) => u.hasUpdate,
                      ).length;
                      const verOtherTagUpdates = verUpdates.filter(
                        (u) =>
                          !u.hasUpdate &&
                          u.distTags.some((t) => t.hasUpdate),
                      ).length;
                      if (verOutdated > 0) {
                        return (
                          <button
                            type="button"
                            onClick={() => openPackagesForVersion(ver.id)}
                            className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-md bg-amber-500/15 text-amber-700 dark:text-amber-300 border border-amber-500/30 font-semibold hover:bg-amber-500/25 transition-colors"
                          >
                            <ArrowUpCircle className="w-3 h-3" />
                            {verOutdated} 个包可升级
                          </button>
                        );
                      }
                      if (verOtherTagUpdates > 0) {
                        return (
                          <button
                            type="button"
                            onClick={() => openPackagesForVersion(ver.id)}
                            className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-md bg-indigo-500/12 text-indigo-700 dark:text-indigo-300 border border-indigo-500/25 font-medium hover:bg-indigo-500/20 transition-colors"
                          >
                            <Sparkles className="w-3 h-3" />
                            {verOtherTagUpdates} 个包有其他 tag 新版
                          </button>
                        );
                      }
                      return null;
                    })()}
                  </div>

                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-500 dark:text-slate-400">
                    <span className="inline-flex items-center gap-1">
                      <Package className="w-3.5 h-3.5 text-slate-400" />
                      <b className="text-slate-700 dark:text-slate-200">
                        {ver.packageCount}
                      </b>{" "}
                      个用户全局包
                    </span>
                    <span className="inline-flex items-center gap-1 font-mono text-[11px]">
                      <HardDrive className="w-3.5 h-3.5 text-slate-400" />
                      {formatBytes(diskSizes[ver.id])}
                    </span>
                    <span
                      className="font-mono text-[11px] truncate max-w-md"
                      title={ver.installDir}
                    >
                      {ver.installDir}
                    </span>
                  </div>
                </div>

                {/* Actions */}
                <div className="flex flex-wrap items-center gap-2 shrink-0">
                  <button
                    type="button"
                    onClick={() => openPackagesForVersion(ver.id)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-200 hover:bg-emerald-500/15 hover:text-emerald-700 dark:hover:text-emerald-300 transition-colors"
                  >
                    <Package className="w-3.5 h-3.5" />
                    管理包
                  </button>

                  <button
                    type="button"
                    onClick={() => openMigrateForVersion(ver.id)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-200 hover:bg-sky-500/15 hover:text-sky-700 dark:hover:text-sky-300 transition-colors"
                  >
                    <ArrowLeftRight className="w-3.5 h-3.5" />
                    迁移包
                  </button>

                  {canSetDefault && !ver.isDefault && (
                    <button
                      type="button"
                      disabled={settingDefaultId === ver.id}
                      onClick={() => void handleSetDefault(ver)}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors disabled:opacity-50"
                    >
                      <Star className="w-3.5 h-3.5" />
                      设为默认
                    </button>
                  )}

                  {canDelete && (
                    <button
                      type="button"
                      onClick={() => setDeletingVersion(ver)}
                      title={`卸载 Node ${ver.version}`}
                      className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-medium text-rose-600 dark:text-rose-400 hover:bg-rose-500/12 transition-colors"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                      删除
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}

      <DeleteNodeModal
        version={deletingVersion}
        onClose={() => setDeletingVersion(null)}
      />

      <UpgradeAllModal
        open={upgradeAllOpen}
        title="跨版本一键升级全部过期包"
        groups={allOutdatedGroups}
        onClose={() => setUpgradeAllOpen(false)}
      />
    </div>
  );
}
