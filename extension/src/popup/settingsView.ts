import { compareVersions } from "../utils/version";
import { isValidToken } from "../utils/token";
import { setSafeHtml, appendSvgMarkup, SVG_ICONS, escapeHtml } from "./helpers";

export function renderCustomDropdown(this: any, 
  id: string,
  options: Array<{ value: string; label: string }>,
  selectedValue: string
): string {
  const selected = options.find((o) => o.value === selectedValue) || options[0];
  const checkSvg = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`;
  const chevSvg = `<svg class="edm-dropdown-chevron" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>`;
  return `
    <div class="edm-dropdown" id="${id}" data-value="${escapeHtml(selected.value)}">
      <button type="button" class="edm-dropdown-trigger" aria-haspopup="listbox" aria-expanded="false">
        <span class="edm-dropdown-label">${escapeHtml(selected.label)}</span>
        ${chevSvg}
      </button>
      <div class="edm-dropdown-menu" role="listbox">
        ${options
          .map(
            (o) => `
          <button type="button" class="edm-dropdown-item ${o.value === selected.value ? "is-selected" : ""}" data-value="${escapeHtml(o.value)}" role="option" aria-selected="${o.value === selected.value}">
            <span>${escapeHtml(o.label)}</span>
            ${o.value === selected.value ? checkSvg : ""}
          </button>`
          )
          .join("")}
      </div>
    </div>
  `;
}

export function bindCustomDropdown(this: any, id: string, onSelect: (value: string) => void | Promise<void>) {
  const root = document.getElementById(id);
  if (!root) return;
  const trigger = root.querySelector<HTMLButtonElement>(".edm-dropdown-trigger");
  const labelEl = root.querySelector<HTMLSpanElement>(".edm-dropdown-label");
  const items = Array.from(root.querySelectorAll<HTMLButtonElement>(".edm-dropdown-item"));
  const checkSvg = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`;

  const closeAll = () => {
    document.querySelectorAll(".edm-dropdown.is-open").forEach((el) => {
      el.classList.remove("is-open");
      el.querySelector(".edm-dropdown-trigger")?.setAttribute("aria-expanded", "false");
    });
  };

  trigger?.addEventListener("click", (e) => {
    e.stopPropagation();
    const wasOpen = root.classList.contains("is-open");
    closeAll();
    if (!wasOpen) {
      root.classList.add("is-open");
      trigger.setAttribute("aria-expanded", "true");
    }
  });

  items.forEach((item) => {
    item.addEventListener("click", async (e) => {
      e.stopPropagation();
      const val = item.getAttribute("data-value") || "";
      const text = item.querySelector("span")?.textContent || "";
      if (labelEl) labelEl.textContent = text;
      root.setAttribute("data-value", val);
      items.forEach((it) => {
        const isSel = it === item;
        it.classList.toggle("is-selected", isSel);
        it.setAttribute("aria-selected", String(isSel));
        const existingSvg = it.querySelector("svg");
        if (existingSvg) existingSvg.remove();
        if (isSel) appendSvgMarkup(it, checkSvg);
      });
      closeAll();
      await onSelect(val);
    });
  });

  // Use an AbortController or skip duplicate document listeners when re-rendering Settings.
  if (!(document as any).__edmDropdownClickBound) {
    (document as any).__edmDropdownClickBound = true;
    document.addEventListener("click", (e) => {
      const target = e.target as Node;
      document.querySelectorAll(".edm-dropdown.is-open").forEach((openEl) => {
        if (!openEl.contains(target)) {
          openEl.classList.remove("is-open");
          openEl.querySelector(".edm-dropdown-trigger")?.setAttribute("aria-expanded", "false");
        }
      });
    });
  }
}

