import { useEffect, useMemo, useState } from "react";
import {
  AlertCircle,
  ArrowRight,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  History,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  Save,
  ShieldAlert,
  Terminal,
  Timer,
  Trash2,
  X,
} from "lucide-react";
import clsx from "clsx";
import {
  DEFAULT_AUTO_UPDATE_CONFIG,
  useAppStore,
} from "../store/useAppStore";
import type { AutoUpdateConfig, AutoUpdateRunRecord } from "../types";

const INTERVAL_PRESETS: { minutes: number; label: string }[] = [
  { minutes: 15, label: "15 分钟" },
  { minutes: 30, label: "30 分钟" },
  { minutes: 60, label: "1 小时" },
  { minutes: 360, label: "6 小时" },
  { minutes: 720, label: "12 小时" },
  { minutes: 1440, label: "24 小时" },
];

function formatDateTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

function formatCountdown(iso: string | null | undefined, nowMs: number): string {
  if (!iso) return "未计划";
  const target = new Date(iso).getTime();
  if (Number.isNaN(target)) return "—";
  const diffSec = Math.max(0, Math.round((target - nowMs) / 1000));
  if (diffSec < 60) return `${diffSec} 秒后`;
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `${mins} 分钟后`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hours < 24) {
    return remMins > 0 ? `${hours} 小时 ${remMins} 分钟后` : `${hours} 小时后`;
  }
  const days = Math.floor(hours / 24);
  const remHours = hours % 24;
  return remHours > 0 ? `${days} 天 ${remHours} 小时后` : `${days} 天后`;
}

function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  const secs = ms / 1000;
  if (secs < 60) return `${secs.toFixed(1)}s`;
  const mins = Math.floor(secs / 60);
  const rem = Math.round(secs % 60);
  return `${mins}m ${rem}s`;
}

function configsEqual(a: AutoUpdateConfig, b: AutoUpdateConfig): boolean {
  return (
    a.enabled === b.enabled &&
    a.intervalMinutes === b.intervalMinutes &&
    a.autoUpgrade === b.autoUpgrade &&
    a.skipMajor === b.skipMajor &&
    a.includeBuiltinNpm === b.includeBuiltinNpm &&
    a.excludedPackages.join("\0") === b.excludedPackages.join("\0") &&
    a.targetVersionIds.join("\0") === b.targetVersionIds.join("\0")
  );
}

