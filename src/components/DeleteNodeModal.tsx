import { useEffect, useState } from "react";
import { AlertTriangle, ArrowLeftRight, Loader2, Trash2, X } from "lucide-react";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type { NodeVersion } from "../types";
import { formatBytes } from "../utils/format";

interface DeleteNodeModalProps {
  version: NodeVersion | null;
  onClose: () => void;
}

export function DeleteNodeModal({ version, onClose }: DeleteNodeModalProps) {
  const loadDiskSize = useAppStore((s) => s.loadDiskSize);
  const diskSizes = useAppStore((s) => s.diskSizes);
  const openMigrateForVersion = useAppStore((s) => s.openMigrateForVersion);
  const pushToast = useAppStore((s) => s.pushToast);

  const [loadingSize, setLoadingSize] = useState(false);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!version) return;
    if (diskSizes[version.id] === undefined) {
      setLoadingSize(true);
      void loadDiskSize(version.id).finally(() => setLoadingSize(false));
    }
  }, [version, diskSizes, loadDiskSize]);

  if (!version) return null;

  const size = diskSizes[version.id];

  const handleConfirmDelete = async () => {
    setSubmitting(true);
    try {
      await api.uninstallNodeVersion(version.id);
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
            <div className="w-8 h-8 rounded-lg bg-rose-500/12 text-rose-600 dark:text-rose-400 flex items-center justify-center">
              <AlertTriangle className="w-4 h-4" />
            </div>
            <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
              确认删除 Node {version.version}？
            </h3>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-md text-slate-400 hover:text-slate-600 dark:hover:text-slate-200"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 space-y-4">
          <div className="rounded-xl bg-slate-50 dark:bg-slate-950/70 border border-slate-200/80 dark:border-slate-800 p-3.5 text-xs space-y-2">
            <div className="flex justify-between">
              <span className="text-slate-500">版本号</span>
              <span className="font-mono font-semibold text-slate-900 dark:text-slate-100">
                {version.version} ({version.providerId})
              </span>
            </div>
            <div className="flex justify-between">
              <span className="text-slate-500">占用磁盘空间</span>
              <span className="font-mono text-slate-700 dark:text-slate-300">
                {loadingSize ? "计算中..." : formatBytes(size)}
              </span>
            </div>
            <div className="flex justify-between">
              <span className="text-slate-500">包含全局 npm 包</span>
              <span className="font-semibold text-slate-900 dark:text-slate-100">
                {version.packageCount} 个用户包
              </span>
            </div>
            <div className="pt-1 border-t border-slate-200/70 dark:border-slate-800">
              <p className="text-[11px] font-mono text-slate-400 break-all">
                {version.installDir}
              </p>
            </div>
          </div>

          {(version.isDefault || version.isActive) && (
            <div className="rounded-xl bg-amber-500/10 border border-amber-500/30 p-3 text-xs text-amber-800 dark:text-amber-300">
              注意：该版本是当前{version.isActive ? "正在使用" : "默认"}的 Node
              版本，卸载后建议立即将其他版本设为默认。
            </div>
          )}

          {version.packageCount > 0 && !version.isSharedGlobalPrefix && (
            <div className="rounded-xl bg-emerald-500/8 border border-emerald-500/25 p-3 flex items-center justify-between gap-3">
              <p className="text-xs text-emerald-800 dark:text-emerald-300">
                此版本下还有 <b>{version.packageCount}</b> 个全局包，删除前可以先迁移到其他版本。
              </p>
              <button
                type="button"
                onClick={() => {
                  onClose();
                  openMigrateForVersion(version.id);
                }}
                className="shrink-0 inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-medium bg-emerald-600 text-white hover:bg-emerald-700 transition-colors"
              >
                <ArrowLeftRight className="w-3.5 h-3.5" />
                先迁移
              </button>
            </div>
          )}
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
            onClick={() => void handleConfirmDelete()}
            disabled={submitting}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-medium bg-rose-600 hover:bg-rose-700 text-white shadow-xs transition-colors disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Trash2 className="w-3.5 h-3.5" />
            )}
            确认卸载
          </button>
        </div>
      </div>
    </div>
  );
}
