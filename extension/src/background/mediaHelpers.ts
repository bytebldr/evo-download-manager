export function cleanUrl(raw: string): string {
  try {
    const u = new URL(raw);
    u.searchParams.delete("bytestart");
    u.searchParams.delete("byteend");
    return u.href;
  } catch {
    return raw;
  }
}

export function parseFbcdnEfg(u: URL): Record<string, any> | null {
  try {
    const rawEfg = u.searchParams.get("efg");
    if (!rawEfg) return null;
    let b64 = rawEfg.replace(/-/g, "+").replace(/_/g, "/");
    while (b64.length % 4) b64 += "=";
    return JSON.parse(atob(b64));
  } catch {
    return null;
  }
}

// One key per video, so all its pieces collapse into one row
export function mediaKey(raw: string): string {
  try {
    const u = new URL(raw);
    const x =
      u.hostname.endsWith("twimg.com") &&
      u.pathname.match(/(?:ext_tw_video|amplify_video|tweet_video|dm_video)[a-z0-9_]*\/([\w-]+)/i);
    if (x) return "x:" + x[1];
    if (u.hostname === "v.redd.it") {
      const rm = u.pathname.match(/^(?:\/link\/[^/]+\/asset)?\/([^/]+)/);
      if (rm && rm[1]) return "reddit:" + rm[1];
    }
    if (u.hostname.endsWith("fbcdn.net") || u.hostname.endsWith("cdninstagram.com")) {
      const meta = parseFbcdnEfg(u);
      // Use post-level video/media IDs only; xpv_asset_id differs per quality rendition on Facebook
      const postId =
        meta?.video_id ||
        meta?.media_id ||
        meta?.ig_media_id ||
        meta?.fb_video_id ||
        u.searchParams.get("video_id");
      if (postId) return "fb:" + postId;
      if (meta && (meta.duration_s || meta.vi_usecase_id || meta.client_name === "ig")) {
        const oeRaw = u.searchParams.get("oe") || "";
        const oeDay = oeRaw ? Math.floor((parseInt(oeRaw, 16) || 0) / 86400) : 0;
        return `ig:${meta.vi_usecase_id || 0}:${meta.duration_s || 0}:${oeDay}`;
      }
      return "fb-path:" + u.pathname;
    }
    return u.origin + u.pathname;
  } catch {
    return raw.split("?")[0];
  }
}

export function scoreVideoQuality(url: string, vencodeTag: string, size: number): { score: number; label?: string } {
  const path = url.split("?")[0];
  const isM3u8 = path.toLowerCase().endsWith(".m3u8");
  const isVariantM3u8 = /\/\d+x\d+\//.test(path);
  if (isM3u8 && !isVariantM3u8) {
    return { score: 2_000_000_000_000 + size, label: undefined };
  }
  const resMatch =
    /\/(\d{3,4})x(\d{3,4})\//.exec(path) ||
    /(?:CMAF_|DASH_|m2-res_|_)(\d{3,4})p?(?:\.|_|$)/i.exec(path) ||
    /(\d{3,4})p/i.exec(vencodeTag);
  const res = resMatch ? Math.max(parseInt(resMatch[1], 10), parseInt(resMatch[2] || "0", 10)) : 0;
  // Prioritize actual byte size (high MB = high quality) when resolution isn't explicitly higher
  const score = res * 100_000_000_000 + size;
  return { score, label: res >= 144 ? `${res}p` : undefined };
}

export function isPrivateOrLoopbackHostname(rawUrl: string): boolean {
  try {
    const u = new URL(rawUrl);
    if (u.protocol !== "http:" && u.protocol !== "https:") return true;
    const h = u.hostname.toLowerCase().replace(/^\[|\]$/g, "");
    if (
      h === "localhost" ||
      h === "0.0.0.0" ||
      h === "::1" ||
      h.endsWith(".localhost") ||
      h.endsWith(".internal") ||
      h === "metadata.google.internal" ||
      /^127\./.test(h) ||
      /^10\./.test(h) ||
      /^192\.168\./.test(h) ||
      /^169\.254\./.test(h) ||
      /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(h) ||
      /^172\.(1[6-9]|2\d|3[01])\./.test(h) ||
      /^::ffff:/i.test(h) ||
      /^f[cd][0-9a-f]{2}:/i.test(h) ||
      /^fe80:/i.test(h)
    ) {
      return true;
    }
    return false;
  } catch {
    return true;
  }
}

export async function toThumb(src: string): Promise<string> {
  if (src.startsWith("data:")) return src;
  if (src.startsWith("blob:")) throw new Error("blob poster unreachable from SW");
  // Prevent untrusted page video posters from causing SW-context SSRF to loopback/private hosts.
  if (isPrivateOrLoopbackHostname(src)) throw new Error("blocked poster URL");
  const res = await fetch(src, { redirect: "error" });
  if (!res.ok) throw new Error("poster " + res.status);
  const img = await createImageBitmap(await res.blob());
  const h = Math.max(48, Math.round((160 * img.height) / Math.max(1, img.width)));
  const canvas = new OffscreenCanvas(160, h);
  canvas.getContext("2d")!.drawImage(img, 0, 0, canvas.width, canvas.height);
  const blob = await canvas.convertToBlob({ type: "image/jpeg", quality: 0.72 });
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return "data:image/jpeg;base64," + btoa(bin);
}

export function mergeMediaGroup(target: any, dup: any) {
  for (const u of dup.urls || []) {
    if (u && !target.urls.includes(u)) target.urls.push(u);
  }
  for (const t of dup.tracks || []) {
    const existing = target.tracks?.find((x: any) => x.url === t.url);
    if (existing) {
      if ((t.size || 0) > (existing.size || 0)) existing.size = t.size;
    } else {
      target.tracks = target.tracks || [];
      target.tracks.push(t);
    }
  }
  if ((dup.qualityScore || 0) > (target.qualityScore || 0)) {
    target.qualityScore = dup.qualityScore;
    target.url = dup.url;
    target.size = dup.size || target.size;
    target.title = dup.title || target.title;
    if (dup.quality) target.quality = dup.quality;
  }
}

export async function resolveGroupDownloadTarget(group: any): Promise<{ url: string; audioUrl?: string }> {
  const urls: string[] = Array.isArray(group?.urls) && group.urls.length ? group.urls : [group?.url].filter(Boolean);
  const hlsUrls = urls.filter((u) => /\.m3u8(\?|$)/i.test(u.split("?")[0]) || group?.format?.includes("HLS"));
  if (hlsUrls.length > 1) {
    for (const candidate of hlsUrls.slice(0, 6)) {
      try {
        const res = await fetch(candidate);
        if (res.ok) {
          const text = await res.text();
          if (text.includes("#EXT-X-STREAM-INF")) return { url: candidate };
        }
      } catch {}
    }
  }

  const tracks: Array<{ url: string; size?: number; kind?: string }> = Array.isArray(group?.tracks) ? group.tracks : [];
  const videoTracks = tracks
    .filter((t) => t.kind !== "audio")
    .sort((a, b) => scoreVideoQuality(b.url, "", b.size || 0).score - scoreVideoQuality(a.url, "", a.size || 0).score);
  const audioTracks = tracks
    .filter((t) => t.kind === "audio")
    .sort((a, b) => (b.size || 0) - (a.size || 0));

  return {
    url: videoTracks[0]?.url || urls[0] || group.url,
    audioUrl: audioTracks[0]?.url,
  };
}
