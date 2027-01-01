export type FeaturePackId =
  | "http_pack"
  | "bittorrent_pack"
  | "ftp_pack"
  | "m3u8_pack"
  | "ffmpeg_pack"
  | "yt_dlp_pack"
  | "github_pack"
  | "huggingface_pack"
  | "aria2_pack";

export interface FeaturePackMeta {
  id: FeaturePackId;
  name: string;
  category: "core" | "p2p" | "media" | "mirrors" | "network";
  version: string;
  description: string;
  details: string;
  status: "core" | "ready" | "installed" | "available";
  protocols: string[];
  capabilities: string[];
  isCore: boolean;
  author: string;
  badge: string;
  color: string;
  requiresPack?: FeaturePackId;
}

export const FEATURE_PACKS: FeaturePackMeta[] = [
  {
    id: "http_pack",
    name: "HTTP / HTTPS Protocol Pack",
    category: "core",
    version: "2.1.0 (Core)",
    description: "HTTP downloads, smart chunking, resumable transfers",
    details: "Byte-range multi-stream engine with dynamic chunk balancing, adaptive speed scheduler, pre-flight range probing, and transient network error recovery.",
    protocols: ["http://", "https://"],
    capabilities: ["Dynamic Chunking", "Byte-Range Resumption", "TLS 1.3 / ALPN", "Adaptive Throttling", "Pre-Flight Range Probing"],
    isCore: true,
    author: "EDM Core Team",
    badge: "CORE ENGINE",
    color: "#3B82F6",
    status: "core",
  },
  {
    id: "bittorrent_pack",
    name: "BitTorrent & Magnet Pack",
    category: "p2p",
    version: "9.1.0",
    description: "Magnet links, .torrent files, DHT, and peer transfers",
    details: "Embedded BitTorrent client powered by librqbit with DHT trackerless discovery, uTP/TCP peer wire, optional public tracker injection, and token-bucket download limiting.",
    protocols: ["magnet:?xt=", ".torrent", "urn:btih:"],
    capabilities: ["Magnet Link & .torrent Resolver", "DHT Kademlia", "uTP & TCP Peer Wire", "Public Tracker Injection", "Token-Bucket Limiter"],
    isCore: false,
    author: "EDM P2P Protocol Group",
    badge: "P2P TORRENT",
    color: "#10B981",
    status: "ready",
  },
  {
    id: "ftp_pack",
    name: "FTP / FTPS / SFTP Protocol Pack",
    category: "network",
    version: "1.1.0",
    description: "FTP file downloads and external curl-based FTPS/SFTP support",
    details: "Standard passive-mode FTP client with REST resume support; explicit FTPS and SFTP delegate to an external curl binary when available.",
    protocols: ["ftp://", "ftps://", "sftp://"],
    capabilities: ["PASV Mode Transfer", "Anonymous & Authenticated", "FTP REST Resumption", "Anti-Lockout Socket Clamping"],
    isCore: false,
    author: "EDM Network Protocol Group",
    badge: "FTP / FTPS",
    color: "#F59E0B",
    status: "ready",
  },
  {
    id: "m3u8_pack",
    name: "M3U8 / HLS & DASH Stream Pack",
    category: "media",
    version: "2.1.0",
    description: "HLS/DASH playlist parsing and segment downloads",
    details: "Playlist parser and segment fetcher with AES-128 decryption, master bitrate selection, and segment concatenation (uses FFmpeg for container muxing when installed).",
    protocols: [".m3u8", ".mpd", "application/x-mpegurl", "application/vnd.apple.mpegurl"],
    capabilities: ["Concurrent TS Segment Fetcher", "AES-128 Decryption", "Master Multi-Bitrate Selector", "Segment Concatenation"],
    isCore: false,
    author: "EDM Media Stream Group",
    badge: "HLS / M3U8",
    color: "#06B6D4",
    status: "ready",
    requiresPack: "ffmpeg_pack",
  },
  {
    id: "ffmpeg_pack",
    name: "FFmpeg Media Toolchain Pack",
    category: "media",
    version: "external",
    description: "External FFmpeg binary bridge for stream copy muxing",
    details: "Optional external ffmpeg wrapper used for stream copy muxing and stitching separate video/audio tracks when ffmpeg is installed on PATH or in EDM tools.",
    protocols: ["internal:media_mux"],
    capabilities: ["Fast Stream Copy Muxing", "Audio/Video Track Stitching", "Pipe Deadlock Prevention"],
    isCore: false,
    author: "FFmpeg Project Integration",
    badge: "MEDIA PIPELINE",
    color: "#EC4899",
    status: "available",
  },
  {
    id: "yt_dlp_pack",
    name: "yt-dlp Video & Audio Extractor Pack",
    category: "media",
    version: "2026.12.12",
    description: "Optional external yt-dlp bridge for supported video sites",
    details: "Delegates video/audio extraction to yt-dlp when installed locally, with optional FFmpeg track muxing.",
    protocols: ["youtube.com", "youtu.be", "twitter.com", "x.com", "instagram.com", "tiktok.com", "twitch.tv", "bilibili.com", "vimeo.com"],
    capabilities: ["External yt-dlp Bridge", "Dual-Stream Parallel Pipelining", "Audio Only Extraction"],
    isCore: false,
    author: "yt-dlp Community Integration",
    badge: "STREAM EXTRACTOR",
    color: "#EF4444",
    status: "available",
    requiresPack: "ffmpeg_pack",
  },
  {
    id: "github_pack",
    name: "GitHub Releases Pack",
    category: "mirrors",
    version: "1.2.0",
    description: "Official GitHub releases, tarballs, and raw asset downloads",
    details: "Resolves GitHub repository release tags and raw assets directly over official GitHub endpoints with credential isolation across redirects.",
    protocols: ["github.com", "raw.githubusercontent.com"],
    capabilities: ["Release Tag Resolution", "Credential Isolation & Header Stripping"],
    isCore: false,
    author: "EDM Mirror Team",
    badge: "GITHUB RELEASES",
    color: "#64748B",
    status: "ready",
  },
  {
    id: "huggingface_pack",
    name: "Hugging Face Models & Dataset Pack",
    category: "mirrors",
    version: "1.1.0",
    description: "Hugging Face model and file downloads",
    details: "Loader for AI weights, Safetensors, GGUF models, and Hugging Face repositories with Git-LFS pointer resolution and gated token isolation.",
    protocols: ["huggingface.co", "hf.co"],
    capabilities: ["Git-LFS Pointer Resolution", "Safetensors & GGUF Shards", "Gated Token Isolation Protection"],
    isCore: false,
    author: "EDM AI Infrastructure Group",
    badge: "AI MODEL LOADER",
    color: "#EAB308",
    status: "ready",
  },
  {
    id: "aria2_pack",
    name: "aria2 Mirror & Metalink Pack",
    category: "mirrors",
    version: "external",
    description: "Multi-mirror and Metalink (.meta4/.metalink) downloader via external aria2c",
    details: "Runs an externally installed aria2c binary (GPL-2.0) over localhost JSON-RPC for Metalink files and multi-mirror downloads.",
    protocols: ["metalink", "meta4", "mirrors"],
    capabilities: ["Metalink & .meta4 Support", "Multi-Mirror Aggregation", "Isolated JSON-RPC Daemon", "Session Resume (.aria2)"],
    isCore: false,
    author: "aria2 Project (GPL-2.0 External Process)",
    badge: "MIRROR & METALINK",
    color: "#14B8A6",
    status: "available",
  },
];

