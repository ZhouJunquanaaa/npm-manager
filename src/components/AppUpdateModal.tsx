import {
  AlertCircle,
  ArrowRight,
  CheckCircle2,
  Download,
  ExternalLink,
  Loader2,
  RotateCw,
  ShieldCheck,
  Sparkles,
  Square,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";

export function AppUpdateModal() {
  const open = useAppStore((s) => s.appUpdateModalOpen);
  const setOpen = useAppStore((s) => s.setAppUpdateModalOpen);
  const appVersion = useAppStore((s) => s.appVersion);
  const appUpdate = useAppStore((s) => s.appUpdate);
  const appUpdateError = useAppStore((s) => s.appUpdateError);
  const tasks = useAppStore((s) => s.tasks);
  const startAppHotUpdate = useAppStore((s) => s.startAppHotUpdate);
  const restartForAppUpdate = useAppStore((s) => s.restartForAppUpdate);
  const restartingApp = useAppStore((s) => s.restartingApp);

  if (!open || !appUpdate?.hasUpdate) return null;

  const updateTask = tasks.find((t) => t.kind === "updateApp") ?? null;
  const isDownloading = updateTask?.status === "running";
  const progress = updateTask?.progress ?? null;
  const readyToRestart = appUpdate.readyToRestart;
  const isDesktop = isTauriRuntime();
  const canHotUpdate = appUpdate.hotUpdateSupported ?? isDesktop;
  const displayCurrent = appUpdate.currentVersion || appVersion || "0.1.9";
  const displayLatest = appUpdate.latestVersion ?? "最新版";

  const handleCancelDownload = async () => {
    if (updateTask && updateTask.status === "running") {
      await api.cancelTask(updateTask.id);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-slate-950/50 backdrop-blur-xs flex items-center justify-center p-4">
      <div className="w-full max-w-lg rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="px-5 py-4 border-b border-slate-200/80 dark:border-slate-800 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 flex items-center justify-center">
              <Sparkles className="w-4 h-4" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
                {readyToRestart ? "热更新已就绪" : "发现新版本"}
              </h3>
              <p className="text-[11px] text-slate-500 dark:text-slate-400">
                {canHotUpdate
                  ? isDesktop
                    ? "支持签名校验热更新，仅需重启应用，无需重新安装"
                    : "支持在线下载校验与原子热替换，重启服务一遍即可完成更新"
                  : "当前平台暂不支持一键热更新，可从 GitHub Releases 下载替换二进制"}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="p-1 rounded-md text-slate-400 hover:text-slate-600 dark:hover:text-slate-200"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Body */}
        <div className="p-5 space-y-4">
          {/* Version comparison badge */}
          <div className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 px-4 py-3 flex items-center justify-between gap-3">
            <div className="flex items-center gap-2.5 font-mono text-sm">
              <span className="px-2 py-0.5 rounded bg-slate-200/70 dark:bg-slate-800 text-slate-700 dark:text-slate-300">
                v{displayCurrent}
              </span>
              <ArrowRight className="w-4 h-4 text-slate-400" />
              <span className="px-2 py-0.5 rounded bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 font-semibold border border-emerald-500/30">
                v{displayLatest}
              </span>
            </div>
            <span className="inline-flex items-center gap-1 text-[11px] text-emerald-600 dark:text-emerald-400">
              <ShieldCheck className="w-3.5 h-3.5" />
              {isDesktop ? "Ed25519 签名验证" : "校验并原子热替换"}
            </span>
          </div>

          {/* Release notes */}
          {appUpdate.notes && (
            <div className="space-y-1.5">
              <p className="text-xs font-medium text-slate-600 dark:text-slate-300">
                更新说明
              </p>
              <div className="max-h-44 overflow-y-auto rounded-xl border border-slate-200/70 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-950/40 p-3 text-xs text-slate-700 dark:text-slate-300 whitespace-pre-wrap leading-relaxed">
                {appUpdate.notes}
              </div>
            </div>
          )}

          {/* Downloading progress */}
          {isDownloading && (
            <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/6 p-3.5 space-y-2">
              <div className="flex items-center justify-between text-xs">
                <span className="font-medium text-emerald-700 dark:text-emerald-300 flex items-center gap-1.5">
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  {progress?.label ?? "正在下载热更新包..."}
                </span>
                <span className="font-mono text-[11px] text-emerald-700 dark:text-emerald-300">
                  {progress
                    ? `${Math.round(
                        (progress.completed / Math.max(1, progress.total)) * 100,
                      )}%`
                    : "0%"}
                </span>
              </div>
              <div className="w-full h-2 rounded-full bg-slate-200 dark:bg-slate-800 overflow-hidden">
                <div
                  className="h-full bg-emerald-500 transition-all duration-300"
                  style={{
                    width: `${
                      progress
                        ? Math.round(
                            (progress.completed / Math.max(1, progress.total)) *
                              100,
                          )
                        : 4
                    }%`,
                  }}
                />
              </div>
            </div>
          )}

          {/* Ready to restart notice */}
          {readyToRestart && (
            <div className="rounded-xl border border-emerald-500/35 bg-emerald-500/10 p-3.5 flex items-start gap-2.5 text-xs text-emerald-800 dark:text-emerald-200">
              <CheckCircle2 className="w-4 h-4 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
              <div className="space-y-0.5 leading-relaxed">
                <p className="font-semibold">热更新已应用完成</p>
                <p>
                  新版本 v{displayLatest} 已完成本地替换，现在只需点击下方「立即重启生效」，
                  {isDesktop
                    ? "无需任何安装步骤。"
                    : "服务将原地重启并自动刷新页面。"}
                </p>
              </div>
            </div>
          )}

          {/* Error banner */}
          {appUpdateError && !isDownloading && !readyToRestart && (
            <div className="rounded-xl border border-rose-500/30 bg-rose-500/10 p-3 flex items-start gap-2 text-xs text-rose-700 dark:text-rose-300">
              <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
              <span className="break-words">{appUpdateError}</span>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-5 py-3.5 bg-slate-50 dark:bg-slate-950/50 border-t border-slate-200/80 dark:border-slate-800 flex items-center justify-end gap-2">
          {isDownloading ? (
            <>
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
              >
                后台继续下载
              </button>
              <button
                type="button"
                onClick={() => void handleCancelDownload()}
                className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-lg text-xs font-medium text-rose-600 dark:text-rose-400 hover:bg-rose-500/12"
              >
                <Square className="w-3 h-3 fill-current" />
                取消下载
              </button>
            </>
          ) : readyToRestart ? (
            <>
              <button
                type="button"
                disabled={restartingApp}
                onClick={() => setOpen(false)}
                className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800 disabled:opacity-50"
              >
                稍后手动重启
              </button>
              <button
                type="button"
                disabled={restartingApp}
                onClick={() => void restartForAppUpdate()}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-60"
              >
                {restartingApp ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <RotateCw className="w-3.5 h-3.5" />
                )}
                {restartingApp ? "正在重启服务..." : "立即重启生效"}
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                onClick={() => setOpen(false)}
                className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
              >
                稍后再说
              </button>
              {canHotUpdate ? (
                <button
                  type="button"
                  onClick={() => void startAppHotUpdate()}
                  className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors"
                >
                  <Download className="w-3.5 h-3.5" />
                  立即热更新
                </button>
              ) : (
                <a
                  href="https://github.com/ZhouJunquanaaa/npm-manager/releases/latest"
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors"
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  前往 GitHub Releases 下载
                </a>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