export function AutoUpdatePage() {
  const overview = useAppStore((s) => s.overview);
  const packagesByVersion = useAppStore((s) => s.packagesByVersion);
  const autoUpdateStatus = useAppStore((s) => s.autoUpdateStatus);
  const autoUpdateHistory = useAppStore((s) => s.autoUpdateHistory);
  const loadingAutoUpdate = useAppStore((s) => s.loadingAutoUpdate);
  const savingAutoUpdate = useAppStore((s) => s.savingAutoUpdate);
  const runtimeInfo = useAppStore((s) => s.runtimeInfo);
  const loadAutoUpdateState = useAppStore((s) => s.loadAutoUpdateState);
  const saveAutoUpdateConfig = useAppStore((s) => s.saveAutoUpdateConfig);
  const triggerAutoUpdateNow = useAppStore((s) => s.triggerAutoUpdateNow);
  const clearAutoUpdateHistory = useAppStore((s) => s.clearAutoUpdateHistory);
  const pushToast = useAppStore((s) => s.pushToast);

  const serverConfig = autoUpdateStatus?.config ?? DEFAULT_AUTO_UPDATE_CONFIG;
  const [draft, setDraft] = useState<AutoUpdateConfig>(serverConfig);
  const [excludeInput, setExcludeInput] = useState("");
  const [expandedRunIds, setExpandedRunIds] = useState<Record<string, boolean>>(
    {},
  );
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    void loadAutoUpdateState();
  }, [loadAutoUpdateState]);

  useEffect(() => {
    setDraft(serverConfig);
  }, [
    serverConfig.enabled,
    serverConfig.intervalMinutes,
    serverConfig.autoUpgrade,
    serverConfig.skipMajor,
    serverConfig.includeBuiltinNpm,
    serverConfig.excludedPackages.join("\0"),
    serverConfig.targetVersionIds.join("\0"),
  ]);

  useEffect(() => {
    const timer = window.setInterval(() => setNowMs(Date.now()), 15_000);
    return () => window.clearInterval(timer);
  }, []);

  const isDirty = useMemo(
    () => !configsEqual(draft, serverConfig),
    [draft, serverConfig],
  );

  const isRunning = autoUpdateStatus?.running ?? false;

  const knownPackages = useMemo(() => {
    const set = new Set<string>();
    for (const list of Object.values(packagesByVersion)) {
      for (const pkg of list) {
        if (!pkg.isBuiltin) set.add(pkg.name);
      }
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }, [packagesByVersion]);

  const cliExample = useMemo(() => {
    const port = runtimeInfo?.port ?? 5039;
    const parts = [`npm-manager web --port ${port}`];
    if (draft.enabled) {
      parts.push(`--interval ${Math.max(5, Math.round(draft.intervalMinutes || 60))}`);
    }
    if (draft.autoUpgrade) {
      parts.push("--auto-upgrade");
    }
    if (draft.skipMajor) {
      parts.push("--skip-major");
    }
    if (draft.includeBuiltinNpm) {
      parts.push("--include-npm");
    }
    if (draft.excludedPackages.length > 0) {
      parts.push(`--exclude ${draft.excludedPackages.join(",")}`);
    }
    return parts.join(" ");
  }, [draft, runtimeInfo?.port]);

  const handleAddExclude = (rawName?: string) => {
    const candidate = (rawName ?? excludeInput).trim();
    if (!candidate) return;
    if (draft.excludedPackages.includes(candidate)) {
      setExcludeInput("");
      return;
    }
    setDraft({
      ...draft,
      excludedPackages: [...draft.excludedPackages, candidate],
    });
    setExcludeInput("");
  };

  const handleRemoveExclude = (name: string) => {
    setDraft({
      ...draft,
      excludedPackages: draft.excludedPackages.filter((x) => x !== name),
    });
  };

  const handleToggleTargetVersion = (versionId: string) => {
    const exists = draft.targetVersionIds.includes(versionId);
    const next = exists
      ? draft.targetVersionIds.filter((x) => x !== versionId)
      : [...draft.targetVersionIds, versionId];
    setDraft({ ...draft, targetVersionIds: next });
  };

  const handleSave = async () => {
    const clampedMinutes = Math.min(
      43_200,
      Math.max(5, Math.round(Number(draft.intervalMinutes) || 60)),
    );
    await saveAutoUpdateConfig({
      ...draft,
      intervalMinutes: clampedMinutes,
    });
  };

  const handleCopyCli = async () => {
    try {
      await navigator.clipboard.writeText(cliExample);
      pushToast({ kind: "info", title: "CLI 启动命令已复制到剪贴板" });
    } catch {
      pushToast({ kind: "error", title: "复制失败，请手动选中复制" });
    }
  };

  const toggleRunExpanded = (id: string) => {
    setExpandedRunIds((prev) => ({ ...prev, [id]: !prev[id] }));
  };

  const versions = overview?.versions ?? [];

  return (
    <div className="h-full w-full overflow-y-auto p-6 space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2.5">
            <h2 className="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
              定时检查与自动升级
            </h2>
            <span
              className={clsx(
                "inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-semibold border",
                isRunning
                  ? "bg-amber-500/15 text-amber-700 dark:text-amber-300 border-amber-500/30"
                  : serverConfig.enabled
                    ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 border-emerald-500/30"
                    : "bg-slate-200/70 dark:bg-slate-800 text-slate-600 dark:text-slate-400 border-slate-300/60 dark:border-slate-700",
              )}
            >
              <span
                className={clsx(
                  "w-1.5 h-1.5 rounded-full",
                  isRunning
                    ? "bg-amber-500 animate-pulse"
                    : serverConfig.enabled
                      ? "bg-emerald-500 animate-pulse"
                      : "bg-slate-400",
                )}
              />
              {isRunning
                ? "执行中"
                : serverConfig.enabled
                  ? serverConfig.autoUpgrade
                    ? "定时自动升级已开启"
                    : "定时检查已开启"
                  : "未开启"}
            </span>
          </div>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
            服务端后台按周期自动检查全局 npm 包更新，发现新版本时可按规则自动升级并持久化执行历史
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={isRunning}
            onClick={() => void triggerAutoUpdateNow()}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl text-xs font-semibold border border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300 hover:bg-emerald-500/18 transition-colors disabled:opacity-50"
          >
            {isRunning ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Play className="w-3.5 h-3.5" />
            )}
            {isRunning ? "正在执行..." : "立即执行一次"}
          </button>

          <button
            type="button"
            disabled={savingAutoUpdate || !isDirty}
            onClick={() => void handleSave()}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-50"
          >
            {savingAutoUpdate ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Save className="w-3.5 h-3.5" />
            )}
            {isDirty ? "保存定时配置" : "配置已同步"}
          </button>
        </div>
      </div>

      {/* KPI Status Cards */}
      <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
        <div className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-1.5">
          <div className="flex items-center justify-between text-[11px] font-medium text-slate-500 dark:text-slate-400">
            <span>当前模式</span>
            <Timer className="w-3.5 h-3.5 text-emerald-500" />
          </div>
          <p className="text-sm font-semibold text-slate-900 dark:text-slate-100">
            {!serverConfig.enabled
              ? "已暂停调度"
              : serverConfig.autoUpgrade
                ? `每 ${serverConfig.intervalMinutes} 分钟检查并自动升级`
                : `每 ${serverConfig.intervalMinutes} 分钟定时检查`}
          </p>
          <p className="text-[11px] text-slate-500 dark:text-slate-400">
            {serverConfig.skipMajor ? "跳过 Major 大版本" : "允许全部语义化升级"}
            {" · "}
            {serverConfig.includeBuiltinNpm ? "含内置 npm@latest" : "不含内置 npm"}
          </p>
        </div>

        <div className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-1.5">
          <div className="flex items-center justify-between text-[11px] font-medium text-slate-500 dark:text-slate-400">
            <span>下次计划执行</span>
            <Clock className="w-3.5 h-3.5 text-sky-500" />
          </div>
          <p className="text-sm font-semibold text-slate-900 dark:text-slate-100">
            {serverConfig.enabled
              ? formatCountdown(autoUpdateStatus?.nextRunAt, nowMs)
              : "未启用"}
          </p>
          <p className="text-[11px] font-mono text-slate-500 dark:text-slate-400">
            {serverConfig.enabled
              ? formatDateTime(autoUpdateStatus?.nextRunAt)
              : "开启定时检查后自动排程"}
          </p>
        </div>

        <div className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 space-y-1.5">
          <div className="flex items-center justify-between text-[11px] font-medium text-slate-500 dark:text-slate-400">
            <span>最近一次结果</span>
            <History className="w-3.5 h-3.5 text-violet-500" />
          </div>
          <p
            className="text-sm font-semibold text-slate-900 dark:text-slate-100 truncate"
            title={autoUpdateStatus?.lastResult?.summary ?? ""}
          >
            {autoUpdateStatus?.lastResult?.summary ?? "尚无执行记录"}
          </p>
          <p className="text-[11px] font-mono text-slate-500 dark:text-slate-400">
            {autoUpdateStatus?.lastRunAt
              ? formatDateTime(autoUpdateStatus.lastRunAt)
              : "点击右上角「立即执行一次」测试"}
          </p>
        </div>
      </div>

      {/* Configuration Section */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-5">
        <div className="flex items-center justify-between gap-3">
          <div>
            <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
              定时与自动升级规则
            </h3>
            <p className="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
              规则会持久化到本机 <code className="font-mono">config.json</code>
              ，关闭浏览器后服务端仍会在后台持续运行
            </p>
          </div>
          {isDirty && (
            <span className="text-[11px] font-medium px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-700 dark:text-amber-300">
              有未保存修改
            </span>
          )}
        </div>

        {/* Main toggles */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5">
          <label className="flex items-start justify-between gap-3 p-3.5 rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/50 cursor-pointer">
            <div className="space-y-0.5">
              <p className="text-xs font-semibold text-slate-800 dark:text-slate-100">
                开启后台定时检查
              </p>
              <p className="text-[11px] text-slate-500 dark:text-slate-400">
                按下方时间间隔自动扫描所有目标 Node 版本的全局 npm 包更新
              </p>
            </div>
            <input
              type="checkbox"
              checked={draft.enabled}
              onChange={(e) => setDraft({ ...draft, enabled: e.target.checked })}
              className="mt-1 h-4 w-4 rounded border-slate-300 text-emerald-600 focus:ring-emerald-500"
            />
          </label>

          <label className="flex items-start justify-between gap-3 p-3.5 rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/50 cursor-pointer">
            <div className="space-y-0.5">
              <p className="text-xs font-semibold text-slate-800 dark:text-slate-100">
                检测到更新时自动升级
              </p>
              <p className="text-[11px] text-slate-500 dark:text-slate-400">
                开启后将自动按每个包所在通道（默认 <code className="font-mono">latest</code>）执行{" "}
                <code className="font-mono">npm install -g</code>
              </p>
            </div>
            <input
              type="checkbox"
              checked={draft.autoUpgrade}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  autoUpgrade: e.target.checked,
                  enabled: e.target.checked ? true : draft.enabled,
                })
              }
              className="mt-1 h-4 w-4 rounded border-slate-300 text-emerald-600 focus:ring-emerald-500"
            />
          </label>
        </div>

        {/* Interval selector */}
        <div className="space-y-2">
          <label className="block text-xs font-medium text-slate-700 dark:text-slate-200">
            检查周期（分钟，最小 5 分钟）
          </label>
          <div className="flex flex-wrap items-center gap-2">
            {INTERVAL_PRESETS.map((preset) => (
              <button
                key={preset.minutes}
                type="button"
                onClick={() =>
                  setDraft({ ...draft, intervalMinutes: preset.minutes })
                }
                className={clsx(
                  "px-2.5 py-1.5 rounded-lg text-xs border transition-colors",
                  draft.intervalMinutes === preset.minutes
                    ? "bg-emerald-500/12 border-emerald-500/40 text-emerald-700 dark:text-emerald-300 font-semibold"
                    : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                )}
              >
                {preset.label}
              </button>
            ))}
            <div className="flex items-center gap-1.5 ml-1">
              <span className="text-[11px] text-slate-500 dark:text-slate-400">
                自定义：
              </span>
              <input
                type="number"
                min={5}
                max={43200}
                value={draft.intervalMinutes}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    intervalMinutes: Math.max(1, Number(e.target.value) || 5),
                  })
                }
                className="w-24 px-2.5 py-1.5 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
              />
              <span className="text-[11px] text-slate-500 dark:text-slate-400">
                分钟
              </span>
            </div>
          </div>
        </div>

        {/* Fine-grained safety rules */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-3.5 pt-1">
          <label className="flex items-start justify-between gap-3 p-3.5 rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/40 dark:bg-slate-950/30 cursor-pointer">
            <div className="space-y-0.5">
              <p className="text-xs font-medium text-slate-800 dark:text-slate-100">
                跳过大版本更新 (Major)
              </p>
              <p className="text-[11px] text-slate-500 dark:text-slate-400">
                防止例如 <code className="font-mono">1.x → 2.0</code> 的破坏性变更自动升级，仅自动升级 Minor/Patch
              </p>
            </div>
            <input
              type="checkbox"
              checked={draft.skipMajor}
              onChange={(e) =>
                setDraft({ ...draft, skipMajor: e.target.checked })
              }
              className="mt-1 h-4 w-4 rounded border-slate-300 text-emerald-600 focus:ring-emerald-500"
            />
          </label>

          <label className="flex items-start justify-between gap-3 p-3.5 rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/40 dark:bg-slate-950/30 cursor-pointer">
            <div className="space-y-0.5">
              <p className="text-xs font-medium text-slate-800 dark:text-slate-100">
                允许自动升级内置 npm（仅 latest）
              </p>
              <p className="text-[11px] text-slate-500 dark:text-slate-400">
                开启后将一并自动升级内置 <code className="font-mono">npm@latest</code>，绝不会卸载或切到预发布版
              </p>
            </div>
            <input
              type="checkbox"
              checked={draft.includeBuiltinNpm}
              onChange={(e) =>
                setDraft({ ...draft, includeBuiltinNpm: e.target.checked })
              }
              className="mt-1 h-4 w-4 rounded border-slate-300 text-emerald-600 focus:ring-emerald-500"
            />
          </label>
        </div>

        {/* Target Node versions */}
        <div className="space-y-2 pt-1">
          <div className="flex items-center justify-between gap-2">
            <label className="text-xs font-medium text-slate-700 dark:text-slate-200">
              作用 Node 版本范围
            </label>
            {draft.targetVersionIds.length > 0 && (
              <button
                type="button"
                onClick={() => setDraft({ ...draft, targetVersionIds: [] })}
                className="text-[11px] text-emerald-600 dark:text-emerald-400 hover:underline"
              >
                重置为全部版本
              </button>
            )}
          </div>
          <p className="text-[11px] text-slate-500 dark:text-slate-400">
            未勾选任何项时默认覆盖所有已安装的 Node 版本；勾选特定版本后仅检查与升级所选版本。
          </p>
          {versions.length > 0 ? (
            <div className="flex flex-wrap gap-2">
              {versions.map((ver) => {
                const selected = draft.targetVersionIds.includes(ver.id);
                return (
                  <button
                    key={ver.id}
                    type="button"
                    onClick={() => handleToggleTargetVersion(ver.id)}
                    className={clsx(
                      "px-2.5 py-1 rounded-lg text-xs font-mono border transition-colors",
                      selected
                        ? "bg-emerald-500/15 border-emerald-500/40 text-emerald-700 dark:text-emerald-300 font-semibold"
                        : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                    )}
                  >
                    {ver.version} ({ver.providerId})
                  </button>
                );
              })}
            </div>
          ) : (
            <p className="text-xs text-slate-400">暂未探测到 Node 版本</p>
          )}
        </div>

        {/* Excluded packages */}
        <div className="space-y-2.5 pt-1">
          <label className="block text-xs font-medium text-slate-700 dark:text-slate-200">
            排除自动升级的包（仅跳过自动升级，仍可手动升级）
          </label>
          <div className="flex flex-wrap sm:flex-nowrap gap-2">
            <input
              type="text"
              value={excludeInput}
              onChange={(e) => setExcludeInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  handleAddExclude();
                }
              }}
              placeholder="输入包名，例如 typescript 或 @angular/cli，按回车添加"
              className="min-w-0 flex-1 w-full sm:w-auto px-3 py-2 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
            />
            <button
              type="button"
              onClick={() => handleAddExclude()}
              disabled={!excludeInput.trim()}
              className="shrink-0 inline-flex items-center gap-1 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 disabled:opacity-50"
            >
              <Plus className="w-3.5 h-3.5" />
              添加
            </button>
          </div>

          {draft.excludedPackages.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {draft.excludedPackages.map((name) => (
                <span
                  key={name}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-xs font-mono bg-amber-500/12 text-amber-800 dark:text-amber-300 border border-amber-500/30"
                >
                  {name}
                  <button
                    type="button"
                    onClick={() => handleRemoveExclude(name)}
                    className="hover:text-rose-600 dark:hover:text-rose-400"
                    title="移除排除"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </span>
              ))}
            </div>
          )}

          {knownPackages.length > 0 && (
            <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-slate-500 dark:text-slate-400">
              <span>快速排除已安装包：</span>
              {knownPackages
                .filter((name) => !draft.excludedPackages.includes(name))
                .slice(0, 12)
                .map((name) => (
                  <button
                    key={name}
                    type="button"
                    onClick={() => handleAddExclude(name)}
                    className="px-2 py-0.5 rounded-md font-mono border border-slate-200 dark:border-slate-700 hover:border-amber-500/40 hover:text-amber-700 dark:hover:text-amber-300 transition-colors"
                  >
                    + {name}
                  </button>
                ))}
            </div>
          )}
        </div>
      </section>

      {/* Linux CLI Quick Reference */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-slate-900 text-slate-100 p-4 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-xs font-semibold text-emerald-400">
            <Terminal className="w-4 h-4 shrink-0" />
            Linux 服务器 CLI 启动命令参考（对应当前配置）
          </div>
          <button
            type="button"
            onClick={() => void handleCopyCli()}
            className="shrink-0 inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-[11px] bg-slate-800 hover:bg-slate-700 text-slate-200 transition-colors"
          >
            <Copy className="w-3 h-3" />
            复制命令
          </button>
        </div>
        <pre className="text-xs font-mono text-emerald-200 bg-slate-950/70 rounded-xl px-3.5 py-2.5 overflow-x-auto border border-slate-800">
          {cliExample}
        </pre>
        <p className="text-[11px] text-slate-400">
          提示：追加 <code className="text-slate-200">--token 你的密码</code>{" "}
          可启用远程访问密码保护；追加{" "}
          <code className="text-slate-200">--run-now</code> 可在启动后立即执行首轮检查。
        </p>
      </section>

      {/* Execution History */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2">
              <History className="w-4 h-4 shrink-0 text-emerald-600 dark:text-emerald-400" />
              定时检查与自动升级历史 ({autoUpdateHistory.length})
            </h3>
            <p className="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
              保留最近 50 次执行记录，点击单条记录可展开查看升级前后版本号与跳过原因
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={loadingAutoUpdate}
              onClick={() => void loadAutoUpdateState()}
              className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs border border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800"
            >
              <RefreshCw
                className={clsx("w-3 h-3", loadingAutoUpdate && "animate-spin")}
              />
              刷新
            </button>
            {autoUpdateHistory.length > 0 && (
              <button
                type="button"
                onClick={() => void clearAutoUpdateHistory()}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs border border-rose-500/30 text-rose-600 dark:text-rose-400 hover:bg-rose-500/10"
              >
                <Trash2 className="w-3 h-3" />
                清空历史
              </button>
            )}
          </div>
        </div>

        {autoUpdateHistory.length === 0 ? (
          <div className="rounded-xl border border-dashed border-slate-200 dark:border-slate-800 p-8 text-center text-xs text-slate-400 space-y-1">
            <p>暂无自动更新执行记录</p>
            <p>开启定时调度或点击「立即执行一次」后，每次检查与升级详情将自动记录在此</p>
          </div>
        ) : (
          <div className="space-y-2.5">
            {autoUpdateHistory.map((run) => (
              <HistoryRunCard
                key={run.id}
                run={run}
                expanded={Boolean(expandedRunIds[run.id])}
                onToggle={() => toggleRunExpanded(run.id)}
              />
            ))}
          </div>
        )}
      </section>
    </div>
  );
}

