(function () {
  const MAX_BYTES = 2899102924; // 2.70 GB exact scale (matches index.html)
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const offsetEl = document.getElementById('nav-byte-offset');
  const pctEl = document.getElementById('nav-byte-pct');
  const segEls = Array.from(document.querySelectorAll('[data-nav-seg]'));
  if (!offsetEl || !pctEl || segEls.length === 0) return;

  let targetRatio = 0;
  let lerpedRatio = 0;
  let rafId = null;

  function scheduleRender() {
    if (rafId === null) {
      rafId = requestAnimationFrame(render);
    }
  }

  function readTarget() {
    const docHeight = document.documentElement.scrollHeight - window.innerHeight;
    targetRatio = docHeight > 0 ? Math.min(1, Math.max(0, window.scrollY / docHeight)) : 0;
    scheduleRender();
  }

  function render() {
    rafId = null;
    lerpedRatio += (targetRatio - lerpedRatio) * (reducedMotion ? 1 : 0.12);
    const settled = Math.abs(targetRatio - lerpedRatio) < 0.0002;
    if (settled) lerpedRatio = targetRatio;

    const curBytes = Math.floor(lerpedRatio * MAX_BYTES);
    offsetEl.textContent = '0x' + curBytes.toString(16).toUpperCase().padStart(8, '0');
    pctEl.textContent = `${(lerpedRatio * 100).toFixed(1)}% · ${(lerpedRatio * 2.7).toFixed(2)} GB / 2.70 GB`;

    // Parallel staggered fill matching index.html
    segEls.forEach((seg, idx) => {
      const localFill = Math.min(1, Math.max(0, (lerpedRatio * 1.15) - idx * 0.03)) * 100;
      seg.style.width = `${localFill}%`;
    });

    if (!settled) {
      scheduleRender();
    }
  }

  window.addEventListener('scroll', readTarget, { passive: true });
  window.addEventListener('resize', readTarget, { passive: true });
  readTarget();
  lerpedRatio = targetRatio;
  scheduleRender();
})();
