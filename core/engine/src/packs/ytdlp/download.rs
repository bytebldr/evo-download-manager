use super::super::process::configure_hidden_command;
use super::{parse_eta_secs, parse_speed_str, TempCookieFile, YtDlpPack};
use crate::adaptive::{
    AccelerationMode, AdaptiveDownloadTask, AdaptiveTelemetry, TelemetryCallback, WorkerStatus,
    WorkerTelemetry,
};
use chrono::Utc;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const MAX_PIPE_LINE_BYTES: usize = 64 * 1024;
const MAX_STDERR_LINES: usize = 64;

async fn read_line_bounded<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    use tokio::io::AsyncBufReadExt;
    let mut buf = Vec::new();
    let mut truncated = false;
    loop {
        let avail = reader.fill_buf().await?;
        if avail.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
            let take = nl + 1;
            if buf.len() < max_bytes {
                let keep = take.min(max_bytes - buf.len());
                buf.extend_from_slice(&avail[..keep]);
            }
            reader.consume(take);
            break;
        } else {
            let len = avail.len();
            if buf.len() < max_bytes {
                let keep = len.min(max_bytes - buf.len());
                buf.extend_from_slice(&avail[..keep]);
                if keep < len {
                    truncated = true;
                }
            } else {
                truncated = true;
            }
            reader.consume(len);
        }
    }
    if truncated {
        tracing::warn!(
            "Truncated oversized yt-dlp output line at {} bytes",
            max_bytes
        );
    }
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

