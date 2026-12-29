use super::MediaProbeResult;
use edm_core::media::MediaGrabber;
use edm_ipc::MediaVariant;
use reqwest::Client;
use std::time::Duration;

pub async fn probe_media(url: &str) -> Result<MediaProbeResult, String> {
    crate::validate_url_security(url)?;

    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .dns_resolver(std::sync::Arc::new(edm_core::security::SafeDnsResolver {
            allow_loopback: false,
        }))
        .redirect(crate::os::safe_redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;

    use edm_core::packs::extractors::{SiteExtractor, VimeoExtractor, YouTubeExtractor};
    use edm_core::packs::ytdlp::YtDlpPack;

    if (url.contains("youtube.com") || url.contains("youtu.be"))
        && YtDlpPack::locate_binary().is_some()
    {
        if let Ok(meta) = YtDlpPack::extract_info(url).await {
            let ipc_variants = meta
                .formats
                .into_iter()
                .map(|f| {
                    let is_audio = f.vcodec.as_deref() == Some("none");
                    MediaVariant {
                        quality: f.resolution.clone().unwrap_or(f.format_id),
                        url: f.url.unwrap_or_else(|| url.to_string()),
                        media_type: if is_audio {
                            "audio".into()
                        } else {
                            "direct".into()
                        },
                        resolution: f.resolution,
                        bitrate: f.filesize.map(|s| s * 8),
                    }
                })
                .collect();
            return Ok(MediaProbeResult {
                variants: ipc_variants,
                is_drm: false,
            });
        }
    }

    let yt = YouTubeExtractor;
    if yt.can_extract(url) {
        if let Ok(meta) = yt.extract(url, &client).await {
            let ipc_variants = meta
                .formats
                .into_iter()
                .map(|f| MediaVariant {
                    quality: f.resolution.clone().unwrap_or(f.format_id),
                    url: f.url,
                    media_type: if f.is_audio && !f.is_video {
                        "audio".into()
                    } else {
                        "direct".into()
                    },
                    resolution: f.resolution,
                    bitrate: f.filesize.map(|s| s * 8),
                })
                .collect();
            return Ok(MediaProbeResult {
                variants: ipc_variants,
                is_drm: false,
            });
        }
    }

    let vimeo = VimeoExtractor;
    if vimeo.can_extract(url) {
        if let Ok(meta) = vimeo.extract(url, &client).await {
            let ipc_variants = meta
                .formats
                .into_iter()
                .map(|f| MediaVariant {
                    quality: f.resolution.clone().unwrap_or(f.format_id),
                    url: f.url,
                    media_type: if f.is_audio && !f.is_video {
                        "audio".into()
                    } else {
                        "direct".into()
                    },
                    resolution: f.resolution,
                    bitrate: f.filesize.map(|s| s * 8),
                })
                .collect();
            return Ok(MediaProbeResult {
                variants: ipc_variants,
                is_drm: false,
            });
        }
    }

    let (variants, is_drm) = MediaGrabber::probe_media_stream(url, &client).await?;
    let ipc_variants = variants
        .into_iter()
        .map(|v| MediaVariant {
            quality: v.quality,
            url: v.url,
            media_type: if url.contains(".m3u8") {
                "hls".into()
            } else if url.contains(".mpd") {
                "dash".into()
            } else {
                "direct".into()
            },
            resolution: v.resolution,
            bitrate: v.bandwidth,
        })
        .collect();

    Ok(MediaProbeResult {
        variants: ipc_variants,
        is_drm,
    })
}
