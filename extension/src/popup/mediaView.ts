import { setSafeHtml, appendSvgMarkup, SVG_ICONS, CATEGORY_SVGS, formatBytes, escapeHtml, sanitizeUrl } from "./helpers";
import { isSafeRemoteMediaUrl } from "../utils/url";

const MAX_THUMB_FETCH_BYTES = 512 * 1024;

async function readCappedArrayBuffer(res: Response, maxBytes: number): Promise<ArrayBuffer | null> {
  const len = Number(res.headers.get("content-length") || 0);
  if (len > maxBytes) {
    try {
      await res.body?.cancel();
    } catch {}
    return null;
  }
  if (!res.body || typeof res.body.getReader !== "function") {
    const buf = await res.arrayBuffer();
    return buf.byteLength <= maxBytes ? buf : null;
  }
  const reader = res.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel().catch(() => {});
        return null;
      }
      chunks.push(value);
    }
  } catch {
    return null;
  }
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return merged.buffer;
}

export function renderMediaTab(this: any): string {
  const displayMedia = this.getDisplayMediaList();
  this.syncMediaBadge();
  if (displayMedia.length === 0) {
    return `
      <div class="empty-state">
        <div class="empty-icon-box">
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"></rect>
            <line x1="7" y1="2" x2="7" y2="22"></line>
            <line x1="17" y1="2" x2="17" y2="22"></line>
            <line x1="2" y1="12" x2="22" y2="12"></line>
          </svg>
        </div>
        <div style="font-weight: 500; font-size: 13px; color: var(--text-primary);">No video streams detected</div>
        <div style="font-size: 11px; color: var(--text-muted); max-width: 260px; line-height: 1.4;">Play any video on the active tab to capture and accelerate via EDM.</div>
        <button id="btnRescanMedia" class="btn-3d" style="margin-top: 4px; padding: 6px 14px;">Rescan Current Tab</button>
      </div>
    `;
  }

  const cleanTabLabel = (raw: string | undefined): string =>
    (raw || "").replace(/^\(\d+\)\s*/, "").trim();

  const itemsHtml = displayMedia.map((m, idx) => {
    const isAudio = m.type === "audio";
    const icon = isAudio ? CATEGORY_SVGS.music : CATEGORY_SVGS.video;
    const rawTitle = (m.title || "").split("?")[0].trim();
    const stem = rawTitle.replace(/\.[a-z0-9]{1,5}$/i, "");
    const isOpaqueToken =
      (/^[a-z0-9_.-]{16,}$/i.test(stem) && !/[a-z]{3,}\s+[a-z]{3,}/i.test(stem)) ||
      /^[0-9a-f]{14,}$/i.test(stem);
    const genericStreamName =
      !rawTitle ||
      isOpaqueToken ||
      /^(master|index|playlist|videoplayback|chunk|segment|media|stream|video|audio)(\.[a-z0-9]+)?$/i.test(rawTitle);

    const pageTitle = cleanTabLabel(m.tabTitle) || cleanTabLabel(this.pageMediaMeta.pageTitle);
    let urlHost = "";
    try {
      urlHost = new URL(m.url).hostname.replace(/^www\./, "");
    } catch {}

    const displayTitle =
      (!genericStreamName && rawTitle) ||
      pageTitle ||
      (urlHost ? `${urlHost} Stream` : "Detected Media");
    const subLabel =
      !genericStreamName && rawTitle && rawTitle !== displayTitle
        ? rawTitle
        : genericStreamName && urlHost && !displayTitle.includes(urlHost)
        ? urlHost
        : "";

    const cachedThumb = this.videoThumbCache.get(m.url);
    const matchedPoster =
      this.pageMediaMeta.videoPosters?.find((vp) => vp.src && vp.src === m.url)?.poster || "";
    const rawThumbUrl = m.thumbnail || cachedThumb || matchedPoster || this.pageMediaMeta.poster || "";
    const thumbUrl =
      rawThumbUrl &&
      (rawThumbUrl.startsWith("data:image/jpeg;base64,") || /^https?:\/\//i.test(rawThumbUrl))
        ? rawThumbUrl
        : "";
    if (!m.thumbnail && !cachedThumb && !isAudio && !/\.mpd(\?|$)/i.test(m.url)) {
      this.extractFirstFrameFromUrl(m.url);
    }
    const thumbHtml = thumbUrl
      ? `<img class="edm-media-thumb-img" referrerpolicy="no-referrer" src="${escapeHtml(thumbUrl)}" alt="" loading="lazy" />${
          isAudio
            ? ""
            : `<span class="edm-media-play-badge"><svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6 4 20 12 6 20 6 4"/></svg></span>`
        }<span class="edm-media-thumb-fallback" style="display:none;">${icon}</span>`
      : `<span class="edm-media-thumb-fallback">${icon}</span>`;

    return `
      <div class="edm-media-card">
        <div style="display: flex; align-items: center; gap: 10px; min-width: 0; flex: 1;">
          <div class="edm-media-thumb">
            ${thumbHtml}
          </div>
          <div style="min-width: 0; flex: 1;">
            <div style="font-size: 12px; font-weight: 600; color: var(--text-primary); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;" data-tooltip="${escapeHtml(displayTitle)}">
              ${escapeHtml(displayTitle)}
            </div>
            ${
              subLabel
                ? `<div style="font-size: 10px; color: var(--text-muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; margin-top: 1px;">${escapeHtml(subLabel)}</div>`
                : ""
            }
            <div style="display: flex; align-items: center; gap: 6px; margin-top: 4px; flex-wrap: wrap;">
              <span style="font-size: 9.5px; padding: 1px 6px; border-radius: 4px; background: var(--accent-badge-bg); border: 1px solid var(--accent-badge-border); color: var(--accent-badge-text); font-weight: 600;">${escapeHtml(m.format || m.type.toUpperCase())}</span>
              ${m.size ? `<span style="font-size: 9.5px; color: var(--text-secondary); font-variant-numeric: tabular-nums;">${formatBytes(m.size)}</span>` : ""}
              ${m.quality ? `<span style="font-size: 9.5px; padding: 1px 5px; border-radius: 4px; background: rgba(16, 185, 129, 0.15); color: #34d399; font-weight: 600;">${escapeHtml(m.quality)}</span>` : ""}
              ${m.duration ? `<span style="font-size: 9.5px; color: var(--text-muted);">${Math.floor(m.duration / 60)}m ${m.duration % 60}s</span>` : ""}
            </div>
          </div>
        </div>
        <button class="edm-btn edm-btn-primary act-download-media" data-idx="${idx}" style="height:30px;padding:0 12px;font-size:11px;">
          Download
        </button>
      </div>
    `;
  }).join("");

  return `
    <div style="padding: 12px;">
      <div style="display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px;">
        <span style="font-size: 11px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.05em; color: var(--text-muted);">
          Detected Streams (${displayMedia.length})
        </span>
        <button id="btnRescanMedia" class="btn-3d" style="font-size: 10px; padding: 3px 8px;">Refresh</button>
      </div>
      ${itemsHtml}
    </div>
  `;
}

export async function resolveBlobSourceForFrame(this: any, videoUrl: string): Promise<string | null> {
  try {
    if (!isSafeRemoteMediaUrl(videoUrl)) return null;
    const cleanPath = videoUrl.split("?")[0].toLowerCase();
    if (cleanPath.endsWith(".m3u8")) {
      let playlistUrl = videoUrl;
      let text = await (await fetch(playlistUrl, { redirect: "error" })).text();
      if (text.includes("#EXT-X-STREAM-INF")) {
        // Pick lowest-bandwidth variant playlist for fast first-frame decode
        const lines = text.split(/\r?\n/);
        let bestUri = "";
        let bestBw = Infinity;
        for (let i = 0; i < lines.length; i++) {
          if (lines[i].startsWith("#EXT-X-STREAM-INF")) {
            const bw = Number(/BANDWIDTH=(\d+)/.exec(lines[i])?.[1] || Infinity);
            const nextLine = (lines[i + 1] || "").trim();
            if (nextLine && !nextLine.startsWith("#") && bw < bestBw) {
              bestBw = bw;
              bestUri = nextLine;
            }
          }
        }
        if (!bestUri) return null;
        playlistUrl = new URL(bestUri, playlistUrl).href;
        if (!isSafeRemoteMediaUrl(playlistUrl)) return null;
        text = await (await fetch(playlistUrl, { redirect: "error" })).text();
      }
      const mapMatch = /#EXT-X-MAP:URI="([^"]+)"/i.exec(text);
      const segLine = text.split(/\r?\n/).find((l) => l.trim() && !l.trim().startsWith("#"));
      if (!mapMatch || !segLine) return null; // Only fMP4 HLS can be played directly as video/mp4 blob
      const initUrl = new URL(mapMatch[1], playlistUrl).href;
      const segUrl = new URL(segLine.trim(), playlistUrl).href;
      if (!isSafeRemoteMediaUrl(initUrl) || !isSafeRemoteMediaUrl(segUrl)) return null;
      const initRes = await fetch(initUrl, { redirect: "error" });
      const segRes = await fetch(segUrl, { redirect: "error" });
      if (!initRes.ok || !segRes.ok) return null;
      const initBuf = await readCappedArrayBuffer(initRes, MAX_THUMB_FETCH_BYTES);
      const segBuf = initBuf ? await readCappedArrayBuffer(segRes, Math.max(0, MAX_THUMB_FETCH_BYTES - initBuf.byteLength)) : null;
      if (!initBuf || !segBuf) return null;
      const blob = new Blob([initBuf, segBuf], { type: "video/mp4" });
      return URL.createObjectURL(blob);
    }
    // Instagram DASH-fMP4 endpoints use ?bytestart=&byteend= natively rather than HTTP Range headers
    const parsedHost = new URL(videoUrl).hostname.toLowerCase();
    if (parsedHost.includes("instagram.") || parsedHost.endsWith("cdninstagram.com")) {
      try {
        const igUrl = new URL(videoUrl);
        igUrl.searchParams.set("bytestart", "0");
        igUrl.searchParams.set("byteend", String(MAX_THUMB_FETCH_BYTES - 1));
        if (isSafeRemoteMediaUrl(igUrl.href)) {
          const igRes = await fetch(igUrl.href, { redirect: "error" });
          if (igRes.ok) {
            const igBuf = await readCappedArrayBuffer(igRes, MAX_THUMB_FETCH_BYTES);
            if (igBuf && igBuf.byteLength >= 1024) {
              return URL.createObjectURL(new Blob([igBuf], { type: "video/mp4" }));
            }
          }
        }
      } catch {}
    }
    // For MP4 / fbcdn segmented streams, fetch up to 512 KiB via extension <all_urls> (bypasses CORS tainting)
    const res = await fetch(videoUrl, {
      headers: { Range: `bytes=0-${MAX_THUMB_FETCH_BYTES - 1}` },
      redirect: "error",
    });
    if (!res.ok) return null;
    const buf = await readCappedArrayBuffer(res, MAX_THUMB_FETCH_BYTES);
    if (!buf || buf.byteLength < 1024) return null;
    return URL.createObjectURL(new Blob([buf], { type: "video/mp4" }));
  } catch {
    return null;
  }
}

export function extractFirstFrameFromUrl(this: any, videoUrl: string) {
  if (!videoUrl || this.videoThumbCache.has(videoUrl) || this.videoThumbPending.has(videoUrl)) return;
  if (this.videoThumbPending.size >= 3) return;
  this.videoThumbPending.add(videoUrl);

  const decodeFromSrc = (src: string, isBlob: boolean): Promise<string | null> =>
    new Promise((resolve) => {
      const video = document.createElement("video");
      video.muted = true;
      video.playsInline = true;
      video.preload = "auto";
      if (!isBlob) video.crossOrigin = "anonymous";

      let finished = false;
      const finish = (val: string | null) => {
        if (finished) return;
        finished = true;
        window.clearTimeout(timer);
        video.removeAttribute("src");
        video.load();
        if (isBlob) URL.revokeObjectURL(src);
        resolve(val);
      };
      const timer = window.setTimeout(() => finish(null), 3500);

      const capture = () => {
        if (finished || video.videoWidth <= 0 || video.videoHeight <= 0) return;
        try {
          const canvas = document.createElement("canvas");
          canvas.width = 148;
          canvas.height = 92;
          const ctx = canvas.getContext("2d");
          if (ctx) {
            ctx.drawImage(video, 0, 0, 148, 92);
            const dataUrl = canvas.toDataURL("image/jpeg", 0.72);
            if (dataUrl.startsWith("data:image/jpeg")) return finish(dataUrl);
          }
        } catch {}
        finish(null);
      };

      video.addEventListener("loadeddata", () => {
        try {
          if (video.duration && video.duration > 0.3 && video.currentTime < 0.05) {
            video.currentTime = 0.15;
            return;
          }
        } catch {}
        capture();
      });
      video.addEventListener("seeked", capture);
      video.addEventListener("error", () => finish(null));
      video.src = src;
    });

  (async () => {
    try {
      let frame: string | null = null;
      const blobUrl = await this.resolveBlobSourceForFrame(videoUrl);
      if (blobUrl) {
        frame = await decodeFromSrc(blobUrl, true);
      }
      // Fallback for small moov-at-end MP4s (capped at 512 KiB to protect popup memory)
      if (!frame && !videoUrl.split("?")[0].toLowerCase().endsWith(".m3u8") && isSafeRemoteMediaUrl(videoUrl)) {
        try {
          const fullRes = await fetch(videoUrl, { redirect: "error" });
          if (fullRes.ok) {
            const buf = await readCappedArrayBuffer(fullRes, MAX_THUMB_FETCH_BYTES);
            if (buf && buf.byteLength >= 1024) {
              const fullBlobUrl = URL.createObjectURL(new Blob([buf], { type: "video/mp4" }));
              frame = await decodeFromSrc(fullBlobUrl, true);
            }
          }
        } catch {}
      }
      if (!frame && !videoUrl.split("?")[0].toLowerCase().endsWith(".m3u8")) {
        frame = await decodeFromSrc(videoUrl, false);
      }
      if (frame) {
        this.videoThumbCache.set(videoUrl, frame);
        if (this.activeTab === "media") this.render();
      }
    } finally {
      this.videoThumbPending.delete(videoUrl);
    }
  })();
}

export function attachMediaEvents(this: any) {
  document.querySelectorAll<HTMLImageElement>(".edm-media-thumb-img").forEach((img) => {
    img.addEventListener("error", () => {
      img.style.display = "none";
      const parent = img.parentElement;
      const badge = parent?.querySelector<HTMLElement>(".edm-media-play-badge");
      if (badge) badge.style.display = "none";
      const fallback = parent?.querySelector<HTMLElement>(".edm-media-thumb-fallback");
      if (fallback) fallback.style.display = "flex";
      if (!this.pageMediaMeta.capturedPreview) {
        this.captureTabVideoThumbnail();
      }
    });
  });

  const rescanBtn = document.getElementById("btnRescanMedia");
  if (rescanBtn) {
    rescanBtn.addEventListener("click", () => {
      this.pageMediaMeta.capturedPreview = false;
      this.pageMediaMeta.poster = undefined;
      this.fetchDetectedMedia();
    });
  }

  document.querySelectorAll(".act-download-media").forEach((btn) => {
    btn.addEventListener("click", () => {
      const idx = Number(btn.getAttribute("data-idx"));
      const media = this.getDisplayMediaList()[idx];
      if (media && media.url) {
        btn.textContent = "Sent...";
        (btn as HTMLButtonElement).disabled = true;
        chrome.runtime.sendMessage(
          {
            action: "create_task",
            url: media.url,
            media_key: media.key,
            tabId: this.activeTabId,
            filename: media.title,
            referrer: this.pageMediaMeta.pageUrl || "",
            created_at: Date.now(),
          },
          (resp) => {
            if (resp && resp.ok) {
              btn.textContent = "Added ✓";
              setTimeout(() => {
                this.activeTab = "tasks";
                document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
                document.querySelector('.tab-btn[data-tab="tasks"]')?.classList.add("active");
                this.render();
              }, 800);
            } else {
              btn.textContent = "Error";
              setTimeout(() => {
                btn.textContent = "Download";
                (btn as HTMLButtonElement).disabled = false;
              }, 1500);
            }
          }
        );
      }
    });
  });
}

// ─────────────────────────────────────────────────────────────
// 1. TASKS TAB
