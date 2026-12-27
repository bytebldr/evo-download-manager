use super::super::process::configure_hidden_command;
use super::{MediaFormat, MediaMetadata, YtDlpPack};

impl YtDlpPack {
    pub async fn extract_info(url: &str) -> Result<MediaMetadata, String> {
        let bin =
            Self::locate_binary().ok_or_else(|| "yt-dlp binary not found on system".to_string())?;

        let mut args = vec![
            "--dump-json".to_string(),
            "--no-playlist".to_string(),
            "--skip-download".to_string(),
        ];

        if let Some(node_path) = Self::locate_node() {
            args.push("--js-runtimes".to_string());
            args.push(format!("node:{}", node_path.to_string_lossy()));
        }

        if let Some(ffmpeg_path) = Self::locate_ffmpeg() {
            args.push("--ffmpeg-location".to_string());
            let loc = ffmpeg_path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ffmpeg_path.to_string_lossy().to_string());
            args.push(loc);
        }

        if url.contains("youtube.com") || url.contains("youtu.be") {
            args.push("--extractor-args".to_string());
            args.push("youtube:player_client=ios,web,default".to_string());
        }

        args.push("--".to_string());
        args.push(url.to_string());

        let mut cmd = configure_hidden_command(bin, &args);
        cmd.env("PYTHONUNBUFFERED", "1");
        cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.env("PYTHONUTF8", "1");
        let output = cmd
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .await
            .map_err(|e| format!("Failed to execute yt-dlp: {}", e))?;

        if !output.status.success() {
            let err_text = String::from_utf8_lossy(&output.stderr);
            return Err(format!("yt-dlp extraction error: {}", err_text.trim()));
        }

        let json_str = String::from_utf8_lossy(&output.stdout);
        let val: serde_json::Value = serde_json::from_str(&json_str)
            .map_err(|e| format!("Failed to parse yt-dlp JSON: {}", e))?;

        let title = val["title"].as_str().unwrap_or("Media Stream").to_string();
        let uploader = val["uploader"].as_str().map(|s| s.to_string());
        let duration = val["duration"].as_f64();
        let thumbnail = val["thumbnail"].as_str().map(|s| s.to_string());
        let webpage_url = val["webpage_url"].as_str().unwrap_or(url).to_string();

        let mut formats = Vec::new();
        let mut best_video_url = None;
        let mut best_audio_url = None;

        if let Some(arr) = val["formats"].as_array() {
            for item in arr {
                let format_id = item["format_id"].as_str().unwrap_or("").to_string();
                let ext = item["ext"].as_str().unwrap_or("mp4").to_string();
                let resolution = item["resolution"].as_str().map(|s| s.to_string());
                let fps = item["fps"].as_f64();
                let filesize = item["filesize"]
                    .as_u64()
                    .or_else(|| item["filesize_approx"].as_u64());
                let item_url = item["url"].as_str().map(|s| s.to_string());
                let vcodec = item["vcodec"].as_str().map(|s| s.to_string());
                let acodec = item["acodec"].as_str().map(|s| s.to_string());

                if vcodec.as_deref() != Some("none") && item_url.is_some() {
                    best_video_url = item_url.clone();
                }
                if acodec.as_deref() != Some("none") && item_url.is_some() {
                    best_audio_url = item_url.clone();
                }

                formats.push(MediaFormat {
                    format_id,
                    ext,
                    resolution,
                    fps,
                    filesize,
                    url: item_url,
                    vcodec,
                    acodec,
                });
            }
        }

        Ok(MediaMetadata {
            title,
            uploader,
            duration,
            thumbnail,
            webpage_url,
            formats,
            best_video_url,
            best_audio_url,
        })
    }

}
