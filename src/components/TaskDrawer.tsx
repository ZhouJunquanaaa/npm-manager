import { useEffect, useRef } from "react";
import {
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  Loader2,
  Square,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import clsx from "clsx";
import { api } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";

export function TaskDrawer() {
  const tasks = useAppStore((s) => s.tasks);
  const activeTaskId = useAppStore((s) => s.activeTaskId);
  const drawerOpen = useAppStore((s) => s.drawerOpen);
  const setDrawerOpen = useAppStore((s) => s.setDrawerOpen);
  const setActiveTaskId = useAppStore((s) => s.setActiveTaskId);
  const clearCompletedTasks = useAppStore((s) => s.clearCompletedTasks);
  const pushToast = useAppStore((s) => s.pushToast);

  const logEndRef = useRef<HTMLDivElement>(null);

  const activeTask =
    tasks.find((t) => t.id === activeTaskId) ?? tasks[0] ?? null;
  const runningCount = tasks.filter((t) => t.status === "running").length;

  useEffect(() => {
    if (drawerOpen) {
      logEndRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [drawerOpen, activeTask?.logs.length]);

  const handleCancel = async (taskId: string) => {
    await api.cancelTask(taskId);
  };

  const handleCopyLogs = async () => {
    if (!activeTask) return;
    const text = activeTask.logs.map((l) => l.line).join("\n");
    await navigator.clipboard.writeText(text);
    pushToast({ kind: "info", title: "日志已复制到剪贴板" });
  };

  return (
    <div className="shrink-0 border-t border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900">
      {/* Status bar header */}
      <div
        onClick={() => setDrawerOpen(!drawerOpen)}
        className="h-10 px-4 flex items-center justify-between gap-3 cursor-pointer hover:bg-slate-50 dark:hover:bg-slate-800/50 transition-colors select-none"
      >
        <div className="flex items-center gap-2.5 min-w-0">
          <Terminal className="w-4 h-4 text-slate-500 dark:text-slate-400 shrink-0" />
          <span className="text-xs font-medium text-slate-700 dark:text-slate-200 shrink-0">
            任务中心
          </span>
          {runningCount > 0 ? (
            <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[11px] font-medium bg-emerald-500/15 text-emerald-700 dark:text-emerald-300">
              <Loader2 className="w-3 h-3 animate-spin" />
              {runningCount} 个任务运行中
            </span>
          ) : tasks.length > 0 ? (
            <span className="text-xs text-slate-500 dark:text-slate-400 truncate">
              最近：{activeTask?.title}
            </span>
          ) : (
            <span className="text-xs text-slate-400 dark:text-slate-500">
              空闲 · 暂无执行记录
            </span>
          )}

          {activeTask?.status === "running" && activeTask.progress && (
            <div className="hidden sm:flex items-center gap-2 ml-2">
              <div className="w-28 h-1.5 rounded-full bg-slate-200 dark:bg-slate-700 overflow-hidden">
                <div
                  className="h-full bg-emerald-500 transition-all duration-300"
                  style={{
                    width: `${Math.round(
                      (activeTask.progress.completed /
                        Math.max(1, activeTask.progress.total)) *
                        100,
                    )}%`,
                  }}
                />
              </div>
              <span className="text-[11px] font-mono text-slate-500 dark:text-slate-400">
                {activeTask.progress.completed}/{activeTask.progress.total}
              </span>
            </div>
          )}
        </div>

        <div className="flex items-center gap-2 shrink-0">
          {activeTask?.status === "running" && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                void handleCancel(activeTask.id);
              }}
              className="inline-flex items-center gap-1 px-2 py-1 rounded text-[11px] font-medium text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 transition-colors"
            >
              <Square className="w-3 h-3 fill-current" />
              取消
            </button>
          )}
          {drawerOpen ? (
            <ChevronDown className="w-4 h-4 text-slate-400" />
          ) : (
            <ChevronUp className="w-4 h-4 text-slate-400" />
          )}
        </div>
      </div>

      {/* Expanded Drawer */}
      {drawerOpen && (
        <div className="h-64 border-t border-slate-200/80 dark:border-slate-800 flex">
          {/* Task list column */}
          <div className="w-64 shrink-0 border-r border-slate-200/80 dark:border-slate-800 flex flex-col bg-slate-50/70 dark:bg-slate-950/50">
            <div className="px-3 py-2 flex items-center justify-between border-b border-slate-200/70 dark:border-slate-800/80">
              <span className="text-[11px] font-medium text-slate-500 dark:text-slate-400">
                任务记录 ({tasks.length})
              </span>
              {tasks.some((t) => t.status !== "running") && (
                <button
                  type="button"
                  onClick={clearCompletedTasks}
                  className="text-[11px] text-slate-500 hover:text-slate-800 dark:hover:text-slate-200 flex items-center gap-1"
                >
                  <Trash2 className="w-3 h-3" />
                  清空已完成
                </button>
              )}
            </div>
            <div className="flex-1 overflow-y-auto p-1.5 space-y-1">
              {tasks.length === 0 ? (
                <p className="text-xs text-slate-400 text-center py-8">
                  暂无任务日志
                </p>
              ) : (
                tasks.map((task) => {
                  const selected = task.id === activeTask?.id;
                  return (
                    <button
                      key={task.id}
                      type="button"
                      onClick={() => setActiveTaskId(task.id)}
                      className={clsx(
                        "w-full text-left px-2.5 py-2 rounded-lg text-xs transition-colors flex items-start gap-2",
                        selected
                          ? "bg-white dark:bg-slate-800 shadow-xs border border-slate-200/80 dark:border-slate-700"
                          : "hover:bg-slate-200/50 dark:hover:bg-slate-800/40",
                      )}
                    >
                      <span className="mt-0.5 shrink-0">
                        {task.status === "running" && (
                          <Loader2 className="w-3.5 h-3.5 text-emerald-500 animate-spin" />
                        )}
                        {task.status === "completed" && (
                          <CheckCircle2 className="w-3.5 h-3.5 text-emerald-500" />
                        )}
                        {task.status === "failed" && (
                          <XCircle className="w-3.5 h-3.5 text-rose-500" />
                        )}
                        {task.status === "cancelled" && (
                          <Square className="w-3.5 h-3.5 text-amber-500" />
                        )}
                      </span>
                      <div className="min-w-0 flex-1">
                        <p className="font-medium text-slate-800 dark:text-slate-100 truncate">
                          {task.title}
                        </p>
                        <p className="text-[10px] text-slate-400 mt-0.5 truncate">
                          {task.resultMessage ??
                            task.error?.message ??
                            (task.status === "running"
                              ? task.progress?.label ?? "正在执行..."
                              : task.status === "cancelled"
                                ? "已取消"
                                : "")}
                        </p>
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          {/* Live terminal logs */}
          <div className="flex-1 flex flex-col min-w-0 bg-slate-50/80 dark:bg-slate-900/95 text-slate-700 dark:text-slate-300">
            <div className="px-3.5 py-2 border-b border-slate-200/80 dark:border-slate-800 bg-white/85 dark:bg-slate-900 flex items-center justify-between text-[11px] text-slate-500 dark:text-slate-400">
              <span className="truncate font-medium text-slate-700 dark:text-slate-200">
                {activeTask ? activeTask.title : "实时输出"}
              </span>
              <div className="flex items-center gap-1.5">
                {activeTask?.status === "running" && (
                  <button
                    type="button"
                    onClick={() => void handleCancel(activeTask.id)}
                    className="px-2 py-0.5 rounded-md bg-rose-500/12 text-rose-600 dark:text-rose-300 hover:bg-rose-500/20 font-medium transition-colors"
                  >
                    终止任务
                  </button>
                )}
                {activeTask && activeTask.logs.length > 0 && (
                  <button
                    type="button"
                    onClick={() => void handleCopyLogs()}
                    className="flex items-center gap-1 px-2 py-0.5 rounded-md hover:bg-slate-200/70 dark:hover:bg-slate-800 text-slate-600 dark:text-slate-300 transition-colors"
                  >
                    <Copy className="w-3 h-3" />
                    复制日志
                  </button>
                )}
              </div>
            </div>
            <div className="flex-1 overflow-y-auto px-3.5 py-2.5 font-mono text-[11.5px] leading-relaxed space-y-0.5">
              {activeTask && activeTask.logs.length > 0 ? (
                activeTask.logs.map((entry, idx) => (
                  <div
                    key={idx}
                    className={clsx(
                      "whitespace-pre-wrap break-all px-1.5 -mx-1.5 py-0.2 rounded hover:bg-slate-200/45 dark:hover:bg-slate-800/45",
                      entry.stream === "system" &&
                        "text-emerald-700 dark:text-emerald-400 font-medium",
                      entry.stream === "stderr" &&
                        "text-rose-600 dark:text-amber-300",
                      entry.stream === "stdout" &&
                        "text-slate-700 dark:text-slate-300",
                    )}
                  >
                    {entry.line}
                  </div>
                ))
              ) : (
                <div className="text-slate-400 dark:text-slate-500">
                  {activeTask ? "等待命令输出..." : "选择左侧任务以查看输出日志。"}
                </div>
              )}
              {activeTask?.error && (
                <div className="mt-2 p-2.5 rounded-lg bg-rose-50 dark:bg-rose-950/50 border border-rose-200 dark:border-rose-800/70 text-rose-800 dark:text-rose-200">
                  <p className="font-semibold">{activeTask.error.message}</p>
                  {activeTask.error.hint && (
                    <p className="text-rose-700/80 dark:text-rose-300/80 mt-1">
                      {activeTask.error.hint}
                    </p>
                  )}
                </div>
              )}
              <div ref={logEndRef} />
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
