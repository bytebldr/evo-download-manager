import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ShieldCheck } from "lucide-react";
import type { EdmSettings } from "../../types/settings";
import { Select } from "../ui/Select";

interface DetectedAntivirus {
  name: string;
  is_defender: boolean;
  enabled: boolean;
}

interface EngineSettingsTabProps {
  settings: EdmSettings;
  update: <K extends keyof EdmSettings>(section: K, patch: Partial<EdmSettings[K]>) => void;
}

export const EngineSettingsTab: React.FC<EngineSettingsTabProps> = ({
  settings,
  update,
}) => {
  const [detectedAvs, setDetectedAvs] = useState<DetectedAntivirus[]>([]);

  useEffect(() => {
    let active = true;
    invoke<DetectedAntivirus[]>("detect_antivirus_products")
      .then((list) => {
        if (active && Array.isArray(list)) setDetectedAvs(list);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const isWindows =
    typeof navigator !== "undefined" && /win/i.test(navigator.platform || navigator.userAgent);

  const avSummary =
    detectedAvs.length > 0
      ? `Detected: ${detectedAvs.map((a) => `${a.name}${a.enabled ? "" : " (off)"}`).join(", ")}`
      : isWindows
      ? "No antivirus product reported by Windows Security Center."
      : "Antivirus detection is Windows-only.";

  return (
    <section id="section-engine" className="space-y-5">
      <div>
        <div className="flex items-center gap-2">
          <ShieldCheck className="w-4 h-4 text-[var(--accent)]" />
          <h2 className="text-sm font-semibold text-[var(--text-primary)]">Security &amp; Core Engine</h2>
        </div>
        <p className="text-xs text-[var(--text-muted)] mt-1">
          Post-download antivirus scanning, Mark of the Web protection, and transport security policies.
        </p>
      </div>

      <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] divide-y divide-[var(--border-dim)]">
        <div className="px-4 py-3">
          <label className="text-xs font-semibold text-[var(--text-primary)] block">Download Security</label>
        </div>

        <div className="px-4 py-3 flex flex-col sm:flex-row sm:items-center justify-between gap-3">
          <div>
            <span className="font-medium text-xs text-[var(--text-primary)] block">Post-Download Security Scan</span>
            <span className="text-[11px] text-[var(--text-muted)] block">
              Runs only when a download finishes (zero idle memory overhead).
            </span>
            <span className="text-[10px] text-[var(--text-muted)] block mt-0.5">{avSummary}</span>
          </div>
          <Select
            value={settings.security?.scanMode || "motw_only"}
            onChange={(val) => update("security", { scanMode: val as NonNullable<EdmSettings["security"]["scanMode"]> })}
            ariaLabel="Post-Download Security Scan"
            align="right"
            className="w-64 shrink-0"
            options={[
              { value: "motw_only", label: "Mark of the Web only (Default)" },
              { value: "auto", label: "Auto-detect (respect 3rd-party AV)" },
              { value: "defender", label: "Windows Defender scan (MpCmdRun)" },
              { value: "off", label: "Off (no scan or Mark of the Web)" },
            ]}
          />
        </div>

        <label className="px-4 py-3 flex items-center justify-between gap-4 cursor-pointer group">
          <div>
            <span className="text-xs font-medium text-[var(--text-primary)] block">
              Block unencrypted plain HTTP downloads
            </span>
            <span className="text-[11px] text-[var(--text-muted)]">
              Require HTTPS for new downloads; rejects plain http:// links.
            </span>
          </div>
          <input
            type="checkbox"
            checked={settings.security.blockInsecureHttp}
            onChange={(e) => update("security", { blockInsecureHttp: e.target.checked })}
            className="edm-checkbox"
          />
        </label>
      </div>

      <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 space-y-3">
        <label className="text-xs font-semibold text-[var(--text-primary)] block">
          Core Engine Architecture
        </label>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <div className="p-3 rounded-lg bg-[var(--bg-chassis)] border border-[var(--border-dim)]">
            <span className="text-xs font-semibold text-[var(--text-primary)] block">
              {isWindows ? "NTFS Sparse Allocation" : "Direct Offset Writes"}
            </span>
            <span className="text-[11px] text-[var(--text-muted)] mt-0.5 block">
              {isWindows
                ? "Requests sparse allocation on NTFS volumes to avoid pre-zeroing large files."
                : "Writes segments directly to their target file offsets without merging temp parts."}
            </span>
            <span
              className={`mt-2 inline-block text-[10px] font-mono ${
                isWindows ? "text-emerald-400" : "text-[var(--text-muted)]"
              }`}
            >
              {isWindows
                ? "FSCTL_SET_SPARSE (NTFS, best-effort)"
                : "FSCTL_SET_SPARSE unavailable (Windows only)"}
            </span>
          </div>

          <div className="p-3 rounded-lg bg-[var(--bg-chassis)] border border-[var(--border-dim)]">
            <span className="text-xs font-semibold text-[var(--text-primary)] block">
              Flush-Before-Checkpoint &amp; Checksums
            </span>
            <span className="text-[11px] text-[var(--text-muted)] mt-0.5 block">
              Crash-consistent WAL recovery and automatic hash verification whenever a server advertises a digest.
            </span>
            <span className="mt-2 inline-block text-[10px] font-mono text-emerald-400">
              Always Enforced
            </span>
          </div>
        </div>
      </div>
    </section>
  );
};
