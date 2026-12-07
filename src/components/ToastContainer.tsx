import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";
import clsx from "clsx";
import { useAppStore } from "../store/useAppStore";

export function ToastContainer() {
  const toasts = useAppStore((s) => s.toasts);
  const dismissToast = useAppStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div className="fixed top-4 right-4 z-50 flex flex-col gap-2 w-80 pointer-events-none">
      {toasts.map((t) => (
        <div
          key={t.id}
          className={clsx(
            "pointer-events-auto rounded-xl border px-3.5 py-3 shadow-lg backdrop-blur-md flex items-start gap-2.5 transition-all",
            t.kind === "success" &&
              "bg-white/95 dark:bg-slate-900/95 border-emerald-500/30 text-slate-900 dark:text-slate-100",
            t.kind === "error" &&
              "bg-white/95 dark:bg-slate-900/95 border-rose-500/40 text-slate-900 dark:text-slate-100",
            t.kind === "info" &&
              "bg-white/95 dark:bg-slate-900/95 border-slate-300/80 dark:border-slate-700 text-slate-900 dark:text-slate-100",
          )}
        >
          <span className="mt-0.5 shrink-0">
            {t.kind === "success" && (
              <CheckCircle2 className="w-4 h-4 text-emerald-500" />
            )}
            {t.kind === "error" && (
              <AlertCircle className="w-4 h-4 text-rose-500" />
            )}
            {t.kind === "info" && <Info className="w-4 h-4 text-sky-500" />}
          </span>
          <div className="flex-1 min-w-0">
            <p className="text-xs font-semibold leading-snug">{t.title}</p>
            {t.detail && (
              <p className="text-[11px] text-slate-500 dark:text-slate-400 mt-0.5 leading-relaxed break-words">
                {t.detail}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={() => dismissToast(t.id)}
            className="p-0.5 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
