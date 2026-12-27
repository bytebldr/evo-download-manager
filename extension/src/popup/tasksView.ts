import { setSafeHtml, appendSvgMarkup, SVG_ICONS, CATEGORY_SVGS, formatBytes, formatSpeed, formatEta, escapeHtml, sanitizeUrl, type DownloadItem } from "./helpers";

export function renderTasksTab(this: any): string {
  const isDone = (d: DownloadItem) => d.state === "completed";
  const activeDownloads = this.downloads.filter(
    (d) =>
      (d.state === "downloading" ||
        d.state === "probing" ||
        d.state === "connecting" ||
        d.state === "allocating" ||
        d.state === "queued" ||
        d.state === "finishing") &&
      !isDone(d)
  );
  const aggSpeed = activeDownloads.reduce((sum, d) => sum + (d.speed_bytes_per_sec || 0), 0);
  const completedCount = this.downloads.filter((d) => isDone(d)).length;

  return `
    <div class="tasks-toolbar">
      <div class="toolbar-row">
        <input type="text" id="taskSearch" class="search-input" placeholder="Search files or links..." value="${escapeHtml(this.searchQuery)}">
      </div>

      ${
        this.isAddFormOpen
          ? `
        <div class="settings-group" style="margin-top: 4px; padding: 8px;">
          <div style="font-weight: 600; font-size: 11px; margin-bottom: 4px;">Add New Download</div>
          <input type="text" id="newUrlInput" placeholder="https://example.com/file.mp4" value="${escapeHtml(this.newUrlInput)}" style="width: 100%; margin-bottom: 6px;">
          <input type="text" id="newFileNameInput" placeholder="File name (optional, e.g. video.mp4)" value="${escapeHtml(this.newFileNameInput)}" style="width: 100%; margin-bottom: 6px;">
          <div style="display: flex; justify-content: flex-end; gap: 6px;">
            <button id="cancelAddBtn" class="btn-3d">Cancel</button>
            <button id="startAddBtn" class="btn-3d btn-primary">Start Download</button>
          </div>
        </div>
      `
          : ""
      }

      <div class="aggregate-strip">
        <span>Active: <span style="color: #60A5FA; font-weight:600;">${activeDownloads.length}</span> · Completed: ${completedCount}</span>
        <span class="aggregate-speed">${formatSpeed(aggSpeed)} Total</span>
      </div>
    </div>

    <div id="tasksListContainer" class="downloads-list">
      ${this.renderTasksListHtml()}
    </div>
  `;
}

export function getFilteredBatchLinks(this: any) {
  const q = this.batchFilterText.trim().toLowerCase();
  return this.pendingBatchLinks.filter((l) => {
    if (q && !l.url.toLowerCase().includes(q) && !l.text.toLowerCase().includes(q)) return false;
    if (this.batchCategory === "archives") return /^\.(zip|rar|7z|tar|gz|xz|iso)$/.test(l.ext);
    if (this.batchCategory === "media") return /^\.(mp4|mkv|webm|mov|mp3|flac|wav|m3u8|mpd)$/.test(l.ext);
    if (this.batchCategory === "docs") return /^\.(pdf|epub|docx?|xlsx?|csv)$/.test(l.ext);
    if (this.batchCategory === "torrents") return l.ext === ".torrent" || l.ext === "magnet";
    return true;
  });
}

