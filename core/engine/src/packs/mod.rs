//! EDM Modular Feature Packs - Native Rust Implementation
//! Unifying protocol packs: HTTP, BitTorrent, FTP/FTPS/SFTP, M3U8/DASH, FFmpeg bridge, yt-dlp bridge, GitHub, Hugging Face, aria2

pub mod aria2;
pub mod bittorrent;
pub mod dash;
pub mod ed2k;
pub mod executor;
pub mod extractors;
pub mod ffmpeg;
pub mod ftp;
pub mod github;
pub mod http;
pub mod huggingface;
pub mod m3u8;
pub mod metalink;
pub mod process;
pub mod remux;
pub mod sftp_ftps;
pub mod torrent_power;
pub mod traits;
pub mod ytdlp;

pub use aria2::{
    Aria2Daemon, Aria2Pack, Aria2RpcClient, Aria2Status, EngineComparisonReport,
    ARIA2_LICENSE_NOTICE, ARIA2_MAX_CONNS_PER_SERVER, ARIA2_VERSION_BADGE,
};
pub use bittorrent::{BencodeValue, BitTorrentPack, MagnetInfo};
pub use ed2k::{Ed2kFileInfo, Ed2kPack, ED2K_CHUNK_SIZE};
pub use executor::PackExecutor;
pub use ffmpeg::{FfmpegCapability, FfmpegPack};
pub use ftp::{FtpPack, FtpTarget};
pub use github::{GithubAsset, GithubPack, GithubRelease};
pub use http::{HttpPack, HttpProbeInfo};
pub use huggingface::{GitLfsPointer, HfModelTarget, HuggingFacePack};
pub use m3u8::{HlsMediaPlaylist, HlsSegment, HlsVariantStream, M3u8Pack};
pub use process::{configure_hidden_command, spawn_hidden};
pub use traits::{FeaturePack, PackProbeResult, PackTask};
pub use ytdlp::{MediaFormat, MediaMetadata, YtDlpPack};

use serde::{Deserialize, Serialize};

pub const PACK_API_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackCapabilities {
    pub pack_id: FeaturePackId,
    pub api_version: u32,
    pub resumable: bool,
    pub multi_source: bool,
    pub needs_auth: bool,
    pub supports_refresh: bool,
    pub max_connections: u32,
}

impl PackCapabilities {
    pub fn validate_api_version(&self) -> Result<(), String> {
        if self.api_version != PACK_API_VERSION {
            return Err(format!(
                "Incompatible pack '{}' API version {} (expected {})",
                self.pack_id.as_str(),
                self.api_version,
                PACK_API_VERSION
            ));
        }
        Ok(())
    }
}

