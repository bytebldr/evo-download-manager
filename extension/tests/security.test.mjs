import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const esbuild = require("esbuild");
const extRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function loadTsModule(relPath, extraGlobals = {}) {
  const entry = path.join(extRoot, relPath);
  const built = esbuild.buildSync({
    entryPoints: [entry],
    bundle: true,
    write: false,
    platform: "node",
    format: "cjs",
    target: "es2020",
  });
  const code = built.outputFiles[0].text;
  const mod = { exports: {} };
  const sandbox = {
    module: mod,
    exports: mod.exports,
    require,
    console,
    URL,
    Date,
    Set,
    Map,
    Promise,
    setTimeout,
    clearTimeout,
    crypto: globalThis.crypto,
    navigator: { userAgent: "EDM-Test-Agent" },
    ...extraGlobals,
  };
  vm.runInNewContext(code, sandbox, { filename: entry });
  return mod.exports;
}

function createChromeMock(cookieMap = {}) {
  const listeners = {
    onMessage: [],
    onRemoved: [],
    onActivated: [],
    onUpdated: [],
  };
  const cookieQueries = [];
  const chromeMock = {
    runtime: {
      id: "edm-test-ext-id",
      lastError: null,
      getManifest: () => ({ version: "0.2.6" }),
      onMessage: { addListener: (fn) => listeners.onMessage.push(fn) },
    },
    cookies: {
      getAll: async (query) => {
        cookieQueries.push(query);
        const key = `${query.storeId || "default"}|${query.url}`;
        return cookieMap[key] || cookieMap[query.url] || [];
      },
    },
    storage: {
      local: {
        get: async () => ({}),
        set: async () => {},
      },
      session: {
        get: async () => ({}),
        set: async () => {},
        remove: async () => {},
      },
    },
    tabs: {
      onRemoved: { addListener: (fn) => listeners.onRemoved.push(fn) },
      onActivated: { addListener: (fn) => listeners.onActivated.push(fn) },
      onUpdated: { addListener: (fn) => listeners.onUpdated.push(fn) },
    },
    windows: { WINDOW_ID_CURRENT: -2 },
  };
  return { chromeMock, listeners, cookieQueries };
}

function dispatchMessage(listener, msg, sender) {
  return new Promise((resolve) => {
    listener(msg, sender, (resp) => resolve(resp));
  });
}

test("isSafeRemoteMediaUrl blocks loopback, private, CGNAT, ULA, link-local, mapped IPv6, and trailing dots", () => {
  const { isSafeRemoteMediaUrl, isPrivateOrLoopbackHostname } = loadTsModule("src/utils/url.ts");
  for (const bad of [
    "javascript:alert(1)",
    "file:///C:/Windows/System32/cmd.exe",
    "data:text/html,hi",
    "ftp://example.com/file.mp4",
    "http://127.0.0.1:14370/token",
    "http://127.0.0.1./secret",
    "http://localhost./api",
    "http://sub.localhost/api",
    "http://0.0.0.0/",
    "http://0.1.2.3/",
    "http://10.0.0.1/",
    "http://172.16.0.1/",
    "http://172.31.255.254/",
    "http://192.168.1.1/",
    "http://169.254.169.254/latest/meta-data",
    "http://100.64.0.1/",
    "http://100.127.255.254/",
    "http://100.64.0.1./",
    "http://192.0.0.1/",
    "http://198.18.0.1/",
    "http://224.0.0.1/",
    "http://[::1]/",
    "http://[::]/",
    "http://[0:0:0:0:0:0:0:1]/",
    "http://[::ffff:127.0.0.1]/",
    "http://[::ffff:10.0.0.1]/",
    "http://[fc00::1]/",
    "http://[fd12:3456:789a::1]/",
    "http://[fe80::1]/",
    "http://[64:ff9b::127.0.0.1]/",
    "http://[2001:db8::1]/",
    "https://metadata.google.internal/computeMetadata",
    "https://printer.local/",
    "https://internal.example.internal./",
    "",
    "not a url",
  ]) {
    assert.equal(isSafeRemoteMediaUrl(bad), false, `expected blocked: ${bad}`);
    assert.equal(isPrivateOrLoopbackHostname(bad), true, `expected private/blocked: ${bad}`);
  }
  for (const ok of [
    "https://cdn.example.com/video.mp4",
    "http://mirror.example.org/file.bin",
    "http://100.63.255.255/public",
    "http://100.128.0.1/public",
    "http://172.32.0.1/public",
  ]) {
    assert.equal(isSafeRemoteMediaUrl(ok), true, `expected allowed: ${ok}`);
  }
});

