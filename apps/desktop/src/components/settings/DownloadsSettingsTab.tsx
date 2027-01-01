import { Download, Folder, FolderOpen, HardDrive, Plus, Trash2 } from "lucide-react";
import { EdmSettings, saveSettings } from "../../types/settings";
import { DiskFreeSpace } from "../../services/tauriBridge";
import { RoutingAndCategoryPanel } from "../../features/routing";
import { Tooltip } from "../ui/Tooltip";
import { Select } from "../ui/Select";

interface DownloadsSettingsTabProps {
  settings: EdmSettings;
  update: <K extends keyof EdmSettings>(section: K, patch: Partial<EdmSettings[K]>) => void;
  onUpdateSettings: (newSettings: EdmSettings) => void;
  diskSpace: DiskFreeSpace | null;
  customCatName: string;
  setCustomCatName: (v: string) => void;
  customCatExt: string;
  setCustomCatExt: (v: string) => void;
  handleAddCategory: () => void;
  categoryError?: string | null;
  handleDeleteCategory: (id: string) => void;
  handleBrowseFolder: () => void;
  handleBrowseCategoryFolder: (catId: string, currentPath: string) => void;
  handleFolderModeSwitch: (mode: "auto" | "fixed" | "none" | "flat") => void;
  updateFixedDirectory: (dir: string) => void;
}

