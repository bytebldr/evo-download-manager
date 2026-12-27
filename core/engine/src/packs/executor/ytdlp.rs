use super::PackExecutor;
use crate::adaptive::{AdaptiveDownloadTask, AdaptiveEngine, TelemetryCallback};
use reqwest::Client;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

impl PackExecutor {
    pub(crate) async fn execute_ytdlp(
        task: AdaptiveDownloadTask,
        engine: Arc<AdaptiveEngine>,
        client: Client,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        use crate::packs::extractors::{SiteExtractor, VimeoExtractor, YouTubeExtractor};
        use crate::packs::ytdlp::YtDlpPack;

        // 1. If yt-dlp is available on host system, prioritize it!
        // Solves YouTube JavaScript challenges and merges high-res video + audio streams cleanly.
        let mut ytdlp_err: Option<String> = None;
        if YtDlpPack::ensure_binary().await.is_some() {
            match YtDlpPack::download_media(task.clone(), telemetry_cb.clone()).await {
                Ok(path) => return Ok(path),
                Err(err) => {
                    if err.contains("cancelled") || task.cancelled.load(Ordering::Relaxed) {
                        return Err(err);
                    }
                    tracing::warn!(
                        "yt-dlp execution error: {}. Falling back to in-process extractors...",
                        err
                    );
                    ytdlp_err = Some(err);
                }
            }
        }

        // 2. In-process extractor fallback
        let yt = YouTubeExtractor;
        let vimeo = VimeoExtractor;

        let extracted = if yt.can_extract(&task.url) {
            match yt.extract(&task.url, &client).await {
                Ok(ext) => ext,
                Err(ext_err) => {
                    if let Some(err) = ytdlp_err {
                        return Err(format!("Media extraction failed: {err}"));
                    } else {
                        return Err(format!("YouTube extraction error: {ext_err}"));
                    }
                }
            }
        } else if vimeo.can_extract(&task.url) {
            match vimeo.extract(&task.url, &client).await {
                Ok(ext) => ext,
                Err(ext_err) => {
                    if let Some(err) = ytdlp_err {
                        return Err(format!("Media extraction failed: {err}"));
                    } else {
                        return Err(format!("Vimeo extraction error: {ext_err}"));
                    }
                }
            }
        } else {
            if let Some(err) = ytdlp_err {
                return Err(format!("Media extraction failed: {err}"));
            }
            return Err("Site not supported by EDM yet. Please install yt-dlp for universal media extraction.".to_string());
        };

        let stream_url = extracted
            .best_stream_url
            .ok_or_else(|| "No streamable format found".to_string())?;

        let mut actual_task = task;
        actual_task.url = stream_url;
        if yt.can_extract(&actual_task.url) || actual_task.url.contains("googlevideo.com") {
            actual_task.user_agent = Some("Mozilla/5.0 (Linux; Android 12; Quest 3) AppleWebKit/537.36 (KHTML, like Gecko) OculusBrowser/32.0.0.35.485 Chrome/120.0.6099.144 Mobile VR Safari/537.36".to_string());
        }
        if actual_task.filename.is_empty()
            || actual_task.filename == "download"
            || actual_task.filename == "download.bin"
            || actual_task.filename == "watch"
            || actual_task.filename == "watch.mp4"
            || actual_task.filename == "video"
            || actual_task.filename == "video.mp4"
        {
            let sanitized_title = crate::sanitizer::Sanitizer::sanitize_filename(&extracted.title);
            actual_task.filename = format!("{}.mp4", sanitized_title);
        }

        engine.download(actual_task, telemetry_cb).await
    }

}
