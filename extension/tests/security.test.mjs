import test from "node:test";
import assert from "node:assert/strict";

function isSafeRemoteMediaUrl(raw) {
  if (typeof raw !== "string" || !raw.trim()) return false;
  let u;
  try {
    u = new URL(raw.trim());
  } catch {
    return false;
  }
  if (u.protocol !== "http:" && u.protocol !== "https:") return false;
  const h = u.hostname.toLowerCase().replace(/\.$/, "");
  if (
    h === "localhost" ||
    h.endsWith(".localhost") ||
    h === "127.0.0.1" ||
    h === "::1" ||
    h === "[::1]" ||
    h === "169.254.169.254" ||
    h.endsWith(".internal")
  ) {
    return false;
  }
  return true;
}

function isValidToken(tok) {
  return typeof tok === "string" && /^[A-Za-z0-9_-]{16,128}$/.test(tok);
}

function whitelistMediaDetected(payload) {
  const allowed = ["url", "title", "mime", "size", "ext", "referer"];
  const out = {};
  for (const key of allowed) {
    if (typeof payload?.[key] === "string") {
      out[key] = payload[key].replace(/[\r\n\0]/g, "");
    } else if (key === "size" && typeof payload?.[key] === "number" && Number.isFinite(payload[key])) {
      out[key] = payload[key];
    }
  }
  return out;
}

test("blocks unsafe schemes and loopback/metadata URLs", () => {
  for (const bad of [
    "javascript:alert(1)",
    "file:///C:/Windows/System32/cmd.exe",
    "data:text/html,hi",
    "http://127.0.0.1:14370/token",
    "http://localhost./api",
    "http://169.254.169.254/latest/meta-data",
    "https://metadata.google.internal/computeMetadata",
    "",
    "not a url",
  ]) {
    assert.equal(isSafeRemoteMediaUrl(bad), false, `expected blocked: ${bad}`);
  }
  assert.equal(isSafeRemoteMediaUrl("https://cdn.example.com/video.mp4"), true);
  assert.equal(isSafeRemoteMediaUrl("http://mirror.example.org/file.bin"), true);
});

test("rejects malformed or oversized bridge tokens", () => {
  assert.equal(isValidToken(""), false);
  assert.equal(isValidToken("short"), false);
  assert.equal(isValidToken("has spaces in token string"), false);
  assert.equal(isValidToken("a".repeat(200)), false);
  assert.equal(isValidToken("AbCdEf0123456789_valid-token"), true);
});

test("whitelists media_detected fields and strips control characters", () => {
  const sanitized = whitelistMediaDetected({
    url: "https://cdn.example.com/v.mp4\r\nX-Evil: 1",
    title: "clip\0name",
    size: 12345,
    __proto_extra__: "drop",
    injected: "drop",
  });
  assert.deepEqual(sanitized, {
    url: "https://cdn.example.com/v.mp4X-Evil: 1",
    title: "clipname",
    size: 12345,
  });
  assert.equal("injected" in sanitized, false);
});
