import { useEffect, useState } from "react";
import { ArrowUpCircle, Loader2, X } from "lucide-react";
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

  useEffect(() => {
    if (!open) return;
    const defaults: Record<string, string> = {};
    for (const g of groups) {
      for (const p of g.packages) {
        defaults[`${g.versionId}:${p.name}`] =
          p.name === "npm" ? "latest" : getPrimaryTargetTag(p);
      }
    }
    setSelectedTags(defaults);
  }, [open, groups]);

  if (!open || groups.length === 0) return null;

  const totalPackages = groups.reduce((acc, g) => acc + g.packages.length, 0);

  const handleConfirm = async () => {
    setSubmitting(true);
    try {
      const targets: UpgradeTargetGroup[] = groups.map((g) => ({
        versionId: g.versionId,
        packages: g.packages.map((p) => {
          const key = `${g.versionId}:${p.name}`;
          return {
            name: p.name,
            tag:
              p.name === "npm"
                ? "latest"
                : selectedTags[key] ?? getPrimaryTargetTag(p),
          };
        }),
      }));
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
      <div className="w-full max-w-lg rounded-2xl bg-white dark:bg-slate-900 border border-slate-200 dark:border-slate-800 shadow-2xl overflow-hidden">
        <div className="px-5 py-4 border-b border-slate-200/80 dark:border-slate-800 flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <div className="w-8 h-8 rounded-lg bg-emerald-500/12 text-emerald-600 dark:text-emerald-400 flex items-center justify-center">
              <ArrowUpCircle className="w-4 h-4" />
            </div>
            <div>
              <h3 className="text-sm font-semibold text-slate-900 dark:text-slate-100">
                {title}
              </h3>
              <p className="text-[11px] text-slate-500">
                共 {groups.length} 个 Node 版本，将逐包升级 {totalPackages}{" "}
                个全局 npm 包（多 tag 包可按需切换目标标签）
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

        <div className="p-5 max-h-80 overflow-y-auto space-y-3">
          {groups.map((g) => (
            <div
              key={g.versionId}
              className="rounded-xl border border-slate-200/80 dark:border-slate-800 bg-slate-50/70 dark:bg-slate-950/60 p-3 space-y-2"
            >
              <div className="flex items-center justify-between text-xs">
                <span className="font-mono font-semibold text-slate-900 dark:text-slate-100">
                  Node {g.versionLabel} ({g.providerId})
                </span>
                <span className="text-[11px] text-slate-500">
                  {g.packages.length} 个包
                </span>
              </div>
              <div className="space-y-1.5">
                {g.packages.map((p) => {
                  const key = `${g.versionId}:${p.name}`;
                  const activeTag = selectedTags[key] ?? getPrimaryTargetTag(p);
                  const primaryVer = getPrimaryTargetVersion(p);

                  return (
                    <div
                      key={p.name}
                      className="flex items-center justify-between gap-2 text-xs font-mono"
                    >
                      <span className="text-slate-700 dark:text-slate-200 truncate pr-2">
                        {p.name}
                      </span>
                      <span className="shrink-0 flex items-center gap-1.5 text-[11px]">
                        <span className="text-slate-400">
                          v{p.currentVersion}
                        </span>
                        <span className="text-slate-400">→</span>
                        {p.name !== "npm" && p.distTags.length > 1 ? (
                          <select
                            value={activeTag}
                            disabled={submitting}
                            onChange={(e) =>
                              setSelectedTags((prev) => ({
                                ...prev,
                                [key]: e.target.value,
                              }))
                            }
                            className="font-mono text-[11px] font-semibold px-1.5 py-0.5 rounded-md bg-white dark:bg-slate-900 border border-emerald-500/40 text-emerald-700 dark:text-emerald-300 focus:outline-none focus:ring-1 focus:ring-emerald-500/50"
                          >
                            {p.distTags.map((t) => (
                              <option key={t.tag} value={t.tag}>
                                {t.tag} · v{t.version}
                              </option>
                            ))}
                          </select>
                        ) : (
                          <span className="text-emerald-600 dark:text-emerald-400 font-semibold">
                            v{primaryVer}
                          </span>
                        )}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>
          ))}
        </div>

        <div className="px-5 py-3.5 bg-slate-50 dark:bg-slate-950/50 border-t border-slate-200/80 dark:border-slate-800 flex items-center justify-end gap-2">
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
            disabled={submitting}
            onClick={() => void handleConfirm()}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-lg text-xs font-semibold bg-emerald-600 hover:bg-emerald-700 text-white shadow-xs disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <ArrowUpCircle className="w-3.5 h-3.5" />
            )}
            开始一键升级 ({totalPackages})
          </button>
        </div>
      </div>
    </div>
  );
}