export function renderBatchModal(this: any): string {
  if (!this.pendingBatchLinks || this.pendingBatchLinks.length === 0) return "";
  const filtered = this.getFilteredBatchLinks();
  const rows = filtered
    .slice(0, 100)
    .map((l) => {
      const checked = this.selectedBatchUrls.has(l.url) ? "checked" : "";
      const label = l.text || l.url.split("/").pop()?.split("?")[0] || l.url;
      return `
        <label style="display:flex;align-items:center;gap:8px;padding:6px 8px;border-bottom:1px solid var(--border-dim);cursor:pointer;font-size:11px;">
          <input type="checkbox" class="batch-link-cb" data-url="${escapeHtml(l.url)}" ${checked}>
          <div style="min-width:0;flex:1;">
            <div style="color:var(--text-primary);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${escapeHtml(label)}</div>
            <div style="color:var(--text-muted);font-size:9.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${escapeHtml(l.url)}</div>
          </div>
          ${l.ext ? `<span style="font-size:9.5px;padding:1px 5px;border-radius:4px;background:rgba(255,255,255,0.06);color:var(--text-secondary);">${escapeHtml(l.ext)}</span>` : ""}
        </label>
      `;
    })
    .join("");

  return `
    <div class="modal-overlay" id="batchModalOverlay">
      <div class="modal-dialog" style="max-width:390px;max-height:500px;">
        <div style="display:flex;align-items:center;justify-content:space-between;">
          <div class="modal-title">Download All Links (${this.selectedBatchUrls.size} selected)</div>
          <button id="batchCloseBtn" class="btn-3d" style="padding:3px 7px;">Close</button>
        </div>
        <input type="text" id="batchSearchInput" placeholder="Filter links by name or URL..." value="${escapeHtml(this.batchFilterText)}" style="width:100%;">
        <div class="filter-pills" style="flex-wrap:wrap;">
          ${["all", "archives", "media", "docs", "torrents"]
            .map(
              (cat) =>
                `<button class="filter-pill batch-cat-pill ${this.batchCategory === cat ? "active" : ""}" data-cat="${cat}">${cat.charAt(0).toUpperCase() + cat.slice(1)}</button>`
            )
            .join("")}
        </div>
        <div style="overflow-y:auto;max-height:240px;border:1px solid var(--border-subtle);border-radius:8px;background:var(--bg-chassis);">
          ${rows || `<div style="padding:16px;text-align:center;color:var(--text-muted);font-size:11px;">No matching links</div>`}
        </div>
        <div class="modal-buttons" style="justify-content:space-between;">
          <div style="display:flex;gap:6px;">
            <button id="batchSelectAllBtn" class="btn-3d">Select All</button>
            <button id="batchSelectNoneBtn" class="btn-3d">None</button>
          </div>
          <button id="batchStartBtn" class="btn-3d btn-primary">Download (${this.selectedBatchUrls.size})</button>
        </div>
      </div>
    </div>
  `;
}

export function attachBatchModalEvents(this: any) {
  if (this.pendingBatchLinks.length === 0) return;
  document.getElementById("batchCloseBtn")?.addEventListener("click", () => {
    this.pendingBatchLinks = [];
    chrome.storage.local.remove("pending_batch_links");
    this.render();
  });
  document.getElementById("batchSearchInput")?.addEventListener("input", (e) => {
    this.batchFilterText = (e.target as HTMLInputElement).value;
    this.render();
    const inp = document.getElementById("batchSearchInput") as HTMLInputElement | null;
    if (inp) {
      inp.focus();
      inp.setSelectionRange(inp.value.length, inp.value.length);
    }
  });
  document.querySelectorAll(".batch-cat-pill").forEach((btn) => {
    btn.addEventListener("click", () => {
      this.batchCategory = btn.getAttribute("data-cat") || "all";
      this.render();
    });
  });
  document.querySelectorAll(".batch-link-cb").forEach((cb) => {
    cb.addEventListener("change", () => {
      const url = cb.getAttribute("data-url") || "";
      if ((cb as HTMLInputElement).checked) this.selectedBatchUrls.add(url);
      else this.selectedBatchUrls.delete(url);
      const startBtn = document.getElementById("batchStartBtn");
      if (startBtn) startBtn.textContent = `Download (${this.selectedBatchUrls.size})`;
    });
  });
  document.getElementById("batchSelectAllBtn")?.addEventListener("click", () => {
    for (const l of this.getFilteredBatchLinks()) this.selectedBatchUrls.add(l.url);
    this.render();
  });
  document.getElementById("batchSelectNoneBtn")?.addEventListener("click", () => {
    for (const l of this.getFilteredBatchLinks()) this.selectedBatchUrls.delete(l.url);
    this.render();
  });
  document.getElementById("batchStartBtn")?.addEventListener("click", () => {
    const urls = Array.from(this.selectedBatchUrls);
    for (const url of urls) {
      chrome.runtime.sendMessage({
        action: "create_task",
        url,
        referrer: this.batchReferrer,
        created_at: Date.now(),
      });
    }
    this.pendingBatchLinks = [];
    this.selectedBatchUrls.clear();
    chrome.storage.local.remove("pending_batch_links");
    this.render();
  });
}

