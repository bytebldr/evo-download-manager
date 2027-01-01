use super::super::process::configure_hidden_command;
use super::{MediaFormat, MediaMetadata, TempCookieFile, YtDlpPack};

fn parse_height(resolution: Option<&str>, height_field: Option<u64>) -> u64 {
    if let Some(h) = height_field {
        return h;
    }
    let Some(res) = resolution else {
        return 0;
    };
    if let Some((_, h_str)) = res.split_once('x') {
        if let Ok(h) = h_str.trim().parse::<u64>() {
            return h;
        }
    }
    res.trim_end_matches('p').trim().parse::<u64>().unwrap_or(0)
}

fn codec_rank(codec: Option<&str>) -> u8 {
    let Some(c) = codec.map(|s| s.to_ascii_lowercase()) else {
        return 0;
    };
    if c.starts_with("av01") || c.starts_with("av1") || c.starts_with("opus") {
        3
    } else if c.starts_with("vp9") || c.starts_with("vp09") || c.starts_with("mp4a") {
        2
    } else if c.starts_with("avc1") || c.starts_with("h264") {
        1
    } else {
        0
    }
}

impl YtDlpPack {
    pub async fn extract_info(url: &str) -> Result<MediaMetadata, String> {
        Self::extract_info_with_cookies(url, None).await
    }

    pub async fn extract_info_with_cookies(
        url: &str,
        cookies: Option<&str>,
    ) -> Result<MediaMetadata, String> {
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

        let _cookie_guard = match cookies.filter(|c| !c.trim().is_empty()) {
            Some(raw) => {
                let guard = TempCookieFile::from_header(raw, url)?;
                args.push("--cookies".to_string());
                args.push(guard.path().to_string_lossy().to_string());
                Some(guard)
            }
            None => None,
        };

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

        type VideoRankKey = (u64, u64, u64, u64, u8);
        type AudioRankKey = (bool, u64, u64, u64, u8);
        let mut formats = Vec::new();
        let mut ranked_video: Vec<(VideoRankKey, String)> = Vec::new();
        let mut ranked_audio: Vec<(AudioRankKey, String)> = Vec::new();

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

                if let Some(ref u) = item_url {
                    if !u.trim().is_empty() {
                        let height = parse_height(resolution.as_deref(), item["height"].as_u64());
                        let fps_scaled = (fps.unwrap_or(0.0) * 100.0) as u64;
                        let tbr_kbps = item["tbr"].as_f64().unwrap_or(0.0) as u64;
                        let abr_kbps = item["abr"].as_f64().unwrap_or(0.0) as u64;
                        let sz = filesize.unwrap_or(0);
                        let is_video = vcodec.as_deref().is_some_and(|v| v != "none");
                        let is_audio = acodec.as_deref().is_some_and(|a| a != "none");
                        if is_video {
                            ranked_video.push((
                                (
                                    height,
                                    fps_scaled,
                                    tbr_kbps,
                                    sz,
                                    codec_rank(vcodec.as_deref()),
                                ),
                                u.clone(),
                            ));
                        }
                        if is_audio {
                            let audio_only = !is_video;
                            ranked_audio.push((
                                (
                                    audio_only,
                                    abr_kbps,
                                    tbr_kbps,
                                    sz,
                                    codec_rank(acodec.as_deref()),
                                ),
                                u.clone(),
                            ));
                        }
                    }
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

        ranked_video.sort_by_key(|(k, _)| *k);
        ranked_audio.sort_by_key(|(k, _)| *k);
        let best_video_url = ranked_video.pop().map(|(_, u)| u);
        let best_audio_url = ranked_audio.pop().map(|(_, u)| u);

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
