import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowLeftRight,
  ArrowRight,
  CheckCircle2,
  Copy,
  Link2,
  Loader2,
  Play,
  RotateCcw,
  Scissors,
  Shield,
  XCircle,
} from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type {
  MigrationMode,
  MigrationPlan,
  MigrationVersionStrategy,
} from "../types";
import { NPM_REGISTRY_PRESETS } from "../utils/format";

export function MigratePage() {
  const overview = useAppStore((s) => s.overview);
  const config = useAppStore((s) => s.config);
  const migrationPrefill = useAppStore((s) => s.migrationPrefill);
  const clearMigrationPrefill = useAppStore((s) => s.clearMigrationPrefill);
  const tasks = useAppStore((s) => s.tasks);
  const pushToast = useAppStore((s) => s.pushToast);

  const versions = useMemo(() => overview?.versions ?? [], [overview]);

  const [sourceId, setSourceId] = useState<string>("");
  const [targetId, setTargetId] = useState<string>("");
  const [strategy, setStrategy] = useState<MigrationVersionStrategy>(
    config.defaultMigrationStrategy,
  );
  const [mode, setMode] = useState<MigrationMode>(
    config.defaultMigrationMode ?? "copy",
  );
  const [registry, setRegistry] = useState<string>(config.npmRegistry ?? "");
  const [plan, setPlan] = useState<MigrationPlan | null>(null);
  const [loadingPlan, setLoadingPlan] = useState(false);
  const [selectedNames, setSelectedNames] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [currentTaskId, setCurrentTaskId] = useState<string | null>(null);

  // Consume one-shot navigation prefill (e.g. from "迁移包" button) and clear it
  // so subsequent manual changes to source/target are never reverted.
  useEffect(() => {
    if (versions.length === 0 || !migrationPrefill) return;
    if (
      migrationPrefill.sourceId &&
      versions.some((v) => v.id === migrationPrefill.sourceId)
    ) {
      setSourceId(migrationPrefill.sourceId);
      if (
        migrationPrefill.targetId &&
        versions.some((v) => v.id === migrationPrefill.targetId)
      ) {
        setTargetId(migrationPrefill.targetId);
      } else {
        const alt = versions.find((v) => v.id !== migrationPrefill.sourceId);
        if (alt) setTargetId(alt.id);
      }
    } else if (
      migrationPrefill.targetId &&
      versions.some((v) => v.id === migrationPrefill.targetId)
    ) {
      setTargetId(migrationPrefill.targetId);
      const alt = versions.find((v) => v.id !== migrationPrefill.targetId);
      if (alt) setSourceId(alt.id);
    }
    setCurrentTaskId(null);
    clearMigrationPrefill();
  }, [versions, migrationPrefill, clearMigrationPrefill]);

  // Initialize defaults only when sourceId or targetId is unset or no longer exists
  useEffect(() => {
    if (versions.length === 0 || migrationPrefill) return;

    let nextSource = sourceId;
    if (!nextSource || !versions.some((v) => v.id === nextSource)) {
      const defaultSrc =
        versions.find((v) => v.packageCount > 0 && !v.isActive) ??
        versions.find((v) => v.packageCount > 0) ??
        versions[versions.length - 1];
      nextSource = defaultSrc.id;
      setSourceId(nextSource);
    }

    if (!targetId || !versions.some((v) => v.id === targetId)) {
      const defaultDst =
        versions.find((v) => v.isActive && v.id !== nextSource) ??
        versions.find((v) => v.id !== nextSource) ??
        versions[0];
      setTargetId(defaultDst.id);
    }
  }, [versions, migrationPrefill, sourceId, targetId]);

  const handleSourceChange = (nextSource: string) => {
    setCurrentTaskId(null);
    if (nextSource === targetId && sourceId && sourceId !== nextSource) {
      // Auto-swap when picking the version currently selected as target
      setTargetId(sourceId);
    }
    setSourceId(nextSource);
  };

  const handleTargetChange = (nextTarget: string) => {
    setCurrentTaskId(null);
    if (nextTarget === sourceId && targetId && targetId !== nextTarget) {
      // Auto-swap when picking the version currently selected as source
      setSourceId(targetId);
    }
    setTargetId(nextTarget);
  };

  const handleSwapVersions = () => {
    if (!sourceId || !targetId || sourceId === targetId) return;
    setCurrentTaskId(null);
    setSourceId(targetId);
    setTargetId(sourceId);
  };

  // Fetch diff plan whenever source or target changes
  useEffect(() => {
    if (!sourceId || !targetId) {
      setPlan(null);
      return;
    }
    let cancelled = false;
    setLoadingPlan(true);
    api
      .planMigration(sourceId, targetId)
      .then((res) => {
        if (cancelled) return;
        setPlan(res);
        setSelectedNames(
          res.items
            .filter((item) => item.recommendedSelected)
            .map((item) => item.name),
        );
      })
      .catch((err) => {
        if (cancelled) return;
        const parsed = parseError(err);
        pushToast({
          kind: "error",
          title: "生成迁移计划失败",
          detail: parsed.message,
        });
      })
      .finally(() => {
        if (!cancelled) setLoadingPlan(false);
      });
    return () => {
      cancelled = true;
    };
  }, [sourceId, targetId, pushToast]);

  const activeTask = useMemo(
    () => tasks.find((t) => t.id === currentTaskId) ?? null,
    [tasks, currentTaskId],
  );

  // Refresh plan once migration task finishes
  useEffect(() => {
    if (
      activeTask &&
      (activeTask.status === "completed" || activeTask.status === "cancelled") &&
      sourceId &&
      targetId
    ) {
      void api.planMigration(sourceId, targetId).then(setPlan).catch(() => {});
    }
  }, [activeTask?.status, sourceId, targetId]);

  const toggleItem = (name: string) => {
    setSelectedNames((prev) =>
      prev.includes(name) ? prev.filter((n) => n !== name) : [...prev, name],
    );
  };

  const selectRecommended = () => {
    if (!plan) return;
    setSelectedNames(
      plan.items.filter((i) => i.recommendedSelected).map((i) => i.name),
    );
  };

  const selectAllUser = () => {
    if (!plan) return;
    setSelectedNames(
      plan.items
        .filter((i) => !i.isBuiltin && !i.isSymlink)
        .map((i) => i.name),
    );
  };

  const runMigration = async (pkgNames: string[]) => {
    if (!plan || pkgNames.length === 0) return;
    const packages = plan.items
      .filter((i) => pkgNames.includes(i.name))
      .map((i) => ({ name: i.name, sourceVersion: i.sourceVersion }));

    if (packages.length === 0) return;

    setSubmitting(true);
    try {
      const summary = await api.startMigration({
        sourceVersionId: sourceId,
        targetVersionId: targetId,
        packages,
        strategy,
        mode,
        registry: registry.trim() ? registry.trim() : null,
      });
      setCurrentTaskId(summary.id);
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

  const canStart =
    Boolean(plan) &&
    sourceId !== targetId &&
    selectedNames.length > 0 &&
    !(plan?.warnings.some((w) => w.includes("共享同一个")) ?? false) &&
    !submitting &&
    activeTask?.status !== "running";

  const failedItems = activeTask?.migrationReport?.failed ?? [];

  return (
    <div className="h-full overflow-y-auto p-6 space-y-5">
      {/* Header */}
      <div>
        <h2 className="text-xl font-bold tracking-tight text-slate-900 dark:text-slate-100">
          一键迁移全局 npm 包
        </h2>
        <p className="text-xs text-slate-500 dark:text-slate-400 mt-1">
          将旧 Node 版本的全局 npm 包迁移到新版本（支持跨来源，如从系统 Node / Brew 迁移到 nvm / fnm），逐包隔离容错执行
        </p>
      </div>

      {versions.length < 2 ? (
        <div className="rounded-2xl border border-dashed border-slate-300 dark:border-slate-700 p-10 text-center text-sm text-slate-500 dark:text-slate-400">
          当前仅检测到 {versions.length} 个 Node 版本。请先在“获取与安装”中安装一个新版本，即可在此进行跨版本全局包迁移。
        </div>
      ) : (
        <>
          {/* Source -> Target configuration card */}
          <div className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 p-5 space-y-4">
            <div className="grid grid-cols-1 md:grid-cols-[1fr_auto_1fr] items-center gap-3">
              <div className="space-y-1.5">
                <label className="text-xs font-semibold text-slate-600 dark:text-slate-300">
                  源 Node 版本（迁出）
                </label>
                <select
                  value={sourceId}
                  onChange={(e) => handleSourceChange(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
                >
                  {versions.map((v) => (
                    <option key={v.id} value={v.id}>
                      {v.version} ({v.providerId}) · {v.packageCount} 个用户包
                      {v.isActive ? " [活跃]" : ""}
                    </option>
                  ))}
                </select>
              </div>

              <div className="flex justify-center pt-4">
                <button
                  type="button"
                  onClick={handleSwapVersions}
                  title="点击互换源版本与目标版本"
                  className="group w-9 h-9 rounded-full bg-emerald-500/12 hover:bg-emerald-500/22 text-emerald-600 dark:text-emerald-400 flex items-center justify-center transition-colors cursor-pointer"
                >
                  <ArrowRight className="w-4 h-4 group-hover:hidden" />
                  <ArrowLeftRight className="w-4 h-4 hidden group-hover:block" />
                </button>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-semibold text-slate-600 dark:text-slate-300">
                  目标 Node 版本（迁入）
                </label>
                <select
                  value={targetId}
                  onChange={(e) => handleTargetChange(e.target.value)}
                  className="w-full px-3 py-2 rounded-xl text-xs font-mono bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
                >
                  {versions.map((v) => (
                    <option key={v.id} value={v.id}>
                      {v.version} ({v.providerId}) · {v.packageCount} 个用户包
                      {v.isActive ? " [活跃]" : ""}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <div className="pt-3 border-t border-slate-200/70 dark:border-slate-800 grid grid-cols-1 lg:grid-cols-3 gap-4">
              <div className="space-y-1.5">
                <label className="text-xs font-medium text-slate-600 dark:text-slate-300">
                  迁移方式（复制 / 剪切）
                </label>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setMode("copy")}
                    className={clsx(
                      "flex-1 px-3 py-2 rounded-lg text-xs font-medium border text-left transition-colors",
                      mode === "copy"
                        ? "border-emerald-500 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                        : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                    )}
                  >
                    <div className="flex items-center gap-1.5">
                      <Copy className="w-3.5 h-3.5" />
                      复制
                    </div>
                    <div className="text-[10px] opacity-75 mt-0.5">
                      保留源版本原包
                    </div>
                  </button>
                  <button
                    type="button"
                    onClick={() => setMode("move")}
                    className={clsx(
                      "flex-1 px-3 py-2 rounded-lg text-xs font-medium border text-left transition-colors",
                      mode === "move"
                        ? "border-amber-500 bg-amber-500/12 text-amber-800 dark:text-amber-300"
                        : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                    )}
                  >
                    <div className="flex items-center gap-1.5">
                      <Scissors className="w-3.5 h-3.5" />
                      剪切
                    </div>
                    <div className="text-[10px] opacity-75 mt-0.5">
                      成功后卸载源包
                    </div>
                  </button>
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-medium text-slate-600 dark:text-slate-300">
                  迁移版本策略
                </label>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setStrategy("latest")}
                    className={clsx(
                      "flex-1 px-3 py-2 rounded-lg text-xs font-medium border text-left transition-colors",
                      strategy === "latest"
                        ? "border-emerald-500 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                        : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                    )}
                  >
                    <div>最新版 (@latest)</div>
                    <div className="text-[10px] opacity-75 mt-0.5">
                      推荐 · 避免 ABI 冲突
                    </div>
                  </button>
                  <button
                    type="button"
                    onClick={() => setStrategy("exact")}
                    className={clsx(
                      "flex-1 px-3 py-2 rounded-lg text-xs font-medium border text-left transition-colors",
                      strategy === "exact"
                        ? "border-emerald-500 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                        : "border-slate-200 dark:border-slate-700 text-slate-600 dark:text-slate-400 hover:bg-slate-50 dark:hover:bg-slate-800",
                    )}
                  >
                    <div>锁定原版 (@x.y.z)</div>
                    <div className="text-[10px] opacity-75 mt-0.5">
                      与源环境严格一致
                    </div>
                  </button>
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-medium text-slate-600 dark:text-slate-300">
                  本次迁移 npm Registry
                </label>
                <select
                  value={registry}
                  onChange={(e) => setRegistry(e.target.value)}
                  className="w-full px-3 py-2.5 rounded-lg text-xs bg-slate-50 dark:bg-slate-950 border border-slate-300 dark:border-slate-700 text-slate-900 dark:text-slate-100"
                >
                  {NPM_REGISTRY_PRESETS.map((p) => (
                    <option key={p.label} value={p.url}>
                      {p.label} {p.url ? `(${p.url})` : ""}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            {mode === "move" && (
              <div className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-3.5 py-2.5 flex items-center gap-2 text-xs text-amber-800 dark:text-amber-300">
                <Scissors className="w-4 h-4 shrink-0" />
                <span>
                  <b>剪切模式已开启：</b>
                  将逐包先在目标 Node 版本安装，<b>确认安装成功后</b>
                  再自动从源 Node 版本卸载；若某个包安装失败，源版本中的原包会被完整保留。
                </span>
              </div>
            )}
          </div>

          {/* Warnings */}
          {plan && plan.warnings.length > 0 && (
            <div className="space-y-2">
              {plan.warnings.map((w, idx) => (
                <div
                  key={idx}
                  className="rounded-xl border border-amber-500/30 bg-amber-500/10 px-4 py-3 flex items-center gap-2 text-xs text-amber-800 dark:text-amber-300"
                >
                  <AlertTriangle className="w-4 h-4 shrink-0" />
                  <span>{w}</span>
                </div>
              ))}
            </div>
          )}

          {/* Retry banner if last migration had failures */}
          {failedItems.length > 0 && activeTask?.status !== "running" && (
            <div className="rounded-xl border border-rose-500/35 bg-rose-500/10 px-4 py-3 flex flex-wrap items-center justify-between gap-3">
              <div className="text-xs text-rose-800 dark:text-rose-200">
                上次迁移有 <b>{failedItems.length}</b> 个包失败（
                {failedItems.map((f) => f.name).join("、")}），你可以直接一键重试。
              </div>
              <button
                type="button"
                onClick={() => void runMigration(failedItems.map((f) => f.name))}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium bg-rose-600 hover:bg-rose-700 text-white"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                重试失败的 {failedItems.length} 个包
              </button>
            </div>
          )}

          {/* Migration diff table */}
          <div className="rounded-2xl border border-slate-200/85 dark:border-slate-800 bg-white dark:bg-slate-900 overflow-hidden">
            <div className="px-4 py-3 border-b border-slate-200/80 dark:border-slate-800 flex flex-wrap items-center justify-between gap-2 bg-slate-50/70 dark:bg-slate-950/40">
              <div className="flex items-center gap-2 text-xs">
                <span className="font-semibold text-slate-800 dark:text-slate-100">
                  待迁移差异清单
                </span>
                <span className="text-slate-500">
                  （已勾选 <b>{selectedNames.length}</b> / {plan?.items.length ?? 0}）
                </span>
              </div>
              <div className="flex items-center gap-2 text-xs">
                <button
                  type="button"
                  onClick={selectRecommended}
                  className="px-2.5 py-1 rounded-md text-slate-600 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
                >
                  仅选推荐项
                </button>
                <button
                  type="button"
                  onClick={selectAllUser}
                  className="px-2.5 py-1 rounded-md text-slate-600 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
                >
                  全选用户包
                </button>
                <button
                  type="button"
                  onClick={() => setSelectedNames([])}
                  className="px-2.5 py-1 rounded-md text-slate-600 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
                >
                  清空
                </button>
              </div>
            </div>

            {loadingPlan ? (
              <div className="py-12 flex items-center justify-center gap-2 text-xs text-slate-400">
                <Loader2 className="w-4 h-4 animate-spin text-emerald-500" />
                正在对比两个版本的全局 npm 包...
              </div>
            ) : !plan || plan.items.length === 0 ? (
              <div className="py-12 text-center text-xs text-slate-400">
                源 Node 版本下没有可迁移的全局 npm 包
              </div>
            ) : (
              <table className="w-full text-left border-collapse">
                <thead>
                  <tr className="border-b border-slate-200/70 dark:border-slate-800 text-[11px] font-semibold text-slate-500 dark:text-slate-400">
                    <th className="py-2.5 pl-4 pr-2 w-10" />
                    <th className="py-2.5 px-3">包名</th>
                    <th className="py-2.5 px-3 w-32">源版本</th>
                    <th className="py-2.5 px-3">目标状态 / 建议</th>
                    <th className="py-2.5 pl-3 pr-4 w-36 text-right">执行状态</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-200/60 dark:divide-slate-800/70 text-xs">
                  {plan.items.map((item) => {
                    const checked = selectedNames.includes(item.name);
                    const liveState = activeTask?.migrationItems[item.name];
                    return (
                      <tr
                        key={item.name}
                        className={clsx(
                          "transition-colors",
                          item.isBuiltin
                            ? "opacity-55 bg-slate-50/40 dark:bg-slate-950/20"
                            : "hover:bg-slate-50/80 dark:hover:bg-slate-800/35",
                        )}
                      >
                        <td className="py-2.5 pl-4 pr-2">
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={item.isBuiltin}
                            onChange={() => toggleItem(item.name)}
                            className="rounded border-slate-300 text-emerald-600 focus:ring-emerald-500 disabled:opacity-40"
                          />
                        </td>
                        <td className="py-2.5 px-3">
                          <div className="flex items-center gap-1.5">
                            <span className="font-mono font-semibold text-slate-900 dark:text-slate-100">
                              {item.name}
                            </span>
                            {item.isBuiltin && (
                              <span className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.2 rounded bg-slate-200 dark:bg-slate-800 text-slate-500">
                                <Shield className="w-2.5 h-2.5" />
                                内置
                              </span>
                            )}
                            {item.isSymlink && (
                              <span className="inline-flex items-center gap-0.5 text-[10px] px-1.5 py-0.2 rounded bg-purple-500/12 text-purple-600 dark:text-purple-300">
                                <Link2 className="w-2.5 h-2.5" />
                                Linked
                              </span>
                            )}
                          </div>
                        </td>
                        <td className="py-2.5 px-3 font-mono text-slate-600 dark:text-slate-300">
                          v{item.sourceVersion}
                        </td>
                        <td className="py-2.5 px-3">
                          {item.skipReason ? (
                            <span className="text-[11px] text-slate-500 dark:text-slate-400">
                              {item.skipReason}
                            </span>
                          ) : (
                            <span className="text-[11px] text-emerald-600 dark:text-emerald-400 font-medium">
                              目标未安装 · 推荐迁移
                            </span>
                          )}
                        </td>
                        <td className="py-2.5 pl-3 pr-4 text-right">
                          {liveState ? (
                            <span
                              title={liveState.error ?? undefined}
                              className={clsx(
                                "inline-flex items-center gap-1 text-[11px] font-medium",
                                (liveState.status === "installing" ||
                                  liveState.status === "removingSource") &&
                                  "text-sky-600 dark:text-sky-400",
                                liveState.status === "success" &&
                                  "text-emerald-600 dark:text-emerald-400",
                                liveState.status === "failed" &&
                                  "text-rose-600 dark:text-rose-400",
                                liveState.status === "skipped" &&
                                  "text-slate-400",
                              )}
                            >
                              {liveState.status === "installing" && (
                                <>
                                  <Loader2 className="w-3 h-3 animate-spin" />
                                  安装中
                                </>
                              )}
                              {liveState.status === "removingSource" && (
                                <>
                                  <Loader2 className="w-3 h-3 animate-spin" />
                                  清理源包
                                </>
                              )}
                              {liveState.status === "success" && (
                                <>
                                  <CheckCircle2 className="w-3.5 h-3.5" />
                                  {liveState.sourceRemoved
                                    ? "已剪切"
                                    : liveState.error
                                      ? "已装(源未删)"
                                      : "已复制"}
                                </>
                              )}
                              {liveState.status === "failed" && (
                                <>
                                  <XCircle className="w-3.5 h-3.5" />
                                  失败
                                </>
                              )}
                              {liveState.status === "skipped" && "已跳过"}
                            </span>
                          ) : (
                            <span className="text-[11px] text-slate-400">—</span>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}

            {/* Action footer */}
            <div className="px-4 py-3.5 border-t border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/50 flex flex-wrap items-center justify-between gap-3">
              <div className="text-xs text-slate-500 dark:text-slate-400">
                {activeTask?.status === "running" && activeTask.progress ? (
                  <span className="text-emerald-600 dark:text-emerald-400 font-medium">
                    正在迁移 ({activeTask.progress.completed}/
                    {activeTask.progress.total})：{activeTask.progress.label}
                  </span>
                ) : (
                  <span>
                    已选 <b>{selectedNames.length}</b> 个包 · 模式：
                    <b>{mode === "move" ? "剪切（清理源包）" : "复制（保留源包）"}</b>
                    {" · "}版本：
                    {strategy === "latest" ? "最新版 (@latest)" : "锁定原版本"}
                  </span>
                )}
              </div>

              <button
                type="button"
                disabled={!canStart}
                onClick={() => void runMigration(selectedNames)}
                className={clsx(
                  "inline-flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold text-white shadow-xs transition-colors disabled:opacity-45",
                  mode === "move"
                    ? "bg-amber-600 hover:bg-amber-700"
                    : "bg-emerald-600 hover:bg-emerald-700",
                )}
              >
                {submitting || activeTask?.status === "running" ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : mode === "move" ? (
                  <Scissors className="w-3.5 h-3.5" />
                ) : (
                  <Play className="w-3.5 h-3.5 fill-current" />
                )}
                {mode === "move" ? "开始剪切迁移" : "开始复制迁移"} (
                {selectedNames.length})
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  );
}
