import React, { useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  Download,
  ExternalLink,
  FolderOpen,
  Info,
  RefreshCw,
  Sparkles,
  Upload,
  Wrench,
} from "lucide-react";
import { EdmSettings, defaultSettings, saveSettings } from "../../types/settings";
import { OtaProgress, UpdateCheckResult, tauriOpenInstallerFolder } from "../../services/tauriBridge";
import { formatBytes } from "../../utils/format";

interface AboutSettingsTabProps {
  settings: EdmSettings;
  update: <K extends keyof EdmSettings>(section: K, patch: Partial<EdmSettings[K]>) => void;
  onUpdateSettings: (newSettings: EdmSettings) => void;
  appVersion: string;
  updateStatus: "idle" | "checking" | "update-available" | "up-to-date" | "downloading" | "ready" | "error";
  updateInfo: UpdateCheckResult | null;
  otaProgress: OtaProgress | null;
  updateError: string | null;
  lastCheckedTime: string;
  importStatus: { type: "success" | "error"; message: string } | null;
  diagStatus: { type: "success" | "error"; message: string } | null;
  diagBusy: boolean;
  handleCheckUpdate: () => void;
  handleInstallUpdate: () => void;
  handleExport: () => void;
  handleExportDiagnostics: () => void;
  handleImport: (e: React.ChangeEvent<HTMLInputElement>) => void;
}