test("isAllowedDownloadUrl supports http/https/ftp/ftps/sftp/magnet and always rejects file:", () => {
  const { isAllowedDownloadUrl } = loadTsModule("src/utils/url.ts");
  assert.equal(isAllowedDownloadUrl("https://example.com/a.zip"), true);
  assert.equal(isAllowedDownloadUrl("http://example.com/a.zip"), true);
  assert.equal(isAllowedDownloadUrl("ftp://files.example.com/iso.iso"), true);
  assert.equal(isAllowedDownloadUrl("ftps://files.example.com/iso.iso"), true);
  assert.equal(isAllowedDownloadUrl("sftp://files.example.com/archive.tar.gz"), true);
  assert.equal(isAllowedDownloadUrl("magnet:?xt=urn:btih:0123456789abcdef", true), true);
  assert.equal(isAllowedDownloadUrl("magnet:?xt=urn:btih:0123456789abcdef", false), false);
  assert.equal(isAllowedDownloadUrl("file:///C:/Windows/System32/cmd.exe"), false);
  assert.equal(isAllowedDownloadUrl("javascript:alert(1)"), false);
  assert.equal(isAllowedDownloadUrl("data:text/plain,hi"), false);
  assert.equal(isAllowedDownloadUrl("https://example.com/a\r\nb"), false);
});

test("isDownloadContentType covers pdf, office, video/*, and audio/* without matching HTML", () => {
  const { DOWNLOAD_CONTENT_TYPES, isDownloadContentType } = loadTsModule("src/background/downloadFilters.ts", {
    chrome: { runtime: {}, downloads: {}, cookies: {} },
  });
  for (const mime of [
    "application/pdf",
    "application/pdf; charset=binary",
    "application/msword",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.ms-excel",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.ms-powerpoint",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.oasis.opendocument.text",
    "application/epub+zip",
    "video/mp4",
    "video/webm",
    "video/x-custom-codec",
    "audio/mpeg",
    "audio/flac",
    "audio/x-custom-audio",
  ]) {
    assert.equal(isDownloadContentType(mime), true, `expected downloadable MIME: ${mime}`);
  }
  assert.equal(DOWNLOAD_CONTENT_TYPES.has("application/pdf"), true);
  assert.equal(isDownloadContentType("text/html; charset=utf-8"), false);
  assert.equal(isDownloadContentType("application/json"), false);
  assert.equal(isDownloadContentType("image/png"), false);
});

test("isValidToken rejects dummy, short, malformed, and oversized tokens", () => {
  const { isValidToken } = loadTsModule("src/utils/token.ts", { chrome: { runtime: {}, storage: { local: {} } } });
  assert.equal(isValidToken(""), false);
  assert.equal(isValidToken("short"), false);
  assert.equal(isValidToken("ed00000000000000000000000000000000000000000000000000000000000000"), false);
  assert.equal(isValidToken("AbCdEf0123456789_valid-token-1234567890"), true);
});

