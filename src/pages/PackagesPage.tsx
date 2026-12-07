import { useEffect, useMemo, useState } from "react";
import {
  ArrowLeftRight,
  ArrowUpCircle,
  CheckCircle2,
  Link2,
  Loader2,
  Package,
  PackagePlus,
  RefreshCw,
  Search,
  Shield,
  Sparkles,
  Terminal,
  Trash2,
} from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { InstallPackageModal } from "../components/InstallPackageModal";
import {
  UpgradeAllModal,
  type UpgradeGroupDisplay,
} from "../components/UpgradeAllModal";
import { useAppStore } from "../store/useAppStore";
import type { UpdateKind } from "../types";
import { providerBadgeStyle } from "../utils/format";

type PackageFilter = "all" | "outdated" | "user" | "symlink" | "builtin";

function updateBadgeClass(kind: UpdateKind): string {
  switch (kind) {
    case "major":
      return "bg-amber-500/15 text-amber-700 dark:text-amber-300 border-amber-500/30";
    case "minor":
      return "bg-sky-500/15 text-sky-700 dark:text-sky-300 border-sky-500/30";
    case "patch":
    case "prerelease":
      return "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 border-emerald-500/30";
    default:
      return "bg-slate-200/70 dark:bg-slate-800 text-slate-600 dark:text-slate-300 border-slate-300/60 dark:border-slate-700";
  }
}

