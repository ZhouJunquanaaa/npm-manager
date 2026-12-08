import type { PackageDistTag, PackageUpdateInfo, UpdateKind } from "../types";

interface ParsedSemver {
  major: number;
  minor: number;
  patch: number;
  pre: string[];
}

const SEMVER_RE =
  /^[vV]?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/;

export function parseSemver(raw: string): ParsedSemver | null {
  const m = SEMVER_RE.exec(raw.trim());
  if (!m) return null;
  return {
    major: Number(m[1]),
    minor: Number(m[2]),
    patch: Number(m[3]),
    pre: m[4] ? m[4].split(".") : [],
  };
}

export function compareSemver(a: ParsedSemver, b: ParsedSemver): number {
  if (a.major !== b.major) return a.major - b.major;
  if (a.minor !== b.minor) return a.minor - b.minor;
  if (a.patch !== b.patch) return a.patch - b.patch;

  const aPre = a.pre;
  const bPre = b.pre;
  if (aPre.length === 0 && bPre.length === 0) return 0;
  if (aPre.length === 0) return 1;
  if (bPre.length === 0) return -1;

  const len = Math.max(aPre.length, bPre.length);
  for (let i = 0; i < len; i++) {
    const ai = aPre[i];
    const bi = bPre[i];
    if (ai === undefined) return -1;
    if (bi === undefined) return 1;
    if (ai === bi) continue;

    const aNum = /^\d+$/.test(ai);
    const bNum = /^\d+$/.test(bi);
    if (aNum && bNum) {
      const diff = Number(ai) - Number(bi);
      if (diff !== 0) return diff;
    } else if (aNum) {
      return -1;
    } else if (bNum) {
      return 1;
    } else {
      return ai < bi ? -1 : 1;
    }
  }
  return 0;
}

export function classifyUpdate(
  current: string,
  target: string,
): { hasUpdate: boolean; updateKind: UpdateKind; isCurrent: boolean } {
  const curClean = current.trim().replace(/^[vV]/, "");
  const tgtClean = target.trim().replace(/^[vV]/, "");
  const cur = parseSemver(curClean);
  const tgt = parseSemver(tgtClean);

  if (cur && tgt) {
    const cmp = compareSemver(tgt, cur);
    if (cmp === 0) {
      return { hasUpdate: false, updateKind: "upToDate", isCurrent: true };
    }
    if (cmp < 0) {
      return { hasUpdate: false, updateKind: "upToDate", isCurrent: false };
    }
    if (tgt.major > cur.major) {
      return { hasUpdate: true, updateKind: "major", isCurrent: false };
    }
    if (tgt.minor > cur.minor) {
      return { hasUpdate: true, updateKind: "minor", isCurrent: false };
    }
    if (tgt.patch > cur.patch) {
      return { hasUpdate: true, updateKind: "patch", isCurrent: false };
    }
    return { hasUpdate: true, updateKind: "prerelease", isCurrent: false };
  }

  if (curClean === tgtClean) {
    return { hasUpdate: false, updateKind: "upToDate", isCurrent: true };
  }
  return { hasUpdate: true, updateKind: "unknown", isCurrent: false };
}

export function hasAnyTagUpdate(upd: PackageUpdateInfo | undefined): boolean {
  if (!upd || upd.error) return false;
  return upd.hasUpdate || upd.distTags.some((t) => t.hasUpdate);
}

export function getPrimaryTargetTag(upd: PackageUpdateInfo): string {
  return upd.recommendedTag || upd.distTags[0]?.tag || "latest";
}

export function getPrimaryTargetVersion(
  upd: PackageUpdateInfo,
): string | null {
  const recTag = upd.recommendedTag;
  if (recTag) {
    const found = upd.distTags.find((t) => t.tag === recTag);
    if (found) return found.version;
  }
  return upd.latestVersion ?? upd.distTags[0]?.version ?? null;
}

/**
 * Recompute dist-tag statuses immediately after a package finishes upgrading to a specific tag/version,
 * keeping UI badges accurate even before the full directory rescan returns.
 */
export function reconcilePackageUpdateAfterUpgrade(
  prev: PackageUpdateInfo,
  installedVersion: string | null,
  installedTag: string | null,
): PackageUpdateInfo {
  const tagEntry = installedTag
    ? prev.distTags.find((t) => t.tag === installedTag)
    : undefined;
  const newCurrent =
    installedVersion ||
    tagEntry?.version ||
    getPrimaryTargetVersion(prev) ||
    prev.currentVersion;

  const nextDistTags: PackageDistTag[] = prev.distTags.map((t) => {
    const res = classifyUpdate(newCurrent, t.version);
    return {
      ...t,
      hasUpdate: res.hasUpdate,
      updateKind: res.updateKind,
      isCurrent: res.isCurrent,
    };
  });

  const latestEntry = nextDistTags.find((t) => t.tag === "latest");
  const curParsed = parseSemver(newCurrent);

  const matchingPrerelease =
    curParsed && curParsed.pre.length > 0
      ? (() => {
          const firstToken = (curParsed.pre[0] ?? "")
            .split("-")[0]
            .toLowerCase();
          if (!firstToken) return undefined;
          return (
            nextDistTags.find((t) => t.tag.toLowerCase() === firstToken) ??
            nextDistTags.find((t) => {
              const tl = t.tag.toLowerCase();
              return (
                tl.startsWith(`${firstToken}-`) ||
                tl.startsWith(`${firstToken}.`)
              );
            })
          );
        })()
      : undefined;

  let hasUpdate = false;
  let updateKind: UpdateKind = "upToDate";
  let recommendedTag: string | null = prev.recommendedTag;

  if (matchingPrerelease) {
    if (latestEntry?.hasUpdate && !matchingPrerelease.hasUpdate) {
      hasUpdate = true;
      updateKind = latestEntry.updateKind;
      recommendedTag = "latest";
    } else if (matchingPrerelease.hasUpdate) {
      if (latestEntry?.hasUpdate) {
        const latSv = parseSemver(latestEntry.version);
        const mSv = parseSemver(matchingPrerelease.version);
        if (latSv && mSv && compareSemver(latSv, mSv) >= 0) {
          hasUpdate = true;
          updateKind = latestEntry.updateKind;
          recommendedTag = "latest";
        } else {
          hasUpdate = true;
          updateKind = matchingPrerelease.updateKind;
          recommendedTag = matchingPrerelease.tag;
        }
      } else {
        hasUpdate = true;
        updateKind = matchingPrerelease.updateKind;
        recommendedTag = matchingPrerelease.tag;
      }
    } else {
      hasUpdate = false;
      updateKind = "upToDate";
      recommendedTag = matchingPrerelease.tag;
    }
  } else if (prev.latestVersion) {
    const res = classifyUpdate(newCurrent, prev.latestVersion);
    hasUpdate = res.hasUpdate;
    updateKind = res.updateKind;
    recommendedTag =
      latestEntry?.tag ??
      nextDistTags.find((t) => t.version === prev.latestVersion)?.tag ??
      nextDistTags[0]?.tag ??
      "latest";
  }

  return {
    ...prev,
    currentVersion: newCurrent,
    recommendedTag,
    distTags: nextDistTags,
    hasUpdate,
    updateKind,
    error: null,
  };
}