export function getFilteredDownloads(this: any): DownloadItem[] {
  const sorted = this.downloads
    .slice()
    .sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
  return sorted.filter((d) => {
    const matchesSearch =
      d.filename.toLowerCase().includes(this.searchQuery.toLowerCase()) ||
      d.url.toLowerCase().includes(this.searchQuery.toLowerCase());
    const isDone = d.state === "completed";
    const matchesFilter =
      this.taskFilter === "all" ||
      (this.taskFilter === "active" &&
        (d.state === "downloading" ||
          d.state === "probing" ||
          d.state === "connecting" ||
          d.state === "allocating" ||
          d.state === "queued" ||
          d.state === "finishing") &&
        !isDone) ||
      (this.taskFilter === "completed" && isDone) ||
      (this.taskFilter === "failed" &&
        (d.state === "failed" || d.state === "cancelled"));
    return matchesSearch && matchesFilter;
  });
}

export function getCardMetaHtml(this: any, 
  item: DownloadItem,
  isDownloading: boolean,
  isCompleted: boolean,
  isPaused: boolean,
  isQueued: boolean,
  total: number,
  done: number,
  pct: number
): string {
  if (isDownloading) {
    return `
      <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
      <span>•</span>
      <span style="color: var(--accent); font-weight: 600;">${formatSpeed(item.speed_bytes_per_sec)}</span>
      <span>•</span>
      <span>${formatEta(total, done, item.speed_bytes_per_sec)}</span>
    `;
  } else if (isCompleted) {
    let scanBadge = "";
    if (item.scan_status === "clean") {
      scanBadge = ` <span>•</span> <span style="color: #34D399; font-weight: 600;">Clean</span>`;
    } else if (item.scan_status === "scanning") {
      scanBadge = ` <span>•</span> <span style="color: #60A5FA; font-weight: 600;">Scanning...</span>`;
    } else if (item.scan_status === "quarantined") {
      scanBadge = ` <span>•</span> <span style="color: #F87171; font-weight: 600;">Quarantined</span>`;
    } else if (item.scan_status === "threat_detected") {
      scanBadge = ` <span>•</span> <span style="color: #F87171; font-weight: 600;">Threat detected</span>`;
    } else if (item.scan_status === "not_scanned") {
      scanBadge = ` <span>•</span> <span style="color: var(--text-muted);">Not scanned</span>`;
    }
    return `
      <span>${formatBytes(done || total)}</span>
      <span>•</span>
      <span>${escapeHtml(item.category || "General")}</span>
      <span>•</span>
      <span style="color: #34D399; font-weight: 600; display: inline-flex; align-items: center; gap: 3px;">
        <span style="display: inline-block; width: 11px; height: 11px;">${SVG_ICONS.check}</span> Finished
      </span>${scanBadge}
    `;
  } else if (isPaused) {
    return `
      <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
      <span>•</span>
      <span style="color: #FBBF24; font-weight: 600;">Paused</span>
    `;
  } else if (item.state === "needs_fresh_link" || item.state === "link_expired") {
    return `
      <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
      <span>•</span>
      <span style="color: #F59E0B; font-weight: 600;">Link Expired</span>
    `;
  } else if (isQueued) {
    return `
      <span>${formatBytes(total || done)}</span>
      <span>•</span>
      <span style="color: #60A5FA; font-weight: 600; display: inline-flex; align-items: center; gap: 3px;">
        <span style="display: inline-block; width: 11px; height: 11px;">${SVG_ICONS.clock}</span> Queued
      </span>
    `;
  } else {
    const failReason = item.error_msg
      ? escapeHtml(item.error_msg)
      : "Download failed or link expired";
    return `
      <span>${formatBytes(done)}</span>
      <span>•</span>
      <span style="color: #F87171; font-weight: 600;" title="${failReason}">
        Failed${item.error_msg ? `: ${failReason}` : ""}
      </span>
    `;
  }
}

