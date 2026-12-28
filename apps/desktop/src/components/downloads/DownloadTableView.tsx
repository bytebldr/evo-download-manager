import type { ReactNode } from "react";
import { CheckCircle2, ChevronDown, ChevronUp, Download, FolderOpen, Layers, Pause, Play, Plus, RotateCcw, Trash2, Zap } from "lucide-react";
import { formatBytes } from "../../utils/format";
import { tauriOpenFile, tauriOpenFolder } from "../../services/tauriBridge";
import { Tooltip } from "../ui/Tooltip";
import type { DownloadItem } from "../../App";

type SortField = "dateAdded" | "name" | "size" | "progress" | "speed";

interface DownloadTableViewProps {
  filteredDownloads: DownloadItem[];
  selectedIds: string[];
  setSelectedIds: (ids: string[]) => void;
  setSelectedDownload: (item: DownloadItem | null) => void;
  toggleSelect: (id: string, e: React.MouseEvent) => void;
  selectRow: (item: DownloadItem) => void;
  sortField: SortField;
  sortDirection: "asc" | "desc";
  handleSort: (field: SortField) => void;
  getCategoryIcon: (cat: DownloadItem["category"]) => ReactNode;
  handleContextMenu: (e: React.MouseEvent, item: DownloadItem) => void;
  toggleDownloadState: (id: string, e?: React.MouseEvent) => void;
  handleRequestDelete: (id: string, name: string) => void;
  setIsInspectorOpen: (open: boolean) => void;
  setIsAddModalOpen: (open: boolean) => void;
  setRefreshModalTask: (item: DownloadItem | null) => void;
}

