mod common;

use common::{start_test_server, TestServerConfig};
use edm_core::adaptive::{AdaptiveConfig, AdaptiveDownloadTask, AdaptiveEngine, AdaptiveTelemetry};
use edm_core::engine::{DownloadTask, Engine};
use edm_store::Store;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tempfile::TempDir;
use uuid::Uuid;

#[derive(Deserialize)]
struct PerfBaseline {
    min_unthrottled_n16_mbps: f64,
    min_unthrottled_n32_mbps: f64,
    max_regression_pct: f64,
    max_peak_rss_mb_at_64: f64,
}

fn current_process_rss_mb() -> f64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[allow(non_snake_case)]
        struct PROCESS_MEMORY_COUNTERS {
            cb: u32,
            PageFaultCount: u32,
            PeakWorkingSetSize: usize,
            WorkingSetSize: usize,
            QuotaPeakPagedPoolUsage: usize,
            QuotaPagedPoolUsage: usize,
            QuotaPeakNonPagedPoolUsage: usize,
            QuotaNonPagedPoolUsage: usize,
            PagefileUsage: usize,
            PeakPagefileUsage: usize,
        }
        #[link(name = "psapi")]
        extern "system" {
            fn GetProcessMemoryInfo(
                process: isize,
                ppsmem_counters: *mut PROCESS_MEMORY_COUNTERS,
                cb: u32,
            ) -> i32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
        }
        unsafe {
            let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
                return pmc.PeakWorkingSetSize as f64 / (1024.0 * 1024.0);
            }
        }
        0.0
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmHWM:") {
                    if let Some(kb_str) = rest.trim().split_whitespace().next() {
                        if let Ok(kb) = kb_str.parse::<f64>() {
                            return kb / 1024.0;
                        }
                    }
                }
            }
        }
        0.0
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        0.0
    }
}

