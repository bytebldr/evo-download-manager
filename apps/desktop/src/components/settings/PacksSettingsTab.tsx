import React, { useEffect, useState } from "react";
import { Cpu, Film, Globe, Layers, Package, Server, Share2, Sparkles } from "lucide-react";
import { FEATURE_PACKS } from "../../types/featurePacks";
import { isTauri, tauriGetFeaturePacks } from "../../services/tauriBridge";

interface LiveFeaturePack {
  id: string;
  name: string;
  version: string;
  active: boolean;
  installed: boolean;
  description: string;
  capabilities: string[];
}

export const PacksSettingsTab: React.FC = () => {
  const [packs, setPacks] = useState<LiveFeaturePack[]>(() =>
    isTauri()
      ? []
      : FEATURE_PACKS.map((p) => ({
          id: p.id,
          name: p.name,
          version: p.version,
          active: p.status === "core" || p.status === "ready",
          installed: p.status === "core" || p.status === "ready" || p.status === "installed",
          description: p.description,
          capabilities: p.capabilities,
        }))
  );
  const [loading, setLoading] = useState<boolean>(isTauri());

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    tauriGetFeaturePacks()
      .then((res) => {
        if (!active) return;
        const normalized: LiveFeaturePack[] = res
          .filter((item): item is LiveFeaturePack => Boolean(item && typeof item.id === "string"))
          .map((item) => ({
            id: item.id,
            name: String(item.name || item.id),
            version: String(item.version || "unknown"),
            active: Boolean(item.active),
            installed: Boolean(item.installed),
            description: String(item.description || ""),
            capabilities: Array.isArray(item.capabilities) ? item.capabilities.map(String) : [],
          }));
        setPacks(normalized);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const installedCount = packs.filter((p) => p.installed).length;

  return (
    <section id="section-packs" className="space-y-5">
      <div className="flex flex-col sm:flex-row sm:items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2">
            <Package className="w-4 h-4 text-[var(--accent)]" />
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">Feature Packs &amp; Protocol Engines</h2>
          </div>
          <p className="text-xs text-[var(--text-muted)] mt-1">
            Live status reported by the backend engine for built-in protocol adapters and external tool bridges.
          </p>
        </div>
        <span className="text-xs font-medium text-[var(--text-muted)] shrink-0">
          {loading ? "Checking..." : `${installedCount} / ${packs.length} Installed`}
        </span>
      </div>

      {loading ? (
        <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 text-xs text-[var(--text-muted)]">
          Querying installed protocol packs...
        </div>
      ) : packs.length === 0 ? (
        <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 text-xs text-[var(--text-muted)]">
          Unable to read feature pack status from backend engine.
        </div>
      ) : (
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2.5">
          {packs.map((pack) => (
            <div
              key={pack.id}
              className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-3 flex flex-col gap-2 min-w-0"
            >
              <div className="flex items-center justify-between gap-2 min-w-0">
                <div className="flex items-center gap-2.5 min-w-0">
                  <div className="p-1.5 rounded bg-[var(--bg-chassis)] border border-[var(--border-dim)] shrink-0">
                    {pack.id === "http_pack" && <Globe className="w-4 h-4 text-blue-400" />}
                    {pack.id === "bittorrent_pack" && <Share2 className="w-4 h-4 text-emerald-400" />}
                    {pack.id === "ftp_pack" && <Server className="w-4 h-4 text-amber-400" />}
                    {pack.id === "m3u8_pack" && <Film className="w-4 h-4 text-cyan-400" />}
                    {pack.id === "ffmpeg_pack" && <Layers className="w-4 h-4 text-pink-400" />}
                    {pack.id === "yt_dlp_pack" && <Sparkles className="w-4 h-4 text-rose-400" />}
                    {pack.id === "github_pack" && <Package className="w-4 h-4 text-slate-300" />}
                    {pack.id === "huggingface_pack" && <Cpu className="w-4 h-4 text-yellow-400" />}
                    {pack.id === "aria2_pack" && <Server className="w-4 h-4 text-teal-400" />}
                  </div>
                  <span className="text-xs font-medium text-[var(--text-primary)] truncate" title={pack.name}>
                    {pack.name}
                  </span>
                </div>
                <span
                  className={`shrink-0 text-[10px] font-medium px-1.5 py-0.5 rounded border ${
                    pack.installed && pack.active
                      ? "text-emerald-400 bg-emerald-500/10 border-emerald-500/30"
                      : pack.installed
                      ? "text-[var(--accent-badge-text)] bg-[var(--accent-badge-bg)] border-[var(--accent-badge-border)]"
                      : "text-[var(--text-muted)] bg-[var(--bg-chassis)] border-[var(--border-dim)]"
                  }`}
                >
                  {pack.installed ? (pack.active ? "Active" : "Installed") : "Not Installed"}
                </span>
              </div>
              {pack.description && (
                <p className="text-[11px] text-[var(--text-muted)] leading-snug">{pack.description}</p>
              )}
              <div className="flex items-center justify-between gap-2 pt-1 border-t border-[var(--border-dim)]">
                <span className="font-mono text-[10px] text-[var(--text-secondary)] truncate" title={pack.version}>
                  {pack.version}
                </span>
              </div>
            </div>
          ))}
        </div>
      )}
    </section>
  );
};
