use super::super::ftp::FtpPack;
use super::PackExecutor;
use crate::adaptive::{
    AccelerationMode, AdaptiveDownloadTask, AdaptiveTelemetry, TelemetryCallback,
};
use chrono::Utc;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

impl PackExecutor {
    pub(crate) async fn execute_ftp(
        task: AdaptiveDownloadTask,
        telemetry_cb: Option<TelemetryCallback>,
    ) -> Result<PathBuf, String> {
        let lower_url = task.url.trim().to_ascii_lowercase();
        if lower_url.starts_with("ftps://") || lower_url.starts_with("sftp://") {
            if task.cancelled.load(Ordering::Relaxed) {
                return Err("Download cancelled by user".to_string());
            }
            let spec = crate::packs::sftp_ftps::parse_sftp_or_ftps_url(&task.url)?;
            tokio::fs::create_dir_all(&task.save_dir)
                .await
                .map_err(|e| format!("Failed to create save directory: {}", e))?;
            let safe_name = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
            let target_file = task.save_dir.join(&safe_name);
            crate::packs::sftp_ftps::execute_remote_transfer(&spec, &target_file).await?;
            let _ = crate::security::apply_mark_of_the_web(&target_file, Some(&task.url));
            return Ok(target_file);
        }

        let target = FtpPack::parse_url(&task.url)?;
        if crate::security::is_private_or_loopback_host(&target.host) {
            return Err(format!(
                "Blocked FTP connection to private/loopback host '{}'",
                target.host
            ));
        }
        let resolved_addrs: Vec<std::net::SocketAddr> =
            tokio::net::lookup_host((target.host.as_str(), target.port))
                .await
                .map_err(|e| format!("FTP DNS resolution failed for '{}': {}", target.host, e))?
                .collect();
        if resolved_addrs.is_empty() {
            return Err(format!(
                "FTP DNS resolution returned no addresses for '{}'",
                target.host
            ));
        }
        for addr in &resolved_addrs {
            if crate::security::is_private_or_loopback_host(&addr.ip().to_string()) {
                return Err(format!(
                    "Blocked FTP SSRF: '{}' resolved to private/loopback IP {}",
                    target.host,
                    addr.ip()
                ));
            }
        }
        let connect_addr = resolved_addrs[0];

        tokio::fs::create_dir_all(&task.save_dir)
            .await
            .map_err(|e| format!("Failed to create FTP save directory: {}", e))?;
        let safe_name = crate::sanitizer::Sanitizer::sanitize_filename(&task.filename);
        let target_file = task.save_dir.join(&safe_name);
        let part_file = task.save_dir.join(format!("{}.edmpart", safe_name));
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&part_file)
            .await
            .map_err(|e| format!("Failed to open FTP partial file: {}", e))?;
        let mut existing_len = file.metadata().await.map(|m| m.len()).unwrap_or(0);