fn non_colliding_dest(save_dir: &Path, filename: &str) -> PathBuf {
    let safe = crate::sanitizer::Sanitizer::sanitize_filename(filename);
    let candidate = save_dir.join(&safe);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(&safe);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("download");
    let ext = p.extension().and_then(|s| s.to_str());
    for i in 1..10_000u32 {
        let name = match ext {
            Some(e) if !e.is_empty() => format!("{} ({}).{}", stem, i, e),
            _ => format!("{} ({})", stem, i),
        };
        let next = save_dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    save_dir.join(format!("{}_{}", uuid::Uuid::new_v4(), safe))
}

impl YtDlpPack {
    pub async fn download_media(
        task: AdaptiveDownloadTask,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        let bin = Self::ensure_binary()
            .await
            .ok_or_else(|| "yt-dlp binary could not be located or downloaded".to_string())?;

        tokio::fs::create_dir_all(&task.save_dir)
            .await
            .map_err(|e| format!("Failed to create save directory: {}", e))?;
        let task_temp_dir = task.save_dir.join(format!(".edm_ytdlp_{}", task.id));
        tokio::fs::create_dir_all(&task_temp_dir)
            .await
            .map_err(|e| format!("Failed to create yt-dlp task temp directory: {}", e))?;

        let is_generic = task.filename.trim().is_empty()
            || task.filename == "download"
            || task.filename == "download.bin"
            || task.filename == "watch"
            || task.filename == "watch.mp4"
            || task.filename == "video"
            || task.filename == "video.mp4"
            || task.filename == "media"
            || task.filename == "media.mp4";

        let target_name = if !is_generic {
            let sanitized = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
            let safe_name = sanitized.replace('%', "%%");
            let ext = safe_name.rsplit('.').next().unwrap_or("mp4");
            if ext == "mp4" || ext == "mkv" || ext == "webm" || ext == "mp3" || ext == "m4a" {
                format!(
                    "{}.%(ext)s",
                    safe_name.trim_end_matches(&format!(".{}", ext))
                )
            } else {
                format!("{}.%(ext)s", safe_name)
            }
        } else {
            "%(title)s.%(ext)s".to_string()
        };

        let out_template = task_temp_dir.join(target_name);
        let out_template_str = out_template.to_string_lossy().to_string();

        let mut args = vec![
            "--newline".to_string(),
            "--progress".to_string(),
            "--no-overwrites".to_string(),
            "--no-playlist".to_string(),
            "--concurrent-fragments".to_string(),
            task.config.max_connections.clamp(1, 32).to_string(),
            "--print".to_string(),
            "before_dl:EDM_INFO:%(filesize,filesize_approx)s|%(requested_formats.0.filesize,requested_formats.0.filesize_approx)s|%(requested_formats.1.filesize,requested_formats.1.filesize_approx)s".to_string(),
            "--progress-template".to_string(),
            "download:EDM_PROG:%(progress._percent_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress._speed_str)s|%(progress.eta)s".to_string(),
            "--print".to_string(),
            "after_move:EDM_FINAL:%(filepath)s".to_string(),
            "--print".to_string(),
            "after_video:EDM_FINAL:%(filepath)s".to_string(),
            "-o".to_string(),
            out_template_str,
        ];

        let ffmpeg_opt = Self::locate_ffmpeg();
        if let Some(ref ffmpeg_path) = ffmpeg_opt {
            args.push("--ffmpeg-location".to_string());
            let loc = ffmpeg_path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|| ffmpeg_path.to_string_lossy().to_string());
            args.push(loc);
        }

        let clean_url = task.url.split('#').next().unwrap_or(&task.url).to_string();
        let is_audio = task.filename.ends_with(".mp3")
            || task.filename.ends_with(".m4a")
            || task.url.contains("#audio")
            || task.url.contains("audio_only=true");

        if is_audio {
            args.push("-x".to_string());
            args.push("--audio-format".to_string());
            if task.filename.ends_with(".m4a") || task.url.contains("#m4a") {
                args.push("m4a".to_string());
            } else {
                args.push("mp3".to_string());
            }
        } else {
            // Check for specific height requested, e.g. 4320p (8k), 2160p (4k), 1440p (2k), 1080p, 720p, 480p, 360p, 240p, 144p
            let height_pref = if task.url.contains("#4320p")
                || task.filename.contains("4320p")
                || task.url.contains("#8k")
            {
                Some("4320")
            } else if task.url.contains("#2160p")
                || task.filename.contains("2160p")
                || task.url.contains("#4k")
            {
                Some("2160")
            } else if task.url.contains("#1440p")
                || task.filename.contains("1440p")
                || task.url.contains("#2k")
            {
                Some("1440")
            } else if task.url.contains("#1080p") || task.filename.contains("1080p") {
                Some("1080")
            } else if task.url.contains("#720p") || task.filename.contains("720p") {
                Some("720")
            } else if task.url.contains("#480p") || task.filename.contains("480p") {
                Some("480")
            } else if task.url.contains("#360p") || task.filename.contains("360p") {
                Some("360")
            } else if task.url.contains("#240p") || task.filename.contains("240p") {
                Some("240")
            } else if task.url.contains("#144p") || task.filename.contains("144p") {
                Some("144")
            } else {
                None
            };

            if let Some(h) = height_pref {
                args.push("-f".to_string());
                if ffmpeg_opt.is_some() {
                    args.push(format!("bestvideo[height<={h}][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<={h}]+bestaudio/bestvideo[height<={h}]+bestaudio[ext=m4a]/best[height<={h}][ext=mp4]/best[height<={h}]/best"));
                    args.push("--merge-output-format".to_string());
                    args.push("mp4".to_string());
                } else {
                    args.push(format!("best[height<={h}][ext=mp4]/best[height<={h}]/best"));
                }
            } else {
                args.push("-f".to_string());
                if ffmpeg_opt.is_some() {
                    args.push("bestvideo[ext=mp4]+bestaudio[ext=m4a]/bestvideo+bestaudio/bestvideo+bestaudio[ext=m4a]/best[ext=mp4]/best".to_string());
                    args.push("--merge-output-format".to_string());
                    args.push("mp4".to_string());
                } else {
                    args.push("best[ext=mp4]/best".to_string());
                }
            }
        }

        if let Some(node_path) = Self::locate_node() {
            args.push("--js-runtimes".to_string());
            args.push(format!("node:{}", node_path.to_string_lossy()));
        }

        if let Some(ref lim) = task.limiter {
            let bps = lim.get_limit();
            if bps > 0 {
                args.push("--limit-rate".to_string());
                args.push(bps.to_string());
            }
        }

        let _cookie_guard = match task.cookies.as_deref().filter(|c| !c.trim().is_empty()) {
            Some(cookies) => {
                let guard = TempCookieFile::from_header(cookies, &clean_url)?;
                args.push("--cookies".to_string());
                args.push(guard.path().to_string_lossy().to_string());
                Some(guard)
            }
            None => None,
        };

        if let Some(ref referer) = task.referer {
            if referer.contains(['\r', '\n', '\0']) {
                return Err("Rejected referer header containing control characters".into());
            }
            if !referer.trim().is_empty() {
                args.push("--referer".to_string());
                args.push(referer.clone());
            }
        }

        if let Some(ref ua) = task.user_agent {
            if ua.contains(['\r', '\n', '\0']) {
                return Err("Rejected user-agent containing control characters".into());
            }
            args.push("--user-agent".to_string());
            args.push(ua.clone());
        }

        args.push("--".to_string());
        args.push(clean_url.clone());

        let mut cmd = configure_hidden_command(bin, &args);
        cmd.env("PYTHONUNBUFFERED", "1");
        cmd.env("PYTHONIOENCODING", "utf-8");
        cmd.env("PYTHONUTF8", "1");
        cmd.stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
                return Err(format!("Failed to spawn yt-dlp: {}", e));
            }
        };
        crate::packs::process::assign_child_to_job(&child);
        let stdout = child
            .stdout
            .take()
            .ok_or("Failed to capture yt-dlp stdout")?;
        let stderr = child
            .stderr
            .take()
            .ok_or("Failed to capture yt-dlp stderr")?;

        let cancelled = task.cancelled.clone();
        let download_id = task.id.to_string();
        let mut final_path: Option<PathBuf> = None;
        let mut stderr_lines: VecDeque<String> = VecDeque::with_capacity(MAX_STDERR_LINES);

        if let Some(ref cb) = telemetry_cb {
            cb(AdaptiveTelemetry {
                download_id: download_id.clone(),
                total_bytes: None,
                downloaded_bytes: 0,
                progress_pct: 0.0,
                instant_throughput_bps: 0,
                rolling_throughput_bps: 0,
                upload_throughput_bps: 0,
                uploaded_bytes: 0,
                active_connections: 1,
                target_connections: 1,
                live_workers: 1,
                max_allowed_connections: 1,
                mode: AccelerationMode::Stable,
                eta_seconds: None,
                decision_reason: "Fetching video info...".to_string(),
                phase: Some("Resolving".to_string()),
                workers: vec![WorkerTelemetry {
                    idx: 0,
                    start: 0,
                    end: 0,
                    pos: 0,
                    bytes_downloaded: 0,
                    speed_bps: 0,
                    status: WorkerStatus::Connecting,
                    retry_count: 0,
                    ..Default::default()
                }],
                updated_at: Utc::now(),
                ..Default::default()
            });
        }

        use tokio::io::BufReader;
        let mut stdout_reader = BufReader::new(stdout);
        let mut stderr_reader = BufReader::new(stderr);

        let mut highest_pct: f64 = 0.0;
        let mut current_stream: usize = 0;
        let mut stream0_total: u64 = 0;
        let mut stream1_total: u64 = 0;
        let mut stream0_done: u64 = 0;
        let mut stream1_done: u64 = 0;
        let is_dual_stream = !is_audio && ffmpeg_opt.is_some();
        let mut merge_ticks: u32 = 0;
        let mut combined_total_reported: u64 = 0;
        let mut combined_done_reported: u64 = 0;

        let contain_in_task_dir = |raw: &str| -> Option<PathBuf> {
            let p = PathBuf::from(raw);
            let abs_p = if p.is_absolute() {
                p
            } else {
                task_temp_dir.join(p)
            };
            let canon_dir = task_temp_dir.canonicalize().ok()?;
            let canon_target = abs_p.canonicalize().ok().unwrap_or_else(|| abs_p.clone());
            if canon_target.starts_with(&canon_dir) {
                Some(abs_p)
            } else {
                tracing::warn!(
                    "Ignoring yt-dlp output path outside task temp dir: {}",
                    abs_p.display()
                );
                None
            }
        };

        loop {
            if cancelled.load(Ordering::Relaxed) {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
                return Err("Download cancelled by user".to_string());
            }

            let contain_in_save_dir = contain_in_task_dir;

            tokio::select! {
                line_res = read_line_bounded(&mut stdout_reader, MAX_PIPE_LINE_BYTES) => {
                    match line_res {
                        Ok(Some(line)) => {
                            let line = line.trim();
                            if line.starts_with("EDM_FINAL:") {
                                let path_str = line.trim_start_matches("EDM_FINAL:").trim();
                                if !path_str.is_empty() && path_str != "NA" {
                                    if let Some(abs_p) = contain_in_save_dir(path_str) {
                                        final_path = Some(abs_p);
                                    }
                                }
                            } else if line.starts_with("[download] Destination:") {
                                let path_str = line.trim_start_matches("[download] Destination:").trim();
                                if !path_str.is_empty() {
                                    if let Some(abs_p) = contain_in_save_dir(path_str) {
                                        final_path = Some(abs_p);
                                    }
                                }
                                if is_dual_stream && stream0_done > 0 {
                                    current_stream = 1;
                                }
                            } else if line.contains("has already been downloaded") {
                                let path_str = line
                                    .trim_start_matches("[download]")
                                    .trim()
                                    .trim_end_matches("has already been downloaded")
                                    .trim();
                                if !path_str.is_empty() {
                                    if let Some(abs_p) = contain_in_save_dir(path_str) {
                                        final_path = Some(abs_p);
                                    }
                                }
                            } else if line.starts_with("EDM_INFO:") {
                                let payload = line.trim_start_matches("EDM_INFO:").trim();
                                let parts: Vec<&str> = payload.split('|').collect();
                                let tot_val = parts.first().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                                let vid_val = parts.get(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                                let aud_val = parts.get(2).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);

                                if vid_val > 0 { stream0_total = vid_val; }
                                if aud_val > 0 { stream1_total = aud_val; }
                                let calc_tot = if stream0_total > 0 && stream1_total > 0 {
                                    stream0_total + stream1_total
                                } else if tot_val > 0 {
                                    tot_val
                                } else {
                                    stream0_total
                                };

                                if calc_tot > 0 {
                                    combined_total_reported = calc_tot;
                                    if let Some(ref cb) = telemetry_cb {
                                        cb(AdaptiveTelemetry {
                                            download_id: download_id.clone(),
                                            total_bytes: Some(calc_tot),
                                            downloaded_bytes: 0,
                                            progress_pct: 0.0,
                                            instant_throughput_bps: 0,
                                            rolling_throughput_bps: 0,
                                            upload_throughput_bps: 0,
                uploaded_bytes: 0,
                                            active_connections: 1,
                                            target_connections: 1,
                                            live_workers: 1,
                                            max_allowed_connections: 1,
                                            mode: AccelerationMode::Stable,
                                            eta_seconds: None,
                                            decision_reason: if is_dual_stream { "Downloading video stream...".to_string() } else { "Downloading media stream...".to_string() },
                                            phase: Some(if is_dual_stream { "DownloadingVideo".to_string() } else { "Downloading".to_string() }),
                                            workers: vec![WorkerTelemetry {
                                                idx: 0,
                                                start: 0,
                                                end: calc_tot,
                                                pos: 0,
                                                bytes_downloaded: 0,
                                                speed_bps: 0,
                                                status: WorkerStatus::Downloading,
                                                retry_count: 0,
                ..Default::default()
                                            }],
                                            updated_at: Utc::now(),
                                            ..Default::default()
                                        });
                                    }
                                }
                            } else if line.starts_with("post_process:EDM_POST:") {
                                let status_val = line.trim_start_matches("post_process:EDM_POST:").trim();
                                if status_val == "finished" && is_dual_stream && current_stream == 0 {
                                    current_stream = 1;
                                }
                            } else if line.contains("[Merger]") || line.contains("Merging formats") || line.contains("[ffmpeg]") {
                                merge_ticks = merge_ticks.saturating_add(1);
                                let merge_pct = (90.0 + (merge_ticks as f64 * 1.5).min(9.0)).clamp(90.0, 99.0);
                                highest_pct = highest_pct.max(merge_pct);
                                let combined_total = if stream0_total > 0 && stream1_total > 0 {
                                    stream0_total + stream1_total
                                } else if stream0_total > 0 {
                                    stream0_total + (stream0_total as f64 * 0.12) as u64
                                } else {
                                    combined_total_reported
                                };
                                let combined_done = if combined_total > 0 {
                                    (combined_total as f64 * (highest_pct / 100.0)) as u64
                                } else {
                                    stream0_done + stream1_done
                                };
                                combined_total_reported = combined_total;
                                combined_done_reported = combined_done;

                                if let Some(ref cb) = telemetry_cb {
                                    cb(AdaptiveTelemetry {
                                        download_id: download_id.clone(),
                                        total_bytes: if combined_total > 0 { Some(combined_total) } else { None },
                                        downloaded_bytes: combined_done,
                                        progress_pct: highest_pct,
                                        instant_throughput_bps: 0,
                                        rolling_throughput_bps: 0,
                                        upload_throughput_bps: 0,
                uploaded_bytes: 0,
                                        active_connections: 1,
                                        target_connections: 1,
                                        live_workers: 1,
                                        max_allowed_connections: 1,
                                        mode: AccelerationMode::Stable,
                                        eta_seconds: Some(2),
                                        decision_reason: "Merging video and audio streams with FFmpeg...".to_string(),
                                        phase: Some("Merging".to_string()),
                                        workers: vec![WorkerTelemetry {
                                            idx: 0,
                                            start: 0,
                                            end: combined_total,
                                            pos: combined_done,
                                            bytes_downloaded: combined_done,
                                            speed_bps: 0,
                                            status: WorkerStatus::Downloading,
                                            retry_count: 0,
                ..Default::default()
                                        }],
                                        updated_at: Utc::now(),
                                        ..Default::default()
                                    });
                                }
                            } else if line.starts_with("EDM_PROG:") {
                                let payload = line.trim_start_matches("EDM_PROG:").trim();
                                let parts: Vec<&str> = payload.split('|').collect();
                                if parts.len() >= 6 {
                                    let pct_str = parts[0].trim().trim_end_matches('%');
                                    let raw_pct = pct_str.parse::<f64>().unwrap_or(0.0);
                                    let parsed_done = parts[1].trim().parse::<u64>().unwrap_or(0);
                                    let parsed_total = parts[2]
                                        .trim()
                                        .parse::<u64>()
                                        .or_else(|_| parts[3].trim().parse::<u64>())
                                        .unwrap_or(0);
                                    let speed_str = parts[4].trim();
                                    let speed_bps = parse_speed_str(speed_str);
                                    let eta_str = parts[5].trim();
                                    let raw_eta = parse_eta_secs(eta_str);

                                    // Transition detection for dual streams (video stream complete -> audio stream start)
                                    if is_dual_stream && current_stream == 0 && raw_pct < 10.0 && highest_pct > 35.0 {
                                        current_stream = 1;
                                    }

                                    let (current_phase, overall_pct, combined_done, combined_total, effective_eta, status_desc) = if is_dual_stream {
                                        if current_stream == 0 {
                                            stream0_done = parsed_done;
                                            if parsed_total > 0 {
                                                stream0_total = parsed_total.max(stream0_done);
                                            }
                                            let tot = if stream0_total > 0 && stream1_total > 0 {
                                                (stream0_total + stream1_total).max(stream0_done)
                                            } else if stream0_total > 0 {
                                                (stream0_total + (stream0_total as f64 * 0.12) as u64).max(stream0_done)
                                            } else {
                                                combined_total_reported
                                            };
                                            let done = stream0_done;
                                            let mapped = if tot > 0 {
                                                (done as f64 / tot as f64 * 90.0).clamp(0.0, 90.0)
                                            } else {
                                                (raw_pct * 0.48).clamp(0.0, 48.0)
                                            };
                                            highest_pct = highest_pct.max(mapped);
                                            let eta = raw_eta.map(|e| e + (e as f64 * 0.15) as u64 + 2);
                                            let desc = format!("Downloading Video Stream: {:.1}% ({})", raw_pct, speed_str);
                                            ("DownloadingVideo", highest_pct, done, tot, eta, desc)
                                        } else {
                                            stream1_done = parsed_done;
                                            if parsed_total > 0 {
                                                stream1_total = parsed_total.max(stream1_done);
                                            }
                                            let base_video = stream0_total.max(stream0_done);
                                            let done = base_video + stream1_done;
                                            let tot = if base_video > 0 && stream1_total > 0 {
                                                (base_video + stream1_total).max(done)
                                            } else if base_video > 0 {
                                                (base_video + (base_video as f64 * 0.12) as u64).max(done)
                                            } else {
                                                combined_total_reported.max(done)
                                            };
                                            let mapped = if tot > 0 {
                                                (done as f64 / tot as f64 * 90.0).clamp(0.0, 90.0)
                                            } else {
                                                (48.0 + (raw_pct * 0.42)).clamp(48.0, 90.0)
                                            };
                                            highest_pct = highest_pct.max(mapped);
                                            let eta = raw_eta.map(|e| e + 2);
                                            let desc = format!("Downloading Audio Stream: {:.1}% ({})", raw_pct, speed_str);
                                            ("DownloadingAudio", highest_pct, done, tot, eta, desc)
                                        }
                                    } else {
                                        stream0_done = parsed_done;
                                        if parsed_total > 0 {
                                            stream0_total = parsed_total.max(stream0_done);
                                        }
                                        let mapped = (raw_pct * 0.92).clamp(0.0, 92.0);
                                        highest_pct = highest_pct.max(mapped);
                                        let desc = format!("Downloading Media: {:.1}% ({})", raw_pct, speed_str);
                                        ("Downloading", highest_pct, stream0_done, stream0_total, raw_eta, desc)
                                    };

                                    combined_total_reported = combined_total;
                                    combined_done_reported = combined_done;

                                    if let Some(ref cb) = telemetry_cb {
                                        cb(AdaptiveTelemetry {
                                            download_id: download_id.clone(),
                                            total_bytes: if combined_total > 0 { Some(combined_total) } else { None },
                                            downloaded_bytes: combined_done,
                                            progress_pct: overall_pct,
                                            instant_throughput_bps: speed_bps,
                                            rolling_throughput_bps: speed_bps,
                                            upload_throughput_bps: 0,
                uploaded_bytes: 0,
                                            active_connections: 1,
                                            target_connections: 1,
                                            live_workers: 1,
                                            max_allowed_connections: 1,
                                            mode: AccelerationMode::Stable,
                                            eta_seconds: effective_eta,
                                            decision_reason: status_desc,
                                            phase: Some(current_phase.to_string()),
                                            workers: vec![WorkerTelemetry {
                                                idx: 0,
                                                start: 0,
                                                end: combined_total,
                                                pos: combined_done,
                                                bytes_downloaded: combined_done,
                                                speed_bps,
                                                status: WorkerStatus::Downloading,
                                                retry_count: 0,
                ..Default::default()
                                            }],
                                            updated_at: Utc::now(),
                                            ..Default::default()
                                        });
                                    }
                                }
                            }
                        }
                        Ok(None) => break,
                        Err(_) => break,
                    }
                }
                err_res = read_line_bounded(&mut stderr_reader, MAX_PIPE_LINE_BYTES) => {
                    if let Ok(Some(line)) = err_res {
                        let trimmed = line.trim();
                        if trimmed.starts_with("[download] Destination:") {
                            let path_str = trimmed.trim_start_matches("[download] Destination:").trim();
                            if !path_str.is_empty() {
                                if let Some(abs_p) = contain_in_save_dir(path_str) {
                                    final_path = Some(abs_p);
                                }
                            }
                            if is_dual_stream && stream0_done > 0 {
                                current_stream = 1;
                            }
                        } else if trimmed.contains("has already been downloaded") {
                            let path_str = trimmed
                                .trim_start_matches("[download]")
                                .trim()
                                .trim_end_matches("has already been downloaded")
                                .trim();
                            if !path_str.is_empty() {
                                if let Some(abs_p) = contain_in_save_dir(path_str) {
                                    final_path = Some(abs_p);
                                }
                            }
                        } else if trimmed.contains("[Merger]") || trimmed.contains("Merging formats") || trimmed.contains("[ffmpeg]") {
                            merge_ticks = merge_ticks.saturating_add(1);
                            let merge_pct = (90.0 + (merge_ticks as f64 * 1.5).min(9.0)).clamp(90.0, 99.0);
                            highest_pct = highest_pct.max(merge_pct);
                            if let Some(ref cb) = telemetry_cb {
                                cb(AdaptiveTelemetry {
                                    download_id: download_id.clone(),
                                    total_bytes: if combined_total_reported > 0 { Some(combined_total_reported) } else { None },
                                    downloaded_bytes: combined_done_reported,
                                    progress_pct: highest_pct,
                                    instant_throughput_bps: 0,
                                    rolling_throughput_bps: 0,
                                    upload_throughput_bps: 0,
                uploaded_bytes: 0,
                                    active_connections: 1,
                                    target_connections: 1,
                                    live_workers: 1,
                                    max_allowed_connections: 1,
                                    mode: AccelerationMode::Stable,
                                    eta_seconds: Some(1),
                                    decision_reason: "Merging video and audio streams with FFmpeg...".to_string(),
                                    phase: Some("Merging".to_string()),
                                    workers: vec![WorkerTelemetry {
                                        idx: 0,
                                        start: 0,
                                        end: combined_total_reported,
                                        pos: combined_done_reported,
                                        bytes_downloaded: combined_done_reported,
                                        speed_bps: 0,
                                        status: WorkerStatus::Downloading,
                                        retry_count: 0,
                ..Default::default()
                                    }],
                                    updated_at: Utc::now(),
                                    ..Default::default()
                                });
                            }
                        }
                        if !trimmed.is_empty() {
                            if stderr_lines.len() >= MAX_STDERR_LINES {
                                stderr_lines.pop_front();
                            }
                            let capped = if trimmed.len() > 4096 {
                                trimmed[..4096].to_string()
                            } else {
                                trimmed.to_string()
                            };
                            stderr_lines.push_back(capped);
                        }
                    }
                }
            }
        }

        let status = child
            .wait()
            .await
            .map_err(|e| format!("Failed to wait for yt-dlp: {}", e))?;
        if !status.success() {
            let last_errs = stderr_lines.make_contiguous().join("\n");
            let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
            return Err(format!("yt-dlp download failed: {}", last_errs));
        }

        // Strict Completion Gate: locate output file strictly inside the per-task temp directory.
        let staged_file = if let Some(ref fp) = final_path {
            if fp.exists() && fp.starts_with(&task_temp_dir) {
                Some(fp.clone())
            } else {
                None
            }
        } else {
            None
        };

        let staged_file = match staged_file {
            Some(tf) => tf,
            None => {
                let mut found = None;
                if let Ok(entries) = std::fs::read_dir(&task_temp_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file() {
                            if let Some(file_name) = p.file_name().and_then(|n| n.to_str()) {
                                if file_name.ends_with(".part")
                                    || file_name.ends_with(".ytdl")
                                    || file_name.ends_with(".temp")
                                {
                                    continue;
                                }
                                found = Some(p);
                                break;
                            }
                        }
                    }
                }
                match found {
                    Some(p) => p,
                    None => {
                        let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
                        return Err("Download failed: output file not found on disk".to_string());
                    }
                }
            }
        };

        let file_size = std::fs::metadata(&staged_file)
            .map(|m| m.len())
            .unwrap_or(0);
        if file_size == 0 {
            let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
            return Err("Download failed: 0 bytes received or merge failed".to_string());
        }

        let staged_name = staged_file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media.mp4");
        let target_file = non_colliding_dest(&task.save_dir, staged_name);
        if let Err(e) = tokio::fs::rename(&staged_file, &target_file).await {
            let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
            return Err(format!("Failed to move yt-dlp output into save_dir: {}", e));
        }
        let _ = tokio::fs::remove_dir_all(&task_temp_dir).await;
        let _ = crate::security::apply_mark_of_the_web(&target_file, Some(&clean_url));

        // Emit final 100% telemetry only after verified on disk with size > 0
        if let Some(ref cb) = telemetry_cb {
            cb(AdaptiveTelemetry {
                download_id: download_id.clone(),
                total_bytes: Some(file_size),
                downloaded_bytes: file_size,
                progress_pct: 100.0,
                instant_throughput_bps: 0,
                rolling_throughput_bps: 0,
                upload_throughput_bps: 0,
                uploaded_bytes: 0,
                active_connections: 0,
                target_connections: 0,
                live_workers: 0,
                max_allowed_connections: 1,
                mode: AccelerationMode::Stable,
                eta_seconds: Some(0),
                decision_reason: "Download & Processing Complete ✓".to_string(),
                phase: Some("Completed".to_string()),
                workers: vec![WorkerTelemetry {
                    idx: 0,
                    start: 0,
                    end: file_size,
                    pos: file_size,
                    bytes_downloaded: file_size,
                    speed_bps: 0,
                    status: WorkerStatus::Completed,
                    retry_count: 0,
                    ..Default::default()
                }],
                updated_at: Utc::now(),
                ..Default::default()
            });
        }

        Ok(target_file)
    }
}
