import { useEffect, useMemo, useState } from "react";
import {
  AlertCircle,
  ArrowLeftRight,
  CheckCircle2,
  Download,
  Globe,
  Loader2,
  RefreshCw,
  Search,
  ShieldAlert,
  Wrench,
} from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type {
  MigrationMode,
  MigrationVersionStrategy,
  RemoteNodeRelease,
} from "../types";
import { NODE_MIRROR_PRESETS } from "../utils/format";

type ReleaseTab = "lts" | "latestMajor" | "security" | "all";

export function RemoteInstallPage() {
  const overview = useAppStore((s) => s.overview);
  const config = useAppStore((s) => s.config);
  const remoteReleases = useAppStore((s) => s.remoteReleases);
  const loadingRemote = useAppStore((s) => s.loadingRemote);
  const remoteError = useAppStore((s) => s.remoteError);
  const loadRemoteReleases = useAppStore((s) => s.loadRemoteReleases);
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

  const writableProviders = useMemo(
    () =>
      overview?.providers.filter((p) => p.capabilities.canInstallNode) ?? [],
    [overview],
  );

  const [selectedProviderId, setSelectedProviderId] = useState<string>("");
  const [mirrorUrl, setMirrorUrl] = useState<string>(config.nodeMirror);
  const [tab, setTab] = useState<ReleaseTab>("lts");
  const [selectedMajor, setSelectedMajor] = useState<number | "all">("all");
  const [search, setSearch] = useState("");
  const [visibleLimit, setVisibleLimit] = useState(50);

  // Optional auto-migrate after install
  const [autoMigrate, setAutoMigrate] = useState(false);
  const [migrateSourceId, setMigrateSourceId] = useState<string>("");
  const [migrateStrategy, setMigrateStrategy] =
    useState<MigrationVersionStrategy>(config.defaultMigrationStrategy);
  const [migrateMode, setMigrateMode] = useState<MigrationMode>(
    config.defaultMigrationMode ?? "copy",
  );
  const [installingVersion, setInstallingVersion] = useState<string | null>(
    null,
  );

  useEffect(() => {
    setMirrorUrl(config.nodeMirror);
  }, [config.nodeMirror]);

  useEffect(() => {
    if (
      writableProviders.length > 0 &&
      !writableProviders.some((p) => p.id === selectedProviderId)
    ) {
      const primary =
        writableProviders.find((p) => p.isPrimary) ?? writableProviders[0];
      setSelectedProviderId(primary.id);
    }
  }, [writableProviders, selectedProviderId]);

  const versionsWithPackages = useMemo(
    () => overview?.versions.filter((v) => v.packageCount > 0) ?? [],
    [overview],
  );

  useEffect(() => {
    if (
      versionsWithPackages.length > 0 &&
      !versionsWithPackages.some((v) => v.id === migrateSourceId)
    ) {
      const active =
        versionsWithPackages.find((v) => v.isActive) ?? versionsWithPackages[0];
      setMigrateSourceId(active.id);
    }
  }, [versionsWithPackages, migrateSourceId]);

  useEffect(() => {
    if (remoteReleases.length === 0 && !loadingRemote && !remoteError) {
      void loadRemoteReleases(false, mirrorUrl);
    }
  }, [remoteReleases.length, loadingRemote, remoteError, loadRemoteReleases, mirrorUrl]);

  const activeProvider = writableProviders.find(
    (p) => p.id === selectedProviderId,
  );

  const majorLines = useMemo(() => {
    const set = new Set<number>();
    for (const r of remoteReleases) {
      if (r.major >= 16) set.add(r.major);
    }
    return Array.from(set).sort((a, b) => b - a);
  }, [remoteReleases]);

  const filteredReleases = useMemo(() => {
    const q = search.trim().toLowerCase();
    let list = remoteReleases;

    if (tab === "lts") {
      list = list.filter((r) => r.lts !== null);
    } else if (tab === "latestMajor") {
      // Latest release of each major line
      const seen = new Set<number>();
      list = list.filter((r) => {
        if (seen.has(r.major)) return false;
        seen.add(r.major);
        return true;
      });
    } else if (tab === "security") {
      list = list.filter((r) => r.security);
    }

    if (selectedMajor !== "all") {
      list = list.filter((r) => r.major === selectedMajor);
    }

    if (q) {
      list = list.filter(
        (r) =>
          r.version.toLowerCase().includes(q) ||
          (r.lts?.toLowerCase().includes(q) ?? false),
      );
    }

    return list;
  }, [remoteReleases, tab, selectedMajor, search]);

  const handleInstall = async (release: RemoteNodeRelease) => {
    if (!activeProvider) {
      pushToast({
        kind: "error",
        title: "未找到支持安装的版本管理器",
        detail: "请先安装 nvm、fnm 或 Homebrew。",
      });
      return;
    }

    const versionArg =
      activeProvider.capabilities.installMode === "majorFormula"
        ? `node@${release.major}`
        : release.version;

    setInstallingVersion(release.version);
    try {
      await api.installNodeVersion({
        providerId: activeProvider.id,
        version: versionArg,
        mirror: activeProvider.capabilities.supportsMirror ? mirrorUrl : null,
        migrateFromVersionId:
          autoMigrate && migrateSourceId ? migrateSourceId : null,
        migrationStrategy: autoMigrate ? migrateStrategy : null,
        migrationMode: autoMigrate ? migrateMode : null,
      });
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: parsed.message,
        detail: parsed.hint,
      });
    } finally {
      setInstallingVersion(null);
    }
  };

  return (
    <div className="h-full overflow-y-auto p-6 space-y-5">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h2 className="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
            获取与一键安装 Node
          </h2>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
            拉取官方或国内镜像源的 Node.js 发行版本，一键安装并可选自动迁移旧版本全局 npm 包
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {/* Mirror quick switcher */}
          <div className="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 px-2.5 py-1">
            <Globe className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400 shrink-0" />
            <select
              value={mirrorUrl}
              onChange={(e) => {
                setMirrorUrl(e.target.value);
                void loadRemoteReleases(true, e.target.value);
              }}
              className="text-xs font-medium bg-transparent text-slate-700 dark:text-slate-200 focus:outline-none"
            >
              {NODE_MIRROR_PRESETS.map((preset) => (
                <option key={preset.url} value={preset.url}>
                  {preset.label}
                </option>
              ))}
              {!NODE_MIRROR_PRESETS.some((p) => p.url === mirrorUrl) && (
                <option value={mirrorUrl}>自定义 ({mirrorUrl})</option>
              )}
            </select>
          </div>

          <button
            type="button"
            disabled={loadingRemote}
            onClick={() => void loadRemoteReleases(true, mirrorUrl)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-50"
          >
            <RefreshCw
              className={clsx("w-3.5 h-3.5", loadingRemote && "animate-spin")}
            />
            刷新列表
          </button>
        </div>
      </div>

      {/* Target Provider + Auto-migrate toolbar */}
      <div className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <span className="text-xs font-medium text-slate-600 dark:text-slate-300">
              安装目标管理器：
            </span>
            {writableProviders.length > 0 ? (
              <select
                value={selectedProviderId}
                onChange={(e) => setSelectedProviderId(e.target.value)}
                className="px-3 py-1.5 rounded-lg text-xs font-medium bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100 focus:outline-none focus:ring-2 focus:ring-emerald-500/40"
              >
                {writableProviders.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.displayName} {p.isPrimary ? "(主管理器)" : ""} · {p.rootDir}
                  </option>
                ))}
              </select>
            ) : (
              <div className="flex flex-wrap items-center gap-2.5">
                <span className="text-xs text-rose-600 dark:text-rose-400">
                  {hasNoManager
                    ? "未检测到任何 Node 环境或版本管理器"
                    : "未检测到可写入的版本管理器（仅检测到只读系统 Node）"}
                </span>
                {hasNoManager && (
                  <button
                    type="button"
                    disabled={installingManager}
                    onClick={() => setInstallManagerModalOpen(true)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-2xs transition-colors disabled:opacity-60"
                  >
                    {installingManager ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <Wrench className="w-3.5 h-3.5" />
                    )}
                    {installingManager ? "安装中..." : "一键安装管理器"}
                  </button>
                )}
              </div>
            )}
          </div>

          {activeProvider?.capabilities.installMode === "majorFormula" && (
            <span className="text-[11px] text-amber-700 dark:text-amber-300 bg-amber-500/10 px-2.5 py-1 rounded-md border border-amber-500/25">
              Homebrew 将按主版本安装对应的 node@&lt;major&gt; Formula
            </span>
          )}
        </div>

        {/* Post-install migration switch */}
        {versionsWithPackages.length > 0 && (
          <div className="pt-3 border-t border-slate-200/70 dark:border-slate-800 flex flex-wrap items-center gap-3">
            <label className="inline-flex items-center gap-2 cursor-pointer select-none">
              <input
                type="checkbox"
                checked={autoMigrate}
                onChange={(e) => setAutoMigrate(e.target.checked)}
                className="rounded border-slate-300 text-emerald-600 focus:ring-emerald-500"
              />
              <span className="text-xs font-medium text-slate-700 dark:text-slate-200 flex items-center gap-1.5">
                <ArrowLeftRight className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
                安装完成后自动迁移全局 npm 包
              </span>
            </label>

            {autoMigrate && (
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs text-slate-500">来源：</span>
                <select
                  value={migrateSourceId}
                  onChange={(e) => setMigrateSourceId(e.target.value)}
                  className="px-2.5 py-1 rounded-lg text-xs bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
                >
                  {versionsWithPackages.map((v) => (
                    <option key={v.id} value={v.id}>
                      {v.version} ({v.providerId}) · {v.packageCount} 个包
                    </option>
                  ))}
                </select>

                <select
                  value={migrateMode}
                  onChange={(e) =>
                    setMigrateMode(e.target.value as MigrationMode)
                  }
                  className="px-2.5 py-1 rounded-lg text-xs bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
                >
                  <option value="copy">复制（保留源版本包）</option>
                  <option value="move">剪切（迁移后卸载源包）</option>
                </select>

                <select
                  value={migrateStrategy}
                  onChange={(e) =>
                    setMigrateStrategy(e.target.value as MigrationVersionStrategy)
                  }
                  className="px-2.5 py-1 rounded-lg text-xs bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
                >
                  <option value="latest">安装最新版 (@latest 推荐)</option>
                  <option value="exact">锁定原版本号 (@x.y.z)</option>
                </select>
              </div>
            )}
          </div>
        )}
      </div>

      {/* Filters */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-0.5">
            {(
              [
                ["lts", "LTS 推荐"],
                ["latestMajor", "各主版本最新"],
                ["security", "安全更新"],
                ["all", "全部版本"],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                onClick={() => {
                  setTab(id);
                  setVisibleLimit(50);
                }}
                className={clsx(
                  "px-3 py-1.5 rounded-md text-xs font-medium transition-colors",
                  tab === id
                    ? "bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900"
                    : "text-slate-600 dark:text-slate-300 hover:bg-slate-100 dark:hover:bg-slate-800",
                )}
              >
                {label}
              </button>
            ))}
          </div>

          <select
            value={selectedMajor}
            onChange={(e) => {
              const v = e.target.value;
              setSelectedMajor(v === "all" ? "all" : Number(v));
              setVisibleLimit(50);
            }}
            className="px-2.5 py-1.5 rounded-lg text-xs bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 text-slate-700 dark:text-slate-200"
          >
            <option value="all">全部主版本</option>
            {majorLines.map((m) => (
              <option key={m} value={m}>
                Node v{m}.x
              </option>
            ))}
          </select>
        </div>

        <div className="relative w-60">
          <Search className="w-3.5 h-3.5 text-slate-400 absolute left-3 top-1/2 -translate-y-1/2" />
          <input
            type="text"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder="搜索版本号或 LTS 代号..."
            className="w-full pl-8 pr-3 py-1.5 rounded-lg text-xs bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 text-slate-900 dark:text-slate-100 focus:outline-none focus:ring-2 focus:ring-emerald-500/35"
          />
        </div>
      </div>

      {/* Error banner */}
      {remoteError && (
        <div className="rounded-xl border border-rose-500/30 bg-rose-500/10 p-4 flex items-center justify-between gap-3 text-xs text-rose-700 dark:text-rose-300">
          <div className="flex items-center gap-2">
            <AlertCircle className="w-4 h-4 shrink-0" />
            <span>{remoteError}</span>
          </div>
          <button
            type="button"
            onClick={() => void loadRemoteReleases(true, mirrorUrl)}
            className="px-3 py-1 rounded-lg bg-rose-600 text-white hover:bg-rose-700"
          >
            重试
          </button>
        </div>
      )}

      {/* Releases table */}
      {loadingRemote && remoteReleases.length === 0 ? (
        <div className="py-16 flex flex-col items-center justify-center gap-2 text-slate-400">
          <Loader2 className="w-6 h-6 animate-spin text-emerald-500" />
          <span className="text-xs">正在获取远程 Node.js 发行列表...</span>
        </div>
      ) : (
        <div className="rounded-xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 overflow-hidden">
          <table className="w-full text-left border-collapse">
            <thead>
              <tr className="border-b border-slate-200/80 dark:border-slate-800 bg-slate-50/80 dark:bg-slate-950/60 text-[11px] font-semibold text-slate-500 dark:text-slate-400">
                <th className="py-2.5 pl-4 pr-3">Node 版本</th>
                <th className="py-2.5 px-3">标签</th>
                <th className="py-2.5 px-3">自带 npm</th>
                <th className="py-2.5 px-3">发布日期</th>
                <th className="py-2.5 pl-3 pr-4 text-right">操作</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-200/60 dark:divide-slate-800/70 text-xs">
              {filteredReleases.slice(0, visibleLimit).map((rel) => (
                <tr
                  key={rel.version}
                  className="hover:bg-slate-50/70 dark:hover:bg-slate-800/35 transition-colors"
                >
                  <td className="py-3 pl-4 pr-3 font-mono font-semibold text-slate-900 dark:text-slate-100">
                    {rel.version}
                  </td>
                  <td className="py-3 px-3">
                    <div className="flex flex-wrap items-center gap-1.5">
                      {rel.lts && (
                        <span className="text-[11px] px-2 py-0.5 rounded bg-teal-500/12 text-teal-700 dark:text-teal-300 border border-teal-500/25 font-medium">
                          LTS · {rel.lts}
                        </span>
                      )}
                      {rel.security && (
                        <span className="inline-flex items-center gap-0.5 text-[11px] px-1.5 py-0.5 rounded bg-amber-500/12 text-amber-700 dark:text-amber-300">
                          <ShieldAlert className="w-3 h-3" />
                          安全更新
                        </span>
                      )}
                      {!rel.availableForPlatform && (
                        <span className="text-[11px] px-1.5 py-0.5 rounded bg-slate-200/80 dark:bg-slate-800 text-slate-500">
                          无预编译包
                        </span>
                      )}
                    </div>
                  </td>
                  <td className="py-3 px-3 font-mono text-slate-600 dark:text-slate-300">
                    {rel.npm ? `v${rel.npm}` : "—"}
                  </td>
                  <td className="py-3 px-3 font-mono text-slate-500 dark:text-slate-400">
                    {rel.date}
                  </td>
                  <td className="py-3 pl-3 pr-4 text-right">
                    {rel.isInstalled ? (
                      <span className="inline-flex items-center gap-1 text-xs font-medium text-emerald-600 dark:text-emerald-400">
                        <CheckCircle2 className="w-3.5 h-3.5" />
                        已安装
                      </span>
                    ) : (
                      <button
                        type="button"
                        disabled={
                          !activeProvider ||
                          installingVersion === rel.version ||
                          !rel.availableForPlatform
                        }
                        onClick={() => void handleInstall(rel)}
                        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-emerald-600 hover:bg-emerald-700 text-white shadow-2xs transition-colors disabled:opacity-45"
                      >
                        {installingVersion === rel.version ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        ) : (
                          <Download className="w-3.5 h-3.5" />
                        )}
                        一键安装
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>

          {filteredReleases.length > visibleLimit && (
            <div className="p-3 border-t border-slate-200/80 dark:border-slate-800 text-center">
              <button
                type="button"
                onClick={() => setVisibleLimit((n) => n + 50)}
                className="text-xs font-medium text-emerald-600 dark:text-emerald-400 hover:underline"
              >
                加载更多（还有 {filteredReleases.length - visibleLimit} 个版本）
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
