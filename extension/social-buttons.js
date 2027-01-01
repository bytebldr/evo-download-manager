"use strict";
(() => {
  // src/social-buttons.ts
  (() => {
    const TAG = "edm-dl";
    const rawHost = location.hostname.replace(/^www\./, "").toLowerCase();
    const host = rawHost === "twitter.com" || rawHost.endsWith(".x.com") ? "x.com" : rawHost.endsWith(".reddit.com") ? "reddit.com" : rawHost.endsWith(".instagram.com") ? "instagram.com" : rawHost.endsWith(".facebook.com") || rawHost === "fb.com" ? "facebook.com" : rawHost;
    const abs = (u) => {
      if (!u) return null;
      try {
        return new URL(u, location.origin).href;
      } catch {
        return null;
      }
    };
    const link = (root, sel) => abs(root?.querySelector(sel)?.getAttribute("href"));
    function deepFind(root, sel) {
      if (!root) return null;
      const hit = root.querySelector(sel);
      if (hit) return hit;
      const nodes = root.querySelectorAll("*");
      for (let i = 0; i < nodes.length; i++) {
        const sr = nodes[i].shadowRoot;
        if (sr) {
          const found = deepFind(sr, sel);
          if (found) return found;
        }
      }
      return null;
    }
    function childOf(row, el) {
      while (el && el.parentElement !== row) el = el.parentElement;
      return el;
    }
    function makeButton(getUrl) {
      const wrap = document.createElement(TAG);
      wrap.style.cssText = "display:inline-flex;align-items:center;align-self:center;flex:0 0 auto;margin:0 4px;";
      const shadow = wrap.attachShadow({ mode: "open" });
      shadow.innerHTML = `
      <style>
        button{all:unset;box-sizing:border-box;cursor:pointer;width:32px;height:32px;border-radius:50%;
          display:flex;align-items:center;justify-content:center;color:#8b98a5}
        button:hover{background:rgba(29,155,240,.15);color:#1d9bf0}
        button:focus-visible{outline:2px solid #1d9bf0}
        button.ok{color:#22c55e} button.err{color:#ef4444}
      </style>
      <button title="Download with EDM" aria-label="Download with EDM">
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor"
             stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M12 3v12m-5-5 5 5 5-5M5 21h14"/>
        </svg>
      </button>`;
      const btn = shadow.querySelector("button");
      for (const type of ["pointerdown", "mousedown", "mouseup"]) {
        wrap.addEventListener(type, (e) => e.stopPropagation());
      }
      wrap.addEventListener("click", async (e) => {
        e.preventDefault();
        e.stopPropagation();
        let ok = false;
        try {
          const pageUrl = getUrl();
          if (pageUrl) {
            const res = await chrome.runtime.sendMessage({ type: "edm-download", pageUrl, site: host });
            ok = !!res?.ok;
          }
        } catch (err) {
          console.warn("[EDM]", err);
        }
        btn.className = ok ? "ok" : "err";
        setTimeout(() => btn.className = "", 2e3);
      });
      return wrap;
    }
    const has = (parent) => Boolean(parent && Array.from(parent.children).some((c) => c.tagName.toLowerCase() === TAG));
    const sites = {
      "reddit.com"() {
        for (const post of document.querySelectorAll("shreddit-post")) {
          const sel = '[slot="share-button"], shreddit-post-share-button, slot[name="share-button"]';
          const share = deepFind(post, sel) || deepFind(post.shadowRoot, sel);
          if (!share || !share.parentNode || has(share.parentNode)) continue;
          const btn = makeButton(() => abs(post.getAttribute("permalink")) || location.href);
          const slot = share.tagName !== "SLOT" && share.getAttribute("slot");
          if (slot) btn.setAttribute("slot", slot);
          share.after(btn);
        }
      },
      "x.com"() {
        const marks = '[data-testid="bookmark"], [data-testid="removeBookmark"]';
        for (const mark of document.querySelectorAll(marks)) {
          const row = mark.closest('[role="group"]');
          if (!row || has(row)) continue;
          const grok = row.querySelector('[aria-label*="Grok" i]');
          const anchor = childOf(row, grok || mark);
          if (!anchor) continue;
          const post = row.closest("article");
          anchor.before(
            makeButton(() => {
              const time = post?.querySelector('a[href*="/status/"] time');
              const url = abs(time?.closest("a")?.getAttribute("href"));
              return url || (location.pathname.includes("/status/") ? location.href : null);
            })
          );
        }
      },
      "instagram.com"() {
        const like = 'svg[aria-label="Like"], svg[aria-label="Unlike"]';
        for (const icon of document.querySelectorAll('svg[aria-label="Save"], svg[aria-label="Remove"]')) {
          let cell = icon.closest('[role="button"], button') || icon.parentElement;
          let depth = 0;
          while (cell && cell.parentElement && !cell.parentElement.querySelector(like) && depth++ < 6) {
            cell = cell.parentElement;
          }
          if (!cell || !cell.parentElement?.querySelector(like) || has(cell)) continue;
          cell.style.display = "flex";
          cell.style.flexDirection = "row";
          cell.style.alignItems = "center";
          const post = cell.closest("article");
          cell.prepend(
            makeButton(() => {
              const url = link(post, 'a[href*="/p/"], a[href*="/reel/"]');
              return url || (/\/(p|reel)\//.test(location.pathname) ? location.href : null);
            })
          );
        }
      },
      "facebook.com"() {
        const sel = '[data-ad-rendering-role="share_button"], [role="button"][aria-label^="Send this to friends"]';
        for (const mark of document.querySelectorAll(sel)) {
          let cell = mark.closest('[role="button"]') || mark;
          while (cell && cell.parentElement && cell.parentElement.querySelectorAll('[role="button"]').length < 2) {
            cell = cell.parentElement;
          }
          const row = cell?.parentElement;
          if (!cell || !row || has(row)) continue;
          const post = row.closest('[aria-posinset], [role="article"], [role="dialog"]');
          cell.after(
            makeButton(() => {
              const url = link(post, 'a[href*="/videos/"], a[href*="/reel/"], a[href*="/posts/"], a[href*="/watch/?v="]');
              return url || (location.pathname !== "/" ? location.href : null);
            })
          );
        }
      }
    };
    const inject = sites[host];
    if (!inject) return;
    let enabled = true;
    let pending = false;
    function schedule() {
      if (!enabled || pending || document.visibilityState !== "visible") return;
      pending = true;
      setTimeout(() => {
        pending = false;
        if (!enabled || document.visibilityState !== "visible") return;
        try {
          inject();
        } catch (err) {
          console.warn("[EDM] inject failed", err);
        }
      }, 250);
    }
    let pollTimer = null;
    function startPolling() {
      if (pollTimer || !enabled || document.visibilityState !== "visible") return;
      pollTimer = setInterval(() => {
        if (!enabled || document.visibilityState !== "visible") {
          stopPolling();
          return;
        }
        schedule();
      }, 1500);
    }
    function stopPolling() {
      if (pollTimer) {
        clearInterval(pollTimer);
        pollTimer = null;
      }
    }
    try {
      chrome.storage.local.get(["edm_extension_enabled"], (res) => {
        enabled = res?.edm_extension_enabled !== false;
        if (!enabled) {
          stopPolling();
          document.querySelectorAll(TAG).forEach((el) => el.remove());
        } else {
          schedule();
          startPolling();
        }
      });
      chrome.storage.onChanged.addListener((changes, area) => {
        if (area === "local" && changes.edm_extension_enabled) {
          enabled = changes.edm_extension_enabled.newValue !== false;
          if (!enabled) {
            stopPolling();
            document.querySelectorAll(TAG).forEach((el) => el.remove());
          } else {
            schedule();
            startPolling();
          }
        }
      });
    } catch {
    }
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible" && enabled) {
        schedule();
        startPolling();
      } else {
        stopPolling();
      }
    });
    window.addEventListener("pagehide", stopPolling);
    window.addEventListener("pageshow", () => {
      if (document.visibilityState === "visible" && enabled) startPolling();
    });
    new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
    startPolling();
    schedule();
  })();
})();
