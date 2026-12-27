import { CheckCircle2, Clock, Download, Info, Pause, Settings } from "lucide-react";
import { Tooltip } from "../ui/Tooltip";
import type { DownloadItem } from "../../App";

interface AppSidebarProps {
  downloads: DownloadItem[];
  statusFilter: string;
  setStatusFilter: (v: string) => void;
  categoryFilter: string;
  setCategoryFilter: (v: string) => void;
  onOpenSettings: () => void;
  onOpenAbout: () => void;
}

export function AppSidebar({
  downloads,
  statusFilter,
  setStatusFilter,
  categoryFilter,
  setCategoryFilter,
  onOpenSettings,
  onOpenAbout,
}: AppSidebarProps) {
  const navItems = [
    { id: "all", label: "All Downloads", count: downloads.length, icon: Download },
    {
      id: "completed",
      label: "Completed",
      count: downloads.filter((d) => d.state === "completed").length,
      icon: CheckCircle2,
    },
    {
      id: "paused",
      label: "Paused",
      count: downloads.filter((d) => d.state === "paused").length,
      icon: Pause,
    },
    {
      id: "queued",
      label: "Queued",
      count: downloads.filter((d) => d.state === "queued").length,
      icon: Clock,
    },
  ];

  return (
    <aside className="w-14 sidebar-3d flex flex-col shrink-0 select-none py-3 z-20">
      <div className="space-y-1 w-full flex flex-col items-center">
        {navItems.map((item) => {
          const Icon = item.icon;
          const isActive = statusFilter === item.id && categoryFilter === "all";
          return (
            <div key={item.id} className="relative w-full flex items-center justify-center">
              {isActive && (
                <span className="absolute left-0 w-0.5 h-4 rounded-r bg-[var(--accent)]" />
              )}
              <Tooltip content={`${item.label} (${item.count})`} side="right">
                <button
                  onClick={() => {
                    setStatusFilter(item.id);
                    setCategoryFilter("all");
                  }}
                  aria-label={`${item.label} (${item.count})`}
                  className={`w-9 h-9 relative flex items-center justify-center rounded-lg transition-colors duration-150 cursor-pointer ${
                    isActive
                      ? "bg-[var(--accent)]/12 text-[var(--accent)]"
                      : "bg-transparent text-[var(--text-muted)] hover:bg-white/[0.04] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <Icon className="w-4 h-4 stroke-[1.75]" />
                </button>
              </Tooltip>
            </div>
          );
        })}

        <div className="w-6 h-px bg-[var(--border-dim)] my-2" />

        <div className="relative w-full flex items-center justify-center">
          <Tooltip content="Settings" side="right">
            <button
              onClick={onOpenSettings}
              aria-label="Settings"
              className="w-9 h-9 flex items-center justify-center rounded-lg text-[var(--text-muted)] hover:bg-white/[0.04] hover:text-[var(--text-primary)] transition-colors duration-150 cursor-pointer"
            >
              <Settings className="w-4 h-4 stroke-[1.75]" />
            </button>
          </Tooltip>
        </div>

        <div className="relative w-full flex items-center justify-center">
          <Tooltip content="About EDM" side="right">
            <button
              onClick={onOpenAbout}
              aria-label="About EDM"
              className="w-9 h-9 flex items-center justify-center rounded-lg text-[var(--text-muted)] hover:bg-white/[0.04] hover:text-[var(--text-primary)] transition-colors duration-150 cursor-pointer"
            >
              <Info className="w-4 h-4 stroke-[1.75]" />
            </button>
          </Tooltip>
        </div>
      </div>
    </aside>
  );
}