export function AboutSettingsTab({
  settings,
  update,
  onUpdateSettings,
  appVersion,
  updateStatus,
  updateInfo,
  otaProgress,
  updateError,
  lastCheckedTime,
  importStatus,
  diagStatus,
  diagBusy,
  handleCheckUpdate,
  handleInstallUpdate,
  handleExport,
  handleExportDiagnostics,
  handleImport,
}: AboutSettingsTabProps) {
  const [confirmFactoryReset, setConfirmFactoryReset] = useState(false);
  return (            <section id="section-about" className="space-y-5">
              <div>
                <div className="flex items-center gap-2">
                  <Info className="w-4 h-4 text-[var(--accent)]" />
                  <h2 className="text-sm font-semibold text-[var(--text-primary)]">About &amp; Maintenance</h2>
                </div>
                <p className="text-xs text-[var(--text-muted)] mt-1">
                  Engine telemetry, version specifications, configuration backup/restore, and reset operations.
                </p>
              </div>

              {/* Version & Build Spec */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 flex items-center justify-between gap-4">
                <div className="flex items-center gap-3">
                  <img src="/logo.png" alt="EDM Logo" className="w-9 h-9 object-contain" />
                  <div>
                    <div className="flex items-center gap-2">
                      <span className="font-semibold text-sm text-[var(--text-primary)]">Evo Download Manager</span>
                      <span className="px-1.5 py-0.5 rounded text-[10px] font-mono font-semibold bg-[var(--accent-badge-bg)] text-[var(--accent-badge-text)] border border-[var(--accent-badge-border)]">
                        v{appVersion}
                      </span>
                    </div>
                    <p className="text-[11px] text-[var(--text-muted)] mt-0.5 font-mono">
                      x86_64-pc-windows-msvc • Tokio 1.43 • SQLite 3.46 WAL
                    </p>
                  </div>
                </div>
                <div className="text-right text-[11px] font-mono text-[var(--text-muted)] hidden sm:block">
                  <div>Tauri 2.0 Native Shell</div>
                  <div className="text-emerald-400">Zero Telemetry Leaks</div>
                </div>
              </div>

              {/* Software Updates & Check for Updates */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] divide-y divide-[var(--border-dim)]">
                <div className="p-4 space-y-3.5">
                  <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
                    <div>
                      <label className="text-xs font-semibold text-[var(--text-primary)] block">
                        Software Updates &amp; Pipeline
                      </label>
                      <span className="text-[11px] text-[var(--text-muted)]">
                        {updateStatus === "checking"
                          ? "Checking upstream GitHub releases and signature manifests..."
                          : updateStatus === "up-to-date"
                          ? `EDM is up to date (v${appVersion}). You are running the latest production build.`
                          : updateStatus === "update-available"
                          ? `A newer release (v${updateInfo?.latest_version}) is available for download!`
                          : updateStatus === "downloading"
                          ? `Downloading update package... ${otaProgress ? `${otaProgress.percent.toFixed(0)}% (${formatBytes(otaProgress.downloaded_bytes)} / ${formatBytes(otaProgress.total_bytes)})` : ""}`
                          : updateStatus === "ready"
                          ? "Download complete. Launching installer and restarting EDM..."
                          : updateStatus === "error"
                          ? `Update check failed: ${updateError || "Network error"}`
                          : `Current channel: Stable. Last checked: ${lastCheckedTime}`}
                      </span>
                    </div>

                    <div className="flex items-center gap-2 shrink-0">
                      {updateStatus === "up-to-date" && (
                        <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-xs font-semibold bg-emerald-500/15 text-emerald-400 border border-emerald-500/30">
                          <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
                          Up to Date
                        </span>
                      )}

                      {updateStatus === "update-available" && (
                        <button
                          onClick={handleInstallUpdate}
                          className="h-8 px-3 rounded-lg text-xs font-semibold inline-flex items-center gap-1.5 cursor-pointer bg-emerald-600 hover:bg-emerald-500 text-white transition-colors"
                          title="Download and install update automatically"
                        >
                          <Download className="w-3.5 h-3.5" />
                          <span>Update Now</span>
                        </button>
                      )}

                      {updateStatus === "error" && (
                        <div className="flex items-center gap-1.5">
                          <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-xs font-semibold bg-red-500/15 text-red-400 border border-red-500/30">
                            <AlertTriangle className="w-3.5 h-3.5 text-red-400" />
                            Failed
                          </span>
                          <button
                            onClick={updateInfo ? handleInstallUpdate : handleCheckUpdate}
                            className="h-8 px-2.5 rounded-lg text-xs font-medium inline-flex items-center gap-1 cursor-pointer bg-amber-500/15 text-amber-400 border border-amber-500/30 hover:bg-amber-500/25 transition-colors"
                            title={updateInfo ? "Retry update installation" : "Retry update check"}
                          >
                            <RefreshCw className="w-3 h-3" />
                            <span>Retry</span>
                          </button>
                          <button
                            onClick={() => tauriOpenInstallerFolder()}
                            className="h-8 px-2.5 rounded-lg text-xs font-medium inline-flex items-center gap-1 cursor-pointer bg-blue-500/15 text-blue-400 border border-blue-500/30 hover:bg-blue-500/25 transition-colors"
                            title="Open installer directory in File Explorer"
                          >
                            <FolderOpen className="w-3 h-3" />
                            <span>Open folder</span>
                          </button>
                        </div>
                      )}

                      <button
                        onClick={handleCheckUpdate}
                        disabled={updateStatus === "checking" || updateStatus === "downloading"}
                        className="h-8 px-3 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50 transition-colors"
                        title="Check for newer EDM versions on GitHub"
                      >
                        <RefreshCw
                          className={`w-3.5 h-3.5 text-[var(--accent)] ${
                            updateStatus === "checking" ? "animate-spin" : ""
                          }`}
                        />
                        <span>
                          {updateStatus === "checking"
                            ? "Checking..."
                            : updateStatus === "downloading"
                            ? "Downloading..."
                            : "Check for Updates"}
                        </span>
                      </button>
                    </div>
                  </div>

                  {/* Download Progress Bar */}
                  {(updateStatus === "downloading" || updateStatus === "ready") && (
                    <div className="p-3 rounded-lg bg-[var(--bg-chassis)] border border-[var(--border-dim)] space-y-2">
                      <div className="flex items-center justify-between text-xs">
                        <span className="font-semibold text-[var(--text-primary)]">
                          {updateStatus === "ready" ? "Installer Ready" : "Downloading Over-the-Air Update"}
                        </span>
                        <span className="font-mono text-[var(--accent)] font-bold">
                          {otaProgress ? `${otaProgress.percent.toFixed(0)}%` : "0%"}
                        </span>
                      </div>
                      <div className="w-full h-2 rounded-full bg-[var(--bg-card)] overflow-hidden border border-[var(--border-dim)]">
                        <div
                          className="h-full bg-gradient-to-r from-[var(--accent)] to-emerald-400 transition-all duration-150"
                          style={{ width: `${otaProgress ? otaProgress.percent : 0}%` }}
                        />
                      </div>
                      <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)] font-mono">
                        <span>
                          {otaProgress
                            ? `${formatBytes(otaProgress.downloaded_bytes)} of ${formatBytes(otaProgress.total_bytes)}`
                            : "Connecting..."}
                        </span>
                        <span>Target: {updateInfo?.asset_name || "EDM Setup"}</span>
                      </div>
                    </div>
                  )}

                  {/* Update Available Detail */}
                  {updateStatus === "update-available" && updateInfo && (
                    <div className="p-3.5 rounded-lg bg-[var(--bg-chassis)] border border-emerald-500/30 space-y-2">
                      <div className="flex items-center justify-between">
                        <div className="flex items-center gap-2">
                          <Sparkles className="w-4 h-4 text-emerald-400" />
                          <span className="text-xs font-semibold text-[var(--text-primary)]">
                            {updateInfo.release_name}
                          </span>
                          <span className="px-1.5 py-0.5 rounded text-[10px] font-mono font-semibold bg-emerald-500/20 text-emerald-400">
                            v{updateInfo.latest_version}
                          </span>
                        </div>
                        {/^https?:\/\//i.test(updateInfo.html_url || "") && (
                        <a
                          href={updateInfo.html_url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="text-[11px] text-[var(--accent)] hover:underline inline-flex items-center gap-1 font-medium"
                        >
                          <span>Release Notes</span>
                          <ExternalLink className="w-3 h-3" />
                        </a>
                        )}
                      </div>
                      {updateInfo.asset_name && (
                        <div className="text-[11px] text-[var(--text-muted)] font-mono flex items-center gap-2">
                          <span>Package: {updateInfo.asset_name}</span>
                          <span>•</span>
                          <span>Size: {formatBytes(updateInfo.asset_size)}</span>
                        </div>
                      )}
                    </div>
                  )}

                  {/* Dedicated Reinstall & Repair Mode trigger */}
                  <div className="text-right">
                    <button
                      onClick={() => {
                        window.location.hash = "#repair";
                        window.location.reload();
                      }}
                      className="text-[11px] text-[var(--text-muted)] hover:text-cyan-400 underline cursor-pointer inline-flex items-center gap-1"
                      title="Launch dedicated system repair utility"
                    >
                      <Wrench className="w-3 h-3 text-cyan-400" />
                      <span>Reinstall / Repair v{appVersion}</span>
                    </button>
                  </div>
                </div>

                <div className="px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2">
                  <label className="flex items-center gap-3 cursor-pointer group">
                    <input
                      type="checkbox"
                      checked={settings.general.autoCheckUpdates}
                      onChange={(e) => update("general", { autoCheckUpdates: e.target.checked })}
                      className="edm-checkbox"
                    />
                    <span className="text-xs font-medium text-[var(--text-secondary)] group-hover:text-[var(--text-primary)]">
                      Automatically check for updates on application launch
                    </span>
                  </label>

                  <span className="text-[10px] font-mono text-[var(--text-muted)]">
                    Channel: <span className="text-[var(--accent-badge-text)] font-semibold">Stable (Production)</span>
                  </span>
                </div>
              </div>

              {/* Backup & Import Configuration */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 space-y-3">
                <label className="text-xs font-semibold text-[var(--text-primary)] block">
                  Configuration Backup &amp; Migration
                </label>
                <div className="flex flex-wrap items-center gap-2.5">
                  <button
                    onClick={handleExport}
                    className="h-8 px-3 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer transition-colors"
                  >
                    <Download className="w-3.5 h-3.5 text-[var(--accent)]" />
                    <span>Backup Settings (JSON)</span>
                  </button>

                  <label className="h-8 px-3 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer transition-colors">
                    <Upload className="w-3.5 h-3.5 text-emerald-400" />
                    <span>Restore Settings...</span>
                    <input type="file" accept=".json" onChange={handleImport} className="hidden" />
                  </label>

                  <button
                    onClick={handleExportDiagnostics}
                    disabled={diagBusy}
                    className="h-8 px-3 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50 transition-colors"
                  >
                    <Archive className="w-3.5 h-3.5 text-sky-400" />
                    <span>{diagBusy ? "Exporting..." : "Export Diagnostic Bundle"}</span>
                  </button>
                </div>
                {importStatus && (
                  <p className={`text-xs font-medium ${importStatus.type === "success" ? "text-emerald-400" : "text-rose-400"}`}>
                    {importStatus.message}
                  </p>
                )}
                {diagStatus && (
                  <p className={`text-xs font-medium break-all ${diagStatus.type === "success" ? "text-emerald-400" : "text-rose-400"}`}>
                    {diagStatus.message}
                  </p>
                )}
              </div>

              {/* Danger Zone: Factory Reset */}
              <div className="p-4 rounded-xl border border-rose-500/30 bg-rose-500/5 space-y-2">
                <div className="flex items-center gap-2 text-rose-400 font-semibold text-xs">
                  <AlertTriangle className="w-4 h-4" />
                  <span>Factory Reset</span>
                </div>
                <p className="text-[11px] text-[var(--text-muted)]">
                  Permanently restores all EDM preferences, categories, and network configs to original defaults.
                </p>
                <div className="flex items-center gap-2">
                  <button
                    onClick={() => {
                      if (!confirmFactoryReset) {
                        setConfirmFactoryReset(true);
                        return;
                      }
                      setConfirmFactoryReset(false);
                      onUpdateSettings(defaultSettings);
                      saveSettings(defaultSettings);
                    }}
                    className="px-3 py-1.5 rounded-lg text-xs font-semibold bg-rose-500/20 text-rose-400 border border-rose-500/30 hover:bg-rose-500/30 cursor-pointer transition-colors"
                  >
                    {confirmFactoryReset ? "Confirm Factory Reset" : "Factory Reset All Settings"}
                  </button>
                  {confirmFactoryReset && (
                    <button
                      onClick={() => setConfirmFactoryReset(false)}
                      className="px-3 py-1.5 rounded-lg text-xs font-medium border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer transition-colors"
                    >
                      Cancel
                    </button>
                  )}
                </div>
              </div>
            </section>
  );
}