        let mut control_stream = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            tokio::net::TcpStream::connect(connect_addr),
        )
        .await
        .map_err(|_| format!("FTP connect timed out to {}", connect_addr))?
        .map_err(|e| format!("Failed to connect to FTP server {}: {}", connect_addr, e))?;

        let mut buf = Vec::with_capacity(1024);

        async fn read_ftp_reply(
            stream: &mut tokio::net::TcpStream,
            buf: &mut Vec<u8>,
            allowed_prefixes: &[char],
            step: &str,
        ) -> Result<String, String> {
            let mut reply = String::new();
            let mut expected_code: Option<[u8; 3]> = None;
            let mut tmp = [0u8; 1024];
            loop {
                if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    reply.push_str(&line);
                    let trimmed = line.trim_end_matches(['\r', '\n']);
                    let raw = trimmed.as_bytes();
                    if raw.len() >= 4
                        && raw[0].is_ascii_digit()
                        && raw[1].is_ascii_digit()
                        && raw[2].is_ascii_digit()
                    {
                        let code = [raw[0], raw[1], raw[2]];
                        if raw[3] == b' ' && expected_code.is_none_or(|ec| ec == code) {
                            break;
                        } else if raw[3] == b'-' && expected_code.is_none() {
                            expected_code = Some(code);
                        }
                    } else if raw.len() == 3
                        && raw[0].is_ascii_digit()
                        && raw[1].is_ascii_digit()
                        && raw[2].is_ascii_digit()
                        && expected_code.is_none_or(|ec| ec == [raw[0], raw[1], raw[2]])
                    {
                        break;
                    }
                    continue;
                }
                if reply.len() > 64 * 1024 {
                    return Err(format!("FTP {} reply exceeded size limit", step));
                }
                let n =
                    tokio::time::timeout(std::time::Duration::from_secs(15), stream.read(&mut tmp))
                        .await
                        .map_err(|_| format!("FTP {} timed out", step))?
                        .map_err(|e| format!("FTP {} read error: {}", step, e))?;
                if n == 0 {
                    return Err(format!("FTP {} closed connection unexpectedly", step));
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let final_line = reply.lines().last().unwrap_or("").trim_start();
            let first = final_line.chars().next().unwrap_or('\0');
            if !allowed_prefixes.contains(&first) {
                return Err(format!("FTP {} failed: {}", step, reply.trim()));
            }
            Ok(reply)
        }

        read_ftp_reply(&mut control_stream, &mut buf, &['2'], "greeting").await?;

        control_stream
            .write_all(FtpPack::cmd_user(&target.user).as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        read_ftp_reply(&mut control_stream, &mut buf, &['2', '3'], "USER").await?;

        control_stream
            .write_all(FtpPack::cmd_pass(&target.pass).as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        read_ftp_reply(&mut control_stream, &mut buf, &['2'], "PASS").await?;

        control_stream
            .write_all(FtpPack::cmd_type_binary().as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        read_ftp_reply(&mut control_stream, &mut buf, &['2'], "TYPE I").await?;

        let total_size: Option<u64> = if control_stream
            .write_all(FtpPack::cmd_size(&target.path).as_bytes())
            .await
            .is_ok()
        {
            read_ftp_reply(&mut control_stream, &mut buf, &['2'], "SIZE")
                .await
                .ok()
                .and_then(|r| r.split_whitespace().nth(1)?.parse::<u64>().ok())
        } else {
            None
        };

        if let Some(expected) = total_size {
            if existing_len > expected {
                file.set_len(0)
                    .await
                    .map_err(|e| format!("Failed to reset oversized FTP partial file: {}", e))?;
                existing_len = 0;
            }
        }

        let already_complete = total_size.is_some_and(|t| t > 0 && existing_len == t);
        let ftp_result: Result<(), String> = if already_complete {
            Ok(())
        } else {
            control_stream
                .write_all(FtpPack::cmd_pasv().as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            let pasv_resp = read_ftp_reply(&mut control_stream, &mut buf, &['2'], "PASV").await?;
            let (data_ip, data_port) = FtpPack::parse_pasv_response(&pasv_resp)?;
            let control_peer_ip = control_stream.peer_addr().ok().map(|a| a.ip());
            let data_ip_parsed = data_ip
                .parse::<std::net::IpAddr>()
                .map_err(|e| format!("Invalid FTP PASV IP '{}': {}", data_ip, e))?;
            if let Some(peer_ip) = control_peer_ip {
                if data_ip_parsed != peer_ip
                    && crate::security::is_private_or_loopback_host(&data_ip)
                {
                    return Err(format!(
                        "Blocked FTP PASV bounce to private/mismatched IP {}",
                        data_ip
                    ));
                }
            }
            // Connect to control peer IP with negotiated port to prevent PASV bounce attacks.
            let connect_ip = control_peer_ip.unwrap_or(data_ip_parsed);
            let data_addr = std::net::SocketAddr::new(connect_ip, data_port);
            let mut data_stream = tokio::time::timeout(
                std::time::Duration::from_secs(15),
                tokio::net::TcpStream::connect(data_addr),
            )
            .await
            .map_err(|_| {
                format!(
                    "Timed out connecting to FTP passive data port {}",
                    data_addr
                )
            })?
            .map_err(|e| {
                format!(
                    "Failed to connect to FTP passive data port {}: {}",
                    data_addr, e
                )
            })?;

            let mut resume_offset = 0u64;
            if existing_len > 0 {
                control_stream
                    .write_all(FtpPack::cmd_rest(existing_len).as_bytes())
                    .await
                    .map_err(|e| e.to_string())?;
                if read_ftp_reply(&mut control_stream, &mut buf, &['3'], "REST")
                    .await
                    .is_ok()
                {
                    use tokio::io::AsyncSeekExt;
                    file.seek(std::io::SeekFrom::Start(existing_len))
                        .await
                        .map_err(|e| format!("Failed to seek FTP partial file: {}", e))?;
                    resume_offset = existing_len;
                } else {
                    file.set_len(0)
                        .await
                        .map_err(|e| format!("Failed to truncate FTP partial file: {}", e))?;
                }
            }

            control_stream
                .write_all(FtpPack::cmd_retr(&target.path).as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            read_ftp_reply(&mut control_stream, &mut buf, &['1'], "RETR").await?;

            let mut writer = tokio::io::BufWriter::with_capacity(512 * 1024, file);
            let mut total_downloaded: u64 = resume_offset;
            let mut data_chunk = vec![0u8; 131_072];
            let start_inst = std::time::Instant::now();
            let mut last_telem = start_inst;

            let transfer_res: Result<(), String> = async {
                loop {
                    if task.cancelled.load(Ordering::Relaxed) {
                        return Err("Download cancelled by user".to_string());
                    }

                    let bytes_read = tokio::time::timeout(
                        std::time::Duration::from_secs(30),
                        data_stream.read(&mut data_chunk),
                    )
                    .await
                    .map_err(|_| "FTP data stream timed out after 30s".to_string())?
                    .map_err(|e| e.to_string())?;
                    if bytes_read == 0 {
                        break;
                    }

                    if let Some(ref lim) = task.limiter {
                        lim.acquire(bytes_read as u64).await;
                    }

                    writer
                        .write_all(&data_chunk[..bytes_read])
                        .await
                        .map_err(|e| e.to_string())?;
                    total_downloaded += bytes_read as u64;

                    if let Some(ref cb) = telemetry_cb {
                        if last_telem.elapsed() >= std::time::Duration::from_millis(250) {
                            last_telem = std::time::Instant::now();
                            let elapsed_secs = start_inst.elapsed().as_secs_f64().max(0.1);
                            let session_bytes = total_downloaded.saturating_sub(resume_offset);
                            let bps = ((session_bytes as f64 / elapsed_secs) * 8.0) as u64;
                            let bytes_per_sec = session_bytes as f64 / elapsed_secs;
                            let progress_pct = total_size
                                .map(|t| {
                                    if t > 0 {
                                        ((total_downloaded as f64 / t as f64) * 100.0).min(100.0)
                                    } else {
                                        0.0
                                    }
                                })
                                .unwrap_or(0.0);
                            let eta_seconds = total_size.and_then(|t| {
                                if bytes_per_sec > 0.0 && t > total_downloaded {
                                    Some(((t - total_downloaded) as f64 / bytes_per_sec).ceil()
                                        as u64)
                                } else {
                                    None
                                }
                            });

                            cb(AdaptiveTelemetry {
                                download_id: task.id.to_string(),
                                total_bytes: total_size,
                                downloaded_bytes: total_downloaded,
                                progress_pct,
                                instant_throughput_bps: bps,
                                rolling_throughput_bps: bps,
                                upload_throughput_bps: 0,
                                uploaded_bytes: 0,
                                active_connections: 1,
                                target_connections: 1,
                                live_workers: 1,
                                max_allowed_connections: 1,
                                mode: AccelerationMode::Stable,
                                eta_seconds,
                                decision_reason: if resume_offset > 0 {
                                    format!("FTP REST Resumed from {} bytes", resume_offset)
                                } else {
                                    "FTP Buffered Stream Transfer".into()
                                },
                                phase: Some("Downloading".to_string()),
                                workers: vec![],
                                updated_at: Utc::now(),
                                ..Default::default()
                            });
                        }
                    }
                }

                writer.flush().await.map_err(|e| e.to_string())?;
                drop(data_stream);
                read_ftp_reply(&mut control_stream, &mut buf, &['2'], "transfer completion")
                    .await?;
                if let Some(expected) = total_size {
                    if total_downloaded != expected {
                        return Err(format!(
                            "FTP transfer truncated: expected {} bytes, received {} bytes",
                            expected, total_downloaded
                        ));
                    }
                }
                Ok(())
            }
            .await;

            // Flush partial progress to disk before returning so subsequent resume keeps bytes.
            if transfer_res.is_err() {
                let _ = writer.flush().await;
            }
            drop(writer);
            transfer_res
        };

        // Preserve .edmpart on error/cancel for REST resumption.
        ftp_result?;

        let bak_file = task.save_dir.join(format!("{}.edmbak", safe_name));
        let had_existing = target_file.exists();
        if had_existing {
            let _ = tokio::fs::remove_file(&bak_file).await;
            tokio::fs::rename(&target_file, &bak_file)
                .await
                .map_err(|e| format!("Failed to back up existing FTP target: {}", e))?;
        }
        if let Err(e) = tokio::fs::rename(&part_file, &target_file).await {
            if had_existing {
                let _ = tokio::fs::rename(&bak_file, &target_file).await;
            }
            return Err(format!("Failed to finalize FTP download: {}", e));
        }
        if had_existing {
            let _ = tokio::fs::remove_file(&bak_file).await;
        }
        let _ = crate::security::apply_mark_of_the_web(&target_file, Some(&task.url));
        Ok(target_file)
    }
}
