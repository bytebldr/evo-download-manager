    use super::*;
    use crate::adaptive::types::WorkerStatus;

    fn make_dummy_worker(idx: u32, start: u64, end: u64, pos: u64) -> Arc<AdaptiveWorker> {
        let w = Arc::new(AdaptiveWorker::new(
            idx,
            "http://localhost/test".into(),
            start,
            end,
            pos,
            None,
            None,
            None,
            None,
        ));
        w.set_status(WorkerStatus::Downloading);
        w
    }

    #[test]
    fn test_work_stealing_stress_1000_runs() {
        use crate::adaptive::range_set::RangeSet;

        let total_size = 100 * 1024 * 1024; // 100 MiB
        let min_chunk = 1024 * 1024; // 1 MiB

        let mut rng_state: u64 = 0xDEADBEEFCAFE;
        let mut next_rand = || {
            rng_state ^= rng_state >> 12;
            rng_state ^= rng_state << 25;
            rng_state ^= rng_state >> 27;
            rng_state.wrapping_mul(0x2545F4914F6CDD1D)
        };

        for run in 0..1000 {
            let mut scheduler = WorkScheduler::new(min_chunk, Duration::from_secs(3), 3);
            let initial_conns = (next_rand() % 8 + 1) as u32;
            let plans = crate::planner::Planner::plan(total_size, initial_conns, min_chunk);

            for plan in plans {
                let w = make_dummy_worker(scheduler.next_idx, plan.start, plan.end, plan.start);
                scheduler.next_idx += 1;
                scheduler.workers.push(w);
            }

            // Simulate up to 20 random steal and progress events per run
            let num_events = (next_rand() % 20 + 5) as usize;
            for _ in 0..num_events {
                if !scheduler.workers.is_empty() {
                    let w_idx = (next_rand() as usize) % scheduler.workers.len();
                    let w = &scheduler.workers[w_idx];
                    let cur_pos = w.pos.load(Ordering::SeqCst);
                    let cur_end = w.end.load(Ordering::SeqCst);
                    if cur_pos < cur_end {
                        let advance = (next_rand() % (cur_end - cur_pos + 1)).min(512 * 1024);
                        w.pos.fetch_add(advance, Ordering::SeqCst);
                    }
                }

                if let Some((victim_idx, _)) = scheduler.find_best_steal_candidate(
                    2 * scheduler.min_chunk_size,
                    u64::MAX,
                    None,
                ) {
                    if let Some((new_start, new_end)) =
                        scheduler.claim_next_range(victim_idx, scheduler.min_chunk_size)
                    {
                        let new_w =
                            make_dummy_worker(scheduler.next_idx, new_start, new_end, new_start);
                        scheduler.next_idx += 1;
                        scheduler.workers.push(new_w);
                    }
                }

                let mut range_set = RangeSet::new();
                for w in &scheduler.workers {
                    let s = w.start;
                    let e = w.end.load(Ordering::SeqCst);
                    assert!(s <= e, "Run {}: worker start {} > end {}", run, s, e);
                    range_set.add(s, e);
                }

                assert!(
                    range_set.is_complete(total_size),
                    "Run {}: range_set is not complete! Gaps: {:?}",
                    run,
                    range_set.missing_ranges(total_size)
                );
                assert_eq!(
                    range_set.total_covered_bytes(),
                    total_size,
                    "Run {}: total covered bytes {} != expected {}",
                    run,
                    range_set.total_covered_bytes(),
                    total_size
                );
            }
        }
    }

    #[test]
    fn test_speculative_tail_sniper_disjoint_coverage() {
        use crate::adaptive::range_set::RangeSet;

        let total_size = 2 * 1024 * 1024; // 2 MiB tail
        let min_chunk = 1024 * 1024; // 1 MiB standard min chunk

        let mut scheduler = WorkScheduler::new(min_chunk, Duration::from_secs(3), 3);
        let w = make_dummy_worker(0, 0, total_size - 1, 0);
        scheduler.workers.push(w.clone());
        scheduler.next_idx = 1;

        // Advance worker to 1.5 MiB (512 KiB remaining tail)
        w.pos.store(1536 * 1024, Ordering::SeqCst);
        let rem = w.remaining_bytes();
        assert_eq!(rem, 512 * 1024);
        assert!(rem < 2 * scheduler.min_chunk_size);

        // Slow victim (100 KiB/s -> 5.12s ETA > 0.75s gate) should be eligible for tail snipe
        w.speed_bps.store(100 * 1024 * 8, Ordering::Relaxed);
        let candidate = scheduler.find_best_steal_candidate(
            MIN_TAIL_CHUNK_BYTES * 2,
            5 * 1024 * 1024,
            Some(STEAL_MIN_VICTIM_ETA_SECS),
        );
        assert_eq!(candidate, Some((0, 512 * 1024)));

        let (new_start, new_end) = scheduler
            .claim_next_range(0, MIN_TAIL_CHUNK_BYTES)
            .expect("claim tail range");

        let new_w = make_dummy_worker(scheduler.next_idx, new_start, new_end, new_start);
        scheduler.next_idx += 1;
        scheduler.workers.push(new_w);

        let mut range_set = RangeSet::new();
        for worker in &scheduler.workers {
            range_set.add(worker.start, worker.end.load(Ordering::SeqCst));
        }

        assert!(range_set.is_complete(total_size));
        assert_eq!(range_set.total_covered_bytes(), total_size);
    }

    #[test]
    fn test_fast_warm_socket_gated_and_deadzone_eliminated() {
        let min_chunk = 1024 * 1024; // 1 MiB -> 2*min_chunk = 2 MiB
        let mut scheduler = WorkScheduler::new(min_chunk, Duration::from_secs(3), 3);

        // Fast warm worker with 1.5 MiB remaining at 20 MB/s (ETA = 75ms < 750ms)
        let fast_w = make_dummy_worker(0, 0, 10 * 1024 * 1024 - 1, 8_704 * 1024);
        fast_w
            .speed_bps
            .store(20 * 1024 * 1024 * 8, Ordering::Relaxed);
        scheduler.workers.push(fast_w);

        // Fast socket must NOT be split
        assert_eq!(
            scheduler.find_best_steal_candidate(
                MIN_TAIL_CHUNK_BYTES * 2,
                u64::MAX,
                Some(STEAL_MIN_VICTIM_ETA_SECS),
            ),
            None
        );

        // Slow worker with 6 MiB remaining (would fall in 5 MiB..2*4 MiB deadzone before)
        let slow_w = make_dummy_worker(1, 0, 6 * 1024 * 1024 - 1, 0);
        slow_w.speed_bps.store(256 * 1024 * 8, Ordering::Relaxed); // 256 KiB/s -> 24s ETA
        scheduler.workers.push(slow_w);

        // Tail threshold 5 MiB with 4 MiB min_chunk -> effective threshold 8 MiB eliminates deadzone
        let mut deadzone_sched = WorkScheduler::new(4 * 1024 * 1024, Duration::from_secs(3), 3);
        let dz_w = make_dummy_worker(0, 0, 6 * 1024 * 1024 - 1, 0);
        dz_w.speed_bps.store(256 * 1024 * 8, Ordering::Relaxed);
        deadzone_sched.workers.push(dz_w);
        assert!(deadzone_sched
            .find_best_steal_candidate(
                MIN_TAIL_CHUNK_BYTES * 2,
                (5 * 1024 * 1024).max(2 * 4 * 1024 * 1024),
                Some(STEAL_MIN_VICTIM_ETA_SECS),
            )
            .is_some());
    }

    #[test]
    fn test_telemetry_snapshot_read_safe_on_zero_delta_t_and_prune() {
        let mut scheduler = WorkScheduler::new(512 * 1024, Duration::from_secs(3), 3);
        let w0 = make_dummy_worker(0, 0, 1023, 512);
        w0.bytes_downloaded.store(512, Ordering::Relaxed);
        scheduler.workers.push(w0.clone());

        // First call at t~0: delta_t may be 0; must not lose `bytes_downloaded` baseline
        let s1 = scheduler.get_telemetry_snapshot();
        assert_eq!(s1.len(), 1);

        // Simulate 100ms passing and more bytes arriving
        {
            let mut snaps = scheduler.snapshots.lock().unwrap();
            let entry = snaps.get_mut(&0).unwrap();
            entry.last_ms = 0;
            entry.last_bytes = 0;
        }
        std::thread::sleep(Duration::from_millis(20));
        w0.bytes_downloaded.store(1024, Ordering::Relaxed);
        let s2 = scheduler.get_telemetry_snapshot();
        assert!(s2[0].speed_bps > 0);

        // Completed worker is pruned cleanly, active worker retained
        let w1 = make_dummy_worker(1, 1024, 2047, 1024);
        scheduler.workers.push(w1);
        w0.set_status(WorkerStatus::Completed);
        let pruned = scheduler.prune_finished_workers();
        assert_eq!(pruned, 1);
        assert_eq!(scheduler.workers.len(), 1);
        assert_eq!(scheduler.workers[0].idx, 1);
    }

    #[test]
    fn test_retire_excess_workers_cancels_hedged_without_stranding_ranges() {
        let mut scheduler = WorkScheduler::new(512 * 1024, Duration::from_secs(3), 3);
        let w0 = make_dummy_worker(0, 0, 10_000, 5_000);
        w0.bytes_downloaded.store(5_000, Ordering::Relaxed);
        let w1 = make_dummy_worker(1, 10_001, 20_000, 10_500);
        w1.bytes_downloaded.store(500, Ordering::Relaxed);
        let w2_raw = AdaptiveWorker::new(
            2,
            "http://localhost/test".into(),
            0,
            10_000,
            5_000,
            None,
            None,
            None,
            None,
        )
        .with_hedged(true);
        w2_raw.set_status(WorkerStatus::Downloading);
        let w2 = Arc::new(w2_raw);

        scheduler
            .workers
            .extend([w0.clone(), w1.clone(), w2.clone()]);
        assert!(scheduler.should_retire_worker(1));
        assert_eq!(scheduler.active_count(), 3);

        // Retires the speculative hedged worker immediately, never strands non-hedged ranges w0/w1
        let retired = scheduler.retire_excess_workers(1);
        assert_eq!(retired, 1);
        assert!(w2.cancelled.load(Ordering::Relaxed));
        assert!(!w1.cancelled.load(Ordering::Relaxed));
        assert!(!w0.cancelled.load(Ordering::Relaxed));
        assert_eq!(scheduler.target_connections(), 1);
        assert_eq!(scheduler.active_count(), 2);

        // Second call does not recount already-cancelled w2
        let retired_again = scheduler.retire_excess_workers(1);
        assert_eq!(retired_again, 0);
    }

    #[test]
    fn test_on_worker_failed_preserves_survivor_and_skips_win_counter() {
        let mut scheduler = WorkScheduler::new(512 * 1024, Duration::from_secs(3), 3);
        let primary = make_dummy_worker(0, 0, 10_000, 1_000);
        let hedged_raw = AdaptiveWorker::new(
            1,
            "http://localhost/test".into(),
            1_000,
            10_000,
            1_000,
            None,
            None,
            None,
            None,
        )
        .with_hedged(true);
        hedged_raw.set_status(WorkerStatus::Downloading);
        let hedged = Arc::new(hedged_raw);
        scheduler.workers.extend([primary.clone(), hedged.clone()]);

        let now = Instant::now();
        scheduler.runtime.insert(
            0,
            WorkerRuntime {
                join_handle: None,
                abort_handle: None,
                last_progress_at: now,
                last_observed_pos: 1_000,
                last_observed_bytes: 0,
                hedged_for: None,
            },
        );
        scheduler.runtime.insert(
            1,
            WorkerRuntime {
                join_handle: None,
                abort_handle: None,
                last_progress_at: now,
                last_observed_pos: 1_000,
                last_observed_bytes: 0,
                hedged_for: Some(0),
            },
        );

        // If hedged twin fails, primary must NOT be cancelled and win counter stays 0
        hedged.set_status(WorkerStatus::Failed);
        scheduler.on_worker_failed(1);
        assert!(!primary.cancelled.load(Ordering::Relaxed));
        assert_eq!(scheduler.hedged_requests_won(), 0);
        assert!(scheduler.prune_worker(1));
        assert_eq!(scheduler.workers.len(), 1);
    }

    #[tokio::test]
    async fn test_stall_detector_skips_cancelled_and_disk_writing_workers() {
        let mut scheduler = WorkScheduler::new(512 * 1024, Duration::from_secs(1), 3);
        let w_disk = make_dummy_worker(0, 0, 10_000, 1_000);
        w_disk.is_writing_disk.store(true, Ordering::Release);
        let w_cancelled = make_dummy_worker(1, 10_001, 20_000, 10_500);
        w_cancelled.cancel();

        scheduler
            .workers
            .extend([w_disk.clone(), w_cancelled.clone()]);
        let old = Instant::now() - Duration::from_secs(10);
        for idx in [0u32, 1u32] {
            scheduler.runtime.insert(
                idx,
                WorkerRuntime {
                    join_handle: None,
                    abort_handle: None,
                    last_progress_at: old,
                    last_observed_pos: scheduler.workers[idx as usize].pos.load(Ordering::Relaxed),
                    last_observed_bytes: 0,
                    hedged_for: None,
                },
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let writer_handle = crate::adaptive::pipeline_writer::PipelinedWriterHandle::new(
            dir.path(),
            "stall_skip.bin",
            Some(20_001),
            16,
        )
        .unwrap();
        let writer_tx = writer_handle.writer();
        let (tx, mut rx) = mpsc::channel(8);

        scheduler.check_stalled_workers_adaptive(&Client::new(), &writer_tx, None, &tx, false);
        assert!(rx.try_recv().is_err());
        assert_eq!(w_disk.retry_count.load(Ordering::Relaxed), 0);
        assert_eq!(w_cancelled.retry_count.load(Ordering::Relaxed), 0);
        drop(writer_tx);
        let mut wh = writer_handle;
        let _ = wh.abort();
    }

    #[test]
    fn test_final_telemetry_snapshot_preserves_mid_download_workers() {
        let mut scheduler = WorkScheduler::new(512 * 1024, Duration::from_secs(3), 3);

        // Worker #0 transferred 100 MB and finished early (pruned)
        let w0 = make_dummy_worker(0, 0, 100_000_000, 100_000_000);
        w0.bytes_downloaded.store(100_000_000, Ordering::Relaxed);
        w0.set_status(WorkerStatus::Completed);

        // Worker #1 scaled up mid-download, transferred 50 MB, and finished (pruned)
        let w1 = make_dummy_worker(1, 100_000_000, 150_000_000, 150_000_000);
        w1.bytes_downloaded.store(50_000_000, Ordering::Relaxed);
        w1.set_status(WorkerStatus::Completed);

        // Worker #2 failed with 0 bytes transferred (should not pollute final snapshot)
        let w2 = make_dummy_worker(2, 150_000_000, 160_000_000, 150_000_000);
        w2.bytes_downloaded.store(0, Ordering::Relaxed);
        w2.set_status(WorkerStatus::Failed);

        scheduler.workers.extend([w0, w1, w2]);
        assert_eq!(scheduler.prune_finished_workers(), 3);

        // Tail hedged worker #34 transferred 118 KB
        let w34 = make_dummy_worker(34, 150_000_000, 150_118_800, 150_118_800);
        w34.bytes_downloaded.store(118_800, Ordering::Relaxed);
        w34.set_status(WorkerStatus::Completed);
        scheduler.workers.push(w34);

        let final_snap = scheduler.get_final_telemetry_snapshot();
        let ids: Vec<u32> = final_snap.iter().map(|w| w.idx).collect();
        assert_eq!(ids, vec![0, 1, 34]);
        assert_eq!(final_snap[0].bytes_downloaded, 100_000_000);
        assert_eq!(final_snap[1].bytes_downloaded, 50_000_000);
        assert_eq!(final_snap[2].bytes_downloaded, 118_800);
    }

    #[test]
    fn test_eta_steal_prefers_slow_straggler_and_ignores_unmeasured_unit_mismatch() {
        let mut scheduler = WorkScheduler::new(1024 * 1024, Duration::from_secs(5), 3);
        let fast = make_dummy_worker(0, 0, 20 * 1024 * 1024 - 1, 0);
        fast.set_status(WorkerStatus::Downloading);
        fast.speed_bps.store(80_000_000, Ordering::Relaxed); // ~2s ETA

        let slow = make_dummy_worker(1, 0, 10 * 1024 * 1024 - 1, 0);
        slow.set_status(WorkerStatus::Downloading);
        slow.speed_bps.store(4_000_000, Ordering::Relaxed); // ~20s ETA

        let unmeasured = make_dummy_worker(2, 0, 30 * 1024 * 1024 - 1, 0);
        unmeasured.set_status(WorkerStatus::Connecting);
        unmeasured.speed_bps.store(0, Ordering::Relaxed);

        scheduler.workers.extend([fast, slow, unmeasured]);
        let victim = scheduler.find_best_steal_candidate(2 * 1024 * 1024, u64::MAX, None);
        assert_eq!(victim.map(|(idx, _)| idx), Some(1));
    }

    #[test]
    fn test_dynamic_min_split_bytes_adapts_to_ttfb_and_speed() {
        let mut scheduler = WorkScheduler::new(1024 * 1024, Duration::from_secs(5), 3);
        // Unmeasured fallback
        assert_eq!(scheduler.dynamic_min_split_bytes(), 1024 * 1024);

        // Low latency (20ms TTFB) at 8 Mbps (1 MB/s) -> 60 KB raw -> clamped to 256 KiB floor
        let w_fast = make_dummy_worker(0, 0, 10_000_000, 0);
        w_fast.first_byte_latency_ms.store(20, Ordering::Relaxed);
        w_fast.speed_bps.store(8_000_000, Ordering::Relaxed);
        scheduler.workers.push(w_fast);
        assert_eq!(scheduler.dynamic_min_split_bytes(), 256 * 1024);

        // High latency (1000ms TTFB) at 80 Mbps (10 MB/s) -> 30 MB raw -> clamped to 4 MiB ceiling
        scheduler.workers[0]
            .first_byte_latency_ms
            .store(1000, Ordering::Relaxed);
        scheduler.workers[0]
            .speed_bps
            .store(80_000_000, Ordering::Relaxed);
        assert_eq!(scheduler.dynamic_min_split_bytes(), 4 * 1024 * 1024);
    }