/// Selects the highest-priority compatible pack by capability & target URL.
pub fn route_by_capability(
    url: &str,
    mirror_count: usize,
    registry: &[PackCapabilities],
) -> Result<FeaturePackId, String> {
    let mut best: Option<(u8, FeaturePackId)> = None;
    for cap in registry {
        cap.validate_api_version()?;
        let score = match cap.pack_id {
            FeaturePackId::Aria2Pack => Aria2Pack::can_handle(url, mirror_count),
            FeaturePackId::HttpPack => {
                if url.starts_with("http://") || url.starts_with("https://") {
                    50
                } else {
                    0
                }
            }
            _ => {
                let classified = FeaturePackManager::classify_target(url);
                if classified.pack_id == cap.pack_id {
                    95
                } else {
                    0
                }
            }
        };
        if score > 0 && best.is_none_or(|(b_score, _)| score > b_score) {
            best = Some((score, cap.pack_id));
        }
    }
    Ok(best.map(|(_, id)| id).unwrap_or(FeaturePackId::HttpPack))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeaturePackId {
    HttpPack,
    BitTorrentPack,
    FtpPack,
    Ed2kPack,
    M3u8Pack,
    FfmpegPack,
    YtDlpPack,
    GithubPack,
    HuggingFacePack,
    Aria2Pack,
}

impl FeaturePackId {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::HttpPack => "http_pack",
            Self::BitTorrentPack => "bittorrent_pack",
            Self::FtpPack => "ftp_pack",
            Self::Ed2kPack => "ed2k_pack",
            Self::M3u8Pack => "m3u8_pack",
            Self::FfmpegPack => "ffmpeg_pack",
            Self::YtDlpPack => "yt_dlp_pack",
            Self::GithubPack => "github_pack",
            Self::HuggingFacePack => "huggingface_pack",
            Self::Aria2Pack => "aria2_pack",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaturePackStatus {
    pub id: String,
    pub name: String,
    pub version: String,
    pub active: bool,
    pub installed: bool,
    pub description: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedPackTarget {
    pub pack_id: FeaturePackId,
    pub clean_url: String,
    pub suggested_filename: Option<String>,
    pub estimated_size: Option<u64>,
    pub is_stream: bool,
    pub is_p2p: bool,
}

pub struct FeaturePackManager;

impl FeaturePackManager {
    /// Return advertised feature packs status and honest capability descriptors.
    /// Note: eD2k/Kad is intentionally excluded because no transfer engine is implemented.
    pub fn list_all_packs() -> Vec<FeaturePackStatus> {
        let ffmpeg_installed = ffmpeg::FfmpegPack::locate_binary().is_some();
        let ytdlp_installed = ytdlp::YtDlpPack::locate_binary().is_some();
        let aria2_installed = aria2::Aria2Pack::find_aria2c_binary().is_some();
        let aria2_version = if aria2_installed {
            aria2::Aria2Pack::detect_version_cached()
                .map(|v| format!("{} (External GPL-2.0 Process)", v))
                .unwrap_or_else(|| aria2::ARIA2_VERSION_BADGE.to_string())
        } else {
            aria2::ARIA2_VERSION_BADGE.to_string()
        };

        vec![
            FeaturePackStatus {
                id: "http_pack".to_string(),
                name: "HTTP / HTTPS Protocol Pack".to_string(),
                version: "2.1.0 (Native Adaptive Core)".to_string(),
                active: true,
                installed: true,
                description: "HTTP/1.1 & HTTP/2 downloads, smart chunking, resumable transfers"
                    .to_string(),
                capabilities: vec![
                    "Dynamic Chunking".into(),
                    "Byte-Range Resumption".into(),
                    "TLS 1.3 / ALPN".into(),
                    "Adaptive Throttling".into(),
                    "Pre-Flight Range Probing".into(),
                ],
            },
            FeaturePackStatus {
                id: "bittorrent_pack".to_string(),
                name: "BitTorrent Swarm Pack".to_string(),
                version: "9.1.0 (Built-in librqbit)".to_string(),
                active: true,
                installed: true,
                description: "Per-task peer wire, DHT, and magnet swarm engine".to_string(),
                capabilities: vec![
                    "Magnet Link & .torrent Resolver".into(),
                    "DHT (Kademlia)".into(),
                    "uTP & TCP Peer Wire".into(),
                    "Tier-1 Public Tracker Injection".into(),
                ],
            },
            FeaturePackStatus {
                id: "ftp_pack".to_string(),
                name: "FTP / FTPS / SFTP Protocol Pack".to_string(),
                version: "1.1.0 (Built-in Rust)".to_string(),
                active: true,
                installed: true,
                description: "Plain FTP with REST resume; FTPS/SFTP via external curl/sftp"
                    .to_string(),
                capabilities: vec![
                    "PASV Mode Socket Transfer".into(),
                    "Anonymous & Authenticated".into(),
                    "FTP REST Stream Resumption".into(),
                    "Anti-Bounce PASV Verification".into(),
                ],
            },
            FeaturePackStatus {
                id: "m3u8_pack".to_string(),
                name: "M3U8 / HLS & DASH Stream Pack".to_string(),
                version: "2.1.0 (Built-in Rust)".to_string(),
                active: true,
                installed: true,
                description: "Concurrent HLS/DASH segment fetching with AES-128 decryption"
                    .to_string(),
                capabilities: vec![
                    "Concurrent TS & fMP4 Fetcher".into(),
                    "In-Process AES-128 Decryption".into(),
                    "Master Variant Selector".into(),
                    "Raw Segment Concatenation (FFmpeg for full mux)".into(),
                ],
            },
            FeaturePackStatus {
                id: "ffmpeg_pack".to_string(),
                name: "FFmpeg Media Bridge Pack".to_string(),
                version: "External Toolchain Bridge".to_string(),
                active: ffmpeg_installed,
                installed: ffmpeg_installed,
                description: "External FFmpeg CLI wrapper for stream-copy container remuxing"
                    .to_string(),
                capabilities: vec![
                    "Stream-Copy Container Remuxing (MP4/MKV)".into(),
                    "Lossless Audio Extraction".into(),
                    "Async Stderr Drain".into(),
                ],
            },
            FeaturePackStatus {
                id: "yt_dlp_pack".to_string(),
                name: "yt-dlp Media Extractor Pack".to_string(),
                version: format!("{} (External CLI)", ytdlp::YT_DLP_PINNED_VERSION),
                active: ytdlp_installed,
                installed: ytdlp_installed,
                description: "External yt-dlp video & audio extraction (Windows pinned bootstrap)"
                    .to_string(),
                capabilities: vec![
                    "External yt-dlp CLI Bridge".into(),
                    "Best-Effort YouTube/Vimeo Fallback".into(),
                    "Temp-File Cookie Scoping".into(),
                    "Per-Task Isolated Staging".into(),
                ],
            },
            FeaturePackStatus {
                id: "github_pack".to_string(),
                name: "GitHub Releases Pack".to_string(),
                version: "1.2.0 (Native Rust)".to_string(),
                active: true,
                installed: true,
                description: "Direct official GitHub release API resolution and downloads"
                    .to_string(),
                capabilities: vec![
                    "Release Tag Resolution".into(),
                    "Direct Official Origin Only".into(),
                    "Credential Isolation & Header Stripping".into(),
                ],
            },
            FeaturePackStatus {
                id: "huggingface_pack".to_string(),
                name: "Hugging Face Models & Dataset Pack".to_string(),
                version: "1.1.0 (Native Rust)".to_string(),
                active: true,
                installed: true,
                description: "Hugging Face model and file downloads with bounded LFS probe"
                    .to_string(),
                capabilities: vec![
                    "Git-LFS Pointer Resolution".into(),
                    "Safetensors & GGUF Shards".into(),
                    "Gated Token Isolation Protection".into(),
                    "Streaming SHA-256 Cache Check".into(),
                ],
            },
            FeaturePackStatus {
                id: "aria2_pack".to_string(),
                name: "aria2 Mirror & Metalink Pack".to_string(),
                version: aria2_version,
                active: aria2_installed,
                installed: aria2_installed,
                description:
                    "Multi-mirror and Metalink (.meta4/.metalink) via isolated aria2c RPC process"
                        .to_string(),
                capabilities: vec![
                    "Metalink & .meta4 (addMetalink)".into(),
                    "Same-Origin Mirror Isolation".into(),
                    "Ephemeral Secret Conf RPC".into(),
                    "Graceful Session Save".into(),
                ],
            },
        ]
    }

    /// Automatically classify and route an incoming target URL
    pub fn classify_target(input: &str) -> ParsedPackTarget {
        let trimmed = input.trim();
        let lower = trimmed.to_ascii_lowercase();

        // 1. BitTorrent Magnet
        if lower.starts_with("magnet:") {
            let suggested_name = BitTorrentPack::parse_magnet(trimmed)
                .ok()
                .and_then(|m| m.display_name);
            return ParsedPackTarget {
                pack_id: FeaturePackId::BitTorrentPack,
                clean_url: trimmed.to_string(),
                suggested_filename: suggested_name,
                estimated_size: None,
                is_stream: false,
                is_p2p: true,
            };
        }

        // 1b. BitTorrent .torrent File (HTTP URL or Local Disk Path)
        let clean_path = lower.split('?').next().unwrap_or("");
        if clean_path.ends_with(".torrent")
            || std::path::Path::new(trimmed)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
        {
            let suggested = trimmed
                .split('/')
                .next_back()
                .and_then(|s| s.split('\\').next_back())
                .map(|s| s.split('?').next().unwrap_or(s).to_string());
            return ParsedPackTarget {
                pack_id: FeaturePackId::BitTorrentPack,
                clean_url: trimmed.to_string(),
                suggested_filename: suggested,
                estimated_size: None,
                is_stream: false,
                is_p2p: true,
            };
        }

        // 2. eDonkey2000
        if lower.starts_with("ed2k://") {
            let info = Ed2kPack::parse_link(trimmed).ok();
            return ParsedPackTarget {
                pack_id: FeaturePackId::Ed2kPack,
                clean_url: trimmed.to_string(),
                suggested_filename: info.as_ref().map(|i| i.name.clone()),
                estimated_size: info.as_ref().map(|i| i.size),
                is_stream: false,
                is_p2p: true,
            };
        }

        // 3. FTP / FTPS / SFTP
        if lower.starts_with("ftp://")
            || lower.starts_with("ftps://")
            || lower.starts_with("sftp://")
        {
            let filename = trimmed.split('/').next_back().map(|s| s.to_string());
            return ParsedPackTarget {
                pack_id: FeaturePackId::FtpPack,
                clean_url: trimmed.to_string(),
                suggested_filename: filename,
                estimated_size: None,
                is_stream: false,
                is_p2p: false,
            };
        }

        // 4. M3U8 / HLS & DASH (.mpd) Stream
        if lower.contains(".m3u8") || lower.contains("/hls/") || clean_path.ends_with(".mpd") {
            return ParsedPackTarget {
                pack_id: FeaturePackId::M3u8Pack,
                clean_url: trimmed.to_string(),
                suggested_filename: Some("stream_recording.mp4".to_string()),
                estimated_size: None,
                is_stream: true,
                is_p2p: false,
            };
        }

        // 4b. Metalink (.meta4 / .metalink) -> aria2 Pack
        if clean_path.ends_with(".meta4") || clean_path.ends_with(".metalink") {
            let suggested = trimmed
                .split('/')
                .next_back()
                .map(|s| s.split('?').next().unwrap_or(s).to_string());
            return ParsedPackTarget {
                pack_id: FeaturePackId::Aria2Pack,
                clean_url: trimmed.to_string(),
                suggested_filename: suggested,
                estimated_size: None,
                is_stream: false,
                is_p2p: false,
            };
        }

        // 5. Hugging Face Models
        if lower.contains("huggingface.co/") || lower.contains("hf.co/") {
            let target = HuggingFacePack::parse_target(trimmed);
            let fname = target
                .as_ref()
                .and_then(|t| t.file_path.split('/').next_back().map(|s| s.to_string()));
            return ParsedPackTarget {
                pack_id: FeaturePackId::HuggingFacePack,
                clean_url: trimmed.to_string(),
                suggested_filename: fname,
                estimated_size: None,
                is_stream: false,
                is_p2p: false,
            };
        }

        // 6. GitHub Releases
        if lower.contains("github.com/")
            && (lower.contains("/releases/")
                || lower.contains("/archive/")
                || lower.contains("/raw/"))
        {
            let fname = trimmed
                .split('/')
                .next_back()
                .map(|s| s.split('?').next().unwrap_or(s).to_string());
            return ParsedPackTarget {
                pack_id: FeaturePackId::GithubPack,
                clean_url: trimmed.to_string(),
                suggested_filename: fname,
                estimated_size: None,
                is_stream: false,
                is_p2p: false,
            };
        }

        // 7. Video Extraction (yt-dlp)
        let video_domains = [
            "youtube.com",
            "youtu.be",
            "twitter.com",
            "x.com",
            "instagram.com",
            "reddit.com",
            "v.redd.it",
            "facebook.com",
            "fb.watch",
            "fb.com",
            "tiktok.com",
            "twitch.tv",
            "bilibili.com",
            "vimeo.com",
        ];
        if video_domains.iter().any(|d| lower.contains(d)) {
            return ParsedPackTarget {
                pack_id: FeaturePackId::YtDlpPack,
                clean_url: trimmed.to_string(),
                suggested_filename: Some("Media_Stream.mp4".to_string()),
                estimated_size: None,
                is_stream: true,
                is_p2p: false,
            };
        }

        // 8. Default: HTTP Core
        let fname = trimmed
            .split('/')
            .next_back()
            .map(|s| s.split('?').next().unwrap_or(s).to_string());
        ParsedPackTarget {
            pack_id: FeaturePackId::HttpPack,
            clean_url: trimmed.to_string(),
            suggested_filename: fname,
            estimated_size: None,
            is_stream: false,
            is_p2p: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_http_chunk_ranges() {
        let ranges = HttpPack::calculate_chunk_ranges(1000, 4);
        assert_eq!(ranges.len(), 4);
        assert_eq!(ranges[0], (0, 249));
        assert_eq!(ranges[3], (750, 999));
    }

    #[test]
    fn test_bittorrent_magnet_and_bencode() {
        let uri = "magnet:?xt=urn:btih:d6b67bc5c378546114eb3b5d263b88b488667520&dn=Ubuntu.iso&tr=http%3A%2F%2Ftracker.example.com%2Fannounce";
        let info = BitTorrentPack::parse_magnet(uri).unwrap();
        assert_eq!(info.display_name.as_deref(), Some("Ubuntu.iso"));
        assert_eq!(
            info.info_hash_hex,
            "d6b67bc5c378546114eb3b5d263b88b488667520"
        );
        assert_eq!(info.trackers.len(), 1);

        // Test Bencode decoding
        let bencode_data = b"d4:spami42e3:egg5:worlde";
        let decoded = BitTorrentPack::decode_bencode(bencode_data).unwrap();
        match decoded {
            BencodeValue::Dict(d) => {
                assert_eq!(d.get(b"spam".as_ref()), Some(&BencodeValue::Integer(42)));
                assert_eq!(
                    d.get(b"egg".as_ref()),
                    Some(&BencodeValue::ByteString(b"world".to_vec()))
                );
            }
            _ => panic!("Expected dict"),
        }
    }

    #[test]
    fn test_ftp_url_and_pasv() {
        let target =
            FtpPack::parse_url("ftp://admin:secret@ftp.example.com:2121/pub/archive.tar.gz")
                .unwrap();
        assert_eq!(target.host, "ftp.example.com");
        assert_eq!(target.port, 2121);
        assert_eq!(target.user, "admin");
        assert_eq!(target.pass, "secret");

        let pasv = "227 Entering Passive Mode (192,168,1,50,195,80)";
        let (ip, port) = FtpPack::parse_pasv_response(pasv).unwrap();
        assert_eq!(ip, "192.168.1.50");
        assert_eq!(port, (195 << 8) | 80);
    }

    #[test]
    fn test_ed2k_link_and_md4() {
        let link = "ed2k://|file|sample_video.avi|12345678|a1b2c3d4e5f60718293a4b5c6d7e8f90|/";
        let info = Ed2kPack::parse_link(link).unwrap();
        assert_eq!(info.name, "sample_video.avi");
        assert_eq!(info.size, 12345678);
        assert_eq!(info.hash_hex, "a1b2c3d4e5f60718293a4b5c6d7e8f90");

        // Reject non-hex characters of length 32
        let bad_hex = "ed2k://|file|bad.avi|100|zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz|/";
        assert!(Ed2kPack::parse_link(bad_hex).is_err());

        // Test pure Rust MD4 computation + exact 9,728,000-byte multiple rule
        assert_eq!(
            Ed2kPack::compute_ed2k_hash(b""),
            "31d6cfe0d16ae931b73c59d7e0c089c0"
        );
        let hash = Ed2kPack::compute_ed2k_hash(b"The quick brown fox jumps over the lazy dog");
        assert_eq!(hash.len(), 32);

        let exact_chunk = vec![0u8; ED2K_CHUNK_SIZE];
        let exact_hash = Ed2kPack::compute_ed2k_hash(&exact_chunk);
        // Classic eD2k appends MD4("") for exact non-zero multiples of 9,728,000 bytes.
        assert_eq!(exact_hash, "fc21d9af828f92a8df64beac3357425d");
    }

    #[test]
    fn test_hls_m3u8_parser() {
        let manifest = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n#EXTINF:9.009,\nsegment0.ts\n#EXTINF:9.009,\nsegment1.ts\n#EXT-X-ENDLIST\n";
        let playlist =
            M3u8Pack::parse_media_playlist(manifest, "https://example.com/hls/video.m3u8").unwrap();
        assert_eq!(playlist.segments.len(), 2);
        assert_eq!(
            playlist.segments[0].url,
            "https://example.com/hls/segment0.ts"
        );
        assert!(playlist.is_endlist);
    }

    #[test]
    fn test_native_hls_aes128_decryption() {
        use aes::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};
        type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

        let key: [u8; 16] = [0x11; 16];
        let iv: [u8; 16] = [0x22; 16];
        let plaintext = b"EDM Native AES-128 Decrypted Video Transport Stream Segment Chunk Data!";

        let mut buf = [0u8; 96];
        buf[..plaintext.len()].copy_from_slice(plaintext);
        let encryptor = Aes128CbcEnc::new(&key.into(), &iv.into());
        let ciphertext = encryptor
            .encrypt_padded::<Pkcs7>(&mut buf, plaintext.len())
            .unwrap();

        let decrypted = remux::decrypt_aes128_segment(ciphertext, &key, &iv).unwrap();
        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn test_github_pack_routing() {
        let (owner, repo) =
            GithubPack::parse_repo("https://github.com/rust-lang/cargo/releases/tag/0.80.0")
                .unwrap();
        assert_eq!(owner, "rust-lang");
        assert_eq!(repo, "cargo");
        assert!(GithubPack::MIRRORS.is_empty());

        let url = "https://github.com/rust-lang/cargo/releases/download/0.80.0/cargo.tar.gz";
        let resolved = GithubPack::accelerate_url(url, "ghproxy");
        assert_eq!(resolved, url);
    }

    #[test]
    fn test_list_all_packs_is_honest() {
        let packs = FeaturePackManager::list_all_packs();
        assert!(packs.iter().all(|p| p.id != "ed2k_pack"));
        let ytdlp = packs.iter().find(|p| p.id == "yt_dlp_pack").unwrap();
        assert!(ytdlp.version.contains(ytdlp::YT_DLP_PINNED_VERSION));
        for p in &packs {
            for cap in &p.capabilities {
                assert!(!cap.contains("PEX"));
                assert!(!cap.contains("Sequential"));
                assert!(!cap.contains("NVENC"));
                assert!(!cap.contains("Zero-FFmpeg Native Remuxing"));
                assert!(!cap.contains("Asset Checksum Auto-Verify"));
            }
        }
    }

    #[test]
    fn test_huggingface_pack_routing() {
        let target = HuggingFacePack::parse_target(
            "https://huggingface.co/meta-llama/Llama-3-8B/resolve/main/model.safetensors",
        )
        .unwrap();
        assert_eq!(target.repo_id, "meta-llama/Llama-3-8B");
        assert_eq!(target.revision, "main");
        assert_eq!(target.file_path, "model.safetensors");
        assert_eq!(
            target.mirror_url,
            "https://hf-mirror.com/meta-llama/Llama-3-8B/resolve/main/model.safetensors"
        );
    }

    #[test]
    fn test_torrent_and_magnet_classification() {
        let magnet_target = FeaturePackManager::classify_target(
            "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335de7ece74f6d2&dn=Ubuntu+Linux",
        );
        assert_eq!(magnet_target.pack_id, FeaturePackId::BitTorrentPack);
        assert!(magnet_target.is_p2p);

        let torrent_url_target = FeaturePackManager::classify_target(
            "https://releases.ubuntu.com/24.04/ubuntu-24.04-desktop-amd64.iso.torrent?token=abc",
        );
        assert_eq!(torrent_url_target.pack_id, FeaturePackId::BitTorrentPack);
        assert!(torrent_url_target.is_p2p);

        let caps = vec![
            PackCapabilities {
                pack_id: FeaturePackId::HttpPack,
                api_version: PACK_API_VERSION,
                resumable: true,
                multi_source: false,
                needs_auth: false,
                supports_refresh: false,
                max_connections: 64,
            },
            PackCapabilities {
                pack_id: FeaturePackId::Aria2Pack,
                api_version: PACK_API_VERSION,
                resumable: true,
                multi_source: true,
                needs_auth: false,
                supports_refresh: false,
                max_connections: 16,
            },
        ];
        assert_eq!(
            route_by_capability("https://example.com/file.bin", 0, &caps).unwrap(),
            FeaturePackId::HttpPack
        );
        assert_eq!(
            route_by_capability("https://example.com/file.bin", 2, &caps).unwrap(),
            FeaturePackId::Aria2Pack
        );

        let bad_caps = vec![PackCapabilities {
            pack_id: FeaturePackId::Aria2Pack,
            api_version: PACK_API_VERSION + 99,
            resumable: true,
            multi_source: true,
            needs_auth: false,
            supports_refresh: false,
            max_connections: 16,
        }];
        let err = route_by_capability("https://example.com/file.bin", 0, &bad_caps).unwrap_err();
        assert!(err.contains("Incompatible pack"));

        // Verify that random URLs with /torrent/ in the path do not trigger false positives
        let article_target =
            FeaturePackManager::classify_target("https://example.com/torrent/article.html");
        assert_eq!(article_target.pack_id, FeaturePackId::HttpPack);
    }
}