export function getCardActionsHtml(this: any, 
  item: DownloadItem,
  isDownloading: boolean,
  isPaused: boolean,
  isQueued: boolean,
  isCompleted: boolean,
  isFailed: boolean
): string {
  const isSyncable = this.connectionState === "connected";
  const disAttr = isSyncable ? "" : "disabled";
  const disStyle = isSyncable
    ? ""
    : 'style="opacity: 0.35; pointer-events: none; cursor: not-allowed;"';

  let primaryHtml = "";
  let pillHtml = "";

  if (isDownloading) {
    primaryHtml = `<button class="btn-circle btn-circle-accent act-pause" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Pause Download">${SVG_ICONS.pause}</button>`;
    pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Cancel Download">${SVG_ICONS.cancel}</button>`;
  } else if (isPaused) {
    primaryHtml = `<button class="btn-circle btn-circle-amber act-resume" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Resume Download">${SVG_ICONS.play}</button>`;
    pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Cancel Download">${SVG_ICONS.cancel}</button>`;
  } else if (isQueued) {
    primaryHtml = `<button class="btn-circle btn-circle-zinc act-resume" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Start Download">${SVG_ICONS.play}</button>`;
    pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Cancel Download">${SVG_ICONS.cancel}</button>`;
  } else if (isCompleted) {
    primaryHtml = `<button class="btn-circle btn-circle-emerald act-open-file" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Open File">${SVG_ICONS.openFile}</button>`;
    pillHtml += `<button class="btn-pill-icon act-open-folder" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Reveal in Explorer">${SVG_ICONS.openFolder}</button>`;
  } else if (isFailed) {
    primaryHtml = `<button class="btn-circle btn-circle-danger act-retry" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Retry Download">${SVG_ICONS.retry}</button>`;
  } else if (item.state === "needs_fresh_link" || item.state === "link_expired") {
    primaryHtml = `<button class="btn-circle btn-circle-amber act-refresh-link" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Refresh Expired Link">${SVG_ICONS.retry}</button>`;
  }

  pillHtml += `
    <button class="btn-pill-icon act-copy" ${disAttr} ${disStyle} data-url="${escapeHtml(item.url || item.filename)}" data-tooltip="Copy URL">${SVG_ICONS.copy}</button>
    <button class="btn-pill-icon btn-icon-danger act-delete" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-name="${escapeHtml(item.filename)}" data-tooltip="Delete Task">${SVG_ICONS.trash}</button>
  `;

  return `${primaryHtml}<div class="actions-pill">${pillHtml}</div>`;
}

