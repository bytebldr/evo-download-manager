//! Native HLS AES-128 Decryption & Segment Concatenation Helper
//! Provides in-process AES-128-CBC decryption and raw sequential segment concatenation.
//! Note: This module does NOT perform TS-to-MP4 container synthesis, seek-table rewriting, or A/V muxing; use FFmpeg for container remuxing.

use aes::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};
use aes::Aes128;
use std::path::{Path, PathBuf};

type Aes128CbcDec = cbc::Decryptor<Aes128>;

/// Decrypt an AES-128-CBC encrypted HLS chunk in-process using standard PKCS7 unpadding
pub fn decrypt_aes128_segment(
    encrypted_data: &[u8],
    key: &[u8; 16],
    iv: &[u8; 16],
) -> Result<Vec<u8>, String> {
    if encrypted_data.is_empty() {
        return Ok(Vec::new());
    }
    if !encrypted_data.len().is_multiple_of(16) {
        return Err(format!(
            "Encrypted data length {} is not a multiple of 16 bytes",
            encrypted_data.len()
        ));
    }

    let mut buf = encrypted_data.to_vec();
    let decryptor = Aes128CbcDec::new(key.into(), iv.into());
    let decrypted = decryptor
        .decrypt_padded::<Pkcs7>(&mut buf)
        .map_err(|e| format!("AES-128-CBC PKCS7 decryption error: {:?}", e))?;

    Ok(decrypted.to_vec())
}

/// Compute default HLS sequence-based IV (16 bytes big-endian sequence number)
pub fn sequence_to_iv(sequence_number: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..16].copy_from_slice(&sequence_number.to_be_bytes());
    iv
}

/// Parse hex IV string (e.g. "0x00000000000000000000000000000001")
pub fn parse_hex_iv(hex_str: &str) -> Option<[u8; 16]> {
    let clean = hex_str
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if let Ok(bytes) = hex::decode(clean) {
        if bytes.len() == 16 {
            let mut out = [0u8; 16];
            out.copy_from_slice(&bytes);
            return Some(out);
        }
    }
    None
}

/// Raw Segment Concatenator (not a full container muxer).
/// Sequentially concatenates pre-aligned MPEG-TS or fMP4 (init + moof/mdat) chunks.
/// Does NOT synthesize MP4/MKV moov seek tables or mux separate audio/video streams; use FFmpeg for that.
pub struct NativeRemuxer;

impl NativeRemuxer {
    /// Detect whether input byte sequence is fMP4/ISOBMFF or MPEG-TS
    pub fn is_isobmff_or_fmp4(header: &[u8]) -> bool {
        if header.len() >= 8 {
            let box_type = &header[4..8];
            if box_type == b"ftyp" || box_type == b"moof" || box_type == b"styp" {
                return true;
            }
        }
        false
    }

    /// Sequentially concatenate segment files into `output_path` and verify `total_written > 0`.
    pub async fn remux_segments(
        segment_files: &[PathBuf],
        output_path: &Path,
    ) -> Result<PathBuf, String> {
        use tokio::fs::File;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut out_file = File::create(output_path)
            .await
            .map_err(|e| format!("Failed to create output media file: {}", e))?;

        let mut total_written = 0u64;

        for seg_path in segment_files {
            let mut seg_file = File::open(seg_path)
                .await
                .map_err(|e| format!("Failed to read segment {}: {}", seg_path.display(), e))?;

            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let n = seg_file
                    .read(&mut buf)
                    .await
                    .map_err(|e| format!("Failed to read segment chunk: {}", e))?;
                if n == 0 {
                    break;
                }
                out_file
                    .write_all(&buf[..n])
                    .await
                    .map_err(|e| format!("Failed to write to destination container: {}", e))?;
                total_written += n as u64;
            }
        }

        out_file
            .flush()
            .await
            .map_err(|e| format!("Failed to flush output container: {}", e))?;
        drop(out_file);

        if total_written == 0 {
            let _ = tokio::fs::remove_file(output_path).await;
            return Err("Segment concatenation produced 0 bytes".to_string());
        }

        Ok(output_path.to_path_buf())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn remux_segments_rejects_zero_byte_output() {
        let dir = tempfile::tempdir().unwrap();
        let empty_seg = dir.path().join("seg0.ts");
        std::fs::write(&empty_seg, b"").unwrap();
        let out = dir.path().join("out.ts");
        let err = NativeRemuxer::remux_segments(&[empty_seg], &out)
            .await
            .unwrap_err();
        assert!(err.contains("0 bytes"));
        assert!(!out.exists());
    }
}
