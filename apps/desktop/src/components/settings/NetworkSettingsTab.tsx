import { useState } from "react";
import { Check, Copy, Eye, EyeOff, Globe, Key } from "lucide-react";
import { EdmSettings } from "../../types/settings";
import { RoutingAndCategoryPanel } from "../../features/routing";
import { motion } from "motion/react";
import { springs } from "../../utils/motion";
import { Select } from "../ui/Select";

interface NetworkSettingsTabProps {
  settings: EdmSettings;
  update: <K extends keyof EdmSettings>(section: K, patch: Partial<EdmSettings[K]>) => void;
  wsToken: string;
  copiedToken: boolean;
  handleCopyToken: () => void;
  appVersion: string;
}

export function NetworkSettingsTab({
  settings,
  update,
  wsToken,
  copiedToken,
  handleCopyToken,
  appVersion,
}: NetworkSettingsTabProps) {
  const [showToken, setShowToken] = useState(false);
  return (            <section id="section-network" className="space-y-5">
              <div>
                <div className="flex items-center gap-2">
                  <Globe className="w-4 h-4 text-[var(--accent)]" />
                  <h2 className="text-sm font-semibold text-[var(--text-primary)]">Network &amp; Browser Integration</h2>
                </div>
                <p className="text-xs text-[var(--text-muted)] mt-1">
                  Browser extension companion status, clipboard URL sniffer, proxy gateways, and connection timeouts.
                </p>
              </div>

              {/* Browser Extension Companion Status */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] divide-y divide-[var(--border-dim)]">
                <div className="p-4 flex items-center justify-between gap-3">
                  <div>
                    <label className="text-xs font-semibold text-[var(--text-primary)] block">
                      Browser Interception Engine
                    </label>
                    <span className="text-[11px] text-[var(--text-muted)]">
                      Connects Chromium, Edge, Brave, and Firefox via Native Messaging Host.
                    </span>
                  </div>
                  <div className="flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[10px] font-mono font-medium bg-emerald-500/15 text-emerald-400 border border-emerald-500/30 shrink-0">
                    <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                    Host v{appVersion} Ready
                  </div>
                </div>

                <div className="px-4 py-3 text-[11px] text-[var(--text-muted)]">
                  Download interception, streaming media sniffing, and YouTube button toggles are managed directly inside the browser extension popup.
                </div>

                {/* Local WebSocket Bridge Token */}
                <div className="p-4 space-y-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <Key className="w-3.5 h-3.5 text-[var(--accent)]" />
                      <span className="text-xs font-semibold text-[var(--text-primary)]">
                        Extension WebSocket Authentication Token
                      </span>
                    </div>
                    <div className="flex items-center gap-1.5 px-2 py-0.5 rounded-full text-[10px] font-mono font-medium bg-cyan-500/15 text-cyan-400 border border-cyan-500/30">
                      <span className="w-1.5 h-1.5 rounded-full bg-cyan-400" />
                      ws://127.0.0.1:14370
                    </div>
                  </div>

                  <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                    This security token authenticates your browser extension with the desktop WebSocket engine for live progress synchronization.
                  </p>

                  <div className="flex items-center gap-2 pt-0.5">
                    <input
                      type={showToken ? "text" : "password"}
                      readOnly
                      value={wsToken || ""}
                      placeholder="Loading token..."
                      aria-label="Extension WebSocket Authentication Token"
                      className="flex-1 h-8 px-2.5 rounded-lg text-xs font-mono bg-[var(--bg-chassis)] border border-[var(--border-subtle)] text-[var(--text-primary)] focus:outline-none select-all"
                    />
                    <motion.button
                      whileTap={{ scale: 0.97 }}
                      transition={springs.snappy}
                      onClick={() => setShowToken((v) => !v)}
                      aria-label={showToken ? "Hide token" : "Reveal token"}
                      title={showToken ? "Hide token" : "Reveal token"}
                      className="h-8 px-2.5 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center cursor-pointer shrink-0 transition-colors"
                    >
                      {showToken ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                    </motion.button>
                    <motion.button
                      whileTap={{ scale: 0.97 }}
                      transition={springs.snappy}
                      onClick={handleCopyToken}
                      className="h-8 px-3 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer shrink-0 transition-colors"
                    >
                      {copiedToken ? (
                        <>
                          <Check className="w-3.5 h-3.5 text-emerald-400" />
                          <span className="text-emerald-400">Copied!</span>
                        </>
                      ) : (
                        <>
                          <Copy className="w-3.5 h-3.5" />
                          <span>Copy Token</span>
                        </>
                      )}
                    </motion.button>
                  </div>
                </div>
              </div>

              {/* Proxy & Protocol */}
              <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-4 space-y-3">
                <label className="text-xs font-semibold text-[var(--text-primary)] block">Proxy Configuration</label>

                <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                  {[
                    { id: "direct" as const, label: "Direct Connection", desc: "No proxy intermediary" },
                    { id: "system" as const, label: "Use System Proxy", desc: "Inherit OS network settings" },
                    { id: "manual" as const, label: "Manual Proxy", desc: "Custom SOCKS5 / HTTP proxy" },
                  ].map((p) => (
                    <button
                      key={p.id}
                      onClick={() => update("network", { proxyMode: p.id })}
                      className={`p-2.5 rounded-lg border text-left cursor-pointer transition-colors ${
                        settings.network.proxyMode === p.id
                          ? "bg-[var(--bg-active)] border-[var(--accent)] font-semibold"
                          : "bg-[var(--bg-chassis)] border-[var(--border-dim)] hover:border-[var(--border-subtle)]"
                      }`}
                    >
                      <div className="text-xs text-[var(--text-primary)]">{p.label}</div>
                      <div className="text-[10px] text-[var(--text-muted)] mt-0.5">{p.desc}</div>
                    </button>
                  ))}
                </div>

                {settings.network.proxyMode === "manual" && (
                  <div className="p-3 rounded-lg bg-[var(--bg-chassis)] border border-[var(--border-dim)] grid grid-cols-1 sm:grid-cols-3 gap-2">
                    <div>
                      <label className="text-[10px] font-semibold text-[var(--text-muted)] uppercase block mb-1">
                        Protocol
                      </label>
                      <Select
                        value={settings.network.proxyProtocol}
                        onChange={(val) => update("network", { proxyProtocol: val as any })}
                        ariaLabel="Proxy Protocol"
                        className="w-full"
                        options={[
                          { value: "socks5", label: "SOCKS5" },
                          { value: "http", label: "HTTP" },
                          { value: "https", label: "HTTPS" },
                        ]}
                      />
                    </div>
                    <div>
                      <label className="text-[10px] font-semibold text-[var(--text-muted)] uppercase block mb-1">
                        Proxy Host
                      </label>
                      <input
                        type="text"
                        value={settings.network.proxyHost}
                        onChange={(e) => update("network", { proxyHost: e.target.value })}
                        className="w-full h-8 px-2 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)]"
                      />
                    </div>
                    <div>
                      <label className="text-[10px] font-semibold text-[var(--text-muted)] uppercase block mb-1">
                        Port
                      </label>
                      <input
                        type="number"
                        min={1}
                        max={65535}
                        value={settings.network.proxyPort || ""}
                        onChange={(e) => {
                          const raw = parseInt(e.target.value, 10);
                          update("network", {
                            proxyPort: Number.isFinite(raw) ? Math.min(65535, Math.max(1, raw)) : null,
                          });
                        }}
                        className="w-full h-8 px-2 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)]"
                      />
                    </div>
                  </div>
                )}
              </div>

              <RoutingAndCategoryPanel mode="proxy" />
            </section>
  );
}

