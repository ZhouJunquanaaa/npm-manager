import { useEffect } from "react";
import { api } from "./api/tauri";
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

      <InstallManagerModal />
      <ToastContainer />
    </div>
  );
}

export default App;
