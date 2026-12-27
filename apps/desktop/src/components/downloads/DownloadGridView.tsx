import type { ReactNode } from "react";
import { CheckCircle2, Cpu, Download, FolderOpen, Layers, Pause, Play, Plus, RotateCcw, Trash2 } from "lucide-react";
import { formatBytes } from "../../utils/format";
import { tauriOpenFile, tauriOpenFolder } from "../../services/tauriBridge";
import type { DownloadItem } from "../../App";

interface DownloadGridViewProps {
  filteredDownloads: DownloadItem[];
  selectedIds: string[];
  setSelectedIds: (ids: string[]) => void;
  setSelectedDownload: (item: DownloadItem | null) => void;
  selectRow: (item: DownloadItem) => void;
  getCategoryIcon: (cat: DownloadItem["category"]) => ReactNode;
  getStatusBadge: (state: string, errorMsg?: string | null) => ReactNode;
  handleContextMenu: (e: React.MouseEvent, item: DownloadItem) => void;
  toggleDownloadState: (id: string, e?: React.MouseEvent) => void;
  handleRequestDelete: (id: string, name: string) => void;
  setIsInspectorOpen: (open: boolean) => void;
  setIsAddModalOpen: (open: boolean) => void;
  setRefreshModalTask: (item: DownloadItem | null) => void;
}

