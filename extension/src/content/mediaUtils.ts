import { queryAllDeep } from "../utils/dom";

export interface DetectedMedia {
  url: string;
  title: string;
  type: "video" | "audio" | "stream";
  format?: string;
  duration?: number;
  quality?: string;
}
export function cleanMediaTitle(raw: string | null | undefined, fallbackUrl: string): string {
  if (raw && raw.trim().length > 1) {
    return raw.trim().replace(/[\\/:*?"<>|]/g, "_");
  }
  try {
    const u = new URL(fallbackUrl);
    const lastPart = u.pathname.split("/").pop() || "media";
    return decodeURIComponent(lastPart).replace(/[\\/:*?"<>|]/g, "_");
  } catch {
    return document.title.replace(/[\\/:*?"<>|]/g, "_") || "media_file";
  }
}

export function detectFormat(url: string): string {
  const clean = url.split("?")[0].toLowerCase();
  if (clean.endsWith(".m3u8")) return "HLS (m3u8)";
  if (clean.endsWith(".mpd")) return "DASH (mpd)";
  if (clean.endsWith(".mp4")) return "MP4";
  if (clean.endsWith(".webm")) return "WebM";
  if (clean.endsWith(".mkv")) return "MKV";
  if (clean.endsWith(".mov")) return "MOV";
  if (clean.endsWith(".ts")) return "TS Stream";
  if (clean.endsWith(".mp3")) return "MP3 Audio";
  if (clean.endsWith(".flac")) return "FLAC";
  if (clean.endsWith(".wav")) return "WAV";
  if (clean.endsWith(".m4a")) return "M4A";
  if (clean.endsWith(".aac")) return "AAC";
  if (url.includes("blob:")) return "Media Stream (Blob)";
  return "Media";
}


export function formatBytes(bytes?: number | string): string {
  if (!bytes) return "";
  const n = typeof bytes === "string" ? parseInt(bytes, 10) : bytes;
  if (!n || isNaN(n) || n <= 0) return "";
  if (n >= 1024 * 1024 * 1024) {
    return `~${(n / (1024 * 1024 * 1024)).toFixed(1)} GB`;
  }
  if (n >= 1024 * 1024) {
    return `~${Math.round(n / (1024 * 1024))} MB`;
  }
  return `~${Math.round(n / 1024)} KB`;
}


export interface CollectedPageLink {
  url: string;
  text: string;
  ext: string;
}

export function extractLinkExtension(rawUrl: string): string {
  const lower = rawUrl.toLowerCase();
  if (lower.startsWith("magnet:")) return "magnet";
  try {
    const pathname = new URL(rawUrl).pathname;
    const lastSeg = pathname.split("/").pop() || "";
    const dotIdx = lastSeg.lastIndexOf(".");
    if (dotIdx > 0 && dotIdx < lastSeg.length - 1) {
      const ext = lastSeg.slice(dotIdx).toLowerCase();
      if (/^\.[a-z0-9]{1,8}$/.test(ext)) return ext;
    }
  } catch {
    // Ignore malformed URLs
  }
  return "";
}

export function collectPageLinks(): CollectedPageLink[] {
  const seen = new Set<string>();
  const results: CollectedPageLink[] = [];
  const elements = document.querySelectorAll<HTMLElement>(
    "a[href], video[src], audio[src], source[src]"
  );

  elements.forEach((el) => {
    const rawUrl =
      el instanceof HTMLAnchorElement
        ? el.href
        : (el as HTMLMediaElement | HTMLSourceElement).src || el.getAttribute("src") || "";
    const url = rawUrl.trim();
    if (!url || seen.has(url)) return;
    if (!/^(https?:\/\/|ftps?:\/\/|sftp:\/\/|magnet:)/i.test(url)) return;

    seen.add(url);
    const text = (
      el.textContent ||
      el.getAttribute("title") ||
      el.getAttribute("aria-label") ||
      ""
    )
      .trim()
      .replace(/\s+/g, " ")
      .slice(0, 120);

    results.push({
      url,
      text,
      ext: extractLinkExtension(url),
    });
  });

  return results;
}

export function extractVideoPoster(video: HTMLVideoElement): string {
  const direct = video.getAttribute("poster") || "";
  if (direct) return direct;

  const semanticBox = video.closest(
    "[role='article'], shreddit-post, article, [data-pagelet], [data-testid='tweet'], section"
  );
  const boxes: Element[] = [];
  if (semanticBox) boxes.push(semanticBox);
  let ancestor = video.parentElement;
  for (let i = 0; i < 6 && ancestor && ancestor !== document.body; i++) {
    boxes.push(ancestor);
    ancestor = ancestor.parentElement;
  }
  for (const box of boxes) {
    const imgs = queryAllDeep<HTMLImageElement>(box, "img");
    const siblingImg = imgs.find((im) => {
      const src = im.currentSrc || im.src || "";
      return src && !src.startsWith("data:") && (im.naturalWidth >= 140 || im.clientWidth >= 140);
    });
    if (siblingImg) return siblingImg.currentSrc || siblingImg.src || "";
  }

  if (video.readyState >= 2 && video.videoWidth > 0 && video.videoHeight > 0) {
    try {
      const w = 160;
      const h = Math.max(60, Math.round((w * video.videoHeight) / video.videoWidth));
      const canvas = document.createElement("canvas");
      canvas.width = w;
      canvas.height = h;
      const ctx = canvas.getContext("2d");
      if (ctx) {
        ctx.drawImage(video, 0, 0, w, h);
        const dataUrl = canvas.toDataURL("image/jpeg", 0.72);
        if (dataUrl.startsWith("data:image/jpeg")) return dataUrl;
      }
    } catch {
      // Cross-origin canvas capture is tainted; fallback handled by popup
    }
  }
  return "";
}