async fn bench_standard(url: &str, n: u32, size: u64) -> (u128, f64) {
    let tmp = TempDir::new().unwrap();
    let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
    let engine = Engine::new(store);
    let task = DownloadTask {
        id: Uuid::new_v4(),
        url: url.to_string(),
        filename: format!("bench_{}.bin", n),
        save_dir: tmp.path().to_path_buf(),
        connections: n,
        cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    let t0 = Instant::now();
    engine.download(task, None).await.unwrap();
    let elapsed = t0.elapsed();
    let mbps = (size as f64 / (1024.0 * 1024.0)) / elapsed.as_secs_f64().max(0.0001);
    (elapsed.as_millis(), mbps)
}

#[tokio::test]
async fn test_ci_performance_regression_guard() {
    let baseline: PerfBaseline =
        serde_json::from_str(include_str!("perf_baseline.json")).expect("valid perf_baseline.json");

    let ns = [1u32, 4, 8, 16, 32, 64];
    let mut report = String::from("# EDM Core Engine Performance Guard Report\n\n");

    // (a) Unthrottled 32 MiB sweep
    let cfg_un = TestServerConfig {
        file_size: 32 * 1024 * 1024,
        ..Default::default()
    };
    let (addr_un, srv_un) = start_test_server(cfg_un.clone()).await;
    let url_un = format!("http://{}/file.bin", addr_un);

    report.push_str("## (a) Unthrottled (16 MiB)\n| N | Time (ms) | MB/s | Peak RSS (MB) |\n|---:|---:|---:|---:|\n");
    let mut n16_mbps = 0.0;
    let mut n32_mbps = 0.0;
    let mut peak_rss_64 = 0.0;
    for &n in &ns {
        let (ms, mbps) = bench_standard(&url_un, n, cfg_un.file_size).await;
        let rss = current_process_rss_mb();
        if n == 16 {
            n16_mbps = mbps;
        }
        if n == 32 {
            n32_mbps = mbps;
        }
        if n == 64 {
            peak_rss_64 = rss;
        }
        report.push_str(&format!("| {} | {} | {:.1} | {:.1} |\n", n, ms, mbps, rss));
    }
    srv_un.abort();

    // (b) Server cap = 10 + Adaptive convergence
    let cfg_cap10 = TestServerConfig {
        file_size: 16 * 1024 * 1024,
        max_simultaneous_connections: Some(10),
        ..Default::default()
    };
    let (addr_cap, srv_cap) = start_test_server(cfg_cap10.clone()).await;
    let url_cap = format!("http://{}/file.bin", addr_cap);
    let tmp = TempDir::new().unwrap();
    let store = Store::open(&tmp.path().join("db.sqlite")).unwrap();
    let adp = AdaptiveEngine::new(store).with_allow_loopback(true);
    let samples: Arc<Mutex<Vec<AdaptiveTelemetry>>> = Arc::new(Mutex::new(Vec::new()));
    let scb = samples.clone();
    let task = AdaptiveDownloadTask {
        id: Uuid::new_v4(),
        url: url_cap.clone(),
        filename: "cap10.bin".into(),
        save_dir: tmp.path().to_path_buf(),
        config: AdaptiveConfig {
            initial_connections: 4,
            max_connections: 64,
            max_connections_per_host: 64,
            ..Default::default()
        },
        ..Default::default()
    };
    let t0 = Instant::now();
    let out = adp
        .download(task, Some(Arc::new(move |t| scb.lock().unwrap().push(t))))
        .await
        .unwrap();
    assert_eq!(std::fs::metadata(&out).unwrap().len(), cfg_cap10.file_size);
    let cap10_mbps =
        (cfg_cap10.file_size as f64 / (1024.0 * 1024.0)) / t0.elapsed().as_secs_f64().max(0.001);
    let max_seen_conns = samples
        .lock()
        .unwrap()
        .iter()
        .map(|t| t.target_connections)
        .max()
        .unwrap_or(4);
    report.push_str(&format!(
        "\n## (b) Server Cap = 10 (Adaptive)\n- Speed: {:.1} MB/s\n- Max target connections: {}\n",
        cap10_mbps, max_seen_conns
    ));
    srv_cap.abort();

    // (c) Total bandwidth limited (8 MiB/s)
    let cfg_bw = TestServerConfig {
        file_size: 8 * 1024 * 1024,
        total_bandwidth_bps: Some(8 * 1024 * 1024),
        ..Default::default()
    };
    let (addr_bw, srv_bw) = start_test_server(cfg_bw.clone()).await;
    let url_bw = format!("http://{}/file.bin", addr_bw);
    let (bw_ms, bw_mbps) = bench_standard(&url_bw, 16, cfg_bw.file_size).await;
    report.push_str(&format!(
        "\n## (c) Total Bandwidth Limited (8 MiB/s, N=16)\n- Time: {} ms\n- Speed: {:.1} MB/s\n",
        bw_ms, bw_mbps
    ));
    srv_bw.abort();

    // Write CI artifact
    let artifact_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let _ = std::fs::create_dir_all(&artifact_dir);
    let _ = std::fs::write(artifact_dir.join("perf-report.md"), &report);
    println!("{}", report);

    // Enforce throughput floor only in release builds (`perf-guard` CI job);
    // debug builds (`cargo test --workspace`) are unoptimized and noisy on shared CI VMs.
    if !cfg!(debug_assertions) {
        let floor_factor = 1.0 - (baseline.max_regression_pct / 100.0);
        assert!(
            n16_mbps >= baseline.min_unthrottled_n16_mbps * floor_factor,
            "N=16 throughput regression: {:.1} MB/s < {:.1} MB/s",
            n16_mbps,
            baseline.min_unthrottled_n16_mbps * floor_factor
        );
        assert!(
            n32_mbps >= baseline.min_unthrottled_n32_mbps * floor_factor,
            "N=32 throughput regression: {:.1} MB/s < {:.1} MB/s",
            n32_mbps,
            baseline.min_unthrottled_n32_mbps * floor_factor
        );
    }
    if peak_rss_64 > 0.0 {
        assert!(
            peak_rss_64 <= baseline.max_peak_rss_mb_at_64,
            "Peak RSS at N=64 ({:.1} MB) exceeded baseline ({:.1} MB)",
            peak_rss_64,
            baseline.max_peak_rss_mb_at_64
        );
    }
}
