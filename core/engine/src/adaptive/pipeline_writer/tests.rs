use super::*;

#[tokio::test]
async fn test_coalescing_out_of_order_and_finish() {
    let dir = tempfile::tempdir().unwrap();
    let writer =
        PipelinedWriterHandle::with_byte_budget(dir.path(), "coalesce.bin", Some(16), 8, 1024)
            .unwrap();

    let tx = writer.writer();
    tx.write_bytes_at(8, Bytes::from_static(b"WORLD!!!"))
        .await
        .unwrap();
    tx.write_at(0, b"HELLO___".to_vec()).await.unwrap();
    writer.flush().await.unwrap();

    let final_path = writer.finish(None).unwrap();
    let content = std::fs::read(&final_path).unwrap();
    assert_eq!(&content, b"HELLO___WORLD!!!");
}

#[tokio::test]
async fn test_abort_leaves_no_final_file_and_rejects_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut writer = PipelinedWriterHandle::new(dir.path(), "aborted.bin", Some(64), 8).unwrap();
    let tx = writer.writer();
    tx.write_bytes_at(0, Bytes::from_static(b"partial"))
        .await
        .unwrap();

    writer.abort().unwrap();
    assert!(!dir.path().join("aborted.bin").exists());
    assert!(tx
        .write_bytes_at(7, Bytes::from_static(b"more"))
        .await
        .is_err());
}

#[tokio::test]
async fn test_finish_does_not_hang_when_channel_is_full() {
    let dir = tempfile::tempdir().unwrap();
    let writer =
        PipelinedWriterHandle::with_byte_budget(dir.path(), "full.bin", Some(64), 16, 1024 * 1024)
            .unwrap();
    let tx = writer.writer();
    for i in 0..32u64 {
        let off = (i % 8) * 8;
        tx.write_bytes_at(off, Bytes::from_static(b"ABCDEFGH"))
            .await
            .unwrap();
    }
    // Keep tx alive while calling finish to mimic a full/live sender clone.
    let final_path = writer.finish(None).unwrap();
    assert_eq!(std::fs::metadata(&final_path).unwrap().len(), 64);
    drop(tx);
}

#[tokio::test]
async fn test_duplicate_offset_keeps_longer_slice_without_early_flush() {
    let dir = tempfile::tempdir().unwrap();
    let writer =
        PipelinedWriterHandle::with_byte_budget(dir.path(), "dup.bin", Some(16), 8, 4096).unwrap();
    let tx = writer.writer();
    tx.write_bytes_at(0, Bytes::from_static(b"SHORT"))
        .await
        .unwrap();
    tx.write_bytes_at(0, Bytes::from_static(b"LONGER_SLICE_123"))
        .await
        .unwrap();
    let final_path = writer.finish(None).unwrap();
    let content = std::fs::read(&final_path).unwrap();
    assert_eq!(&content, b"LONGER_SLICE_123");
}

#[test]
fn test_stored_io_error_maps_file_too_large() {
    #[cfg(windows)]
    let raw_code = 223;
    #[cfg(unix)]
    let raw_code = 27;
    let err = StoredIoError {
        raw_os_error: Some(raw_code),
        kind: io::ErrorKind::Other,
        message: "too large".into(),
    }
    .to_io_error();
    assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);
    assert!(err.to_string().contains("FAT32"));
}