export interface DetectedPackResult {
  packId: FeaturePackId;
  meta: FeaturePackMeta;
  suggestedName?: string;
  isMirrorEligible?: boolean;
  mirrorProviders?: { id: string; name: string; urlTemplate: string }[];
}

export function detectProtocolPack(url: string): DetectedPackResult {
  const cleanUrl = url.trim().toLowerCase();

  // 1. BitTorrent Magnet or Torrent
  if (cleanUrl.startsWith("magnet:") || cleanUrl.includes(".torrent")) {
    return {
      packId: "bittorrent_pack",
      meta: FEATURE_PACKS.find((p) => p.id === "bittorrent_pack")!,
      suggestedName: cleanUrl.startsWith("magnet:")
        ? decodeURIComponent(cleanUrl.split("dn=")[1]?.split("&")[0] || "Torrent Task")
        : undefined,
    };
  }

  // 2. FTP / FTPS / SFTP
  if (cleanUrl.startsWith("ftp://") || cleanUrl.startsWith("ftps://") || cleanUrl.startsWith("sftp://")) {
    return {
      packId: "ftp_pack",
      meta: FEATURE_PACKS.find((p) => p.id === "ftp_pack")!,
    };
  }

  // 3. M3U8 / HLS / DASH Stream
  if (cleanUrl.includes(".m3u8") || cleanUrl.includes("/hls/") || cleanUrl.split("?")[0].endsWith(".mpd")) {
    return {
      packId: "m3u8_pack",
      meta: FEATURE_PACKS.find((p) => p.id === "m3u8_pack")!,
    };
  }

  // 4. Hugging Face
  if (cleanUrl.includes("huggingface.co/") || cleanUrl.includes("hf.co/")) {
    return {
      packId: "huggingface_pack",
      meta: FEATURE_PACKS.find((p) => p.id === "huggingface_pack")!,
      isMirrorEligible: true,
      mirrorProviders: [
        { id: "direct", name: "Hugging Face Direct (Global CDN)", urlTemplate: url },
        { id: "hf_mirror", name: "HF-Mirror Cloudflare Accelerated", urlTemplate: url.replace("huggingface.co", "hf-mirror.com") },
      ],
    };
  }

  // 5. GitHub Releases & Raw (official endpoint only — no untrusted third-party proxies)
  if (cleanUrl.includes("github.com/") && (cleanUrl.includes("/releases/") || cleanUrl.includes("/archive/") || cleanUrl.includes("/raw/"))) {
    return {
      packId: "github_pack",
      meta: FEATURE_PACKS.find((p) => p.id === "github_pack")!,
      isMirrorEligible: false,
      mirrorProviders: [
        { id: "direct", name: "GitHub Direct Official", urlTemplate: url },
      ],
    };
  }

  // 6. Video Extraction (yt-dlp)
  const videoHosts = ["youtube.com", "youtu.be", "twitter.com", "x.com", "instagram.com", "tiktok.com", "twitch.tv", "bilibili.com", "vimeo.com"];
  if (videoHosts.some((vh) => cleanUrl.includes(vh))) {
    return {
      packId: "yt_dlp_pack",
      meta: FEATURE_PACKS.find((p) => p.id === "yt_dlp_pack")!,
    };
  }

  // 7. Default to HTTP Pack (Core Engine)
  return {
    packId: "http_pack",
    meta: FEATURE_PACKS.find((p) => p.id === "http_pack")!,
  };
}