function HistoryRunCard({
  run,
  expanded,
  onToggle,
}: {
  run: AutoUpdateRunRecord;
  expanded: boolean;
  onToggle: () => void;
}) {
  const hasDetails =
    run.upgraded.length > 0 ||
    run.failed.length > 0 ||
    run.skipped.length > 0 ||
    Boolean(run.error);

  const hasProblem = Boolean(run.error) || run.failed.length > 0;

  return (
    <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/60 dark:bg-slate-950/50 overflow-hidden">
      <button
        type="button"
        onClick={onToggle}
        className="w-full px-4 py-3 flex items-center justify-between gap-3 text-left hover:bg-slate-100/70 dark:hover:bg-slate-900/70 transition-colors"
      >
        <div className="flex items-center gap-2.5 min-w-0">
          {hasDetails ? (
            expanded ? (
              <ChevronDown className="w-4 h-4 text-slate-400 shrink-0" />
            ) : (
              <ChevronRight className="w-4 h-4 text-slate-400 shrink-0" />
            )
          ) : (
            <span className="w-4 h-4 shrink-0" />
          )}
          {hasProblem ? (
            <AlertCircle className="w-4 h-4 text-rose-500 shrink-0" />
          ) : (
            <CheckCircle2 className="w-4 h-4 text-emerald-500 shrink-0" />
          )}
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span
                className={clsx(
                  "text-[10px] font-semibold px-1.5 py-0.5 rounded border",
                  run.trigger === "scheduled"
                    ? "bg-sky-500/12 text-sky-700 dark:text-sky-300 border-sky-500/25"
                    : "bg-violet-500/12 text-violet-700 dark:text-violet-300 border-violet-500/25",
                )}
              >
                {run.trigger === "scheduled" ? "定时触发" : "手动触发"}
              </span>
              <span className="text-xs font-medium text-slate-800 dark:text-slate-100 truncate">
                {run.summary}
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 mt-1 text-[11px] text-slate-500 dark:text-slate-400 font-mono">
              <span>{formatDateTime(run.finishedAt)}</span>
              <span>耗时 {formatDuration(run.durationMs)}</span>
              <span>检查 {run.checkedPackages} 包</span>
              {run.upgraded.length > 0 && (
                <span className="text-emerald-600 dark:text-emerald-400 font-semibold">
                  升级 {run.upgraded.length}
                </span>
              )}
              {run.failed.length > 0 && (
                <span className="text-rose-600 dark:text-rose-400 font-semibold">
                  失败 {run.failed.length}
                </span>
              )}
              {run.skipped.length > 0 && (
                <span className="text-amber-600 dark:text-amber-400">
                  跳过 {run.skipped.length}
                </span>
              )}
            </div>
          </div>
        </div>
      </button>

      {expanded && hasDetails && (
        <div className="px-4 pb-3.5 pt-2 border-t border-slate-200/70 dark:border-slate-800/80 space-y-2.5 text-xs">
          {run.error && (
            <div className="rounded-lg bg-rose-500/10 border border-rose-500/25 p-2.5 text-rose-700 dark:text-rose-300">
              {run.error}
            </div>
          )}

          {run.upgraded.length > 0 && (
            <div className="space-y-1">
              <p className="text-[11px] font-semibold text-emerald-700 dark:text-emerald-400">
                已自动升级 ({run.upgraded.length})
              </p>
              <div className="space-y-1">
                {run.upgraded.map((item, idx) => (
                  <div
                    key={`${item.versionId}-${item.name}-${idx}`}
                    className="flex flex-wrap items-center gap-2 font-mono text-[11px] px-2.5 py-1.5 rounded-lg bg-emerald-500/8 border border-emerald-500/20"
                  >
                    <span className="text-slate-500 dark:text-slate-400">
                      [{item.versionLabel}]
                    </span>
                    <span className="font-semibold text-slate-800 dark:text-slate-100">
                      {item.name}
                      {item.tag !== "latest" ? `@${item.tag}` : ""}
                    </span>
                    <span className="text-slate-500">{item.fromVersion}</span>
                    <ArrowRight className="w-3 h-3 text-emerald-500" />
                    <span className="text-emerald-700 dark:text-emerald-300 font-semibold">
                      {item.toVersion ?? "最新版"}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}

          {run.failed.length > 0 && (
            <div className="space-y-1">
              <p className="text-[11px] font-semibold text-rose-700 dark:text-rose-400">
                升级失败 ({run.failed.length})
              </p>
              <div className="space-y-1">
                {run.failed.map((item, idx) => (
                  <div
                    key={`${item.versionId}-${item.name}-${idx}`}
                    className="px-2.5 py-1.5 rounded-lg bg-rose-500/8 border border-rose-500/20 text-[11px] space-y-0.5"
                  >
                    <div className="font-mono font-semibold text-rose-700 dark:text-rose-300">
                      [{item.versionLabel}] {item.name}@{item.tag}
                    </div>
                    {item.error && (
                      <p className="text-rose-600/90 dark:text-rose-300/90 break-all">
                        {item.error}
                      </p>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}

          {run.skipped.length > 0 && (
            <div className="space-y-1">
              <p className="text-[11px] font-semibold text-amber-700 dark:text-amber-400 flex items-center gap-1">
                <ShieldAlert className="w-3 h-3" />
                按规则跳过 ({run.skipped.length})
              </p>
              <div className="space-y-1">
                {run.skipped.map((item, idx) => (
                  <div
                    key={`${item.versionId}-${item.name}-${idx}`}
                    className="flex flex-wrap items-center justify-between gap-2 text-[11px] px-2.5 py-1.5 rounded-lg bg-amber-500/8 border border-amber-500/20"
                  >
                    <span className="font-mono text-slate-700 dark:text-slate-200">
                      [{item.versionLabel}] {item.name} ({item.currentVersion} →{" "}
                      {item.latestVersion ?? "?"})
                    </span>
                    <span className="text-amber-700 dark:text-amber-300">
                      {item.reason}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
