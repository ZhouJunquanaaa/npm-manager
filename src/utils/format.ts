import type { ProviderKind } from "../types";

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || Number.isNaN(bytes)) return "—";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let unitIdx = 0;
  while (value >= 1024 && unitIdx < units.length - 1) {
    value /= 1024;
    unitIdx++;
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[unitIdx]}`;
}

export function providerBadgeStyle(kind: ProviderKind): string {
  switch (kind) {
    case "nvm":
      return "bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 border-emerald-500/25";
    case "fnm":
      return "bg-sky-500/12 text-sky-700 dark:text-sky-300 border-sky-500/25";
    case "brew":
      return "bg-amber-500/12 text-amber-700 dark:text-amber-300 border-amber-500/25";
    case "system":
      return "bg-slate-500/12 text-slate-700 dark:text-slate-300 border-slate-500/25";
  }
}

export function providerDisplayLabel(kind: ProviderKind): string {
  switch (kind) {
    case "nvm":
      return "nvm";
    case "fnm":
      return "fnm";
    case "brew":
      return "Homebrew";
    case "system":
      return "系统 Node";
  }
}

export function osDisplayName(os: string): string {
  switch (os) {
    case "macos":
      return "macOS";
    case "windows":
      return "Windows";
    case "linux":
      return "Linux";
    default:
      return os;
  }
}

export const NODE_MIRROR_PRESETS = [
  {
    label: "官方源 (nodejs.org)",
    shortLabel: "官方源",
    url: "https://nodejs.org/dist",
  },
  {
    label: "阿里云 / npmmirror",
    shortLabel: "npmmirror",
    url: "https://npmmirror.com/mirrors/node",
  },
  {
    label: "腾讯云镜像",
    shortLabel: "腾讯云",
    url: "https://mirrors.cloud.tencent.com/nodejs-release",
  },
  {
    label: "清华 TUNA 镜像",
    shortLabel: "清华源",
    url: "https://mirrors.tuna.tsinghua.edu.cn/nodejs-release",
  },
  {
    label: "华为云镜像",
    shortLabel: "华为云",
    url: "https://mirrors.huaweicloud.com/nodejs",
  },
];

export const NPM_REGISTRY_PRESETS = [
  {
    label: "跟随系统 ~/.npmrc",
    url: "",
  },
  {
    label: "官方 Registry (npmjs.org)",
    url: "https://registry.npmjs.org/",
  },
  {
    label: "阿里云 / npmmirror",
    url: "https://registry.npmmirror.com/",
  },
  {
    label: "腾讯云镜像",
    url: "https://mirrors.cloud.tencent.com/npm/",
  },
  {
    label: "华为云镜像",
    url: "https://repo.huaweicloud.com/repository/npm/",
  },
];

export const NPM_SYSTEM_MIRROR_PRESETS = NPM_REGISTRY_PRESETS.filter(
  (p) => p.url !== "",
);