export function DownloadTableView({
  filteredDownloads,
  selectedIds,
  setSelectedIds,
  setSelectedDownload,
  toggleSelect,
  selectRow,
  sortField,
  sortDirection,
  handleSort,
  getCategoryIcon,
  handleContextMenu,
  toggleDownloadState,
  handleRequestDelete,
  setIsInspectorOpen,
  setIsAddModalOpen,
  setRefreshModalTask,
}: DownloadTableViewProps) {
  return (            <div className="flex-1 flex flex-col min-h-0 overflow-y-auto overflow-x-auto px-4 pt-2 pb-4">
              <table className="w-full table-fixed text-left border-separate border-spacing-y-0 min-w-[720px]">
                <thead className="sticky top-0 bg-[var(--bg-chassis)] border-b border-[var(--border-dim)] text-xs font-medium text-[var(--text-muted)] z-10">
                  <tr>
                    <th className="py-2 px-2 w-10 text-center whitespace-nowrap">
                      <input
                        type="checkbox"
                        checked={selectedIds.length === filteredDownloads.length && filteredDownloads.length > 0}
                        onChange={() => {
                          if (selectedIds.length === filteredDownloads.length) {
                            setSelectedIds([]);
                            setSelectedDownload(null);
                          } else {
                            setSelectedIds(filteredDownloads.map((d) => d.id));
                            setSelectedDownload(filteredDownloads[0] || null);
                          }
                        }}
                        className="edm-checkbox transition-transform active:scale-90"
                      />
                    </th>
                    <th
                      onClick={() => handleSort("name")}
                      className="py-2 px-3 w-[36%] xl:w-[40%] min-w-[170px] whitespace-nowrap cursor-pointer select-none hover:text-[var(--text-primary)]"
                    >
                      <div className="flex items-center gap-1">
                        <span>File Name</span>
                        {sortField === "name" && (sortDirection === "asc" ? <ChevronUp className="w-3 h-3 text-[var(--accent)]" /> : <ChevronDown className="w-3 h-3 text-[var(--accent)]" />)}
                      </div>
                    </th>
                    <th
                      onClick={() => handleSort("size")}
                      className="py-2 px-2 w-20 sm:w-24 text-center whitespace-nowrap cursor-pointer select-none hover:text-[var(--text-primary)]"
                    >
                      <div className="flex items-center justify-center gap-1">
                        <span>Size</span>
                        {sortField === "size" && (sortDirection === "asc" ? <ChevronUp className="w-3 h-3 text-[var(--accent)]" /> : <ChevronDown className="w-3 h-3 text-[var(--accent)]" />)}
                      </div>
                    </th>
                    <th
                      onClick={() => handleSort("progress")}
                      className="py-2 px-3 w-[26%] md:w-[24%] xl:w-[22%] min-w-[180px] whitespace-nowrap cursor-pointer select-none hover:text-[var(--text-primary)]"
                    >
                      <div className="flex items-center gap-1">
                        <span>Progress</span>
                        {sortField === "progress" && (sortDirection === "asc" ? <ChevronUp className="w-3 h-3 text-[var(--accent)]" /> : <ChevronDown className="w-3 h-3 text-[var(--accent)]" />)}
                      </div>
                    </th>
                    <th
                      onClick={() => handleSort("speed")}
                      className="py-2 px-2 w-24 md:w-28 text-center whitespace-nowrap cursor-pointer select-none hover:text-[var(--text-primary)]"
                    >
                      <div className="flex items-center justify-center gap-1">
                        <span>Speed</span>
                        {sortField === "speed" && (sortDirection === "asc" ? <ChevronUp className="w-3 h-3 text-[var(--accent)]" /> : <ChevronDown className="w-3 h-3 text-[var(--accent)]" />)}
                      </div>
                    </th>
                    <th className="py-2 px-3 pr-4 w-44 min-w-[176px] whitespace-nowrap text-center">
                      <span className="select-none">Actions</span>
                    </th>
                  </tr>
                </thead>
                <tbody className="text-xs">
                  {filteredDownloads.map((item) => {
                    const isSelected = selectedIds.includes(item.id);
                    return (
                      <tr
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
                        className={`group cursor-pointer table-row-3d ${
                          isSelected ? "table-row-selected-3d text-[var(--text-primary)]" : ""
                        }`}
                      >
                        <td className="py-2.5 px-2 text-center whitespace-nowrap" onClick={(e) => toggleSelect(item.id, e)}>
                          <input
                            type="checkbox"
                            checked={isSelected}
                            onClick={(e) => e.stopPropagation()}
                            onChange={() => {
                              const next = isSelected
                                ? selectedIds.filter((sid) => sid !== item.id)
                                : [...selectedIds, item.id];
                              setSelectedIds(next);
                              setSelectedDownload(next.length > 0 ? item : null);
                            }}
                            aria-label={`Select ${item.name}`}
                            className="edm-checkbox transition-transform active:scale-90"
                          />
                        </td>
                        <td className="py-2.5 px-3 truncate">
                          <div className="flex items-center gap-2 truncate">
                            <div className="p-1.5 rounded-lg icon-box-3d shrink-0">
                              {getCategoryIcon(item.category)}
                            </div>
                            <div className="truncate min-w-0">
                              <div className="font-medium text-[var(--text-primary)] truncate" title={item.name}>
                                {item.name}
                              </div>
                              <div className="text-[10px] text-[var(--text-muted)] truncate flex items-center gap-1">
                                <span className="truncate">{item.domain}</span>
                                <span>•</span>
                                <span className="shrink-0">
                                  {item.state === "downloading" && item.eta ? `ETA: ${item.eta}` : item.dateAdded}
                                </span>
                              </div>
                            </div>
                          </div>
                        </td>
                        <td className="py-3 px-2 tabular-nums text-xs text-[var(--text-secondary)] text-center whitespace-nowrap">
                          {formatBytes(item.sizeTotal)}
                        </td>
                        <td className="py-3 px-3 min-w-0 overflow-hidden">
                          <div className="space-y-1.5 min-w-0">
                            <div className="flex items-center justify-between text-xs tabular-nums min-w-0 gap-2">
                              <div className="flex items-center gap-1.5 shrink-0">
                                <span
                                  className={`w-1.5 h-1.5 rounded-full ${
                                    item.state === "completed"
                                      ? "bg-emerald-400"
                                      : item.state === "downloading"
                                        ? "bg-[var(--accent)]"
                                        : item.state === "paused"
                                          ? "bg-amber-400"
                                          : item.state === "failed"
                                            ? "bg-rose-400"
                                            : "bg-zinc-500"
                                  }`}
                                />
                                <span className="font-medium text-[var(--text-primary)]">
                                  {item.state === "completed" ? 100 : Math.min(99, item.progress)}%
                                </span>
                              </div>
                              <span className="text-[var(--text-secondary)] truncate text-right">
                                {formatBytes(item.state === "completed" ? (item.sizeTotal || item.sizeDone) : item.sizeDone)} / {formatBytes(item.sizeTotal || item.sizeDone)}
                              </span>
                            </div>
                            {/* Semantic Progress Bar (Completed=Emerald, Downloading=Accent+Sweep, Paused=Amber+Sweep, Failed=Rose, Queued=Zinc Sweep) */}
                            <div className="w-full h-1.5 rounded-full overflow-hidden track-3d relative bg-white/[0.06]">
                              {item.state === "queued" && item.progress === 0 ? (
                                <div className="w-1/4 h-full rounded-full bg-gradient-to-r from-transparent via-zinc-400/70 to-transparent edm-queue-sweep" />
                              ) : (
                                <>
                                  <div
                                    className={`h-full rounded-full transition-[width,background-color] duration-200 ease-linear ${
                                      item.state === "completed"
                                        ? "bg-emerald-500"
                                        : item.state === "downloading"
                                          ? "bg-[var(--accent)]"
                                          : item.state === "paused"
                                            ? "bg-amber-500/85"
                                            : item.state === "failed"
                                              ? "bg-rose-500/85"
                                              : "bg-zinc-500/70"
                                    }`}
                                    style={{
                                      width: `${item.state === "completed" ? 100 : Math.min(99, Math.max(0, item.progress))}%`,
                                    }}
                                  />
                                  {(item.state === "downloading" || item.state === "paused" || item.state === "queued") && (
                                    <div
                                      className="absolute inset-y-0 right-0 overflow-hidden pointer-events-none"
                                      style={{ left: `${Math.min(100, Math.max(0, item.progress))}%` }}
                                    >
                                      <div
                                        className={`w-1/3 h-full rounded-full bg-gradient-to-r from-transparent ${
                                          item.state === "paused"
                                            ? "via-amber-300/65"
                                            : item.state === "queued"
                                              ? "via-zinc-300/70"
                                              : "via-[var(--accent)]/60"
                                        } to-transparent edm-queue-sweep`}
                                      />
                                    </div>
                                  )}
                                </>
                              )}
                            </div>
                          </div>
                        </td>
                        <td className="py-3 px-2 tabular-nums font-semibold text-[var(--accent)] text-center whitespace-nowrap text-xs">
                          <div className="inline-flex items-center justify-center gap-1">
                            {item.state === "downloading" && (
                              <Zap className="w-3.5 h-3.5 fill-current shrink-0" />
                            )}
                            <span>{item.speed}</span>
                          </div>
                        </td>
                        <td className="py-3 px-3 pr-4 w-44 min-w-[176px] text-center whitespace-nowrap">
                          <div className="flex items-center justify-center gap-2">
                            {item.state === "completed" ? (
                              <Tooltip content="Open File" side="top">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    tauriOpenFile(item.id);
                                  }}
                                  className="w-8 h-8 rounded-full bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/25 flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Open ${item.name}`}
                                >
                                  <CheckCircle2 className="w-4 h-4 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                            ) : item.state === "downloading" ? (
                              <Tooltip content="Pause Download" side="top">
                                <button
                                  onClick={(e) => toggleDownloadState(item.id, e)}
                                  className="w-8 h-8 rounded-full bg-[var(--accent)]/15 text-[var(--accent)] hover:bg-[var(--accent)]/25 flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Pause ${item.name}`}
                                >
                                  <Pause className="w-4 h-4 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                            ) : item.state === "paused" ? (
                              <Tooltip content="Resume Download" side="top">
                                <button
                                  onClick={(e) => toggleDownloadState(item.id, e)}
                                  className="w-8 h-8 rounded-full bg-amber-500/15 text-amber-400 hover:bg-amber-500/25 flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Resume ${item.name}`}
                                >
                                  <Play className="w-4 h-4 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                            ) : item.state === "failed" ? (
                              <Tooltip content="Retry / Refresh" side="top">
                                <button
                                  onClick={(e) => {
                                    if (item.error_msg?.toLowerCase().includes("expire") || item.error_msg?.includes("401") || item.error_msg?.includes("403") || item.error_msg?.includes("410")) {
                                      e.stopPropagation();
                                      setRefreshModalTask(item);
                                    } else {
                                      toggleDownloadState(item.id, e);
                                    }
                                  }}
                                  className="w-8 h-8 rounded-full bg-rose-500/15 text-rose-400 hover:bg-rose-500/25 flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Retry ${item.name}`}
                                >
                                  <RotateCcw className="w-4 h-4 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                            ) : (
                              <Tooltip content="Start Download" side="top">
                                <button
                                  onClick={(e) => toggleDownloadState(item.id, e)}
                                  className="w-8 h-8 rounded-full bg-[var(--accent)]/15 text-[var(--accent)] hover:bg-[var(--accent)]/25 flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Start ${item.name}`}
                                >
                                  <Play className="w-4 h-4 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                            )}
                            <div className="inline-flex items-center p-0.5 rounded-full bg-white/[0.03] border border-[var(--border-dim)]">
                              <Tooltip content="Reveal in Explorer" side="top">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    tauriOpenFolder(item.id);
                                  }}
                                  className="w-7 h-7 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/[0.07] flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Reveal ${item.name} in Explorer`}
                                >
                                  <FolderOpen className="w-3.5 h-3.5 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                              <Tooltip content="Download Status" side="top">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setSelectedDownload(item);
                                    if (!selectedIds.includes(item.id)) {
                                      setSelectedIds([item.id]);
                                    }
                                    setIsInspectorOpen(true);
                                  }}
                                  className="w-7 h-7 rounded-full text-[var(--text-secondary)] hover:text-[var(--accent)] hover:bg-white/[0.07] flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Download Status for ${item.name}`}
                                >
                                  <Layers className="w-3.5 h-3.5 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                              <Tooltip content="Delete Task" side="top" align="end">
                                <button
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    handleRequestDelete(item.id, item.name);
                                  }}
                                  className="w-7 h-7 rounded-full text-[var(--text-secondary)] hover:text-rose-400 hover:bg-rose-500/12 flex items-center justify-center cursor-pointer transition-colors"
                                  aria-label={`Delete ${item.name}`}
                                >
                                  <Trash2 className="w-3.5 h-3.5 stroke-[1.75]" />
                                </button>
                              </Tooltip>
                            </div>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                  {filteredDownloads.length === 0 && (
                    <tr>
                      <td colSpan={6} className="py-24 text-center">
                        <div className="flex flex-col items-center justify-center gap-3">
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
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
  );
}