export function PackagesPage() {
  const overview = useAppStore((s) => s.overview);
  const config = useAppStore((s) => s.config);
  const selectedVersionId = useAppStore((s) => s.selectedVersionId);
  const setSelectedVersionId = useAppStore((s) => s.setSelectedVersionId);
  const packagesByVersion = useAppStore((s) => s.packagesByVersion);
  const loadingPackagesFor = useAppStore((s) => s.loadingPackagesFor);
  const updatesByVersion = useAppStore((s) => s.updatesByVersion);
  const checkingUpdatesFor = useAppStore((s) => s.checkingUpdatesFor);
  const upgradingKeys = useAppStore((s) => s.upgradingKeys);
  const loadPackages = useAppStore((s) => s.loadPackages);
  const checkVersionUpdates = useAppStore((s) => s.checkVersionUpdates);
  const checkAllUpdates = useAppStore((s) => s.checkAllUpdates);
  const openMigrateForVersion = useAppStore((s) => s.openMigrateForVersion);
  const pushToast = useAppStore((s) => s.pushToast);

  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<PackageFilter>("all");
  const [selectedNames, setSelectedNames] = useState<string[]>([]);
  const [installModalOpen, setInstallModalOpen] = useState(false);
  const [confirmDeleteNames, setConfirmDeleteNames] = useState<string[] | null>(
    null,
  );
  const [uninstalling, setUninstalling] = useState(false);
  const [upgradeModal, setUpgradeModal] = useState<{
    title: string;
    groups: UpgradeGroupDisplay[];
  } | null>(null);
  const [startingSingleKey, setStartingSingleKey] = useState<string | null>(
    null,
  );

  const versions = overview?.versions ?? [];
  const activeVersion =
    versions.find((v) => v.id === selectedVersionId) ?? versions[0] ?? null;

  useEffect(() => {
    if (activeVersion) {
      setSelectedNames([]);
      void loadPackages(activeVersion.id);
    }
  }, [activeVersion?.id, loadPackages]);

  const packages = activeVersion
    ? packagesByVersion[activeVersion.id] ?? []
    : [];
  const currentUpdateMap = activeVersion
    ? updatesByVersion[activeVersion.id] ?? {}
    : {};

  const currentOutdatedPackages = useMemo(
    () => Object.values(currentUpdateMap).filter((u) => u.hasUpdate),
    [currentUpdateMap],
  );

  const allOutdatedGroups = useMemo<UpgradeGroupDisplay[]>(() => {
    const groups: UpgradeGroupDisplay[] = [];
    for (const ver of versions) {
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
  }, [versions, updatesByVersion]);

  const totalOutdatedAll = useMemo(
    () => allOutdatedGroups.reduce((sum, g) => sum + g.packages.length, 0),
    [allOutdatedGroups],
  );

  const filteredPackages = useMemo(() => {
    const q = search.trim().toLowerCase();
    return packages.filter((pkg) => {
      const upd = currentUpdateMap[pkg.name];
      if (filter === "outdated" && !upd?.hasUpdate) return false;
      if (filter === "user" && pkg.isBuiltin) return false;
      if (filter === "symlink" && !pkg.isSymlink) return false;
      if (filter === "builtin" && !pkg.isBuiltin) return false;
      if (!q) return true;
      return (
        pkg.name.toLowerCase().includes(q) ||
        (pkg.description?.toLowerCase().includes(q) ?? false) ||
        pkg.bins.some((b) => b.toLowerCase().includes(q))
      );
    });
  }, [packages, currentUpdateMap, search, filter]);

  const selectableFiltered = filteredPackages.filter((p) => !p.isBuiltin);
  const allSelectableChecked =
    selectableFiltered.length > 0 &&
    selectableFiltered.every((p) => selectedNames.includes(p.name));

  const toggleName = (name: string) => {
    setSelectedNames((prev) =>
      prev.includes(name) ? prev.filter((n) => n !== name) : [...prev, name],
    );
  };

  const toggleSelectAll = () => {
    if (allSelectableChecked) {
      setSelectedNames([]);
    } else {
      setSelectedNames(selectableFiltered.map((p) => p.name));
    }
  };

  const handleUpgradeSingle = async (versionId: string, pkgName: string) => {
    const key = `${versionId}:${pkgName}`;
    setStartingSingleKey(key);
    try {
      await api.upgradePackages(
        [{ versionId, packages: [pkgName] }],
        config.npmRegistry,
      );
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: parsed.message,
        detail: parsed.hint,
      });
    } finally {
      setStartingSingleKey(null);
    }
  };

  const handleConfirmUninstall = async () => {
    if (!activeVersion || !confirmDeleteNames || confirmDeleteNames.length === 0)
      return;
    setUninstalling(true);
    try {
      await api.uninstallGlobalPackages(activeVersion.id, confirmDeleteNames);
      setSelectedNames((prev) =>
        prev.filter((n) => !confirmDeleteNames.includes(n)),
      );
      setConfirmDeleteNames(null);
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: parsed.message,
        detail: parsed.hint,
      });
    } finally {
      setUninstalling(false);
    }
  };

  const isCheckingAll = checkingUpdatesFor === "all";
  const isCheckingCurrent =
    activeVersion != null && checkingUpdatesFor === activeVersion.id;

  return (
    <div className="h-full flex overflow-hidden">
      {/* Left Node Version Selector */}
      <div className="w-64 shrink-0 border-r border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/40 flex flex-col">
        <div className="px-3.5 py-3 border-b border-slate-200/70 dark:border-slate-800/80 space-y-2">
          <div className="flex items-center justify-between">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-slate-500 dark:text-slate-400">
              Node 版本 ({versions.length})
            </h3>
          </div>

          <button
            type="button"
            disabled={checkingUpdatesFor !== null || versions.length === 0}
            onClick={() => void checkAllUpdates()}
            className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-200 hover:border-emerald-500/50 hover:text-emerald-700 dark:hover:text-emerald-300 transition-colors disabled:opacity-50"
          >
            {isCheckingAll ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-500" />
            ) : (
              <Sparkles className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
            )}
            {isCheckingAll ? "正在全部检查..." : "一键全部检查更新"}
          </button>

          {totalOutdatedAll > 0 && (
            <button
              type="button"
              onClick={() =>
                setUpgradeModal({
                  title: "跨版本一键升级全部过期包",
                  groups: allOutdatedGroups,
                })
              }
              className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-2xs transition-colors"
            >
              <ArrowUpCircle className="w-3.5 h-3.5" />
              全部版本一键升级 ({totalOutdatedAll})
            </button>
          )}
        </div>

        <div className="flex-1 overflow-y-auto p-2 space-y-1">
          {versions.length === 0 ? (
            <p className="text-xs text-slate-400 text-center py-8">
              暂无已安装 Node 版本
            </p>
          ) : (
            versions.map((ver) => {
              const selected = activeVersion?.id === ver.id;
              const verOutdated = Object.values(
                updatesByVersion[ver.id] ?? {},
              ).filter((u) => u.hasUpdate).length;

              return (
                <button
                  key={ver.id}
                  type="button"
                  onClick={() => setSelectedVersionId(ver.id)}
                  className={clsx(
                    "w-full text-left px-3 py-2.5 rounded-xl transition-all border",
                    selected
                      ? "bg-white dark:bg-slate-900 border-emerald-500/40 shadow-xs"
                      : "border-transparent hover:bg-slate-200/50 dark:hover:bg-slate-800/40",
                  )}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-mono text-sm font-semibold text-slate-900 dark:text-slate-100">
                      {ver.version}
                    </span>
                    <span className="text-[11px] font-medium px-1.5 py-0.5 rounded bg-slate-200/70 dark:bg-slate-800 text-slate-600 dark:text-slate-300">
                      {ver.packageCount} 包
                    </span>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 mt-1">
                    <span
                      className={clsx(
                        "text-[10px] px-1.5 py-0.2 rounded border",
                        providerBadgeStyle(ver.providerKind),
                      )}
                    >
                      {ver.providerId}
                    </span>
                    {ver.isActive && (
                      <span className="text-[10px] text-emerald-600 dark:text-emerald-400 font-medium">
                        活跃
                      </span>
                    )}
                    {ver.isDefault && (
                      <span className="text-[10px] text-indigo-600 dark:text-indigo-400 font-medium">
                        默认
                      </span>
                    )}
                    {verOutdated > 0 && (
                      <span className="ml-auto text-[10px] font-semibold px-1.5 py-0.2 rounded-full bg-amber-500/18 text-amber-700 dark:text-amber-300">
                        {verOutdated} 可升级
                      </span>
                    )}
                  </div>
                </button>
              );
            })
          )}
        </div>
      </div>

      {/* Right Global Packages Panel */}
      <div className="flex-1 flex flex-col min-w-0 overflow-hidden">
        {!activeVersion ? (
          <div className="flex-1 flex items-center justify-center text-sm text-slate-400">
            请先安装或选择一个 Node 版本
          </div>
        ) : (
          <>
            {/* Top header */}
            <div className="px-6 py-4 border-b border-slate-200/80 dark:border-slate-800 bg-white/80 dark:bg-slate-900/80 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-lg font-bold text-slate-900 dark:text-slate-100 font-mono">
                      Node {activeVersion.version}
                    </h2>
                    <span className="text-xs text-slate-500 dark:text-slate-400">
                      全局 npm 包 ({packages.filter((p) => !p.isBuiltin).length}{" "}
                      个用户包 / 共 {packages.length} 个)
                    </span>
                    {activeVersion.isSharedGlobalPrefix && (
                      <span className="text-[11px] px-2 py-0.5 rounded bg-amber-500/12 text-amber-700 dark:text-amber-300 border border-amber-500/25">
                        共享全局目录
                      </span>
                    )}
                  </div>
                  <p
                    className="text-[11px] font-mono text-slate-400 truncate mt-0.5"
                    title={activeVersion.globalNodeModules}
                  >
                    {activeVersion.globalNodeModules}
                  </p>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    disabled={checkingUpdatesFor !== null}
                    onClick={() => void checkVersionUpdates(activeVersion.id)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:border-emerald-500/50 hover:text-emerald-700 dark:hover:text-emerald-300 transition-colors disabled:opacity-50"
                  >
                    {isCheckingCurrent ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-500" />
                    ) : (
                      <RefreshCw className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
                    )}
                    {isCheckingCurrent ? "检查中..." : "检查更新"}
                  </button>

                  {currentOutdatedPackages.length > 0 && (
                    <button
                      type="button"
                      onClick={() =>
                        setUpgradeModal({
                          title: `一键升级 Node ${activeVersion.version} 全部过期包`,
                          groups: [
                            {
                              versionId: activeVersion.id,
                              versionLabel: activeVersion.version,
                              providerId: activeVersion.providerId,
                              packages: currentOutdatedPackages,
                            },
                          ],
                        })
                      }
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-amber-500 hover:bg-amber-600 text-white shadow-xs transition-colors"
                    >
                      <ArrowUpCircle className="w-3.5 h-3.5" />
                      一键升级全部 ({currentOutdatedPackages.length})
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={() => openMigrateForVersion(activeVersion.id)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors"
                  >
                    <ArrowLeftRight className="w-3.5 h-3.5 text-sky-600 dark:text-sky-400" />
                    迁移包
                  </button>

                  <button
                    type="button"
                    onClick={() => setInstallModalOpen(true)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors"
                  >
                    <PackagePlus className="w-3.5 h-3.5" />
                    安装全局包
                  </button>
                </div>
              </div>

              {/* Search + Filter + Batch Actions */}
              <div className="flex flex-wrap items-center justify-between gap-2.5">
                <div className="flex flex-wrap items-center gap-2 flex-1 min-w-60">
                  <div className="relative flex-1 max-w-sm">
                    <Search className="w-3.5 h-3.5 text-slate-400 absolute left-3 top-1/2 -translate-y-1/2" />
                    <input
                      type="text"
                      value={search}
                      onChange={(e) => setSearch(e.target.value)}
                      placeholder="搜索包名、描述或 CLI 命令..."
                      className="w-full pl-8 pr-3 py-1.5 rounded-lg text-xs bg-slate-100/80 dark:bg-slate-950 border border-slate-200 dark:border-slate-800 text-slate-900 dark:text-slate-100 focus:outline-none focus:ring-2 focus:ring-emerald-500/35"
                    />
                  </div>
                  <div className="flex items-center rounded-lg border border-slate-200 dark:border-slate-800 p-0.5 bg-slate-100/70 dark:bg-slate-950">
                    {(
                      [
                        ["all", "全部"],
                        [
                          "outdated",
                          currentOutdatedPackages.length > 0
                            ? `可更新 (${currentOutdatedPackages.length})`
                            : "可更新",
                        ],
                        ["user", "用户包"],
                        ["symlink", "符号链接"],
                        ["builtin", "内置"],
                      ] as const
                    ).map(([id, label]) => (
                      <button
                        key={id}
                        type="button"
                        onClick={() => setFilter(id)}
                        className={clsx(
                          "px-2.5 py-1 rounded-md text-[11px] font-medium transition-colors",
                          filter === id
                            ? "bg-white dark:bg-slate-800 text-slate-900 dark:text-slate-100 shadow-2xs"
                            : "text-slate-500 hover:text-slate-800 dark:hover:text-slate-200",
                        )}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                </div>

                {selectedNames.length > 0 && (
                  <button
                    type="button"
                    onClick={() => setConfirmDeleteNames([...selectedNames])}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-rose-600 hover:bg-rose-700 text-white transition-colors"
                  >
                    <Trash2 className="w-3.5 h-3.5" />
                    卸载已选 ({selectedNames.length})
                  </button>
                )}
              </div>
            </div>

            {/* Package table */}
            <div className="flex-1 overflow-y-auto p-6">
              {loadingPackagesFor === activeVersion.id &&
              packages.length === 0 ? (
                <div className="py-16 flex flex-col items-center justify-center gap-2 text-slate-400">
                  <Loader2 className="w-6 h-6 animate-spin text-emerald-500" />
                  <span className="text-xs">正在扫描全局包...</span>
                </div>
              ) : filteredPackages.length === 0 ? (
                <div className="py-16 text-center space-y-2">
                  <Package className="w-9 h-9 text-slate-300 dark:text-slate-700 mx-auto" />
                  <p className="text-sm text-slate-500 dark:text-slate-400">
                    {filter === "outdated"
                      ? "暂无可更新的包（可点击右上角“检查更新”进行探测）"
                      : search
                        ? "没有匹配的全局 npm 包"
                        : "该 Node 版本下暂无全局 npm 包"}
                  </p>
                </div>
              ) : (
                <div className="rounded-xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 overflow-hidden">
                  <table className="w-full text-left border-collapse">
                    <thead>
                      <tr className="border-b border-slate-200/80 dark:border-slate-800 bg-slate-50/80 dark:bg-slate-950/60 text-[11px] font-semibold text-slate-500 dark:text-slate-400">
                        <th className="py-2.5 pl-4 pr-2 w-10">
                          <input
                            type="checkbox"
                            checked={allSelectableChecked}
                            disabled={selectableFiltered.length === 0}
                            onChange={toggleSelectAll}
                            className="rounded border-slate-300 text-emerald-600 focus:ring-emerald-500"
                          />
                        </th>
                        <th className="py-2.5 px-3">包名与说明</th>
                        <th className="py-2.5 px-3 w-48">当前版本 / 最新版本</th>
                        <th className="py-2.5 px-3 w-44">暴露命令 (bin)</th>
                        <th className="py-2.5 pl-3 pr-4 w-32 text-right">操作</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-slate-200/60 dark:divide-slate-800/70 text-xs">
                      {filteredPackages.map((pkg) => {
                        const checked = selectedNames.includes(pkg.name);
                        const upd = currentUpdateMap[pkg.name];
                        const pkgKey = `${activeVersion.id}:${pkg.name}`;
                        const isUpgrading =
                          Boolean(upgradingKeys[pkgKey]) ||
                          startingSingleKey === pkgKey;

                        return (
                          <tr
                            key={pkg.name}
                            className="hover:bg-slate-50/80 dark:hover:bg-slate-800/35 transition-colors"
                          >
                            <td className="py-3 pl-4 pr-2 align-top">
                              <input
                                type="checkbox"
                                checked={checked}
                                disabled={pkg.isBuiltin}
                                onChange={() => toggleName(pkg.name)}
                                className="mt-0.5 rounded border-slate-300 text-emerald-600 focus:ring-emerald-500 disabled:opacity-30"
                              />
                            </td>
                            <td className="py-3 px-3 align-top">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span className="font-mono font-semibold text-slate-900 dark:text-slate-100">
                                  {pkg.name}
                                </span>
                                {pkg.isBuiltin && (
                                  <span className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.5 rounded bg-slate-200/80 dark:bg-slate-800 text-slate-600 dark:text-slate-400">
                                    <Shield className="w-2.5 h-2.5" />
                                    内置保护
                                  </span>
                                )}
                                {pkg.isSymlink && (
                                  <span className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.5 rounded bg-purple-500/12 text-purple-700 dark:text-purple-300">
                                    <Link2 className="w-2.5 h-2.5" />
                                    Linked
                                  </span>
                                )}
                              </div>
                              {pkg.description && (
                                <p className="text-[11px] text-slate-500 dark:text-slate-400 mt-1 line-clamp-2">
                                  {pkg.description}
                                </p>
                              )}
                              {pkg.symlinkTarget && (
                                <p className="text-[10px] font-mono text-purple-600 dark:text-purple-400 mt-1 break-all">
                                  → {pkg.symlinkTarget}
                                </p>
                              )}
                            </td>
                            <td className="py-3 px-3 align-top">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <span className="font-mono text-[11px] px-2 py-0.5 rounded bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300">
                                  v{pkg.version}
                                </span>
                                {!upd &&
                                  !pkg.isBuiltin &&
                                  !pkg.isSymlink &&
                                  (isCheckingCurrent || isCheckingAll) && (
                                    <span className="inline-flex items-center gap-1 text-[10px] text-slate-400">
                                      <Loader2 className="w-3 h-3 animate-spin" />
                                      检查中
                                    </span>
                                  )}
                                {upd?.hasUpdate && upd.latestVersion && (
                                  <span
                                    title={`可更新类型: ${upd.updateKind}`}
                                    className={clsx(
                                      "font-mono text-[11px] px-2 py-0.5 rounded border font-semibold",
                                      updateBadgeClass(upd.updateKind),
                                    )}
                                  >
                                    → v{upd.latestVersion}
                                  </span>
                                )}
                                {upd && !upd.hasUpdate && !upd.error && (
                                  <span className="inline-flex items-center gap-0.5 text-[10px] text-emerald-600 dark:text-emerald-400">
                                    <CheckCircle2 className="w-3 h-3" />
                                    最新
                                  </span>
                                )}
                                {upd?.error && (
                                  <button
                                    type="button"
                                    disabled={checkingUpdatesFor !== null}
                                    onClick={() =>
                                      void checkVersionUpdates(activeVersion.id)
                                    }
                                    title={`${upd.error}\n点击重新检查更新`}
                                    className="inline-flex items-center gap-1 text-[10px] text-rose-500 hover:text-rose-600 hover:underline disabled:opacity-50"
                                  >
                                    检查失败
                                    <RefreshCw className="w-2.5 h-2.5" />
                                  </button>
                                )}
                              </div>
                            </td>
                            <td className="py-3 px-3 align-top">
                              <div className="flex flex-wrap gap-1">
                                {pkg.bins.length > 0 ? (
                                  pkg.bins.slice(0, 3).map((b) => (
                                    <span
                                      key={b}
                                      className="inline-flex items-center gap-0.5 font-mono text-[10px] px-1.5 py-0.5 rounded bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                                    >
                                      <Terminal className="w-2.5 h-2.5" />
                                      {b}
                                    </span>
                                  ))
                                ) : (
                                  <span className="text-slate-400">—</span>
                                )}
                                {pkg.bins.length > 3 && (
                                  <span className="text-[10px] text-slate-400">
                                    +{pkg.bins.length - 3}
                                  </span>
                                )}
                              </div>
                            </td>
                            <td className="py-3 pl-3 pr-4 align-top text-right">
                              {pkg.isBuiltin ? (
                                <span
                                  title="内置 npm 受保护，不可直接删除"
                                  className="text-[11px] text-slate-400"
                                >
                                  受保护
                                </span>
                              ) : (
                                <div className="inline-flex items-center justify-end gap-1.5">
                                  {upd?.hasUpdate && (
                                    <button
                                      type="button"
                                      disabled={isUpgrading}
                                      onClick={() =>
                                        void handleUpgradeSingle(
                                          activeVersion.id,
                                          pkg.name,
                                        )
                                      }
                                      title={`升级 ${pkg.name} 至 v${upd.latestVersion}`}
                                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-2xs transition-colors disabled:opacity-50"
                                    >
                                      {isUpgrading ? (
                                        <Loader2 className="w-3 h-3 animate-spin" />
                                      ) : (
                                        <ArrowUpCircle className="w-3 h-3" />
                                      )}
                                      升级
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    disabled={isUpgrading}
                                    onClick={() =>
                                      setConfirmDeleteNames([pkg.name])
                                    }
                                    title={`卸载 ${pkg.name}`}
                                    className="p-1.5 rounded-lg text-slate-400 hover:text-rose-600 hover:bg-rose-500/10 transition-colors disabled:opacity-40"
                                  >
                                    <Trash2 className="w-3.5 h-3.5" />
                                  </button>
                                </div>
                              )}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          </>
        )}
      </div>

      <InstallPackageModal
        version={installModalOpen ? activeVersion : null}
        onClose={() => setInstallModalOpen(false)}
      />

      <UpgradeAllModal
        open={upgradeModal !== null}
        title={upgradeModal?.title ?? ""}
        groups={upgradeModal?.groups ?? []}
        onClose={() => setUpgradeModal(null)}
      />

      {/* Uninstall Packages Confirm Modal */}
      {confirmDeleteNames && activeVersion && (
        <div className="fixed inset-0 z-50 bg-slate-950/50 backdrop-blur-xs flex items-center justify-center p-4">
          <div className="w-full max-w-md rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl overflow-hidden">
            <div className="px-5 py-4 border-b border-slate-200/80 dark:border-slate-800">
              <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
                确认卸载 {confirmDeleteNames.length} 个全局 npm 包？
              </h3>
              <p className="text-xs text-slate-500 mt-0.5">
                仅从 Node {activeVersion.version} 环境中移除，不影响其他 Node
                版本。
              </p>
            </div>
            <div className="p-5 max-h-52 overflow-y-auto">
              <div className="flex flex-wrap gap-1.5">
                {confirmDeleteNames.map((n) => (
                  <span
                    key={n}
                    className="font-mono text-xs px-2 py-1 rounded-md bg-rose-500/10 text-rose-700 dark:text-rose-300 border border-rose-500/20"
                  >
                    {n}
                  </span>
                ))}
              </div>
            </div>
            <div className="px-5 py-3.5 bg-slate-50 dark:bg-slate-950/50 border-t border-slate-200/80 dark:border-slate-800 flex justify-end gap-2">
              <button
                type="button"
                disabled={uninstalling}
                onClick={() => setConfirmDeleteNames(null)}
                className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
              >
                取消
              </button>
              <button
                type="button"
                disabled={uninstalling}
                onClick={() => void handleConfirmUninstall()}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-medium bg-rose-600 hover:bg-rose-700 text-white disabled:opacity-50"
              >
                {uninstalling ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Trash2 className="w-3.5 h-3.5" />
                )}
                确认卸载
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
