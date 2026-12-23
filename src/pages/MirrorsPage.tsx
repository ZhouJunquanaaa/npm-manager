import { useEffect, useState } from "react";
import {
  Check,
  CheckCircle2,
  Gauge,
  Globe,
  Loader2,
  RefreshCw,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type {
  MirrorLatencyResult,
  MirrorStatusItem,
  MirrorTarget,
} from "../types";
import {
  NODE_MIRROR_PRESETS,
  NPM_SYSTEM_MIRROR_PRESETS,
} from "../utils/format";

function normalizeUrl(u: string): string {
  return u.trim().replace(/\/+$/, "").toLowerCase();
}

export function MirrorsPage() {
  const mirrorStatus = useAppStore((s) => s.mirrorStatus);
  const loadingMirrors = useAppStore((s) => s.loadingMirrors);
  const loadMirrorStatus = useAppStore((s) => s.loadMirrorStatus);
  const refreshEnvironment = useAppStore((s) => s.refreshEnvironment);
  const pushToast = useAppStore((s) => s.pushToast);

  const [npmInput, setNpmInput] = useState("");
  const [nvmInput, setNvmInput] = useState("");
  const [fnmInput, setFnmInput] = useState("");
  const [savingTarget, setSavingTarget] = useState<
    MirrorTarget | "all-cn" | "all-official" | null
  >(null);
  const [probing, setProbing] = useState(false);
  const [latencies, setLatencies] = useState<
    Record<string, MirrorLatencyResult>
  >({});

  useEffect(() => {
    void loadMirrorStatus();
  }, [loadMirrorStatus]);

  useEffect(() => {
    if (!mirrorStatus) return;
    setNpmInput(mirrorStatus.npm.currentUrl);
    setNvmInput(mirrorStatus.nvm.currentUrl);
    setFnmInput(mirrorStatus.fnm.currentUrl);
  }, [mirrorStatus]);

  const handleSetSingle = async (target: MirrorTarget, url: string) => {
    const trimmed = url.trim();
    if (!trimmed) return;
    setSavingTarget(target);
    try {
      const updated = await api.setMirror(target, trimmed);
      useAppStore.setState({ mirrorStatus: updated });
      // Sync local config cache too
      const freshCfg = await api.getConfig();
      useAppStore.setState({ config: freshCfg });
      pushToast({
        kind: "success",
        title: `${target.toUpperCase()} 镜像源已更新`,
        detail: trimmed,
      });
      void refreshEnvironment(true);
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: `修改 ${target.toUpperCase()} 源失败`,
        detail: parsed.message,
      });
    } finally {
      setSavingTarget(null);
    }
  };

  const handleApplyAll = async (
    mode: "all-cn" | "all-official",
    npmUrl: string,
    nodeUrl: string,
  ) => {
    setSavingTarget(mode);
    try {
      const updated = await api.applyMirrorPresetAll(npmUrl, nodeUrl);
      useAppStore.setState({ mirrorStatus: updated });
      const freshCfg = await api.getConfig();
      useAppStore.setState({ config: freshCfg });
      pushToast({
        kind: "success",
        title:
          mode === "all-cn"
            ? "已一键将 npm、nvm、fnm 全部切换为国内镜像 (npmmirror)"
            : "已一键将 npm、nvm、fnm 全部恢复为官方源",
        detail: `npm: ${npmUrl} · Node: ${nodeUrl}`,
      });
      void refreshEnvironment(true);
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: "批量切换镜像源失败",
        detail: parsed.message,
      });
    } finally {
      setSavingTarget(null);
    }
  };

  const handleProbeAll = async () => {
    setProbing(true);
    try {
      const urls = [
        ...NPM_SYSTEM_MIRROR_PRESETS.map((p) => p.url),
        ...NODE_MIRROR_PRESETS.map((p) => p.url),
      ];
      const results = await api.probeMirrors(urls);
      const map: Record<string, MirrorLatencyResult> = {};
      for (const r of results) {
        map[normalizeUrl(r.url)] = r;
      }
      setLatencies(map);
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: "测速失败",
        detail: parsed.message,
      });
    } finally {
      setProbing(false);
    }
  };

  const renderLatencyBadge = (url: string) => {
    const res = latencies[normalizeUrl(url)];
    if (!res) return null;
    if (!res.ok || res.latencyMs == null) {
      return (
        <span className="text-[10px] px-1.5 py-0.2 rounded bg-rose-500/12 text-rose-600 dark:text-rose-400">
          不可用
        </span>
      );
    }
    const fast = res.latencyMs < 200;
    const med = res.latencyMs < 600;
    return (
      <span
        className={clsx(
          "text-[10px] font-mono px-1.5 py-0.2 rounded",
          fast
            ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300"
            : med
              ? "bg-amber-500/15 text-amber-700 dark:text-amber-300"
              : "bg-rose-500/15 text-rose-700 dark:text-rose-300",
        )}
      >
        {res.latencyMs}ms
      </span>
    );
  };

  const renderMirrorCard = (params: {
    title: string;
    subtitle: string;
    item: MirrorStatusItem | undefined;
    inputValue: string;
    onInputChange: (v: string) => void;
    presets: { label: string; url: string }[];
    target: MirrorTarget;
  }) => {
    const {
      title,
      subtitle,
      item,
      inputValue,
      onInputChange,
      presets,
      target,
    } = params;
    const isSaving = savingTarget === target;
    const isDirty =
      item != null &&
      normalizeUrl(inputValue) !== normalizeUrl(item.currentUrl);

    return (
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="text-base font-bold text-slate-900 dark:text-slate-100">
                {title}
              </h3>
              {item && (
                <span
                  className={clsx(
                    "text-[11px] px-2 py-0.5 rounded-md font-medium border whitespace-nowrap",
                    item.detectedInstalled
                      ? "bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 border-emerald-500/25"
                      : "bg-slate-100 dark:bg-slate-800 text-slate-500 dark:text-slate-400 border-slate-200 dark:border-slate-700",
                  )}
                >
                  {item.detectedInstalled ? "本机已探测" : "未安装（支持预配置）"}
                </span>
              )}
              {item?.isOfficialDefault ? (
                <span className="text-[11px] px-2 py-0.5 rounded-md bg-slate-100 dark:bg-slate-800 text-slate-600 dark:text-slate-300 whitespace-nowrap">
                  官方默认
                </span>
              ) : (
                item && (
                  <span className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded-md bg-sky-500/12 text-sky-700 dark:text-sky-300 font-medium whitespace-nowrap">
                    <CheckCircle2 className="w-3 h-3 shrink-0" />
                    镜像加速中
                  </span>
                )
              )}
            </div>
            <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
              {subtitle}
            </p>
          </div>

          {item && (
            <div className="text-left sm:text-right text-[11px] text-slate-500 dark:text-slate-400 min-w-0 max-w-full">
              <div>生效来源：{item.sourceDescription}</div>
              {item.configPath && (
                <div className="font-mono text-[10px] text-slate-400 mt-0.5 break-all">
                  {item.configPath}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Preset pills */}
        <div className="flex flex-wrap gap-2">
          {presets.map((preset) => {
            const active =
              item != null &&
              normalizeUrl(item.currentUrl) === normalizeUrl(preset.url);
            return (
              <button
                key={preset.url}
                type="button"
                disabled={savingTarget !== null}
                onClick={() => {
                  onInputChange(preset.url);
                  void handleSetSingle(target, preset.url);
                }}
                className={clsx(
                  "inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium border transition-all disabled:opacity-50",
                  active
                    ? "bg-emerald-500/12 border-emerald-500/50 text-emerald-700 dark:text-emerald-300 shadow-2xs"
                    : "bg-slate-50 dark:bg-slate-950 border-slate-200 dark:border-slate-800 text-slate-700 dark:text-slate-300 hover:border-emerald-500/40 hover:bg-emerald-500/5",
                )}
              >
                {active && <Check className="w-3.5 h-3.5 text-emerald-600" />}
                <span>{preset.label}</span>
                {renderLatencyBadge(preset.url)}
              </button>
            );
          })}
        </div>

        {/* Custom URL input */}
        <div className="flex flex-wrap sm:flex-nowrap items-center gap-2">
          <input
            type="text"
            value={inputValue}
            onChange={(e) => onInputChange(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && inputValue.trim()) {
                void handleSetSingle(target, inputValue);
              }
            }}
            placeholder="输入自定义镜像源地址（以 https:// 开头）"
            className="min-w-0 flex-1 w-full sm:w-auto px-3 py-2 rounded-xl text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100 focus:outline-none focus:ring-2 focus:ring-emerald-500/35"
          />
          <button
            type="button"
            disabled={savingTarget !== null || !inputValue.trim()}
            onClick={() => void handleSetSingle(target, inputValue)}
            className={clsx(
              "shrink-0 inline-flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold transition-colors disabled:opacity-45",
              isDirty
                ? "bg-emerald-600 hover:bg-emerald-700 text-white"
                : "bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-200 hover:bg-emerald-600 hover:text-white",
            )}
          >
            {isSaving ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Globe className="w-3.5 h-3.5" />
            )}
            应用源
          </button>
        </div>

        {item?.note && (
          <p className="text-[11px] text-slate-500 dark:text-slate-400">
            {item.note}
          </p>
        )}
      </section>
    );
  };

  return (
    <div className="h-full w-full overflow-y-auto p-6 space-y-5">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h2 className="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
            npm / nvm / fnm 镜像源管理
          </h2>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
            可视化查看并持久化修改系统级 npm Registry、nvm 与 fnm 的 Node 下载镜像源，支持一键测速与批量切换
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={loadingMirrors}
            onClick={() => void loadMirrorStatus()}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800"
          >
            <RefreshCw
              className={clsx("w-3.5 h-3.5", loadingMirrors && "animate-spin")}
            />
            刷新状态
          </button>
          <button
            type="button"
            disabled={probing}
            onClick={() => void handleProbeAll()}
            className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800"
          >
            {probing ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-500" />
            ) : (
              <Gauge className="w-3.5 h-3.5 text-sky-600 dark:text-sky-400" />
            )}
            一键测速
          </button>
        </div>
      </div>

      {/* One-click switch all banner */}
      <div className="rounded-2xl border border-emerald-500/25 bg-gradient-to-r from-emerald-500/8 via-teal-500/6 to-sky-500/8 p-4 flex flex-wrap items-center justify-between gap-3">
        <div className="space-y-0.5">
          <div className="flex items-center gap-1.5 text-sm font-semibold text-slate-900 dark:text-slate-100">
            <Sparkles className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
            一键全局切换所有源
          </div>
          <p className="text-xs text-slate-600 dark:text-slate-400">
            同时配置 npm（~/.npmrc）、nvm 与 fnm 的镜像源，并同步应用内置下载源设置
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={savingTarget !== null}
            onClick={() =>
              void handleApplyAll(
                "all-cn",
                "https://registry.npmmirror.com/",
                "https://npmmirror.com/mirrors/node",
              )
            }
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-50"
          >
            {savingTarget === "all-cn" ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Sparkles className="w-3.5 h-3.5" />
            )}
            全部切至国内镜像 (npmmirror)
          </button>

          <button
            type="button"
            disabled={savingTarget !== null}
            onClick={() =>
              void handleApplyAll(
                "all-official",
                "https://registry.npmjs.org/",
                "https://nodejs.org/dist",
              )
            }
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-xl text-xs font-medium border border-slate-300 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors disabled:opacity-50"
          >
            {savingTarget === "all-official" ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <RotateCcw className="w-3.5 h-3.5" />
            )}
            全部恢复官方源
          </button>
        </div>
      </div>

      {/* Individual Mirror Cards */}
      {renderMirrorCard({
        title: "npm 源 (Registry)",
        subtitle: "控制全局与项目执行 npm install、包更新检查及包迁移所使用的包仓库地址",
        item: mirrorStatus?.npm,
        inputValue: npmInput,
        onInputChange: setNpmInput,
        presets: NPM_SYSTEM_MIRROR_PRESETS,
        target: "npm",
      })}

      {renderMirrorCard({
        title: "nvm 源 (NVM_NODEJS_ORG_MIRROR / settings.txt)",
        subtitle: "控制 nvm install 下载 Node.js 二进制安装包时的镜像站地址",
        item: mirrorStatus?.nvm,
        inputValue: nvmInput,
        onInputChange: setNvmInput,
        presets: NODE_MIRROR_PRESETS,
        target: "nvm",
      })}

      {renderMirrorCard({
        title: "fnm 源 (FNM_NODE_DIST_MIRROR)",
        subtitle: "控制 fnm install 下载 Node.js 发行版本时的镜像站地址",
        item: mirrorStatus?.fnm,
        inputValue: fnmInput,
        onInputChange: setFnmInput,
        presets: NODE_MIRROR_PRESETS,
        target: "fnm",
      })}
    </div>
  );
}