export function renderSettingsTab(this: any): string {
  const cmp = compareVersions(this.currentVersion, this.expectedVersion || this.currentVersion);
  let badgeBg = "rgba(16, 185, 129, 0.16)";
  let badgeColor = "#34D399";
  let badgeBorder = "rgba(16, 185, 129, 0.35)";
  let statusText = "Up to Date";
  let tooltip = "Installed extension matches desktop application version.";
  if (cmp < 0) {
    badgeBg = "rgba(245, 158, 11, 0.16)";
    badgeColor = "#FBBF24";
    badgeBorder = "rgba(245, 158, 11, 0.35)";
    statusText = `Update v${this.expectedVersion}`;
    tooltip = `A newer extension version is provided by EDM Desktop v${this.expectedVersion}.`;
  } else if (cmp > 0) {
    badgeBg = "rgba(59, 130, 246, 0.16)";
    badgeColor = "#60A5FA";
    badgeBorder = "rgba(59, 130, 246, 0.35)";
    statusText = `Ahead (v${this.expectedVersion || this.currentVersion})`;
    tooltip = `Installed extension (v${this.currentVersion}) is newer than desktop application (v${this.expectedVersion}).`;
  }

  const keyIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 2l-2 2m-7.61 7.61a5.5 5.5 0 1 1-7.778 7.778 5.5 5.5 0 0 1 7.777-7.777zm0 0L15.5 7.5m0 0l3 3L22 7l-3-3m-3.5 3.5L19 4"/></svg>`;
  const dlIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>`;
  const slidersIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/></svg>`;
  const refreshIcon = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/></svg>`;

  return `
    <div class="edm-settings-wrap">
      <!-- 1. Connection & Authentication -->
      <section class="edm-card">
        <div class="edm-card-head">
          <div class="edm-card-title-group">
            <span class="edm-card-icon">${keyIcon}</span>
            <span class="edm-card-title">Connection &amp; Authentication</span>
          </div>
          <button id="testConnBtn" class="edm-btn edm-btn-secondary" style="height:28px;padding:0 10px;">Test Link</button>
        </div>
        <div class="edm-card-sub">
          Pair with EDM Desktop on <code>127.0.0.1:14370</code> using your WebSocket token.
        </div>
        <div class="edm-token-row">
          <input type="text" id="popupWsTokenInput" class="edm-token-input" value="${escapeHtml(this.token || "")}" placeholder="Paste 64-character token" spellcheck="false" autocomplete="off" />
          <button id="popupBtnAutoDetectToken" class="edm-btn edm-btn-secondary" data-tooltip="Auto-detect token from EDM Desktop">Auto-Detect</button>
          <button id="popupBtnSaveToken" class="edm-btn edm-btn-primary">Save</button>
        </div>
        <div id="popupTokenFeedback" class="edm-feedback"></div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">Auto-Reconnect</div>
            <div class="edm-row-desc">Automatically restore WebSocket link on drop</div>
          </div>
          <label class="switch">
            <input type="checkbox" id="autoReconnectToggle" ${this.autoReconnect ? "checked" : ""}>
            <span class="slider"></span>
          </label>
        </div>
      </section>

      <!-- 2. Downloads & Interception -->
      <section class="edm-card">
        <div class="edm-card-head">
          <div class="edm-card-title-group">
            <span class="edm-card-icon">${dlIcon}</span>
            <span class="edm-card-title">Downloads &amp; Interception</span>
          </div>
        </div>
        <div class="edm-row" style="border-top:none;padding-top:2px;">
          <div class="edm-row-info">
            <div class="edm-row-title">Automatic Interception</div>
            <div class="edm-row-desc">Hold <kbd class="edm-kbd">Shift</kbd> or <kbd class="edm-kbd">Alt</kbd> on click to bypass EDM</div>
          </div>
          <label class="switch">
            <input type="checkbox" id="popupInterceptionToggle" ${this.interceptionEnabled ? "checked" : ""}>
            <span class="slider"></span>
          </label>
        </div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">Social &amp; YouTube Quick Download</div>
            <div class="edm-row-desc">Show download buttons on YouTube, Reddit, X, Instagram &amp; Facebook</div>
          </div>
          <label class="switch">
            <input type="checkbox" id="youtubePillToggle" ${this.youtubePillEnabled ? "checked" : ""}>
            <span class="slider"></span>
          </label>
        </div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">When removing a download</div>
            <div class="edm-row-desc">Default deletion behavior</div>
          </div>
          ${this.renderCustomDropdown(
            "deletePrefSelect",
            [
              { value: "always_ask", label: "Always ask" },
              { value: "list_only", label: "Remove from list only" },
              { value: "delete_file", label: "Delete file & remove" },
            ],
            this.deletePreference
          )}
        </div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">Completion Notifications</div>
            <div class="edm-row-desc">Notify when a download finishes</div>
          </div>
          <label class="switch">
            <input type="checkbox" id="notifyCompleteToggle" ${this.notifyComplete ? "checked" : ""}>
            <span class="slider"></span>
          </label>
        </div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">Failure Notifications</div>
            <div class="edm-row-desc">Notify on network error or stalled task</div>
          </div>
          <label class="switch">
            <input type="checkbox" id="notifyFailToggle" ${this.notifyFail ? "checked" : ""}>
            <span class="slider"></span>
          </label>
        </div>
      </section>

      <!-- 3. Extension Sync & Appearance -->
      <section class="edm-card">
        <div class="edm-card-head">
          <div class="edm-card-title-group">
            <span class="edm-card-icon">${slidersIcon}</span>
            <span class="edm-card-title">Extension Sync &amp; Appearance</span>
          </div>
          <span data-tooltip="${escapeHtml(tooltip)}" style="padding:2px 8px;border-radius:9999px;font-size:10px;font-weight:600;background:${badgeBg};color:${badgeColor};border:1px solid ${badgeBorder};cursor:help;">
            ${escapeHtml(statusText)} &bull; ${escapeHtml(this.detectedBrowser)}
          </span>
        </div>
        <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
          <span style="font-size:11px;color:#94A3B8;">Installed <strong style="color:#F1F5F9;">v${this.currentVersion}</strong> &middot; Expected v${this.expectedVersion || this.currentVersion}</span>
          <div style="display:flex;gap:6px;">
            <button id="popupBtnCheckUpdate" class="edm-btn edm-btn-secondary">Check Updates</button>
            <button id="popupBtnReloadExt" class="edm-btn edm-btn-primary">${refreshIcon} Reload</button>
          </div>
        </div>
        <div id="popupUpdateFeedback" class="edm-feedback"></div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">Telemetry Refresh Rate</div>
            <div class="edm-row-desc">Live progress update frequency</div>
          </div>
          ${this.renderCustomDropdown(
            "rateSelect",
            [
              { value: "250", label: "250 ms (Real-time)" },
              { value: "500", label: "500 ms (Standard)" },
              { value: "1000", label: "1000 ms (Relaxed)" },
              { value: "2000", label: "2000 ms (Battery Saver)" },
            ],
            String(this.refreshRateMs)
          )}
        </div>
        <div class="edm-row">
          <div class="edm-row-info">
            <div class="edm-row-title">Theme Palette</div>
            <div class="edm-row-desc">Matches EDM desktop chassis</div>
          </div>
          ${this.renderCustomDropdown(
            "themeSelect",
            [
              { value: "dark", label: "Obsidian Dark (#000000)" },
              { value: "blue", label: "Deep Blue (#050B14)" },
            ],
            document.documentElement.getAttribute("data-theme") || "dark"
          )}
        </div>
      </section>

      <!-- 4. Host & Wake Diagnostics -->
      <section id="settings-diagnostics-card" class="edm-card">
        ${this.renderDiagnosticsTab()}
      </section>
    </div>
  `;
}

export function attachSettingsEvents(this: any) {
  const tokenInput = document.getElementById("popupWsTokenInput") as HTMLInputElement;
  const btnSave = document.getElementById("popupBtnSaveToken");
  const btnAutoDetect = document.getElementById("popupBtnAutoDetectToken") as HTMLButtonElement;
  const tokenFeedback = document.getElementById("popupTokenFeedback");

  const btnCheckUpdate = document.getElementById("popupBtnCheckUpdate") as HTMLButtonElement;
  const btnReloadExt = document.getElementById("popupBtnReloadExt") as HTMLButtonElement;
  const updateFeedback = document.getElementById("popupUpdateFeedback");

  // Interception toggle
  const toggleInterception = document.getElementById("popupInterceptionToggle") as HTMLInputElement;
  if (toggleInterception) {
    toggleInterception.addEventListener("change", async () => {
      this.interceptionEnabled = toggleInterception.checked;
      await chrome.storage.local.set({ edm_interception_enabled: this.interceptionEnabled });
    });
  }

  // Auto-reconnect toggle
  const autoReconnectToggle = document.getElementById("autoReconnectToggle") as HTMLInputElement;
  if (autoReconnectToggle) {
    autoReconnectToggle.addEventListener("change", async () => {
      this.autoReconnect = autoReconnectToggle.checked;
      await chrome.storage.local.set({ edm_auto_reconnect: this.autoReconnect });
    });
  }

  // Browser notification toggles
  const notifyCompleteToggle = document.getElementById("notifyCompleteToggle") as HTMLInputElement;
  if (notifyCompleteToggle) {
    notifyCompleteToggle.addEventListener("change", async () => {
      this.notifyComplete = notifyCompleteToggle.checked;
      await chrome.storage.local.set({ edm_notify_complete: this.notifyComplete });
    });
  }

  const notifyFailToggle = document.getElementById("notifyFailToggle") as HTMLInputElement;
  if (notifyFailToggle) {
    notifyFailToggle.addEventListener("change", async () => {
      this.notifyFail = notifyFailToggle.checked;
      await chrome.storage.local.set({ edm_notify_fail: this.notifyFail });
    });
  }

  // YouTube pill toggle
  const youtubePillToggle = document.getElementById("youtubePillToggle") as HTMLInputElement;
  if (youtubePillToggle) {
    youtubePillToggle.addEventListener("change", async () => {
      this.youtubePillEnabled = youtubePillToggle.checked;
      await chrome.storage.local.set({ edm_youtube_pill_enabled: this.youtubePillEnabled });
    });
  }

  // Download deletion policy
  this.bindCustomDropdown("deletePrefSelect", async (raw) => {
    const val = raw as "always_ask" | "list_only" | "delete_file";
    this.deletePreference = val;
    await chrome.storage.local.set({
      deletePreference: val,
      edm_delete_preference: val,
    });
  });

  if (btnSave && tokenInput) {
    btnSave.addEventListener("click", () => {
      const token = tokenInput.value.trim();
      if (token.length < 32) {
        if (tokenFeedback) {
          tokenFeedback.style.color = "#EF4444";
          tokenFeedback.textContent = "Token must be at least 32 characters long.";
        }
        return;
      }

      chrome.runtime.sendMessage({ action: "update_token", token }, (resp) => {
        if (resp && resp.ok) {
          this.token = token;
          if (tokenFeedback) {
            tokenFeedback.style.color = "#10B981";
            tokenFeedback.textContent = "Token saved! Reconnecting...";
            setTimeout(() => {
              if (tokenFeedback) tokenFeedback.textContent = "";
            }, 2500);
          }
        } else if (tokenFeedback) {
          tokenFeedback.style.color = "#EF4444";
          tokenFeedback.textContent = "Failed to update token.";
        }
      });
    });
  }

  if (btnAutoDetect && tokenInput) {
    btnAutoDetect.addEventListener("click", async () => {
      if (tokenFeedback) {
        tokenFeedback.style.color = "#8FA0BE";
        tokenFeedback.textContent = "Auto-detecting token from EDM Desktop app...";
      }
      btnAutoDetect.disabled = true;

      const { token, error } = await this.resolveAutoDetectedToken();
      btnAutoDetect.disabled = false;

      if (token) {
        this.token = token;
        tokenInput.value = token;
        if (tokenFeedback) {
          tokenFeedback.style.color = "#10B981";
          tokenFeedback.textContent = "Token auto-detected and synchronized successfully!";
          setTimeout(() => {
            if (tokenFeedback) tokenFeedback.textContent = "";
          }, 3000);
        }
      } else if (tokenFeedback) {
        tokenFeedback.style.color = "#EF4444";
        tokenFeedback.textContent = error || "Could not auto-detect token. Ensure EDM Desktop is running.";
      }
    });
  }

  if (btnCheckUpdate) {
    btnCheckUpdate.addEventListener("click", () => {
      if (updateFeedback) {
        updateFeedback.style.color = "#8FA0BE";
        updateFeedback.textContent = "Checking for extension updates against EDM Desktop...";
      }
      btnCheckUpdate.disabled = true;

      chrome.runtime.sendMessage({ action: "check_update" }, (resp) => {
        btnCheckUpdate.disabled = false;
        if (resp && resp.ok) {
          const cmp = compareVersions(this.currentVersion, resp.version);
          if (cmp < 0) {
            if (updateFeedback) {
              updateFeedback.style.color = "#10B981";
              updateFeedback.textContent = `Update available (v${resp.version})! Click Reload Extension to apply.`;
            }
          } else if (cmp > 0) {
            if (updateFeedback) {
              updateFeedback.style.color = "#60A5FA";
              updateFeedback.textContent = `Installed extension (v${this.currentVersion}) is ahead of running app (v${resp.version}).`;
            }
          } else if (updateFeedback) {
            updateFeedback.style.color = "#10B981";
            updateFeedback.textContent = `Extension is up to date (v${this.currentVersion}).`;
          }
        } else if (updateFeedback) {
          updateFeedback.style.color = "#EF4444";
          updateFeedback.textContent = resp?.error || "Couldn't reach EDM Desktop. Ensure EDM application is running.";
        }
      });
    });
  }

  if (btnReloadExt) {
    btnReloadExt.addEventListener("click", () => {
      if (updateFeedback) {
        updateFeedback.style.color = "#10B981";
        updateFeedback.textContent = "Extension reloaded. Reopen popup.";
      }
      chrome.runtime.sendMessage({ action: "reload_extension" });
      setTimeout(() => {
        window.close();
      }, 300);
    });
  }

  // Test Connection
  const testBtn = document.getElementById("testConnBtn");
  if (testBtn) {
    testBtn.addEventListener("click", () => {
      testBtn.innerText = "Pinging...";
      const token = this.token || (tokenInput?.value.trim());
      chrome.runtime.sendMessage({ action: "test_token", token }, (resp) => {
        if (resp && resp.ok) {
          testBtn.innerText = `Connected (${resp.latency}ms)`;
          testBtn.style.color = "#34D399";
          this.latencyMs = resp.latency;
        } else {
          testBtn.innerText = "Failed";
          testBtn.style.color = "#F87171";
        }
        setTimeout(() => {
          testBtn.innerText = "Test Link";
          testBtn.style.color = "";
        }, 2000);
      });
    });
  }

  // Rate
  this.bindCustomDropdown("rateSelect", async (raw) => {
    const val = parseInt(raw, 10);
    this.refreshRateMs = val;
    await chrome.storage.local.set({ edm_refresh_rate: val });
  });

  // Theme
  this.bindCustomDropdown("themeSelect", async (val) => {
    document.documentElement.setAttribute("data-theme", val);
    await chrome.storage.local.set({ edm_theme: val });
  });

  // Attach embedded diagnostics events
  this.attachDiagnosticsEvents();
}

// ─────────────────────────────────────────────────────────────
// 3. DIAGNOSTICS TAB
