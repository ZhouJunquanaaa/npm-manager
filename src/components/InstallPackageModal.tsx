import { useState } from "react";
import { Loader2, PackagePlus, X } from "lucide-react";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type { NodeVersion } from "../types";

interface InstallPackageModalProps {
  version: NodeVersion | null;
  onClose: () => void;
}

export function InstallPackageModal({
  version,
  onClose,
}: InstallPackageModalProps) {
  const config = useAppStore((s) => s.config);
  const pushToast = useAppStore((s) => s.pushToast);

  const [input, setInput] = useState("");
  const [submitting, setSubmitting] = useState(false);

  if (!version) return null;

  const handleInstall = async () => {
    const specs = input
      .split(/[\s,]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (specs.length === 0) return;

    setSubmitting(true);
    try {
      await api.installGlobalPackages(version.id, specs, config.npmRegistry);
      setInput("");
      onClose();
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
      <div className="w-full max-w-md rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl overflow-hidden">
        <div className="px-5 py-4 border-b border-slate-200/80 dark:border-slate-800 flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 flex items-center justify-center">
              <PackagePlus className="w-4 h-4" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
                安装全局 npm 包
              </h3>
              <p className="text-[11px] text-slate-500">
                目标环境：Node {version.version} ({version.providerId})
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-md text-slate-400 hover:text-slate-600 dark:hover:text-slate-200"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 space-y-3">
          <label className="block text-xs font-medium text-slate-700 dark:text-slate-300">
            包名（多个包用空格或逗号分隔）
          </label>
          <input
            type="text"
            autoFocus
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void handleInstall();
            }}
            placeholder="例如：typescript pnpm @anthropic-ai/claude-code"
            className="w-full px-3 py-2 rounded-lg text-sm font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100 focus:outline-none focus:ring-2 focus:ring-emerald-500/40 focus:border-emerald-500"
          />
          <p className="text-[11px] text-slate-500 dark:text-slate-400">
            支持指定版本号，如 <code className="font-mono">tsx@latest</code> 或{" "}
            <code className="font-mono">eslint@9.0.0</code>。命令将严格在 Node{" "}
            {version.version} 隔离环境中执行。
          </p>
        </div>

        <div className="px-5 py-3.5 bg-slate-50 dark:bg-slate-950/50 border-t border-slate-200/80 dark:border-slate-800 flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            disabled={submitting}
            className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800 transition-colors"
          >
            取消
          </button>
          <button
            type="button"
            onClick={() => void handleInstall()}
            disabled={submitting || !input.trim()}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-medium bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs transition-colors disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <PackagePlus className="w-3.5 h-3.5" />
            )}
            开始安装
          </button>
        </div>
      </div>
    </div>
  );
}