export function patchDownloadCard(this: any, card: HTMLElement, item: DownloadItem) {
  const total = item.size_total || 0;
  const done = item.size_done || 0;
  const isCompleted = item.state === "completed";
  const pct = isCompleted ? 100 : total > 0 ? Math.min(99, Math.floor((done / total) * 100)) : 0;
  const isDownloading =
    (item.state === "downloading" ||
      item.state === "probing" ||
      item.state === "allocating" ||
      item.state === "finishing") &&
    !isCompleted;
  const isPaused = item.state === "paused";
  const isQueued = item.state === "queued" || item.state === "connecting";
  const isFailed = item.state === "failed" || item.state === "cancelled";

  // 1. Update State Class & Actions if state transitioned
  const expectedClass = isCompleted
    ? "card-completed"
    : isQueued
    ? "card-queued"
    : isDownloading
    ? "card-downloading"
    : "";

  const hasExactStateClass = expectedClass
    ? card.classList.contains(expectedClass)
    : !card.classList.contains("card-completed") &&
      !card.classList.contains("card-queued") &&
      !card.classList.contains("card-downloading");
  const prevState = card.getAttribute("data-state");
  if (!hasExactStateClass || prevState !== item.state) {
    card.setAttribute("data-state", item.state);
    card.classList.remove("card-completed", "card-queued", "card-downloading");
    if (expectedClass) card.classList.add(expectedClass);

    const actionsEl = card.querySelector(".card-actions-cluster");
    if (actionsEl) {
      setSafeHtml(
        actionsEl,
        this.getCardActionsHtml(
          item,
          isDownloading,
          isPaused,
          isQueued,
          isCompleted,
          isFailed
        )
      );
      this.attachCardActions();
    }
  }

  // 2. Update Telemetry text in .card-meta-row
  const metaEl = card.querySelector<HTMLElement>(".card-meta-row");
  if (metaEl) {
    const newMeta = this.getCardMetaHtml(
      item,
      isDownloading,
      isCompleted,
      isPaused,
      isQueued,
      total,
      done,
      pct
    );
    if (metaEl.dataset.metaHtml !== newMeta) {
      metaEl.dataset.metaHtml = newMeta;
      setSafeHtml(metaEl, newMeta);
    }
  }

  // 3. Update Live Progress Track (.card-progress-track / .card-progress-fill / .card-sweep-window)
  const trackEl = card.querySelector<HTMLElement>(".card-progress-track");
  if (trackEl) {
    if (isQueued && pct === 0) {
      if (!trackEl.querySelector(".sweep-zinc") || trackEl.querySelector(".card-progress-fill")) {
        const sweepEl = document.createElement("div");
        sweepEl.className = "card-progress-sweep sweep-zinc";
        trackEl.replaceChildren(sweepEl);
      }
    } else {
      const fillColorClass = isCompleted
        ? "fill-emerald"
        : isPaused
        ? "fill-amber"
        : isFailed
        ? "fill-rose"
        : "fill-accent";
      const targetPct = isCompleted ? 100 : pct;
      const targetWidth = `${targetPct}%`;

      let fillEl = trackEl.querySelector<HTMLElement>(".card-progress-fill");
      if (!fillEl) {
        fillEl = document.createElement("div");
        fillEl.className = `card-progress-fill ${fillColorClass}`;
        fillEl.style.width = targetWidth;
        trackEl.replaceChildren(fillEl);
      } else {
        if (!fillEl.classList.contains(fillColorClass)) {
          fillEl.classList.remove("fill-emerald", "fill-amber", "fill-rose", "fill-accent");
          fillEl.classList.add(fillColorClass);
        }
        if (fillEl.style.width !== targetWidth) {
          fillEl.style.width = targetWidth;
        }
      }

      const shouldSweep = (isDownloading || isPaused) && targetPct < 100;
      let sweepWin = trackEl.querySelector<HTMLElement>(".card-sweep-window");
      if (shouldSweep) {
        const sweepClass = isPaused ? "sweep-amber" : "sweep-accent";
        if (!sweepWin) {
          sweepWin = document.createElement("div");
          sweepWin.className = "card-sweep-window";
          const sweepInner = document.createElement("div");
          sweepInner.className = `card-progress-sweep ${sweepClass}`;
          sweepWin.replaceChildren(sweepInner);
          trackEl.appendChild(sweepWin);
        } else {
          const sweepInner = sweepWin.querySelector<HTMLElement>(".card-progress-sweep");
          if (sweepInner && !sweepInner.classList.contains(sweepClass)) {
            sweepInner.classList.remove("sweep-amber", "sweep-accent", "sweep-zinc");
            sweepInner.classList.add(sweepClass);
          }
        }
        if (sweepWin.style.left !== targetWidth) {
          sweepWin.style.left = targetWidth;
        }
      } else if (sweepWin) {
        sweepWin.remove();
      }
    }
  }
}

