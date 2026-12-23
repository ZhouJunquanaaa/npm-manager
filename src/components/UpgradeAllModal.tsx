import { useEffect, useMemo, useState } from "react";
import { ArrowUpCircle, CheckSquare, Loader2, Square, X } from "lucide-react";
import clsx from "clsx";
import { api, parseError } from "../api/tauri";
import { useAppStore } from "../store/useAppStore";
import type { PackageUpdateInfo, UpgradeTargetGroup } from "../types";
import { getPrimaryTargetTag, getPrimaryTargetVersion } from "../utils/semver";

export interface UpgradeGroupDisplay {
  versionId: string;
  versionLabel: string;
  providerId: string;
  packages: PackageUpdateInfo[];
}

interface UpgradeAllModalProps {
  open: boolean;
  title: string;
  groups: UpgradeGroupDisplay[];
  onClose: () => void;
}

function makePkgKey(versionId: string, pkgName: string): string {
  return `${versionId}:${pkgName}`;
}

export function UpgradeAllModal({
  open,
  title,
  groups,
  onClose,
}: UpgradeAllModalProps) {
  const config = useAppStore((s) => s.config);
  const pushToast = useAppStore((s) => s.pushToast);
  const [submitting, setSubmitting] = useState(false);
  const [selectedTags, setSelectedTags] = useState<Record<string, string>>({});
  const [selectedKeys, setSelectedKeys] = useState<Record<string, boolean>>({});

  useEffect(() => {
    if (!open) return;
    const defaultTags: Record<string, string> = {};
    const defaultSelected: Record<string, boolean> = {};
    for (const g of groups) {
      for (const p of g.packages) {
        const key = makePkgKey(g.versionId, p.name);
        defaultTags[key] = p.name === "npm" ? "latest" : getPrimaryTargetTag(p);
        defaultSelected[key] = true;
      }
    }
    setSelectedTags(defaultTags);
    setSelectedKeys(defaultSelected);
  }, [open, groups]);

  useEffect(() => {
    if (!open) return;
    const handleKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape" && !submitting) {
        onClose();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open, submitting, onClose]);

  const { totalPackages, selectedCount, allSelected, noneSelected } =
    useMemo(() => {
      let total = 0;
      let selected = 0;
      for (const g of groups) {
        for (const p of g.packages) {
          total += 1;
          if (selectedKeys[makePkgKey(g.versionId, p.name)]) {
            selected += 1;
          }
        }
      }
      return {
        totalPackages: total,
        selectedCount: selected,
        allSelected: total > 0 && selected === total,
        noneSelected: selected === 0,
      };
    }, [groups, selectedKeys]);

  if (!open || groups.length === 0) return null;

  const handleSelectAll = () => {
    const next: Record<string, boolean> = {};
    for (const g of groups) {
      for (const p of g.packages) {
        next[makePkgKey(g.versionId, p.name)] = true;
      }
    }
    setSelectedKeys(next);
  };

  const handleDeselectAll = () => {
    const next: Record<string, boolean> = {};
    for (const g of groups) {
      for (const p of g.packages) {
        next[makePkgKey(g.versionId, p.name)] = false;
      }
    }
    setSelectedKeys(next);
  };

  const togglePackage = (key: string) => {
    setSelectedKeys((prev) => ({
      ...prev,
      [key]: !prev[key],
    }));
  };

  const toggleGroup = (group: UpgradeGroupDisplay) => {
    const groupAllChecked = group.packages.every(
      (p) => selectedKeys[makePkgKey(group.versionId, p.name)],
    );
    setSelectedKeys((prev) => {
      const next = { ...prev };
      for (const p of group.packages) {
        next[makePkgKey(group.versionId, p.name)] = !groupAllChecked;
      }
      return next;
    });
  };

  const handleConfirm = async () => {
    if (selectedCount === 0) return;
    setSubmitting(true);
    try {
      const targets: UpgradeTargetGroup[] = groups
        .map((g) => ({
          versionId: g.versionId,
          packages: g.packages
            .filter((p) => selectedKeys[makePkgKey(g.versionId, p.name)])
            .map((p) => {
              const key = makePkgKey(g.versionId, p.name);
              return {
                name: p.name,
                tag:
                  p.name === "npm"
                    ? "latest"
                    : selectedTags[key] ?? getPrimaryTargetTag(p),
              };
            }),
        }))
        .filter((g) => g.packages.length > 0);

      if (targets.length === 0) return;

      await api.upgradePackages(targets, config.npmRegistry);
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
      <div className="w-full max-w-2xl max-h-[85vh] flex flex-col rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="shrink-0 px-5 py-4 border-b border-slate-200/80 dark:border-slate-800 flex items-start justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            <div className="w-8 h-8 shrink-0 rounded-lg bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 flex items-center justify-center mt-0.5">
              <ArrowUpCircle className="w-4 h-4" />
            </div>
            <div className="min-w-0">
              <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100 break-words">
                {title}
              </h3>
              <p className="text-[11px] text-slate-500 dark:text-slate-400 mt-0.5 leading-relaxed">
                共 {groups.length} 个 Node 版本，可自由勾选要升级的全局 npm
                包（多 tag 包可按需切换目标标签）
              </p>
            </div>
          </div>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="p-1 shrink-0 rounded-md text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 disabled:opacity-40"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Selection toolbar */}
        <div className="shrink-0 px-5 py-2.5 bg-slate-50/90 dark:bg-slate-950/60 border-b border-slate-200/70 dark:border-slate-800/80 flex flex-wrap items-center justify-between gap-2">
          <span className="text-xs text-slate-600 dark:text-slate-300">
            已选择{" "}
            <span className="font-mono font-semibold text-emerald-600 dark:text-emerald-400">
              {selectedCount}
            </span>{" "}
            / <span className="font-mono">{totalPackages}</span> 个包
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={submitting || allSelected}
              onClick={handleSelectAll}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:border-emerald-500/50 hover:text-emerald-700 dark:hover:text-emerald-300 transition-colors disabled:opacity-45"
            >
              <CheckSquare className="w-3.5 h-3.5 shrink-0" />
              全选
            </button>
            <button
              type="button"
              disabled={submitting || noneSelected}
              onClick={handleDeselectAll}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 hover:border-slate-400 dark:hover:border-slate-500 transition-colors disabled:opacity-45"
            >
              <Square className="w-3.5 h-3.5 shrink-0" />
              全不选
            </button>
          </div>
        </div>

        {/* Package list */}
        <div className="flex-1 min-h-0 p-5 overflow-y-auto space-y-3">
          {groups.map((g) => {
            const groupSelectedCount = g.packages.filter(
              (p) => selectedKeys[makePkgKey(g.versionId, p.name)],
            ).length;
            const groupAllChecked =
              g.packages.length > 0 && groupSelectedCount === g.packages.length;
            const groupPartial =
              groupSelectedCount > 0 && groupSelectedCount < g.packages.length;

            return (
              <div
                key={g.versionId}
                className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 p-3.5 space-y-2.5"
              >
                <div className="flex flex-wrap items-center justify-between gap-2 pb-1.5 border-b border-slate-200/70 dark:border-slate-800/80">
                  <label className="inline-flex items-center gap-2 cursor-pointer min-w-0">
                    <input
                      type="checkbox"
                      checked={groupAllChecked}
                      ref={(el) => {
                        if (el) el.indeterminate = groupPartial;
                      }}
                      disabled={submitting}
                      onChange={() => toggleGroup(g)}
                      className="h-4 w-4 shrink-0 rounded border-slate-300 dark:border-slate-600 text-emerald-600 focus:ring-emerald-500"
                    />
                    <span className="font-mono text-xs font-semibold text-slate-900 dark:text-slate-100 break-all">
                      Node {g.versionLabel} ({g.providerId})
                    </span>
                  </label>
                  <span className="text-[11px] font-mono text-slate-500 dark:text-slate-400 shrink-0">
                    已选 {groupSelectedCount}/{g.packages.length}
                  </span>
                </div>

                <div className="space-y-2">
                  {g.packages.map((p) => {
                    const key = makePkgKey(g.versionId, p.name);
                    const checked = Boolean(selectedKeys[key]);
                    const activeTag =
                      selectedTags[key] ?? getPrimaryTargetTag(p);
                    const primaryVer = getPrimaryTargetVersion(p);

                    return (
                      <div
                        key={p.name}
                        className={clsx(
                          "rounded-lg px-2.5 py-2 border transition-colors flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5",
                          checked
                            ? "bg-white dark:bg-slate-900/90 border-slate-200/80 dark:border-slate-800"
                            : "bg-slate-100/50 dark:bg-slate-900/30 border-transparent opacity-65",
                        )}
                      >
                        <label className="flex items-center gap-2.5 min-w-0 flex-1 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={submitting}
                            onChange={() => togglePackage(key)}
                            className="h-4 w-4 shrink-0 rounded border-slate-300 dark:border-slate-600 text-emerald-600 focus:ring-emerald-500"
                          />
                          <span
                            className="font-mono text-xs font-medium text-slate-800 dark:text-slate-100 break-all"
                            title={p.name}
                          >
                            {p.name}
                          </span>
                          {p.name === "npm" && (
                            <span className="shrink-0 text-[10px] px-1.5 py-0.5 rounded bg-slate-200/80 dark:bg-slate-800 text-slate-600 dark:text-slate-400">
                              内置
                            </span>
                          )}
                        </label>

                        <div className="flex flex-wrap items-center gap-1.5 text-[11px] font-mono max-w-full pl-6 sm:pl-0">
                          <span className="px-1.5 py-0.5 rounded bg-slate-100 dark:bg-slate-800 text-slate-500 dark:text-slate-400 whitespace-nowrap">
                            v{p.currentVersion}
                          </span>
                          <span className="text-slate-400 shrink-0">→</span>
                          {p.name !== "npm" && p.distTags.length > 1 ? (
                            <select
                              value={activeTag}
                              disabled={submitting || !checked}
                              onChange={(e) =>
                                setSelectedTags((prev) => ({
                                  ...prev,
                                  [key]: e.target.value,
                                }))
                              }
                              className="max-w-full sm:max-w-[230px] font-mono text-[11px] font-semibold px-2 py-0.5 rounded-md bg-white dark:bg-slate-900 border border-emerald-500/40 text-emerald-700 dark:text-emerald-300 focus:outline-none focus:ring-1 focus:ring-emerald-500/50 disabled:opacity-50"
                            >
                              {p.distTags.map((t) => (
                                <option key={t.tag} value={t.tag}>
                                  {t.tag} · v{t.version}
                                </option>
                              ))}
                            </select>
                          ) : (
                            <span className="px-1.5 py-0.5 rounded bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 font-semibold whitespace-nowrap">
                              v{primaryVer}
                            </span>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })}
        </div>

        {/* Footer */}
        <div className="shrink-0 px-5 py-3.5 bg-slate-50 dark:bg-slate-950/50 border-t border-slate-200/80 dark:border-slate-800 flex flex-wrap items-center justify-between gap-2">
          <span className="text-[11px] text-slate-500 dark:text-slate-400">
            {selectedCount === 0
              ? "请至少勾选 1 个需要升级的包"
              : `将逐包升级已勾选的 ${selectedCount} 个包`}
          </span>
          <div className="flex items-center gap-2 ml-auto">
            <button
              type="button"
              disabled={submitting}
              onClick={onClose}
              className="px-3.5 py-2 rounded-lg text-xs font-medium text-slate-700 dark:text-slate-300 hover:bg-slate-200/60 dark:hover:bg-slate-800"
            >
              取消
            </button>
            <button
              type="button"
              disabled={submitting || selectedCount === 0}
              onClick={() => void handleConfirm()}
              className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs disabled:opacity-50"
            >
              {submitting ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0" />
              ) : (
                <ArrowUpCircle className="w-3.5 h-3.5 shrink-0" />
              )}
              <span>开始升级已选 ({selectedCount})</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
