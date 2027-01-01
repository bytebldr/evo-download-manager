    (function () {
      const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

      /* -------------------------------------------------------------------
       * 0. LENIS SMOOTH SCROLL INITIALIZATION (WITH GRACEFUL FALLBACK)
       * ------------------------------------------------------------------- */
      let lenis = null;
      if (typeof window.Lenis === 'function' && !reducedMotion) {
        lenis = new window.Lenis({
          duration: 1.25,
          easing: (t) => Math.min(1, 1.001 - Math.pow(2, -10 * t)),
          smoothWheel: true,
          wheelMultiplier: 0.95
        });
      }

      function smoothScrollTo(target, offset = -60) {
        if (lenis) {
          lenis.scrollTo(target, { offset });
        } else {
          const el = typeof target === 'string' ? document.querySelector(target) : target;
          if (el) el.scrollIntoView({ behavior: 'smooth', block: 'start' });
        }
      }

      document.querySelectorAll('[data-lenis-link]').forEach((link) => {
        link.addEventListener('click', (e) => {
          const href = link.getAttribute('href');
          if (href && href.startsWith('#')) {
            e.preventDefault();
            smoothScrollTo(href, -48);
          }
        });
      });

      /* -------------------------------------------------------------------
       * 1. SCROLL-LINKED TELEMETRY BAR & 5-STAGE SCROLLYTELLING
       * ------------------------------------------------------------------- */
      const navByteOffset = document.getElementById('nav-byte-offset');
      const navBytePct = document.getElementById('nav-byte-pct');
      const navSegments = Array.from(document.querySelectorAll('[data-nav-seg]'));
      const stageTriggers = Array.from(document.querySelectorAll('.stage-trigger'));
      const stagePanels = Array.from(document.querySelectorAll('.stage-panel'));
      const stageStepBtns = Array.from(document.querySelectorAll('.stage-step-btn'));
      const pipelineStickyViewport = document.getElementById('pipeline-sticky-viewport');
      let lastIsMobilePipeline = null;

      function syncPipelineLayoutForViewport() {
        const isMobile = window.innerWidth < 1024;
        if (isMobile === lastIsMobilePipeline) return;
        lastIsMobilePipeline = isMobile;
        if (isMobile) {
          stagePanels.forEach((panel, i) => {
            const trigger = stageTriggers[i];
            if (trigger && panel.parentElement !== trigger) {
              panel.classList.add('mt-6');
              trigger.appendChild(panel);
            }
          });
        } else if (pipelineStickyViewport) {
          stagePanels.forEach((panel) => {
            panel.classList.remove('mt-6');
            if (panel.parentElement !== pipelineStickyViewport) {
              pipelineStickyViewport.appendChild(panel);
            }
          });
        }
      }
      syncPipelineLayoutForViewport();
      window.addEventListener('resize', syncPipelineLayoutForViewport);

      const extBar = document.getElementById('ext-progress-bar');
      const appBar = document.getElementById('app-progress-bar');
      const appPctText = document.getElementById('app-pct-text');
      const appBytesText = document.getElementById('app-bytes-text');
      const stage5Bar = document.getElementById('stage5-flytray-bar');
      const stage5Pct = document.getElementById('stage5-flytray-pct');
      const stage5Meta = document.getElementById('stage5-flytray-meta');

      let currentStage = 0;
      let targetScrollRatio = 0;
      let lerpedScrollRatio = 0;
      let scrollVelocity = 0;
      let lastScrollY = window.scrollY;

      function setActiveStage(index) {
        currentStage = index;

        // Darkroom mode exclusively on Stage 04 (index 3)
        if (index === 3) {
          document.body.classList.add('darkroom-active');
        } else {
          document.body.classList.remove('darkroom-active');
        }

        stagePanels.forEach((panel, i) => {
          panel.classList.remove('is-active', 'is-past');
          if (i === index) panel.classList.add('is-active');
          else if (i < index) panel.classList.add('is-past');
        });

        stageStepBtns.forEach((btn, i) => {
          if (i === index) {
            btn.classList.add('bg-[#8B5CF6]', 'text-white', 'font-semibold');
            btn.classList.remove('text-muted');
            if (window.innerWidth < 1024 && typeof btn.scrollIntoView === 'function') {
              btn.scrollIntoView({ behavior: reducedMotion ? 'auto' : 'smooth', inline: 'center', block: 'nearest' });
            }
          } else {
            btn.classList.remove('bg-[#8B5CF6]', 'text-white', 'font-semibold');
            btn.classList.add('text-muted');
          }
        });
      }

      // Clickable stage jump links
      document.querySelectorAll('[data-jump-stage]').forEach((el) => {
        el.addEventListener('click', () => {
          const idx = parseInt(el.getAttribute('data-jump-stage'), 10);
          setActiveStage(idx);
          if (window.innerWidth >= 1024 && stageTriggers[idx]) {
            smoothScrollTo(stageTriggers[idx], -110);
          } else if (stagePanels[idx]) {
            smoothScrollTo(stagePanels[idx], -108);
          } else {
            smoothScrollTo('#pipeline', -56);
          }
        });
      });

      function updateScrollState(scrollY) {
        const docHeight = document.documentElement.scrollHeight - window.innerHeight;
        targetScrollRatio = docHeight > 0 ? Math.min(1, Math.max(0, scrollY / docHeight)) : 0;

        const delta = Math.abs(scrollY - lastScrollY);
        scrollVelocity = Math.min(45, scrollVelocity + delta * 0.22);
        lastScrollY = scrollY;

        const pipelineRect = document.getElementById('pipeline').getBoundingClientRect();
        if (pipelineRect.bottom < window.innerHeight * 0.35 || pipelineRect.top > window.innerHeight * 0.7) {
          document.body.classList.remove('darkroom-active');
        } else {
          const mid = window.innerHeight * 0.45;
          let activeIdx = currentStage;
          stageTriggers.forEach((el, idx) => {
            const rect = el.getBoundingClientRect();
            if (rect.top <= mid && rect.bottom >= mid) {
              activeIdx = idx;
            }
          });
          if (activeIdx !== currentStage) {
            setActiveStage(activeIdx);
          } else if (activeIdx === 3) {
            document.body.classList.add('darkroom-active');
          }
        }
      }

      if (lenis) {
        lenis.on('scroll', (e) => updateScrollState(e.animatedScroll));
      } else {
        window.addEventListener('scroll', () => updateScrollState(window.scrollY), { passive: true });
      }
      setActiveStage(0);

      function resizeCanvas(canvas) {
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        const rect = canvas.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          canvas.width = rect.width * dpr;
          canvas.height = rect.height * dpr;
          canvas.getContext('2d').setTransform(dpr, 0, 0, dpr, 0, 0);
        }
      }

      /* -------------------------------------------------------------------
       * 3. STAGE 04 LIVE 60FPS THROUGHPUT BEZIER CHART
       * ------------------------------------------------------------------- */
      const telCanvas = document.getElementById('telemetry-chart-canvas');
      const telCtx = telCanvas.getContext('2d');
      const telRateTop = document.getElementById('tel-rate-top');
      const telDlSpeed = document.getElementById('tel-dl-speed');
      const telPauseBtn = document.getElementById('tel-pause-btn');
      const telStatusText = document.getElementById('tel-status-text');
      const telStatusDot = document.getElementById('tel-status-dot');

      let telPaused = false;
      const chartPoints = Array.from({ length: 42 }, (_, i) => 16 + Math.sin(i * 0.45) * 5 + Math.cos(i * 0.9) * 3.2);
      let chartTick = 0;

      telPauseBtn.addEventListener('click', () => {
        telPaused = !telPaused;
        telPauseBtn.textContent = telPaused ? 'Resume' : 'Pause';
        telStatusText.textContent = telPaused ? 'Paused' : 'Downloading';
        telStatusDot.classList.toggle('pulse-dot', !telPaused);
      });

      function drawTelemetryChart() {
        const w = telCanvas.clientWidth;
        const h = telCanvas.clientHeight;
        if (!w || !h) return;

        telCtx.clearRect(0, 0, w, h);

        // Dashed top gridline
        telCtx.strokeStyle = 'rgba(255,255,255,0.08)';
        telCtx.setLineDash([3, 4]);
        telCtx.beginPath();
        telCtx.moveTo(28, 14);
        telCtx.lineTo(w - 8, 14);
        telCtx.stroke();
        telCtx.setLineDash([]);

        // Y-axis label
        telCtx.fillStyle = '#71717A';
        telCtx.font = '10px "JetBrains Mono", monospace';
        telCtx.save();
        telCtx.translate(10, h / 2 + 12);
        telCtx.rotate(-Math.PI / 2);
        telCtx.fillText('MB/s', 0, 0);
        telCtx.restore();

        // X-axis markers
        const labels = ['3s', '11s', '19s', '27s', '35s', '43s', '51s', '59s'];
        labels.forEach((lbl, idx) => {
          const x = 32 + (idx / (labels.length - 1)) * (w - 46);
          telCtx.fillText(lbl, x - 8, h - 4);
        });

        const plotH = h - 24;
        const plotW = w - 38;
        const startX = 28;

        // Bezier spline path
        telCtx.beginPath();
        chartPoints.forEach((val, i) => {
          const x = startX + (i / (chartPoints.length - 1)) * plotW;
          const y = plotH - (val / 35) * (plotH - 16);
          if (i === 0) telCtx.moveTo(x, y);
          else {
            const prevX = startX + ((i - 1) / (chartPoints.length - 1)) * plotW;
            const prevY = plotH - (chartPoints[i - 1] / 35) * (plotH - 16);
            const cx = (prevX + x) / 2;
            telCtx.bezierCurveTo(cx, prevY, cx, y, x, y);
          }
        });

        // Stroke curve
        telCtx.strokeStyle = '#8B5CF6';
        telCtx.lineWidth = 2;
        telCtx.stroke();

        // Area gradient fill
        telCtx.lineTo(startX + plotW, plotH);
        telCtx.lineTo(startX, plotH);
        telCtx.closePath();
        const grad = telCtx.createLinearGradient(0, 12, 0, plotH);
        grad.addColorStop(0, 'rgba(139, 92, 246, 0.38)');
        grad.addColorStop(1, 'rgba(139, 92, 246, 0.0)');
        telCtx.fillStyle = grad;
        telCtx.fill();
      }

      /* -------------------------------------------------------------------
       * 4. MAIN ANIMATION LOOP (UNIFIED 60FPS: LENIS + CANVASES + SIM)
       * ------------------------------------------------------------------- */
      let lastFrameTime = performance.now();

      function animate(now) {
        if (document.hidden) {
          requestAnimationFrame(animate);
          return;
        }
        const dt = Math.min((now - lastFrameTime) / 1000, 0.05);
        lastFrameTime = now;

        if (lenis) lenis.raf(now);

        // Lerp scroll progress
        lerpedScrollRatio += (targetScrollRatio - lerpedScrollRatio) * (reducedMotion ? 1 : 0.12);
        scrollVelocity *= 0.92;

        // Update Top Telemetry Bar
        const maxBytes = 2899102924; // 2.70 GB
        const curBytes = Math.floor(lerpedScrollRatio * maxBytes);
        if (navByteOffset) navByteOffset.textContent = '0x' + curBytes.toString(16).toUpperCase().padStart(8, '0');
        if (navBytePct) navBytePct.textContent = `${(lerpedScrollRatio * 100).toFixed(1)}% · ${(lerpedScrollRatio * 2.7).toFixed(2)} GB / 2.70 GB`;

        navSegments.forEach((seg, idx) => {
          const localFill = Math.min(1, Math.max(0, (lerpedScrollRatio * 1.15) - idx * 0.03)) * 100;
          seg.style.width = `${localFill}%`;
        });

        // Sync Stage 01, 03, 05 progress subtly with scroll
        const p1 = Math.round(6 + lerpedScrollRatio * 22);
        if (extBar) extBar.style.width = `${p1}%`;

        const p3 = Math.round(24 + lerpedScrollRatio * 34);
        if (appBar) {
          appBar.style.width = `${p3}%`;
          appPctText.textContent = `${p3}%`;
          appBytesText.textContent = `${((p3 / 100) * 2.7).toFixed(2)} GB / 2.7 GB`;
        }

        const p5 = Math.min(100, Math.round(52 + lerpedScrollRatio * 48));
        if (stage5Bar) {
          stage5Bar.style.width = `${p5}%`;
          stage5Pct.textContent = `${p5}%`;
          stage5Meta.textContent = `${((p5 / 100) * 2.7).toFixed(2)} GB / 2.7 GB • ${p5 === 100 ? 'Complete' : '18.4 MB/s • ' + Math.max(1, Math.round((100 - p5) * 0.9)) + 's'}`;
        }


        // Update Stage 04 Telemetry Chart
        if (telCanvas && telCtx) {
          if (!telPaused && !reducedMotion) {
            chartTick++;
            if (chartTick % 12 === 0) {
              const nextVal = Math.max(11, Math.min(32, 21 + Math.sin(chartTick * 0.08) * 6 + (Math.random() - 0.5) * 5));
              chartPoints.shift();
              chartPoints.push(nextVal);
              const speedStr = `${nextVal.toFixed(1)} MB/s`;
              if (telRateTop) telRateTop.textContent = speedStr;
              if (telDlSpeed) telDlSpeed.textContent = speedStr;
            }
          }
          drawTelemetryChart();
        }

        requestAnimationFrame(animate);
      }

      window.addEventListener('resize', () => {
        resizeCanvas(telCanvas);
      });

      /* -------------------------------------------------------------------
       * 5. INTERACTIVE UI CONTROLS INSIDE THE 5 MOCKUPS
       * ------------------------------------------------------------------- */
      // Stage 01: Extension Tabs
      document.querySelectorAll('.ext-tab-btn').forEach((btn) => {
        btn.addEventListener('click', () => {
          const target = btn.getAttribute('data-ext-tab');
          document.querySelectorAll('.ext-tab-btn').forEach((b) => {
            b.classList.remove('bg-[#1D1D28]', 'text-white');
            b.classList.add('text-[#8E8D99]');
          });
          btn.classList.add('bg-[#1D1D28]', 'text-white');
          btn.classList.remove('text-[#8E8D99]');

          ['tasks', 'media', 'settings'].forEach((pane) => {
            document.getElementById(`ext-pane-${pane}`).classList.toggle('hidden', pane !== target);
          });
        });
      });

      // Stage 01: Pause button
      let extPaused = false;
      document.getElementById('ext-pause-btn').addEventListener('click', () => {
        extPaused = !extPaused;
        document.getElementById('ext-pause-icon').textContent = extPaused ? '▶' : '||';
        document.getElementById('ext-total-speed').textContent = extPaused ? '0.0 MB/s Paused' : '26.4 MB/s Total';
      });

      // Stage 02: Probe & Download buttons
      const probeResult = document.getElementById('modal-probe-result');
      document.getElementById('modal-probe-btn').addEventListener('click', () => {
        probeResult.classList.remove('hidden');
        probeResult.textContent = 'Probing headers...';
        setTimeout(() => {
          probeResult.textContent = 'HTTP 200 OK · 2.70 GB · HTTP 206 Supported · Up to 64 streams available';
        }, 360);
      });

      document.getElementById('modal-download-btn').addEventListener('click', () => {
        setActiveStage(2);
        if (window.innerWidth >= 1024 && stageTriggers[2]) {
          smoothScrollTo(stageTriggers[2], -110);
        }
      });

      // Stage 03: Speed Cap Cycler
      const speedCaps = ['∞ Unlimited ⌄', '25 MB/s Cap ⌄', '10 MB/s Cap ⌄'];
      let capIdx = 0;
      document.getElementById('app-speed-cap-btn').addEventListener('click', (e) => {
        capIdx = (capIdx + 1) % speedCaps.length;
        e.currentTarget.textContent = speedCaps[capIdx];
      });

      /* -------------------------------------------------------------------
       * 7. LIVE INTERACTIVE FLYTRAY DEMO TOAST (TRIGGERED BY DOWNLOAD CTAs)
       * ------------------------------------------------------------------- */
      const toast = document.getElementById('live-flytray-toast');
      const toastBar = document.getElementById('toast-progress-bar');
      const toastPct = document.getElementById('toast-pct');
      const toastMeta = document.getElementById('toast-meta');
      const toastSpeed = document.getElementById('toast-speed');
      const toastState = document.getElementById('toast-state-badge');
      const toastPauseBtn = document.getElementById('toast-pause-btn');
      const toastCloseBtn = document.getElementById('toast-close-btn');
      const toastShimmer = document.getElementById('toast-shimmer');

      let toastTimer = null;
      let toastProgress = 0;
      let toastPaused = false;

      function launchFlytrayDemo() {
        if (!toast || !toastBar || !toastPct || !toastMeta || !toastSpeed || !toastState || !toastPauseBtn || !toastShimmer) return;
        clearInterval(toastTimer);
        toastProgress = 0;
        toastPaused = false;
        toastPauseBtn.textContent = '||';
        toastShimmer.classList.remove('hidden');
        toastState.textContent = 'HTTP 206 · 8 Streams';
        toast.classList.add('is-open');

        toastTimer = setInterval(() => {
          if (toastPaused) return;
          toastProgress = Math.min(100, toastProgress + 2.4);
          const mb = ((toastProgress / 100) * 18.4).toFixed(1);
          toastBar.style.width = `${toastProgress}%`;
          toastPct.textContent = `${Math.round(toastProgress)}%`;
          toastMeta.textContent = `${mb} MB / 18.4 MB • ${toastProgress >= 100 ? 'Ready to install' : '24.2 MB/s'}`;
          toastSpeed.textContent = toastProgress >= 100 ? '✓ Verified' : '↓ 24.2 MB/s';

          if (toastProgress >= 100) {
            clearInterval(toastTimer);
            toastShimmer.classList.add('hidden');
            toastState.textContent = 'Completed · SHA-256 OK';
          }
        }, 90);
      }

      document.querySelectorAll('[data-trigger-flytray]').forEach((btn) => {
        btn.addEventListener('click', launchFlytrayDemo);
      });

      if (toastPauseBtn) {
        toastPauseBtn.addEventListener('click', () => {
          toastPaused = !toastPaused;
          toastPauseBtn.textContent = toastPaused ? '▶' : '||';
          if (toastSpeed) toastSpeed.textContent = toastPaused ? 'Paused' : '↓ 24.2 MB/s';
        });
      }

      if (toastCloseBtn) {
        toastCloseBtn.addEventListener('click', () => {
          if (toast) toast.classList.remove('is-open');
          clearInterval(toastTimer);
        });
      }

      /* -------------------------------------------------------------------
       * HERO PLATFORM DOWNLOAD DROPDOWN
       * ------------------------------------------------------------------- */
      const dlDropdown = document.getElementById('hero-download-dropdown');
      const dlToggle = document.getElementById('hero-download-toggle');
      const dlMenu = document.getElementById('hero-download-menu');
      const dlChevron = document.getElementById('hero-download-chevron');

      if (dlDropdown && dlToggle && dlMenu) {
        const setDlOpen = (open) => {
          dlMenu.classList.toggle('hidden', !open);
          dlToggle.setAttribute('aria-expanded', String(open));
          if (dlChevron) dlChevron.classList.toggle('rotate-180', open);
        };

        dlToggle.addEventListener('click', (e) => {
          e.stopPropagation();
          setDlOpen(dlMenu.classList.contains('hidden'));
        });

        document.addEventListener('click', (e) => {
          if (!dlDropdown.contains(e.target)) setDlOpen(false);
        });

        document.addEventListener('keydown', (e) => {
          if (e.key === 'Escape') setDlOpen(false);
        });

        // Auto-detect visitor OS and update the primary hero button
        const dlPrimary = document.getElementById('hero-download-primary');
        const dlIcon = document.getElementById('hero-download-icon');
        const dlLabel = document.getElementById('hero-download-label');
        const dlSub = document.getElementById('hero-download-sub');
        const rawPlatform = ((navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || navigator.userAgent || '').toLowerCase();
        const ua = (navigator.userAgent || '').toLowerCase();

        const OS_PRESETS = {
          mac: {
            label: 'macOS — Coming Soon',
            sub: 'Planned',
            path: 'M18.71 19.5c-.83 1.24-1.71 2.45-3.05 2.47-1.34.03-1.77-.79-3.29-.79-1.53 0-2 .77-3.27.82-1.31.05-2.3-1.32-3.14-2.53C4.25 17 2.94 12.45 4.7 9.39c.87-1.52 2.43-2.48 4.12-2.51 1.28-.02 2.5.87 3.29.87.78 0 2.26-1.07 3.8-.91.65.03 2.47.26 3.64 1.98-.09.06-2.17 1.28-2.15 3.81.03 3.02 2.65 4.03 2.68 4.04-.03.07-.42 1.44-1.38 2.83M15.97 6.33c.64-.78 1.08-1.86.96-2.94-.93.04-2.06.62-2.72 1.4-.58.68-1.1 1.78-.96 2.84 1.04.08 2.08-.52 2.72-1.3z'
          },
          android: {
            label: 'Android — Coming Soon',
            sub: 'APK Planned',
            path: 'M17.6 9.48l1.84-3.18a.4.4 0 0 0-.15-.54.39.39 0 0 0-.54.15l-1.88 3.24a11.43 11.43 0 0 0-9.74 0L5.25 5.91a.39.39 0 0 0-.54-.15.4.4 0 0 0-.15.54l1.84 3.18A10.67 10.67 0 0 0 2 18h20a10.67 10.67 0 0 0-4.4-8.52zM7 15.25a1.25 1.25 0 1 1 0-2.5 1.25 1.25 0 0 1 0 2.5zm10 0a1.25 1.25 0 1 1 0-2.5 1.25 1.25 0 0 1 0 2.5z'
          },
          linux: {
            label: 'Linux — Coming Soon',
            sub: 'Planned',
            path: 'M12 2c-1.8 0-3 1.5-3 3.5 0 .9.2 1.8.4 2.6-.7.8-1.6 2-2.1 3.4-.6 1.7-.7 3.3-.2 4.7-.8.4-1.4 1-1.3 1.7.1.9 1.2 1.4 2.6 1.3.7 0 1.4-.1 1.9-.4.5.3 1.1.5 1.7.5s1.2-.2 1.7-.5c.5.3 1.2.4 1.9.4 1.4.1 2.5-.4 2.6-1.3.1-.7-.5-1.3-1.3-1.7.5-1.4.4-3-.2-4.7-.5-1.4-1.4-2.6-2.1-3.4.2-.8.4-1.7.4-2.6C15 3.5 13.8 2 12 2zm-1.1 3.5a.7.7 0 1 1 0 1.4.7.7 0 0 1 0-1.4zm2.2 0a.7.7 0 1 1 0 1.4.7.7 0 0 1 0-1.4zm-1.1 2c.7 0 1.3.4 1.3.8 0 .5-.6.9-1.3.9s-1.3-.4-1.3-.9c0-.4.6-.8 1.3-.8zm0 3.2c1.5 0 2.7 1.8 2.7 4s-1.2 3.3-2.7 3.3-2.7-1.1-2.7-3.3 1.2-4 2.7-4z'
          }
        };

        let detected = null;
        if (ua.includes('android')) detected = OS_PRESETS.android;
        else if (rawPlatform.includes('mac') || ua.includes('macintosh')) detected = OS_PRESETS.mac;
        else if (rawPlatform.includes('linux') || ua.includes('linux')) detected = OS_PRESETS.linux;

        if (detected && dlPrimary && dlIcon && dlLabel && dlSub) {
          dlLabel.textContent = detected.label;
          dlSub.textContent = detected.sub;
          const pathEl = dlIcon.querySelector('path');
          if (pathEl) pathEl.setAttribute('d', detected.path);
          dlPrimary.setAttribute('href', './download.html');
          dlPrimary.classList.add('opacity-75');
        }
      }

      /* -------------------------------------------------------------------
       * INIT ON LOAD (SAFE EVEN IF LOAD EVENT ALREADY FIRED)
       * ------------------------------------------------------------------- */
      let started = false;
      function startEngine() {
        if (started) return;
        started = true;
        resizeCanvas(telCanvas);
        lastFrameTime = performance.now();
        requestAnimationFrame(animate);
      }

      if (document.readyState === 'complete') {
        startEngine();
      } else {
        window.addEventListener('load', startEngine);
      }
    })();