export function renderTasksListHtml(this: any): string {
  const filtered = this.getFilteredDownloads();

  if (filtered.length === 0) {
    if (
      this.connectionState === "connection_failed" ||
      this.connectionState === "application_not_running"
    ) {
      return `
        <div class="empty-state">
          <div class="empty-icon-box" style="color: #F87171;">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
              <path d="M12 22v-5"></path><path d="M9 8V2"></path><path d="M15 8V2"></path><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"></path>
            </svg>
          </div>
          <div style="font-weight: 500; font-size: 13px; color: var(--text-primary);">EDM Desktop App Not Reachable</div>
          <div style="font-size: 11px; color: var(--text-muted); max-width: 280px; line-height: 1.4;">Ensure the EDM Desktop application or Native Host is running on your system.</div>
          <button id="retryConnectBtn" class="btn-3d btn-primary" style="margin-top: 6px; padding: 6px 14px;">Retry Connection</button>
        </div>
      `;
    }

    return `
      <div class="empty-state">
        <div class="empty-icon-box">
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
            <polyline points="7 10 12 15 17 10"></polyline>
            <line x1="12" y1="15" x2="12" y2="3"></line>
          </svg>
        </div>
        <div style="font-weight: 500; font-size: 13px; color: var(--text-primary);">No downloads found</div>
        <div style="font-size: 11px; color: var(--text-muted); max-width: 260px; line-height: 1.4;">Downloads added in the browser or EDM desktop will appear here.</div>
      </div>
    `;
  }

  const staleBanner =
    this.connectionState !== "connected"
      ? `
      <div class="stale-notice" style="display: flex; align-items: center; gap: 7px; padding: 7px 12px; border-bottom: 1px solid var(--border-dim); font-size: 10.5px; font-weight: 500; background: var(--bg-card); color: var(--text-secondary);">
        <span style="display: inline-block; width: 6px; height: 6px; border-radius: 50%; background: var(--accent); flex-shrink: 0;"></span>
        <span>EDM is asleep. Showing last known state (actions disabled until connected).</span>
      </div>
    `
      : "";

  return (
    staleBanner +
    filtered
      .map((item) => {
        const total = item.size_total || 0;
        const done = item.size_done || 0;
        const isCompleted = item.state === "completed";
        const pct = isCompleted ? 100 : total > 0 ? Math.min(99, Math.floor((done / total) * 100)) : 0;
        const isDownloading =
    (item.state === "downloading" ||
      item.state === "probing" ||
      item.state === "allocating" ||
      item.state === "finishing") &&
    !isCompleted;
        const isPaused = item.state === "paused";
        const isQueued = item.state === "queued" || item.state === "connecting";
        const isFailed = item.state === "failed" || item.state === "cancelled";

        let catClass = "tile-programs";
        let catSvg = CATEGORY_SVGS.programs;
        const ext = item.filename.split(".").pop()?.toLowerCase() || "";
        if (
          [
            "mp4", "mkv", "webm", "avi", "mov", "flv", "m4v", "ts", "mts", "m2ts",
            "vob", "ogv", "3gp", "3g2", "rm", "rmvb", "divx", "asf"
          ].includes(ext)
        ) {
          catClass = "tile-video";
          catSvg = CATEGORY_SVGS.video;
        } else if (
          [
            "mp3", "flac", "wav", "m4a", "aac", "ogg", "wma", "opus", "aiff", "alac",
            "mid", "midi", "ape", "ac3", "dts", "amr"
          ].includes(ext)
        ) {
          catClass = "tile-music";
          catSvg = CATEGORY_SVGS.music;
        } else if (
          [
            "zip", "rar", "7z", "tar", "gz", "iso", "bin", "7zip", "bz2", "xz",
            "dmg", "img", "vhd", "vhdx", "tgz", "tbz2", "cab", "cpio", "z", "lzma",
            "pkg", "deb", "rpm"
          ].includes(ext)
        ) {
          catClass = "tile-compressed";
          catSvg = CATEGORY_SVGS.compressed;
        } else if (
          [
            "jpg", "jpeg", "png", "gif", "webp", "avif", "svg", "bmp", "ico", "tiff",
            "tif", "psd", "ai", "raw", "cr2", "nef", "heic", "heif", "dng"
          ].includes(ext)
        ) {
          catClass = "tile-pictures";
          catSvg = CATEGORY_SVGS.pictures;
        } else if (
          [
            "pdf", "doc", "docx", "txt", "xlsx", "pptx", "epub", "csv", "rtf", "odt",
            "ods", "odp", "tsv", "md", "mobi", "azw3", "djvu", "pages", "numbers", "key"
          ].includes(ext)
        ) {
          catClass = "tile-document";
          catSvg = CATEGORY_SVGS.document;
        }

        const metaHtml = this.getCardMetaHtml(
          item,
          isDownloading,
          isCompleted,
          isPaused,
          isQueued,
          total,
          done,
          pct
        );

        const actionsHtml = this.getCardActionsHtml(
          item,
          isDownloading,
          isPaused,
          isQueued,
          isCompleted,
          isFailed
        );

        const progressBarHtml =
          isQueued && pct === 0
            ? `<div class="card-progress-track"><div class="card-progress-sweep sweep-zinc"></div></div>`
            : `<div class="card-progress-track">
                 <div class="card-progress-fill ${isCompleted ? "fill-emerald" : isPaused ? "fill-amber" : isFailed ? "fill-rose" : "fill-accent"}" style="width:${isCompleted ? 100 : pct}%;"></div>
                 ${(isDownloading || isPaused) && pct < 100 ? `<div class="card-sweep-window" style="left:${pct}%;"><div class="card-progress-sweep ${isPaused ? "sweep-amber" : "sweep-accent"}"></div></div>` : ""}
               </div>`;

        return `
          <div class="download-card ${isCompleted ? "card-completed" : isQueued ? "card-queued" : "card-downloading"}" data-id="${escapeHtml(item.id)}">
            <div class="card-inner">
              <div class="card-icon-tile ${catClass}">
                ${catSvg}
              </div>
              <div class="card-content">
                <div class="card-title-row">
                  <div class="file-name" title="${escapeHtml(item.filename)}">${escapeHtml(item.filename)}</div>
                </div>
                ${progressBarHtml}
                <div class="card-meta-row">
                  ${metaHtml}
                </div>
              </div>
              <div class="card-actions-cluster">
                ${actionsHtml}
              </div>
            </div>
          </div>
        `;
      })
      .join("")
  );
}

