use super::*;
use serde_json::json;

#[test]
fn test_default_auto_adaptive_starts_at_2_with_ceiling_64() {
    let (cfg, _, _) = resolve_adaptive_and_network(None, None).unwrap();
    assert!(cfg.auto_scale);
    assert_eq!(cfg.initial_connections, 1);
    assert_eq!(cfg.min_connections, 1);
    assert_eq!(cfg.max_connections, 64);
    assert_eq!(cfg.max_connections_per_host, 64);
}

#[test]
fn test_legacy_settings_6_streams_migrates_to_auto_32() {
    let legacy = json!({
        "downloads": {
            "maxConnectionsPerFile": 6
        }
    });
    let (cfg, _, _) = resolve_adaptive_and_network(Some(&legacy), None).unwrap();
    assert!(cfg.auto_scale);
    assert_eq!(cfg.initial_connections, 1);
    assert_eq!(cfg.max_connections, 32);
    assert_eq!(cfg.max_connections_per_host, 32);
}

#[test]
fn test_explicit_auto_0_and_64_max_and_single_stream_1() {
    let settings = json!({
        "downloads": {
            "autoAdaptiveStreams": true,
            "maxConnectionsPerFile": 48
        }
    });

    let (auto_cfg, _, _) = resolve_adaptive_and_network(Some(&settings), Some(0)).unwrap();
    assert!(auto_cfg.auto_scale);
    assert_eq!(auto_cfg.initial_connections, 1);
    assert_eq!(auto_cfg.max_connections, 48);

    let (cap64_cfg, _, _) = resolve_adaptive_and_network(Some(&settings), Some(64)).unwrap();
    assert!(cap64_cfg.auto_scale);
    assert_eq!(cap64_cfg.initial_connections, 1);
    assert_eq!(cap64_cfg.max_connections, 64);
    assert_eq!(cap64_cfg.max_connections_per_host, 64);

    let (single_cfg, _, _) = resolve_adaptive_and_network(Some(&settings), Some(1)).unwrap();
    assert!(!single_cfg.auto_scale);
    assert_eq!(single_cfg.initial_connections, 1);
    assert_eq!(single_cfg.min_connections, 1);
    assert_eq!(single_cfg.max_connections, 1);
    assert_eq!(single_cfg.max_connections_per_host, 1);
}

#[test]
fn test_invalid_manual_proxy_fails_closed() {
    let bad_empty = json!({
        "network": { "proxyMode": "manual", "proxyProtocol": "http", "proxyHost": "", "proxyPort": 8080 }
    });
    assert!(resolve_adaptive_and_network(Some(&bad_empty), None).is_err());

    let bad_scheme = json!({
        "network": { "proxyMode": "manual", "proxyProtocol": "ftp", "proxyHost": "proxy.local", "proxyPort": 8080 }
    });
    assert!(resolve_adaptive_and_network(Some(&bad_scheme), None).is_err());

    let bad_port = json!({
        "network": { "proxyMode": "manual", "proxyProtocol": "http", "proxyHost": "proxy.local", "proxyPort": 99999 }
    });
    assert!(resolve_adaptive_and_network(Some(&bad_port), None).is_err());
}

#[test]
fn test_extension_classification_and_fixed_edm_routing() {
    assert_eq!(classify_category("setup.exe", false, false), "Programs");
    assert_eq!(classify_category("firmware.bin", false, false), "Programs");
    assert_eq!(
        classify_category("archive.tar.gz", false, false),
        "Compressed"
    );
    assert_eq!(
        classify_category("installer.dmg", false, false),
        "Compressed"
    );
    assert_eq!(classify_category("ubuntu.iso", false, false), "Compressed");
    assert_eq!(classify_category("movie.mkv", false, false), "Video");
    assert_eq!(classify_category("song.flac", false, false), "Music");
    assert_eq!(classify_category("photo.webp", false, false), "Pictures");
    assert_eq!(classify_category("report.pdf", false, false), "Documents");

    let tmp = std::env::temp_dir().join("edm_fixed_route_test");
    let _ = std::fs::remove_dir_all(&tmp);
    let settings = json!({
        "downloads": { "defaultDirectory": tmp.to_string_lossy() },
        "storage": { "folderMode": "fixed", "filenameConflictPolicy": "rename" }
    });

    let (name_arch, dir_arch, cat_arch) = resolve_destination(
        Some(&settings),
        "https://example.com/pkg.7z",
        Some("pkg.7z"),
        None,
        None,
        (false, false, false),
    )
    .unwrap();
    assert_eq!(name_arch, "pkg.7z");
    assert_eq!(cat_arch, "Compressed");
    assert_eq!(dir_arch, tmp.join("EDM").join("Archives"));

    let (_, dir_prog, cat_prog) = resolve_destination(
        Some(&settings),
        "https://example.com/app.bin",
        Some("app.bin"),
        None,
        None,
        (false, false, false),
    )
    .unwrap();
    assert_eq!(cat_prog, "Programs");
    assert_eq!(dir_prog, tmp.join("EDM").join("Programs"));
    assert!(tmp.join("EDM").join("Video").is_dir());
    assert!(tmp.join("EDM").join("Audio").is_dir());
    assert!(tmp.join("EDM").join("Pictures").is_dir());
    assert!(tmp.join("EDM").join("Documents").is_dir());

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_settings_hardening_aggressive_chunk_timeout_and_ipv6_proxy() {
    let settings = json!({
        "downloads": {
            "segmentedDownloads": "aggressive",
            "minFileSizeForSegmentationMb": 4
        },
        "network": {
            "connectionTimeoutSeconds": 1,
            "proxyMode": "manual",
            "proxyProtocol": "http",
            "proxyHost": "::1",
            "proxyPort": 8080
        }
    });
    let (cfg, proxy, timeout_secs) = resolve_adaptive_and_network(Some(&settings), None).unwrap();
    assert_eq!(
        cfg.profile,
        edm_core::adaptive::AccelerationProfile::Aggressive
    );
    assert_eq!(cfg.min_chunk_size, 4 * 1024 * 1024);
    assert_eq!(cfg.tuning.min_chunk_bytes, 4 * 1024 * 1024);
    assert_eq!(timeout_secs, 5);
    assert!(proxy.is_some());
    assert_eq!(
        resolve_proxy_url(Some(&settings)).unwrap().as_deref(),
        Some("http://[::1]:8080")
    );
}