export function DownloadsSettingsTab({
  settings,
  update,
  onUpdateSettings,
  diskSpace,
  customCatName,
  setCustomCatName,
  customCatExt,
  setCustomCatExt,
  handleAddCategory,
  categoryError,
  handleDeleteCategory,
  handleBrowseFolder,
  handleBrowseCategoryFolder,
  handleFolderModeSwitch,
  updateFixedDirectory,
}: DownloadsSettingsTabProps) {
  return (            <section id="section-downloads" className="space-y-5">
              <div>
                <div className="flex items-center gap-2">
                  <Download className="w-4 h-4 text-[var(--accent)]" />
                  <h2 className="text-sm font-semibold text-[var(--text-primary)]">Downloads &amp; Storage</h2>
                </div>
                <p className="text-xs text-[var(--text-muted)] mt-1">
                  Manage intelligent folder routing, multi-stream concurrency limits, conflict handling, and category maps.
                </p>
              </div>

              {/* Default Download Folder Strategy */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] divide-y divide-[var(--border-dim)]">
                <div className="p-4 flex items-center justify-between gap-3">
                  <div>
                    <label className="text-xs font-semibold text-[var(--text-primary)] block">
                      Download Directory &amp; Storage Strategy
                    </label>
                    <span className="text-[11px] text-[var(--text-muted)]">
                      Choose between category-based automated sorting or a fixed custom directory.
                    </span>
                  </div>
                  <span className="text-[10px] uppercase font-mono px-2 py-0.5 rounded bg-[var(--accent-badge-bg)] text-[var(--accent-badge-text)] font-semibold border border-[var(--accent-badge-border)] shrink-0">
                    Smart Engine
                  </span>
                </div>

                <div className="p-4 grid grid-cols-1 md:grid-cols-2 gap-3">
                  {/* Option 1: Fixed Target Directory (Recommended) */}
                  <div
                    onClick={() => handleFolderModeSwitch("fixed")}
                    className={`p-3.5 rounded-lg border transition-colors cursor-pointer flex flex-col justify-between ${
                      settings.storage.folderMode === "fixed"
                        ? "bg-[var(--bg-active)] border-[var(--accent)]"
                        : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                    }`}
                  >
                    <div>
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex items-center gap-2">
                          <div
                            className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                              settings.storage.folderMode === "fixed"
                                ? "border-[var(--accent)] bg-[var(--accent)]"
                                : "border-[var(--border-subtle)] bg-[var(--bg-card)]"
                            }`}
                          >
                            {settings.storage.folderMode === "fixed" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                          </div>
                          <span className="font-semibold text-xs text-[var(--text-primary)]">
                            Fixed Target Directory
                          </span>
                        </div>
                        <span className="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-emerald-500/15 text-emerald-400 border border-emerald-500/30">
                          Recommended
                        </span>
                      </div>
                      <p className="text-[11px] text-[var(--text-muted)] mt-2">
                        Creates an EDM folder with Programs, Video, Audio, Pictures, Documents, and Archives subfolders inside your chosen directory.
                      </p>
                    </div>

                    <div className="mt-3 pt-3 border-t border-[var(--border-dim)] space-y-2" onClick={(e) => e.stopPropagation()}>
                      <div className="flex items-center gap-2">
                        <div className="flex-1 relative">
                          <Folder className="w-3.5 h-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)] pointer-events-none" />
                          <input
                            type="text"
                            value={settings.downloads.defaultDirectory}
                            onChange={(e) => updateFixedDirectory(e.target.value)}
                            className="w-full h-8 pl-8 pr-2.5 rounded-lg text-xs font-mono bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-primary)] focus:outline-none focus:border-[var(--accent)]"
                          />
                        </div>
                        <Tooltip content="Choose folder" side="top" align="end">
                          <button
                            onClick={handleBrowseFolder}
                            aria-label="Choose folder"
                            className="h-8 px-2.5 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer shrink-0 transition-colors"
                          >
                            <FolderOpen className="w-3.5 h-3.5 text-[var(--accent)]" />
                            <span>Browse</span>
                          </button>
                        </Tooltip>
                      </div>

                      <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)] font-mono pt-0.5">
                        <div className="flex items-center gap-1.5">
                          <HardDrive className="w-3 h-3 text-emerald-400" />
                          <span>Volume ({diskSpace?.drive || "C:"})</span>
                        </div>
                        <span className="text-emerald-400 font-semibold">
                          {diskSpace && diskSpace.total_bytes > 0 ? `${diskSpace.pct_free}% Free` : "Online"}
                        </span>
                      </div>
                    </div>
                  </div>

                  {/* Option 2: Intelligent Categorization */}
                  <div
                    onClick={() => handleFolderModeSwitch("auto")}
                    className={`p-3.5 rounded-lg border transition-colors cursor-pointer flex flex-col justify-between ${
                      settings.storage.folderMode === "auto"
                        ? "bg-[var(--bg-active)] border-[var(--accent)]"
                        : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                    }`}
                  >
                    <div>
                      <div className="flex items-center gap-2">
                        <div
                          className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                            settings.storage.folderMode === "auto"
                              ? "border-[var(--accent)] bg-[var(--accent)]"
                              : "border-[var(--border-subtle)] bg-[var(--bg-card)]"
                          }`}
                        >
                          {settings.storage.folderMode === "auto" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                        </div>
                        <span className="font-semibold text-xs text-[var(--text-primary)]">
                          Intelligent Categorization
                        </span>
                      </div>
                      <p className="text-[11px] text-[var(--text-muted)] mt-2">
                        Inspects MIME signatures to auto-sort into Windows Known Folders (Videos, Music, Pictures, Documents) and Downloads.
                      </p>
                    </div>

                    <div className="mt-3 pt-3 border-t border-[var(--border-dim)] text-[11px] text-[var(--text-muted)]">
                      Uses OS Known Folders automatically for matching file types.
                    </div>
                  </div>

                  {/* Option 3: Flat Folder */}
                  <div
                    onClick={() => handleFolderModeSwitch("flat")}
                    className={`p-3.5 rounded-lg border transition-colors cursor-pointer flex flex-col justify-between ${
                      settings.storage.folderMode === "flat"
                        ? "bg-[var(--bg-active)] border-[var(--accent)]"
                        : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                    }`}
                  >
                    <div>
                      <div className="flex items-center gap-2">
                        <div
                          className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                            settings.storage.folderMode === "flat"
                              ? "border-[var(--accent)] bg-[var(--accent)]"
                              : "border-[var(--border-subtle)] bg-[var(--bg-card)]"
                          }`}
                        >
                          {settings.storage.folderMode === "flat" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                        </div>
                        <span className="font-semibold text-xs text-[var(--text-primary)]">
                          Flat Directory (No Subfolders)
                        </span>
                      </div>
                      <p className="text-[11px] text-[var(--text-muted)] mt-2">
                        Saves every download directly into your default directory without creating EDM or category subfolders.
                      </p>
                    </div>
                  </div>

                  {/* Option 4: None (No Automatic Sorting) */}
                  <div
                    onClick={() => handleFolderModeSwitch("none")}
                    className={`p-3.5 rounded-lg border transition-colors cursor-pointer flex flex-col justify-between ${
                      settings.storage.folderMode === "none"
                        ? "bg-[var(--bg-active)] border-[var(--accent)]"
                        : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                    }`}
                  >
                    <div>
                      <div className="flex items-center gap-2">
                        <div
                          className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                            settings.storage.folderMode === "none"
                              ? "border-[var(--accent)] bg-[var(--accent)]"
                              : "border-[var(--border-subtle)] bg-[var(--bg-card)]"
                          }`}
                        >
                          {settings.storage.folderMode === "none" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                        </div>
                        <span className="font-semibold text-xs text-[var(--text-primary)]">
                          None (Manual Only)
                        </span>
                      </div>
                      <p className="text-[11px] text-[var(--text-muted)] mt-2">
                        Disables automatic category folder routing; downloads use the default directory unless overridden per task.
                      </p>
                    </div>
                  </div>
                </div>

                {/* Download Deletion Policy (moved from General) */}
                <div className="px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                  <div>
                    <span className="font-medium text-xs text-[var(--text-primary)] block">Download Deletion Policy</span>
                    <span className="text-[11px] text-[var(--text-muted)]">Choose default behavior when removing completed downloads from your list.</span>
                  </div>
                  <Select
                    value={settings.general.deletePreference || "always_ask"}
                    onChange={(val) => update("general", { deletePreference: val as "always_ask" | "list_only" | "delete_file" })}
                    ariaLabel="Download Deletion Policy"
                    align="right"
                    className="w-64 shrink-0"
                    options={[
                      { value: "always_ask", label: "Always ask (show confirmation)" },
                      { value: "list_only", label: "Remove from list only (keep files)" },
                      { value: "delete_file", label: "Delete file and remove from list" },
                    ]}
                  />
                </div>
              </div>

              {/* Filename Conflict Policy */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 space-y-3">
                <label className="text-xs font-semibold text-[var(--text-primary)] block">
                  File Collision &amp; Conflict Policy
                </label>
                <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
                  {[
                    { id: "ask" as const, label: "Ask Every Time", desc: "Show resolution dialog" },
                    { id: "rename" as const, label: "Auto-Rename (1)", desc: "Append numerical counter" },
                    { id: "overwrite" as const, label: "Overwrite File", desc: "Replace target completely" },
                    { id: "skip" as const, label: "Skip Download", desc: "Ignore duplicate tasks" },
                  ].map((p) => {
                    const isSel = settings.storage.filenameConflictPolicy === p.id;
                    return (
                      <button
                        key={p.id}
                        onClick={() => update("storage", { filenameConflictPolicy: p.id })}
                        className={`p-2.5 rounded-lg border text-left cursor-pointer transition-colors ${
                          isSel
                            ? "bg-[var(--bg-active)] border-[var(--accent)] font-semibold"
                            : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                        }`}
                      >
                        <div className="text-xs text-[var(--text-primary)]">{p.label}</div>
                        <div className="text-[10px] text-[var(--text-muted)] mt-0.5">{p.desc}</div>
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Multi-Stream Concurrency & Segment Acceleration */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] divide-y divide-[var(--border-dim)]">
                {/* Ask Before Download Toggle */}
                <div className="px-4 py-3 flex items-center justify-between gap-4 border-b border-[var(--border-dim)]">
                  <div className="space-y-0.5">
                    <span className="font-semibold text-xs text-[var(--text-primary)] block">
                      Ask before starting captured downloads
                    </span>
                    <span className="text-[11px] text-[var(--text-muted)] block">
                      Show the Add Download confirmation dialog when a download link is captured from the browser. When disabled, downloads start immediately.
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.downloads.askBeforeDownload ?? true}
                    onChange={(e) => update("downloads", { askBeforeDownload: e.target.checked })}
                    className="edm-checkbox shrink-0"
                  />
                </div>

                {/* Auto-Extract Downloaded Archives Toggle */}
                <div className="px-4 py-3 space-y-2.5">
                  <div className="flex items-center justify-between gap-4">
                    <div className="space-y-0.5">
                      <span className="font-semibold text-xs text-[var(--text-primary)] block">
                        Auto-extract downloaded archives
                      </span>
                      <span className="text-[11px] text-[var(--text-muted)] block">
                        Safely extract .zip, .tar.gz, and .7z files into a subfolder after download completes (off by default).
                      </span>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.downloads.autoExtractArchives ?? false}
                      onChange={(e) => update("downloads", { autoExtractArchives: e.target.checked })}
                      className="edm-checkbox shrink-0"
                    />
                  </div>
                  {settings.downloads.autoExtractArchives && (
                    <label className="flex items-center justify-between gap-4 pl-4 pt-1 border-t border-[var(--border-dim)] cursor-pointer">
                      <span className="text-[11px] text-[var(--text-secondary)]">
                        Move archive to Recycle Bin after successful extraction
                      </span>
                      <input
                        type="checkbox"
                        checked={settings.downloads.deleteArchiveAfterExtract ?? false}
                        onChange={(e) => update("downloads", { deleteArchiveAfterExtract: e.target.checked })}
                        className="edm-checkbox shrink-0"
                      />
                    </label>
                  )}
                </div>

                {/* Auto-Adaptive Engine Toggle */}
                <div className="px-4 py-3 flex items-center justify-between gap-4">
                  <div className="space-y-0.5">
                    <div className="flex items-center gap-2">
                      <span className="font-semibold text-xs text-[var(--text-primary)]">
                        Auto-Adaptive Engine
                      </span>
                      <span className="px-1.5 py-0.5 rounded text-[10px] font-semibold bg-emerald-500/15 text-emerald-400 border border-emerald-500/30">
                        Recommended
                      </span>
                    </div>
                    <span className="text-[11px] text-[var(--text-muted)] block">
                      Automatic HTTP/2 vs HTTP/1.1 protocol detection, dynamic BDP stream scaling, work-stealing, and speculative tail hedging.
                    </span>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.downloads.autoAdaptiveStreams ?? true}
                    onChange={(e) => update("downloads", { autoAdaptiveStreams: e.target.checked })}
                    className="edm-checkbox shrink-0"
                  />
                </div>

                <div className="p-4 space-y-3">
                  <label className="text-xs font-semibold text-[var(--text-primary)] block">
                    Multi-Stream Acceleration &amp; Concurrency Limits
                  </label>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                    {/* Active Concurrency */}
                    <div className="p-3 rounded-lg bg-[var(--bg-chassis)] border border-[var(--border-dim)] space-y-2">
                      <div className="flex justify-between items-center text-xs">
                        <span className="font-medium text-[var(--text-secondary)]">Max Simultaneous Tasks</span>
                        <span className="font-mono font-bold text-[var(--accent)] text-sm">
                          {settings.downloads.maxActiveDownloads} Downloads
                        </span>
                      </div>
                      <input
                        type="range"
                        min={1}
                        max={10}
                        value={settings.downloads.maxActiveDownloads}
                        onChange={(e) => update("downloads", { maxActiveDownloads: Number(e.target.value) })}
                        className="w-full accent-[var(--accent)] cursor-pointer"
                      />
                      <div className="flex justify-between text-[10px] text-[var(--text-muted)] font-mono">
                        <span>1 (Sequential)</span>
                        <span>5</span>
                        <span>10 (Maximum)</span>
                      </div>
                    </div>

                    {/* Max Connection Ceiling */}
                    <div className="p-3 rounded-lg bg-[var(--bg-chassis)] border border-[var(--border-dim)] space-y-2">
                      <div className="flex justify-between items-center text-xs">
                        <span className="font-medium text-[var(--text-secondary)]">Max Connection Ceiling</span>
                        <span className="font-mono font-bold text-[var(--accent)] text-sm">
                          Up to {Math.max(4, Math.min(64, settings.downloads.maxConnectionsPerFile || 32))} Streams
                        </span>
                      </div>
                      <input
                        type="range"
                        min={4}
                        max={64}
                        value={Math.max(4, Math.min(64, settings.downloads.maxConnectionsPerFile || 32))}
                        onChange={(e) => update("downloads", { maxConnectionsPerFile: Number(e.target.value) })}
                        className="w-full accent-[var(--accent)] cursor-pointer"
                      />
                      <div className="flex justify-between text-[10px] text-[var(--text-muted)] font-mono">
                        <span>4 Max</span>
                        <span>32 (Default)</span>
                        <span>64 Max</span>
                      </div>
                    </div>
                  </div>
                </div>

                {/* Segmentation Strategy Segmented Control */}
                <div className="p-4 space-y-2.5">
                  <label className="text-xs font-semibold text-[var(--text-primary)] block">
                    Dynamic Byte-Range Splitting Strategy
                  </label>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                    {[
                      {
                        id: "automatic" as const,
                        label: "Automatic (Dynamic Range)",
                        desc: "Splits into byte-ranges when HTTP 206 advertised",
                      },
                      {
                        id: "aggressive" as const,
                        label: "Aggressive Multi-Stream",
                        desc: "Immediately probes and partitions chunks",
                      },
                      {
                        id: "disabled" as const,
                        label: "Single Stream Only",
                        desc: "Strict 1-thread mode for fragile servers",
                      },
                    ].map((mode) => (
                      <button
                        key={mode.id}
                        onClick={() => update("downloads", { segmentedDownloads: mode.id })}
                        className={`p-2.5 rounded-lg border text-left cursor-pointer transition-colors ${
                          settings.downloads.segmentedDownloads === mode.id
                            ? "bg-[var(--bg-active)] border-[var(--accent)] font-semibold"
                            : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                        }`}
                      >
                        <div className="text-xs text-[var(--text-primary)]">{mode.label}</div>
                        <div className="text-[10px] text-[var(--text-muted)] mt-0.5">{mode.desc}</div>
                      </button>
                    ))}
                  </div>
                </div>
              </div>

              {/* Smart Category Rules Table */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 space-y-3">
                <div className="flex items-center justify-between">
                  <label className="text-xs font-semibold text-[var(--text-primary)] block">
                    Extension-to-Folder Mapping Rules
                  </label>
                  <span className="text-[11px] text-[var(--text-muted)]">
                    {settings.categories.length} Registered Categories
                  </span>
                </div>

                <div className="rounded-lg border border-[var(--border-dim)] overflow-x-auto bg-[var(--bg-chassis)]">
                  <table className="w-full text-left text-xs table-fixed min-w-[600px]">
                    <thead className="bg-[var(--bg-card)] border-b border-[var(--border-dim)] text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                      <tr>
                        <th className="py-2 px-3 w-12 text-center">Active</th>
                        <th className="py-2 px-3 w-28">Category</th>
                        <th className="py-2 px-3 w-5/12">Extensions</th>
                        <th className="py-2 px-3">Destination Path</th>
                        <th className="py-2 px-3 w-14 text-right">Action</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-[var(--border-dim)] font-mono text-[11px]">
                      {settings.categories.map((cat) => (
                        <tr key={cat.id} className="hover:bg-[var(--bg-card-hover)]">
                          <td className="py-2 px-3 w-12 text-center">
                            <input
                              type="checkbox"
                              checked={cat.enabled}
                              onChange={(e) => {
                                const updatedCats = settings.categories.map((c) =>
                                  c.id === cat.id ? { ...c, enabled: e.target.checked } : c
                                );
                                onUpdateSettings({ ...settings, categories: updatedCats });
                                saveSettings({ ...settings, categories: updatedCats });
                              }}
                              className="w-4 h-4 rounded accent-[var(--accent)] cursor-pointer"
                            />
                          </td>
                          <td className="py-2 px-3 w-28 font-semibold text-[var(--text-primary)]">{cat.name}</td>
                          <td className="py-2 px-3 w-5/12">
                            <div className="flex flex-wrap gap-1.5 items-center">
                              {cat.extensions.map((ext) => (
                                <span
                                  key={ext}
                                  className="px-1 py-0.5 rounded bg-[var(--bg-card)] border border-[var(--border-dim)] text-[10px]"
                                >
                                  .{ext}
                                </span>
                              ))}
                            </div>
                          </td>
                          <td className="py-2 px-3 text-[var(--text-muted)]">
                            <div className="flex items-center justify-between gap-1.5">
                              <span className="truncate flex-1 font-mono text-[11px]" title={cat.destinationDirectory || "Inherit default"}>
                                {cat.destinationDirectory || "(Inherit default)"}
                              </span>
                              <Tooltip content="Browse folder" side="top">
                                <button
                                  onClick={() => handleBrowseCategoryFolder(cat.id, cat.destinationDirectory)}
                                  aria-label="Browse category folder"
                                  className="p-1 rounded hover:bg-white/10 text-[var(--text-muted)] hover:text-[var(--accent)] transition-colors shrink-0 cursor-pointer"
                                >
                                  <FolderOpen className="w-3.5 h-3.5" />
                                </button>
                              </Tooltip>
                            </div>
                          </td>
                          <td className="py-2 px-3 w-14 text-right">
                            <Tooltip content="Delete Rule" side="top" align="end">
                              <button
                                onClick={() => handleDeleteCategory(cat.id)}
                                aria-label="Delete rule"
                                className="p-1 rounded text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/10 cursor-pointer"
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </button>
                            </Tooltip>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>

                {/* Add Custom Rule Strip */}
                <div className="flex items-center gap-2 pt-1">
                  <input
                    type="text"
                    placeholder="New Category (e.g. Torrents)"
                    value={customCatName}
                    onChange={(e) => setCustomCatName(e.target.value)}
                    className="flex-1 h-8 px-2.5 rounded-lg text-xs bg-[var(--bg-chassis)] border border-[var(--border-subtle)] text-[var(--text-primary)] focus:outline-none focus:border-[var(--accent)]"
                  />
                  <input
                    type="text"
                    placeholder="Extensions (e.g. torrent, magnet)"
                    value={customCatExt}
                    onChange={(e) => setCustomCatExt(e.target.value)}
                    className="flex-1 h-8 px-2.5 rounded-lg text-xs bg-[var(--bg-chassis)] border border-[var(--border-subtle)] text-[var(--text-primary)] focus:outline-none focus:border-[var(--accent)]"
                  />
                  <button
                    onClick={handleAddCategory}
                    className="h-8 px-3 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1 cursor-pointer shrink-0 transition-colors"
                  >
                    <Plus className="w-3.5 h-3.5 text-[var(--accent)]" />
                    <span>Add Rule</span>
                  </button>
                </div>
                {categoryError && (
                  <p className="text-[11px] text-rose-400 font-medium">{categoryError}</p>
                )}
              </div>

              {/* Per-Category Concurrency & Bandwidth Policies */}
              <RoutingAndCategoryPanel mode="categories" />
            </section>
  );
}