export function DownloadGridView({
  filteredDownloads,
  selectedIds,
  setSelectedIds,
  setSelectedDownload,
  selectRow,
  getCategoryIcon,
  getStatusBadge,
  handleContextMenu,
  toggleDownloadState,
  handleRequestDelete,
  setIsInspectorOpen,
  setIsAddModalOpen,
  setRefreshModalTask,
}: DownloadGridViewProps) {
  return (            /* Grid Card View (Dense, Crafted, No Void Space) */
            <div className="flex-1 p-4 overflow-y-auto space-y-4">
              <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3.5 auto-rows-max">
                {filteredDownloads.map((item) => (
                  <div
                    key={item.id}
                    onClick={() => selectRow(item)}
                    onDoubleClick={() => {
                      if (item.state === "completed") {
                        tauriOpenFile(item.id);
                      } else {
                        setIsInspectorOpen(true);
                      }
                    }}
                    onContextMenu={(e) => handleContextMenu(e, item)}
                    className={`card-3d p-3.5 rounded-xl flex flex-col gap-2.5 cursor-pointer select-none transition-all ${
                      selectedIds.includes(item.id) ? "border-[var(--accent)] ring-1 ring-[var(--accent-glow)]" : ""
                    }`}
                  >
                    {/* Top Row: File Identity & Status */}
                    <div className="flex items-start justify-between gap-2.5">
                      <div className="flex items-center gap-2.5 min-w-0">
                        <div className="p-2 rounded-lg icon-box-3d shrink-0">
                          {getCategoryIcon(item.category)}
                        </div>
                        <div className="min-w-0">
                          <div className="font-semibold text-xs text-[var(--text-primary)] truncate" title={item.name}>
                            {item.name}
                          </div>
                          <div className="text-[11px] text-[var(--text-muted)] truncate flex items-center gap-1.5">
                            <span>{item.domain}</span>
                            <span>•</span>
                            <span>{item.dateAdded}</span>
                          </div>
                        </div>
                      </div>
                      <div className="shrink-0">{getStatusBadge(item.state, item.error_msg)}</div>
                    </div>

                    {/* Middle Info Strip: Technical Metadata */}
                    <div className="flex items-center justify-between px-2.5 py-1.5 rounded-lg input-3d text-[11px] font-mono tabular-nums text-[var(--text-secondary)]">
                      <div className="flex items-center gap-1.5">
                        <Cpu className="w-3 h-3 text-[var(--accent)]" />
                        <span>{item.connections > 0 ? `${item.connections} Streams` : "Idle"}</span>
                      </div>
                      <div className="text-[var(--text-muted)]">•</div>
                      <div>{formatBytes(item.sizeTotal)}</div>
                      <div className="text-[var(--text-muted)]">•</div>
                      <div
                        className={
                          item.state === "completed"
                            ? "text-emerald-400 font-semibold"
                            : item.state === "downloading"
                            ? "text-cyan-400 font-semibold"
                            : item.state === "paused"
                            ? "text-amber-400 font-semibold"
                            : item.state === "failed"
                            ? "text-rose-400 font-semibold"
                            : "text-[var(--text-muted)]"
                        }
                      >
                        {item.state === "completed"
                          ? "Verified"
                          : item.state === "downloading"
                          ? (item.connections > 1 ? "HTTP 206" : "HTTP 200")
                          : item.state === "paused"
                          ? "Paused"
                          : item.state === "failed"
                          ? "Failed"
                          : "Queued"}
                      </div>
                    </div>

                    {/* Progress & Micro-Segment Track */}
                    <div className="space-y-1">
                      <div className="flex justify-between text-xs font-mono tabular-nums">
                        <span className="font-semibold text-[var(--accent)]">{item.state === "completed" ? 100 : Math.min(99, item.progress)}%</span>
                        <span className="text-[var(--text-muted)]">
                          {formatBytes(item.state === "completed" ? (item.sizeTotal || item.sizeDone) : item.sizeDone)} / {formatBytes(item.sizeTotal || item.sizeDone)}
                        </span>
                      </div>
                      {/* Plain Seamless Progress Bar (100% smooth, zero vertical lines) */}
                      <div className="w-full h-2 rounded bg-[var(--bg-chassis)] overflow-hidden border border-[var(--border-subtle)] relative">
                        <div
                          className="h-full rounded bg-[var(--accent)] transition-[width] duration-200 ease-linear"
                          style={{
                            width: `${item.state === "completed" ? 100 : Math.min(99, Math.max(0, item.progress))}%`,
                            opacity: item.state === "paused" ? 0.6 : 1,
                          }}
                        />
                        {item.state === "downloading" && (item.eta?.includes("Merging") || item.eta?.includes("Fetching") || !item.sizeTotal || item.sizeTotal === 0) ? (
                          <div className="absolute inset-0 bg-gradient-to-r from-transparent via-[var(--accent)]/50 to-transparent pointer-events-none animate-[shimmer_1.5s_infinite]" />
                        ) : item.state === "downloading" ? (
                          <div className="absolute inset-0 bg-white/10 pointer-events-none animate-[pulse_1.5s_infinite]" />
                        ) : null}
                      </div>
                    </div>

                    {/* Metrics & Inline Actions */}
                    <div className="flex items-center justify-between pt-2 border-t border-[var(--border-subtle)] text-xs">
                      <div className="font-mono tabular-nums">
                        <span className="font-semibold text-[var(--accent)]">{item.speed}</span>
                        <span className="text-[var(--text-muted)] ml-2 text-[11px]">ETA: {item.eta}</span>
                      </div>
                      <div className="flex items-center gap-1.5">
                        {item.state === "completed" ? (
                          <button
                            onClick={(e) => {
                              e.stopPropagation();
                              tauriOpenFile(item.id);
                            }}
                            className="btn-3d p-1.5 rounded-md text-emerald-400 hover:text-emerald-300 hover:bg-emerald-500/10 cursor-pointer transition-all"
                            title="Download Complete • Click to Open File"
                          >
                            <CheckCircle2 className="w-4 h-4 text-emerald-400" />
                          </button>
                        ) : item.state === "downloading" ? (
                          <button
                            onClick={(e) => toggleDownloadState(item.id, e)}
                            className="btn-3d p-1.5 rounded-md text-amber-400 hover:text-amber-300 hover:bg-amber-500/10 cursor-pointer transition-all"
                            title="Pause Download"
                          >
                            <Pause className="w-4 h-4" />
                          </button>
                        ) : item.state === "paused" ? (
                          <button
                            onClick={(e) => toggleDownloadState(item.id, e)}
                            className="btn-3d p-1.5 rounded-md text-emerald-400 hover:text-emerald-300 hover:bg-emerald-500/10 cursor-pointer transition-all"
                            title="Resume Download"
                          >
                            <Play className="w-4 h-4 text-emerald-400" />
                          </button>
                        ) : item.state === "failed" ? (
                          item.error_msg?.toLowerCase().includes("expire") || item.error_msg?.includes("401") || item.error_msg?.includes("403") || item.error_msg?.includes("410") ? (
                            <button
                              onClick={(e) => {
                                e.stopPropagation();
                                setRefreshModalTask(item);
                              }}
                              className="btn-3d p-1.5 rounded-md text-amber-400 hover:text-amber-300 hover:bg-amber-500/10 cursor-pointer transition-all"
                              title="Refresh Expired Download Link"
                            >
                              <RotateCcw className="w-4 h-4 text-amber-400" />
                            </button>
                          ) : (
                            <button
                              onClick={(e) => toggleDownloadState(item.id, e)}
                              className="btn-3d p-1.5 rounded-md text-rose-400 hover:text-rose-300 hover:bg-rose-500/10 cursor-pointer transition-all"
                              title="Retry Download"
                            >
                              <RotateCcw className="w-4 h-4 text-rose-400" />
                            </button>
                          )
                        ) : (
                          <button
                            onClick={(e) => toggleDownloadState(item.id, e)}
                            className="btn-3d p-1.5 rounded-md text-[var(--accent)] hover:brightness-110 cursor-pointer transition-all"
                            title="Start Download"
                          >
                            <Play className="w-4 h-4" />
                          </button>
                        )}
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            setSelectedDownload(item);
                            if (!selectedIds.includes(item.id)) {
                              setSelectedIds([item.id]);
                            }
                            setIsInspectorOpen(true);
                          }}
                          className="btn-3d p-1.5 rounded-md text-[var(--accent)] hover:brightness-110 cursor-pointer"
                          title="Download Status"
                        >
                          <Layers className="w-4 h-4" />
                        </button>
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            tauriOpenFolder(item.id);
                          }}
                          className="btn-3d p-1.5 rounded-md text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                          title="Reveal in Explorer"
                        >
                          <FolderOpen className="w-4 h-4" />
                        </button>
                        <button
                          onClick={(e) => {
                            e.stopPropagation();
                            handleRequestDelete(item.id, item.name);
                          }}
                          className="btn-3d p-1.5 rounded-md text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/10 cursor-pointer transition-all"
                          title="Delete Task"
                        >
                          <Trash2 className="w-4 h-4" />
                        </button>
                      </div>
                    </div>
                  </div>
                ))}
                {filteredDownloads.length === 0 && (
                  <div className="col-span-full py-24 text-center flex flex-col items-center justify-center gap-3">
                    <div className="w-11 h-11 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-center text-[var(--text-secondary)]">
                      <Download className="w-5 h-5 stroke-[1.75]" />
                    </div>
                    <div className="space-y-1">
                      <p className="text-sm font-medium text-[var(--text-primary)]">No active downloads</p>
                      <p className="text-xs text-[var(--text-muted)] max-w-xs">
                        Press Ctrl+N or paste a link to start a download.
                      </p>
                    </div>
                    <button
                      onClick={() => setIsAddModalOpen(true)}
                      className="mt-1 h-8 px-3.5 rounded-lg text-xs font-medium bg-[var(--btn-contrast-bg)] text-[var(--btn-contrast-text)] hover:bg-[var(--btn-contrast-hover)] active:scale-[0.98] inline-flex items-center gap-1.5 cursor-pointer transition-colors"
                    >
                      <Plus className="w-3.5 h-3.5 stroke-[2]" />
                      <span>Add Download URL</span>
                    </button>
                  </div>
                )}
              </div>
            </div>
  );
}

