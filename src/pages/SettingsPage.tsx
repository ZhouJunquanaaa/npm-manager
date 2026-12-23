import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Download,
  FolderSearch,
  Loader2,
  RefreshCw,
  RotateCw,
  Save,
  Sparkles,
  Wrench,
} from "lucide-react";
import clsx from "clsx";
import { isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type {
  AppConfig,
  MigrationMode,
  MigrationVersionStrategy,
} from "../types";
import {
  NODE_MIRROR_PRESETS,
  NPM_REGISTRY_PRESETS,
  providerBadgeStyle,
} from "../utils/format";

export function SettingsPage() {
  const config = useAppStore((s) => s.config);
  const overview = useAppStore((s) => s.overview);
  const scanning = useAppStore((s) => s.scanning);
  const saveConfig = useAppStore((s) => s.saveConfig);
  const refreshEnvironment = useAppStore((s) => s.refreshEnvironment);
  const tasks = useAppStore((s) => s.tasks);
  const setInstallManagerModalOpen = useAppStore(
    (s) => s.setInstallManagerModalOpen,
  );
  const appVersion = useAppStore((s) => s.appVersion);
  const appUpdate = useAppStore((s) => s.appUpdate);
  const runtimeInfo = useAppStore((s) => s.runtimeInfo);
  const checkingAppUpdate = useAppStore((s) => s.checkingAppUpdate);
  const checkAppUpdate = useAppStore((s) => s.checkAppUpdate);
  const setAppUpdateModalOpen = useAppStore((s) => s.setAppUpdateModalOpen);
  const restartForAppUpdate = useAppStore((s) => s.restartForAppUpdate);
  const restartingApp = useAppStore((s) => s.restartingApp);

  const runningAppUpdate = tasks.find(
    (t) => t.kind === "updateApp" && t.status === "running",
  );
  const canHotUpdate = appUpdate?.hotUpdateSupported ?? isTauriRuntime();

  const hasNoManager =
    overview !== null &&
    overview.providers.length === 0 &&
    overview.versions.length === 0;
  const installingManager = tasks.some(
    (t) => t.kind === "installManager" && t.status === "running",
  );

  const [draft, setDraft] = useState<AppConfig>(config);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setDraft(config);
  }, [config]);

  const handleSave = async () => {
    setSaving(true);
    try {
      await saveConfig({
        ...draft,
        autoUpdate: config.autoUpdate,
        nodeMirror: draft.nodeMirror.trim() || "https://nodejs.org/dist",
        npmRegistry: draft.npmRegistry?.trim() || null,
        customNvmDir: draft.customNvmDir?.trim() || null,
        customFnmDir: draft.customFnmDir?.trim() || null,
        customBrewPrefix: draft.customBrewPrefix?.trim() || null,
      });
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="h-full w-full overflow-y-auto p-6 space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="min-w-0">
          <h2 className="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
            环境诊断与设置
          </h2>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
            配置 Node/npm 镜像源、默认迁移策略、外观主题与自定义管理器探测路径
          </p>
        </div>

        <button
          type="button"
          disabled={saving}
          onClick={() => void handleSave()}
          className="shrink-0 inline-flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-50"
        >
          <Save className="w-3.5 h-3.5" />
          保存设置
        </button>
      </div>

      {/* Mirrors & Registry */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-4">
        <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
          镜像源与网络配置
        </h3>

        <div className="space-y-2">
          <label className="block text-xs font-medium text-slate-600 dark:text-slate-300">
            Node.js 下载与版本目录镜像源
          </label>
          <div className="flex flex-wrap gap-2 mb-1.5">
            {NODE_MIRROR_PRESETS.map((preset) => (
              <button
                key={preset.url}
                type="button"
                onClick={() => setDraft({ ...draft, nodeMirror: preset.url })}
                className={clsx(
                  "px-2.5 py-1 rounded-lg text-xs border transition-colors",
                  draft.nodeMirror === preset.url
                    ? "bg-emerald-500/12 border-emerald-500/40 text-emerald-700 dark:text-emerald-300 font-medium"
                    : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                )}
              >
                {preset.label}
              </button>
            ))}
          </div>
          <input
            type="text"
            value={draft.nodeMirror}
            onChange={(e) => setDraft({ ...draft, nodeMirror: e.target.value })}
            placeholder="https://nodejs.org/dist"
            className="w-full px-3 py-2 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
          />
        </div>

        <div className="space-y-2">
          <label className="block text-xs font-medium text-slate-600 dark:text-slate-300">
            默认 npm Registry（留空则继承系统 ~/.npmrc）
          </label>
          <div className="flex flex-wrap gap-2 mb-1.5">
            {NPM_REGISTRY_PRESETS.map((preset) => (
              <button
                key={preset.label}
                type="button"
                onClick={() =>
                  setDraft({
                    ...draft,
                    npmRegistry: preset.url || null,
                  })
                }
                className={clsx(
                  "px-2.5 py-1 rounded-lg text-xs border transition-colors",
                  (draft.npmRegistry ?? "") === preset.url
                    ? "bg-emerald-500/12 border-emerald-500/40 text-emerald-700 dark:text-emerald-300 font-medium"
                    : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                )}
              >
                {preset.label}
              </button>
            ))}
          </div>
          <input
            type="text"
            value={draft.npmRegistry ?? ""}
            onChange={(e) =>
              setDraft({ ...draft, npmRegistry: e.target.value || null })
            }
            placeholder="留空继承 ~/.npmrc，或输入 https://registry.npmmirror.com"
            className="w-full px-3 py-2 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
          />
        </div>
      </section>

      {/* Preferences */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 grid grid-cols-1 md:grid-cols-3 gap-4">
        <div className="space-y-1.5">
          <label className="block text-xs font-medium text-slate-600 dark:text-slate-300">
            默认迁移方式
          </label>
          <select
            value={draft.defaultMigrationMode ?? "copy"}
            onChange={(e) =>
              setDraft({
                ...draft,
                defaultMigrationMode: e.target.value as MigrationMode,
              })
            }
            className="w-full px-3 py-2 rounded-lg text-xs bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
          >
            <option value="copy">复制（保留源版本包）</option>
            <option value="move">剪切（目标成功后清理源包）</option>
          </select>
        </div>

        <div className="space-y-1.5">
          <label className="block text-xs font-medium text-slate-600 dark:text-slate-300">
            默认包迁移版本策略
          </label>
          <select
            value={draft.defaultMigrationStrategy}
            onChange={(e) =>
              setDraft({
                ...draft,
                defaultMigrationStrategy: e.target
                  .value as MigrationVersionStrategy,
              })
            }
            className="w-full px-3 py-2 rounded-lg text-xs bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
          >
            <option value="latest">安装最新版 (@latest 推荐)</option>
            <option value="exact">锁定原版本号 (@x.y.z)</option>
          </select>
        </div>

        <div className="space-y-1.5">
          <label className="block text-xs font-medium text-slate-600 dark:text-slate-300">
            外观主题
          </label>
          <div className="flex flex-wrap gap-2">
            {(
              [
                ["system", "跟随系统"],
                ["light", "浅色"],
                ["dark", "深色"],
              ] as const
            ).map(([val, label]) => (
              <button
                key={val}
                type="button"
                onClick={() => setDraft({ ...draft, theme: val })}
                className={clsx(
                  "flex-1 min-w-[68px] py-2 px-2 rounded-lg text-xs font-medium border transition-colors whitespace-nowrap",
                  draft.theme === val
                    ? "bg-emerald-500/12 border-emerald-500/40 text-emerald-700 dark:text-emerald-300"
                    : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                )}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      </section>

      {/* Custom path overrides */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-3.5">
        <div>
          <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2">
            <FolderSearch className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
            自定义路径覆盖（可选）
          </h3>
          <p className="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
            默认情况下会自动探测标准安装位置；仅当你将管理器安装在非常规目录时才需要填写。
          </p>
        </div>

        <div className="grid grid-cols-1 gap-3">
          <div className="space-y-1">
            <label className="text-xs font-medium text-slate-600 dark:text-slate-300">
              自定义 nvm 目录 (NVM_DIR / NVM_HOME)
            </label>
            <input
              type="text"
              value={draft.customNvmDir ?? ""}
              onChange={(e) =>
                setDraft({ ...draft, customNvmDir: e.target.value || null })
              }
              placeholder="留空自动探测（例如 ~/.nvm 或 C:\nvm）"
              className="w-full px-3 py-2 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
            />
          </div>

          <div className="space-y-1">
            <label className="text-xs font-medium text-slate-600 dark:text-slate-300">
              自定义 fnm 数据目录 (FNM_DIR)
            </label>
            <input
              type="text"
              value={draft.customFnmDir ?? ""}
              onChange={(e) =>
                setDraft({ ...draft, customFnmDir: e.target.value || null })
              }
              placeholder="留空自动探测（例如 ~/Library/Application Support/fnm）"
              className="w-full px-3 py-2 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
            />
          </div>

          <div className="space-y-1">
            <label className="text-xs font-medium text-slate-600 dark:text-slate-300">
              自定义 Homebrew Prefix (macOS / Linux)
            </label>
            <input
              type="text"
              value={draft.customBrewPrefix ?? ""}
              onChange={(e) =>
                setDraft({ ...draft, customBrewPrefix: e.target.value || null })
              }
              placeholder="留空自动探测（例如 /opt/homebrew 或 /usr/local）"
              className="w-full px-3 py-2 rounded-lg text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
            />
          </div>
        </div>
      </section>

      {/* Software update */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100 flex items-center gap-2">
              <Sparkles className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />
              {runtimeInfo?.mode === "web"
                ? "Web CLI 版本与热更新"
                : "软件版本与热更新"}
            </h3>
            <p className="text-xs text-slate-500 dark:text-slate-400 mt-0.5">
              当前版本{" "}
              <span className="font-mono font-semibold text-slate-700 dark:text-slate-200">
                v{appVersion ?? "0.1.9"}
              </span>
              {" · "}
              {runtimeInfo?.mode === "web"
                ? `运行于 Web CLI 模式 (${runtimeInfo.host ?? "0.0.0.0"}:${runtimeInfo.port ?? 5039})，支持在线热更新并重启生效`
                : "检测到新版本后将静默下载并签名校验，重启应用即可直接生效"}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {appUpdate?.readyToRestart ? (
              <button
                type="button"
                disabled={restartingApp}
                onClick={() => void restartForAppUpdate()}
                className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-60"
              >
                {restartingApp ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <RotateCw className="w-3.5 h-3.5" />
                )}
                {restartingApp
                  ? "正在重启服务..."
                  : `立即重启生效 (v${appUpdate.latestVersion})`}
              </button>
            ) : appUpdate?.hasUpdate ? (
              <button
                type="button"
                onClick={() => setAppUpdateModalOpen(true)}
                className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors"
              >
                {runningAppUpdate ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <Download className="w-3.5 h-3.5" />
                )}
                {runningAppUpdate
                  ? "查看热更新进度"
                  : canHotUpdate
                    ? `热更新至 v${appUpdate.latestVersion}`
                    : `查看新版本 v${appUpdate.latestVersion}`}
              </button>
            ) : null}

            <button
              type="button"
              disabled={checkingAppUpdate || Boolean(runningAppUpdate)}
              onClick={() => void checkAppUpdate(false)}
              className="inline-flex items-center gap-1.5 px-3 py-2 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-200 hover:bg-slate-50 dark:hover:bg-slate-800 transition-colors disabled:opacity-50"
            >
              {checkingAppUpdate ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <RefreshCw className="w-3.5 h-3.5" />
              )}
              {checkingAppUpdate ? "正在检查..." : "检查软件更新"}
            </button>
          </div>
        </div>

        {runningAppUpdate?.progress && (
          <div className="rounded-xl border border-emerald-500/25 bg-emerald-500/5 p-3 space-y-1.5">
            <div className="flex items-center justify-between text-xs text-emerald-700 dark:text-emerald-300">
              <span>{runningAppUpdate.progress.label}</span>
              <span className="font-mono">
                {Math.round(
                  (runningAppUpdate.progress.completed /
                    Math.max(1, runningAppUpdate.progress.total)) *
                    100,
                )}
                %
              </span>
            </div>
            <div className="w-full h-1.5 rounded-full bg-slate-200 dark:bg-slate-800 overflow-hidden">
              <div
                className="h-full bg-emerald-500 transition-all duration-300"
                style={{
                  width: `${Math.round(
                    (runningAppUpdate.progress.completed /
                      Math.max(1, runningAppUpdate.progress.total)) *
                      100,
                  )}%`,
                }}
              />
            </div>
          </div>
        )}
      </section>

      {/* Diagnostics */}
      <section className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
            自动探索诊断信息
          </h3>
          <button
            type="button"
            disabled={scanning}
            onClick={() => void refreshEnvironment(true)}
            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-300 hover:bg-slate-50 dark:hover:bg-slate-800"
          >
            <RefreshCw className={clsx("w-3 h-3", scanning && "animate-spin")} />
            立即重新探索
          </button>
        </div>

        {overview ? (
          overview.providers.length === 0 ? (
            <div className="rounded-xl border border-dashed border-emerald-500/35 bg-emerald-500/5 p-4 flex flex-wrap items-center justify-between gap-3 text-xs">
              <div className="space-y-0.5">
                <p className="font-medium text-slate-800 dark:text-slate-100">
                  未检测到系统默认 Node、nvm、fnm 或 Homebrew
                </p>
                <p className="text-slate-500 dark:text-slate-400">
                  可以一键安装其中一个版本管理器（仅限单选，防止冲突），或在上方填写自定义安装路径。
                </p>
              </div>
              {hasNoManager && (
                <button
                  type="button"
                  disabled={installingManager}
                  onClick={() => setInstallManagerModalOpen(true)}
                  className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-2xs transition-colors disabled:opacity-60"
                >
                  {installingManager ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <Wrench className="w-3.5 h-3.5" />
                  )}
                  {installingManager ? "正在安装..." : "一键安装管理器"}
                </button>
              )}
            </div>
          ) : (
            <div className="space-y-2.5 text-xs">
              {overview.providers.map((p) => (
                <div
                  key={p.id}
                  className="rounded-xl border border-slate-200/70 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 p-3 space-y-1"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span
                      className={clsx(
                        "px-2 py-0.5 rounded border text-[11px] font-medium",
                        providerBadgeStyle(p.kind),
                      )}
                    >
                      {p.displayName}
                    </span>
                    {p.isPrimary && (
                      <span className="inline-flex items-center gap-1 text-[11px] text-emerald-600 dark:text-emerald-400 font-medium">
                        <CheckCircle2 className="w-3 h-3" />
                        主管理器
                      </span>
                    )}
                    <span className="text-slate-500">
                      已发现 {p.versionCount} 个版本
                    </span>
                  </div>
                  <p className="font-mono text-[11px] text-slate-600 dark:text-slate-400 break-all">
                    根目录：{p.rootDir}
                  </p>
                  {p.executablePath && (
                    <p className="font-mono text-[11px] text-slate-500 break-all">
                      执行入口：{p.executablePath}
                    </p>
                  )}
                  {p.notes.map((n, i) => (
                    <p key={i} className="text-[11px] text-amber-600 dark:text-amber-400">
                      注：{n}
                    </p>
                  ))}
                </div>
              ))}
            </div>
          )
        ) : (
          <p className="text-xs text-slate-400">暂无诊断数据</p>
        )}
      </section>
    </div>
  );
}
