import { useEffect } from "react";
import { Download, Loader2, RotateCw, Sparkles, X } from "lucide-react";
import { api } from "./api/tauri";
import { AppUpdateModal } from "./components/AppUpdateModal";
import { InstallManagerModal } from "./components/InstallManagerModal";
import { Sidebar } from "./components/Sidebar";
import { TaskDrawer } from "./components/TaskDrawer";
import { ToastContainer } from "./components/ToastContainer";
import { MigratePage } from "./pages/MigratePage";
import { MirrorsPage } from "./pages/MirrorsPage";
import { PackagesPage } from "./pages/PackagesPage";
import { RemoteInstallPage } from "./pages/RemoteInstallPage";
import { SettingsPage } from "./pages/SettingsPage";
import { VersionsPage } from "./pages/VersionsPage";
import { useAppStore } from "./store/useAppStore";

export function App() {
  const activePage = useAppStore((s) => s.activePage);
  const theme = useAppStore((s) => s.config.theme);
  const initApp = useAppStore((s) => s.initApp);
  const handleTaskEvent = useAppStore((s) => s.handleTaskEvent);
  const appUpdate = useAppStore((s) => s.appUpdate);
  const appUpdateBannerDismissed = useAppStore(
    (s) => s.appUpdateBannerDismissed,
  );
  const dismissAppUpdateBanner = useAppStore((s) => s.dismissAppUpdateBanner);
  const setAppUpdateModalOpen = useAppStore((s) => s.setAppUpdateModalOpen);
  const restartForAppUpdate = useAppStore((s) => s.restartForAppUpdate);
  const tasks = useAppStore((s) => s.tasks);

  const runningUpdateTask = tasks.find(
    (t) => t.kind === "updateApp" && t.status === "running",
  );

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void initApp();
    void api
      .listenTaskEvents((event) => {
        if (!cancelled) {
          handleTaskEvent(event);
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // Running outside Tauri webview (e.g. plain browser preview)
      });

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, [initApp, handleTaskEvent]);

  // Apply dark/light theme class cleanly
  useEffect(() => {
    const root = document.documentElement;
    const apply = (isDark: boolean) => {
      root.classList.toggle("dark", isDark);
    };

    if (theme === "dark") {
      apply(true);
      return;
    }
    if (theme === "light") {
      apply(false);
      return;
    }

    const media = window.matchMedia("(prefers-color-scheme: dark)");
    apply(media.matches);
    const onChange = (e: MediaQueryListEvent) => apply(e.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [theme]);

  return (
    <div className="h-full flex bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100 overflow-hidden">
      <Sidebar />

      <div className="flex-1 flex flex-col min-w-0 overflow-hidden">
        {appUpdate?.hasUpdate && !appUpdateBannerDismissed && (
          <div className="shrink-0 px-4 py-2 border-b border-emerald-500/25 bg-emerald-500/10 dark:bg-emerald-950/45 flex items-center justify-between gap-3 text-xs">
            <div className="flex items-center gap-2 min-w-0 text-emerald-800 dark:text-emerald-200">
              {runningUpdateTask ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin shrink-0 text-emerald-600 dark:text-emerald-400" />
              ) : (
                <Sparkles className="w-3.5 h-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
              )}
              <span className="truncate font-medium">
                {appUpdate.readyToRestart
                  ? `新版本 v${appUpdate.latestVersion ?? ""} 热更新已就绪，重启软件即可生效`
                  : runningUpdateTask
                    ? runningUpdateTask.progress?.label ??
                      `正在后台下载热更新 v${appUpdate.latestVersion ?? ""}...`
                    : `发现新版本 v${appUpdate.latestVersion ?? ""}（当前 v${appUpdate.currentVersion}），支持一键热更新`}
              </span>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              {appUpdate.readyToRestart ? (
                <button
                  type="button"
                  onClick={() => void restartForAppUpdate()}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md text-[11px] font-semibold bg-emerald-600 hover:bg-emerald-700 text-white transition-colors"
                >
                  <RotateCw className="w-3 h-3" />
                  立即重启
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => setAppUpdateModalOpen(true)}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md text-[11px] font-semibold bg-emerald-600 hover:bg-emerald-700 text-white transition-colors"
                >
                  <Download className="w-3 h-3" />
                  {runningUpdateTask ? "查看进度" : "查看并热更新"}
                </button>
              )}
              <button
                type="button"
                onClick={dismissAppUpdateBanner}
                title="暂时隐藏"
                className="p-1 rounded text-emerald-700/70 hover:text-emerald-900 dark:text-emerald-300/70 dark:hover:text-emerald-100"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        )}
        <main className="flex-1 min-h-0 overflow-hidden">
          {activePage === "versions" && <VersionsPage />}
          {activePage === "packages" && <PackagesPage />}
          {activePage === "install" && <RemoteInstallPage />}
          {activePage === "migrate" && <MigratePage />}
          {activePage === "mirrors" && <MirrorsPage />}
          {activePage === "settings" && <SettingsPage />}
        </main>
        <TaskDrawer />
      </div>

      <AppUpdateModal />
      <InstallManagerModal />
      <ToastContainer />
    </div>
  );
}

export default App;
