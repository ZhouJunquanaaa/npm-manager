import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  Loader2,
  ShieldAlert,
  Sparkles,
  Wrench,
  X,
} from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type { ManagerInstallerKind, ManagerInstallerOption } from "../types";

export function InstallManagerModal() {
  const open = useAppStore((s) => s.installManagerModalOpen);
  const setOpen = useAppStore((s) => s.setInstallManagerModalOpen);
  const overview = useAppStore((s) => s.overview);
  const tasks = useAppStore((s) => s.tasks);
  const pushToast = useAppStore((s) => s.pushToast);

  const [options, setOptions] = useState<ManagerInstallerOption[]>([]);
  const [loading, setLoading] = useState(false);
  const [selected, setSelected] = useState<ManagerInstallerKind>("fnm");
  const [submitting, setSubmitting] = useState(false);

  const hasExistingProvider =
    (overview?.providers.length ?? 0) > 0 ||
    (overview?.versions.length ?? 0) > 0;
  const isInstalling = tasks.some(
    (t) => t.kind === "installManager" && t.status === "running",
  );

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    setLoading(true);
    void api
      .getManagerInstallerOptions()
      .then((list) => {
        if (cancelled) return;
        setOptions(list);
        const firstSupported =
          list.find((o) => o.recommended && o.supportedOnCurrentOs) ??
          list.find((o) => o.supportedOnCurrentOs);
        if (firstSupported) {
          setSelected(firstSupported.kind);
        }
      })
      .catch(() => {
        if (cancelled) return;
        const os = overview?.os ?? "macos";
        const isWin = os === "windows";
        setOptions([
          {
            kind: "fnm",
            displayName: "fnm",
            recommended: true,
            supportedOnCurrentOs: true,
            requiresElevation: false,
            summary:
              "Rust 编写的现代跨平台 Node 版本管理器，启动极速、无需管理员权限，完整支持多版本管理与镜像加速。",
            installPathHint: isWin
              ? "%LOCALAPPDATA%\\fnm\\fnm.exe"
              : "~/.local/share/fnm/fnm",
            note: "将自动配置 Shell 启动环境，安装后即可在应用内直接下载并切换任意 Node.js 版本。",
          },
          {
            kind: "nvm",
            displayName: isWin ? "nvm-windows" : "nvm",
            recommended: false,
            supportedOnCurrentOs: true,
            requiresElevation: isWin,
            summary: isWin
              ? "Windows 经典 Node 版本管理器（nvm-windows），通过系统符号链接切换全局 Node 版本。"
              : "生态最广泛的经典 Node 版本管理器（nvm），支持多版本共存、默认别名与国内镜像加速。",
            installPathHint: isWin ? "%LOCALAPPDATA%\\nvm" : "~/.nvm",
            note: isWin
              ? "安装过程可能弹出 Windows 管理员权限确认（UAC）。"
              : "安装至 ~/.nvm 并自动写入 Shell 配置。",
          },
          {
            kind: "brew",
            displayName: "Homebrew",
            recommended: false,
            supportedOnCurrentOs: !isWin,
            requiresElevation: true,
            summary:
              "macOS / Linux 系统级软件包管理器，按主版本 Formula（如 node@22）管理 Node。",
            installPathHint: isWin
              ? "仅支持 macOS / Linux"
              : os === "macos"
                ? "/opt/homebrew 或 /usr/local"
                : "/home/linuxbrew/.linuxbrew",
            note: isWin
              ? "Homebrew 不支持 Windows，请选择 fnm 或 nvm-windows。"
              : "安装需要系统管理员（sudo）密码确认，可能会打开系统终端引导授权。",
          },
        ]);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open, overview?.os]);

  if (!open) return null;

  const selectedOption = options.find((o) => o.kind === selected) ?? null;

  const handleInstall = async () => {
    if (!selectedOption || !selectedOption.supportedOnCurrentOs) return;
    if (hasExistingProvider || isInstalling) return;

    setSubmitting(true);
    try {
      await api.installNodeManager(selectedOption.kind);
      setOpen(false);
    } catch (err) {
      const parsed = parseError(err);
      pushToast({
        kind: "error",
        title: parsed.message,
        detail: parsed.hint,
      });
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 bg-slate-950/50 backdrop-blur-xs flex items-center justify-center p-4">
      <div className="w-full max-w-xl rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="px-5 py-4 border-b border-slate-200/80 dark:border-slate-800 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 flex items-center justify-center">
              <Wrench className="w-4 h-4" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
                一键安装 Node 版本管理器
              </h3>
              <p className="text-[11px] text-slate-500 dark:text-slate-400">
                仅限单选 · 安装完成后将自动隐藏入口以防多管理器冲突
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
        <div className="p-5 space-y-4 max-h-[70vh] overflow-y-auto">
          {/* Anti-conflict warning */}
          {hasExistingProvider ? (
            <div className="rounded-xl border border-rose-500/30 bg-rose-500/10 px-3.5 py-3 flex items-start gap-2.5 text-xs text-rose-700 dark:text-rose-300">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <span>
                当前已检测到本机存在 Node 环境或管理器（
                {overview?.providers.map((p) => p.displayName).join("、")}
                ）。为避免多管理器 PATH 冲突，已禁止重复安装。
              </span>
            </div>
          ) : (
            <div className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-3.5 py-3 flex items-start gap-2.5 text-xs text-amber-800 dark:text-amber-300">
              <ShieldAlert className="w-4 h-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400" />
              <div className="space-y-0.5 leading-relaxed">
                <p className="font-semibold">防冲突保护（仅允许安装一个）</p>
                <p>
                  本机未检测到系统默认 Node、nvm、fnm 或 Homebrew。请从下方
                  <b>任选一个</b>进行安装；安装成功后系统会自动锁定并隐藏此功能，避免多个管理器互相干扰环境变量。
                </p>
              </div>
            </div>
          )}

          {/* Radio option cards */}
          {loading && options.length === 0 ? (
            <div className="py-10 flex items-center justify-center gap-2 text-xs text-slate-500">
              <Loader2 className="w-4 h-4 animate-spin text-emerald-500" />
              正在加载可用的管理器列表...
            </div>
          ) : (
            <div className="space-y-2.5" role="radiogroup" aria-label="选择要安装的 Node 管理器">
              {options.map((opt) => {
                const isSelected = selected === opt.kind;
                const disabled =
                  !opt.supportedOnCurrentOs ||
                  hasExistingProvider ||
                  isInstalling ||
                  submitting;

                return (
                  <button
                    key={opt.kind}
                    type="button"
                    role="radio"
                    aria-checked={isSelected}
                    disabled={disabled}
                    onClick={() => setSelected(opt.kind)}
                    className={clsx(
                      "w-full text-left rounded-xl border p-3.5 transition-all flex items-start gap-3",
                      !opt.supportedOnCurrentOs
                        ? "border-slate-200/70 dark:border-slate-800 bg-slate-50/60 dark:bg-slate-950/40 opacity-55 cursor-not-allowed"
                        : isSelected
                          ? "border-emerald-500 bg-emerald-500/8 dark:bg-emerald-500/10 ring-1 ring-emerald-500/30"
                          : "border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 hover:border-slate-300 dark:hover:border-slate-700",
                    )}
                  >
                    {/* Radio dot */}
                    <div
                      className={clsx(
                        "mt-0.5 w-4 h-4 rounded-full border flex items-center justify-center shrink-0 transition-colors",
                        isSelected && opt.supportedOnCurrentOs
                          ? "border-emerald-600 bg-emerald-600"
                          : "border-slate-300 dark:border-slate-600",
                      )}
                    >
                      {isSelected && opt.supportedOnCurrentOs && (
                        <span className="w-1.5 h-1.5 rounded-full bg-white" />
                      )}
                    </div>

                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="text-sm font-semibold text-slate-900 dark:text-slate-100">
                          {opt.displayName}
                        </span>
                        {opt.recommended && opt.supportedOnCurrentOs && (
                          <span className="inline-flex items-center gap-0.5 text-[10px] font-semibold px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-700 dark:text-emerald-300 border border-emerald-500/25">
                            <Sparkles className="w-2.5 h-2.5" />
                            推荐
                          </span>
                        )}
                        {opt.requiresElevation && opt.supportedOnCurrentOs && (
                          <span className="text-[10px] font-medium px-1.5 py-0.5 rounded bg-amber-500/12 text-amber-700 dark:text-amber-300 border border-amber-500/25">
                            可能需要管理员权限
                          </span>
                        )}
                        {!opt.supportedOnCurrentOs && (
                          <span className="text-[10px] font-medium px-1.5 py-0.5 rounded bg-slate-200/80 dark:bg-slate-800 text-slate-500">
                            当前系统不支持
                          </span>
                        )}
                      </div>

                      <p className="text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
                        {opt.summary}
                      </p>

                      <p className="text-[11px] font-mono text-slate-500 dark:text-slate-400">
                        安装位置：{opt.installPathHint}
                      </p>

                      {opt.note && (
                        <p className="text-[11px] text-slate-500 dark:text-slate-400">
                          {opt.note}
                        </p>
                      )}
                    </div>

                    {isSelected && opt.supportedOnCurrentOs && (
                      <CheckCircle2 className="w-4 h-4 text-emerald-600 dark:text-emerald-400 shrink-0 mt-0.5" />
                    )}
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-5 py-3.5 bg-slate-50 dark:bg-slate-950/50 border-t border-slate-200/80 dark:border-slate-800 flex items-center justify-between gap-3">
          <span className="text-[11px] text-slate-500 dark:text-slate-400">
            安装日志与进度将实时显示在底部任务中心
          </span>
          <div className="flex items-center gap-2 shrink-0">
            <button
              type="button"
              disabled={submitting}
              onClick={() => setOpen(false)}
              className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
            >
              取消
            </button>
            <button
              type="button"
              disabled={
                submitting ||
                isInstalling ||
                hasExistingProvider ||
                !selectedOption ||
                !selectedOption.supportedOnCurrentOs
              }
              onClick={() => void handleInstall()}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-50"
            >
              {submitting || isInstalling ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Download className="w-3.5 h-3.5" />
              )}
              {isInstalling
                ? "正在安装中..."
                : selectedOption
                  ? `一键安装 ${selectedOption.displayName}`
                  : "开始安装"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