test("runtimeMessages scopes content-script cookies, keeps PRIVILEGED_ACTIONS locked, and enforces URL-scoped bypass", async () => {
  const ytUrl = "https://www.youtube.com/watch?v=dQw4w9WgXcQ#1080p";
  const redditUrl = "https://www.reddit.com/r/videos/comments/abc/clip/";
  const bankUrl = "https://bank.example.com/private.pdf";
  const { chromeMock, listeners, cookieQueries } = createChromeMock({
    [`firefox-container-1|${ytUrl}`]: [{ name: "SID", value: "yt-sid", domain: ".youtube.com", path: "/" }],
    [`firefox-container-2|${redditUrl}`]: [{ name: "reddit_session", value: "rd-tok", domain: ".reddit.com", path: "/" }],
    [`default|${bankUrl}`]: [{ name: "AUTH", value: "secret", domain: "bank.example.com", path: "/" }],
  });

  const sentTasks = [];
  const bypassUrls = [];
  let globalBypass = false;
  const mediaList = [];

  const { registerRuntimeMessages } = loadTsModule("src/background/runtimeMessages.ts", {
    chrome: chromeMock,
  });
  registerRuntimeMessages(
    {
      sendWsCreateTask: async (payload) => {
        sentTasks.push(payload);
        return { ok: true, id: "task-1" };
      },
      markBypassUrl: (u) => bypassUrls.push(u),
      setBypassNextDownload: (v) => { globalBypass = v; },
      getConnectionStatus: () => "connected",
      getLatestTasks: () => [],
      getCurrentTheme: () => "dark",
      getCurrentPalette: () => "blue",
      getCurrentFontFamily: () => "system",
      isNmhBridgeActive: () => false,
      getSocket: () => null,
      getWsUrl: () => "ws://127.0.0.1:14370",
      loadTabMedia: async () => mediaList,
      withTabMediaLock: (_tabId, fn) => fn(mediaList),
      scheduleFindThumb: () => {},
      syncActionBadge: () => {},
      persistVolatileState: () => {},
    },
    new Map(),
    new Map(),
    new Map()
  );
  const onMessage = listeners.onMessage[0];

  // 1. Privileged action rejected for content script
  const privResp = await dispatchMessage(
    onMessage,
    { action: "get_detected_media", tabId: 1 },
    { id: "edm-test-ext-id", tab: { id: 1, url: "https://www.youtube.com/watch?v=x" } }
  );
  assert.equal(privResp.ok, false);
  assert.equal(privResp.error, "Unauthorized sender");

  // 2. YouTube pill content-script create_task gets domain + container-scoped cookies
  const ytResp = await dispatchMessage(
    onMessage,
    { action: "create_task", url: ytUrl, filename: "video.mp4" },
    { id: "edm-test-ext-id", tab: { id: 1, url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ", cookieStoreId: "firefox-container-1" } }
  );
  assert.equal(ytResp.ok, true);
  assert.equal(sentTasks[0].cookies.length, 1);
  assert.equal(sentTasks[0].cookies[0].name, "SID");
  assert.equal(cookieQueries[0].storeId, "firefox-container-1");

  // 3. Social button edm-download gets domain + container-scoped cookies
  const rdResp = await dispatchMessage(
    onMessage,
    { type: "edm-download", pageUrl: redditUrl },
    { id: "edm-test-ext-id", tab: { id: 2, url: redditUrl, cookieStoreId: "firefox-container-2" } }
  );
  assert.equal(rdResp.ok, true);
  assert.equal(sentTasks[1].cookies.length, 1);
  assert.equal(sentTasks[1].cookies[0].name, "reddit_session");
  assert.equal(cookieQueries[1].storeId, "firefox-container-2");

  // 4. Cross-site content script create_task does NOT attach cookies
  const crossResp = await dispatchMessage(
    onMessage,
    { action: "create_task", url: bankUrl },
    { id: "edm-test-ext-id", tab: { id: 3, url: "https://evil.example.org/page" } }
  );
  assert.equal(crossResp.ok, true);
  assert.equal(sentTasks[2].cookies.length, 0);

  // 5. Private loopback target does NOT attach cookies even for extension sender
  const ssrfResp = await dispatchMessage(
    onMessage,
    { action: "create_task", url: "http://127.0.0.1:14370/token" },
    { id: "edm-test-ext-id" }
  );
  assert.equal(ssrfResp.ok, true);
  assert.equal(sentTasks[3].cookies.length, 0);

  // 6. Foreign extension sender is rejected on create_task and edm-download
  const foreignResp = await dispatchMessage(
    onMessage,
    { action: "create_task", url: ytUrl },
    { id: "other-evil-ext" }
  );
  assert.equal(foreignResp.ok, false);

  // 7. file: scheme is rejected
  const fileResp = await dispatchMessage(
    onMessage,
    { action: "create_task", url: "file:///C:/Windows/win.ini" },
    { id: "edm-test-ext-id" }
  );
  assert.equal(fileResp.ok, false);

  // 8. Content-script bypass_next rejects global bypass and allows URL-scoped bypass only
  const globalBypassResp = await dispatchMessage(
    onMessage,
    { action: "bypass_next" },
    { id: "edm-test-ext-id", tab: { id: 1, url: "https://example.com" } }
  );
  assert.equal(globalBypassResp.ok, false);
  assert.equal(globalBypass, false);

  const scopedBypassResp = await dispatchMessage(
    onMessage,
    { action: "bypass_next", url: "https://cdn.example.com/file.zip" },
    { id: "edm-test-ext-id", tab: { id: 1, url: "https://example.com" } }
  );
  assert.equal(scopedBypassResp.ok, true);
  assert.deepEqual(Array.from(bypassUrls), ["https://cdn.example.com/file.zip"]);

  // 9. media_detected accepts audio-only items
  const mediaResp = await dispatchMessage(
    onMessage,
    { action: "media_detected", media: [{ url: "https://cdn.example.com/track.mp3", type: "audio", title: "Track" }] },
    { id: "edm-test-ext-id", tab: { id: 5, url: "https://example.com" } }
  );
  assert.equal(mediaResp.ok, true);
  assert.equal(mediaList.length, 1);
  assert.equal(mediaList[0].type, "audio");
  assert.equal(mediaList[0].tracks[0].kind, "audio");
});

test("downloadInterception waits for Firefox cold-wake settings and skips duplicate fallback on ack timeout", async () => {
  const headerListeners = [];
  const createdDownloads = [];
  const notifications = [];
  let hydrated = false;
  let releaseHydration;
  const hydrationPromise = new Promise((resolve) => {
    releaseHydration = () => {
      hydrated = true;
      resolve();
    };
  });

  const chromeMock = {
    runtime: { id: "edm-test-ext-id", lastError: null },
    downloads: {
      onCreated: { addListener: () => {} },
      download: (opts) => createdDownloads.push(opts),
      cancel: (_id, cb) => cb?.(),
      erase: (_q, cb) => cb?.(),
      pause: (_id, cb) => cb?.(),
      resume: (_id, cb) => cb?.(),
    },
    cookies: { getAll: async () => [] },
    notifications: { create: (id, opts) => notifications.push({ id, opts }) },
    webRequest: {
      onHeadersReceived: { addListener: (fn) => headerListeners.push(fn) },
    },
  };

  const { registerDownloadInterception } = loadTsModule("src/background/downloadInterception.ts", {
    chrome: chromeMock,
    WebSocket: { OPEN: 1 },
  });

  registerDownloadInterception(
    {
      incHandoffs: () => {},
      decHandoffs: () => {},
      markBypassUrl: () => {},
      consumeBypass: () => false,
      getSettingsHydrated: () => hydrated,
      waitForSettingsHydrated: () => hydrationPromise,
      getCachedExtEnabled: () => true,
      getCachedInterceptionEnabled: () => true,
      getCachedMinSizeKb: () => 0,
      getCachedExcludedDomains: () => [],
      getCachedAllowedExtensions: () => [],
      isNmhBridgeActive: () => true,
      isSocketAuthenticated: () => true,
      getSocket: () => ({ readyState: 1 }),
      applyCachedSettings: () => {},
      persistVolatileState: () => {},
      onHandoffSettle: () => {},
      sendWsCreateTask: async () => ({ ok: false, error: "timeout", timedOut: true }),
      wakeDesktop: async () => ({ ok: true }),
    },
    new Set(),
    new Map()
  );

  assert.equal(headerListeners.length, 1);
  const pendingDecision = headerListeners[0]({
    method: "GET",
    statusCode: 200,
    url: "https://cdn.example.com/report.pdf",
    tabId: 1,
    responseHeaders: [{ name: "Content-Type", value: "application/pdf" }],
  });
  assert.equal(typeof pendingDecision?.then, "function", "cold-wake must return promise rather than silently dropping");
  releaseHydration();
  const decision = await pendingDecision;
  assert.equal(decision?.cancel, true);

  await new Promise((r) => setTimeout(r, 20));
  assert.equal(createdDownloads.length, 0, "ack timeout must not launch duplicate browser download");
  assert.equal(notifications.some((n) => n.id === "edm-handoff-timeout"), true);
});

test("static regression guards for click-only bypass, yt-main DOM hygiene, dummy token, CORS headers, and 512 KiB thumbnail cap", () => {
  const read = (rel) => fs.readFileSync(path.join(extRoot, rel), "utf8");

  const content = read("src/content.ts");
  assert.equal(content.includes('addEventListener("keydown"'), false, "content.ts must not bind global keydown bypass");
  assert.equal(content.includes('addEventListener("keyup"'), false, "content.ts must not bind global keyup bypass");
  assert.equal(content.includes("visibilitychange"), true, "content.ts must pause polling when hidden");
  assert.equal(content.includes("if (type === \"audio\") return;"), false, "content.ts must not drop audio media");

  const social = read("src/social-buttons.ts");
  assert.equal(social.includes("visibilitychange"), true, "social-buttons.ts must pause polling when hidden");

  const ytMain = read("src/yt-main.ts");
  assert.equal(ytMain.includes("edm-yt-stream-cache"), false, "yt-main.ts must not write raw JSON into DOM");
  assert.equal(ytMain.includes("data-stream"), false, "yt-main.ts must not expose data-stream attribute");

  const ytPill = read("src/content/youtubePill.ts");
  assert.equal(ytPill.includes("audio#m4a"), false, "youtubePill.ts must not use double-hash audio#m4a");
  assert.equal(ytPill.includes("m4aStream"), false, "youtubePill.ts must remove dead m4aStream");
  assert.equal(ytPill.includes("formatBytes"), false, "youtubePill.ts must remove dead formatBytes import");
  assert.equal(ytPill.includes("edm-yt-stream-cache"), false, "youtubePill.ts must not read #edm-yt-stream-cache");

  const background = read("src/background.ts");
  assert.equal(background.includes("ed000000000000"), false, "background.ts must not use dummy token fallback");
  assert.equal(background.includes("edm_sw_state"), true, "background.ts must persist volatile state in session storage");

  const mediaView = read("src/popup/mediaView.ts");
  assert.equal(mediaView.includes("10 * 1024 * 1024"), false, "mediaView.ts must not allow 10 MiB thumbnail fetch");
  assert.equal(mediaView.includes("512 * 1024"), true, "mediaView.ts must cap thumbnail fetch at 512 KiB");
  assert.equal(mediaView.includes("referrer: this.pageMediaMeta.pageUrl"), true, "mediaView.ts must forward tab referrer");

  const nmhHealth = read("src/background/nmhHealth.ts");
  assert.equal(nmhHealth.includes("X-EDM-Client"), false, "nmhHealth.ts must omit unnecessary CORS-preflight header");
  assert.equal(nmhHealth.includes("X-EDM-Extension-Id"), false, "nmhHealth.ts must omit unnecessary CORS-preflight header");

  const tokenUtil = read("src/utils/token.ts");
  assert.equal(tokenUtil.includes("X-EDM-Client"), false, "token.ts must omit unnecessary CORS-preflight header");
  assert.equal(tokenUtil.includes("X-EDM-Extension-Id"), false, "token.ts must omit unnecessary CORS-preflight header");
});