export function renderTasksListOnly(this: any) {
  const app = document.getElementById("app");
  const container = document.getElementById("tasksListContainer");
  if (!container) return;

  const filtered = this.getFilteredDownloads();
  const existingCards = container.querySelectorAll<HTMLElement>(".download-card");

  // Fast In-Place Reconciliation:
  // If the list of visible cards in DOM matches the filtered tasks in order,
  // patch telemetry and progress without touching container.innerHTML or unmounting DOM.
  let canPatch = existingCards.length === filtered.length && filtered.length > 0;
  if (canPatch) {
    for (let i = 0; i < filtered.length; i++) {
      if (existingCards[i].getAttribute("data-id") !== filtered[i].id) {
        canPatch = false;
        break;
      }
    }
  }

  if (canPatch) {
    for (let i = 0; i < filtered.length; i++) {
      this.patchDownloadCard(existingCards[i], filtered[i]);
    }
    return;
  }

  // Structural mutation (tasks added/removed or filter/search changed):
  // Synchronously preserve and restore scroll position.
  const savedScrollTop = app ? app.scrollTop : 0;
  setSafeHtml(container, this.renderTasksListHtml());
  this.attachCardActions();
  if (app && savedScrollTop > 0) {
    app.scrollTop = savedScrollTop;
  }
}

