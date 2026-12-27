import test from "node:test";
import assert from "node:assert/strict";

const MAX_WS_FRAME_BYTES = 1024 * 1024; // 1 MiB guard

function parseBridgeFrame(raw) {
  if (typeof raw !== "string") return null;
  if (Buffer.byteLength(raw, "utf8") > MAX_WS_FRAME_BYTES) return null;
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return null;
    if (typeof parsed.type !== "string" || !parsed.type) return null;
    return parsed;
  } catch {
    return null;
  }
}

function nextBackoffMs(attempt, baseMs = 500, capMs = 15000) {
  return Math.min(capMs, baseMs * 2 ** Math.max(0, attempt));
}

test("drops malformed and oversized WebSocket bridge frames", () => {
  assert.equal(parseBridgeFrame("not-json"), null);
  assert.equal(parseBridgeFrame("[]"), null);
  assert.equal(parseBridgeFrame("{}"), null);
  assert.equal(parseBridgeFrame(JSON.stringify({ type: "" })), null);
  assert.equal(parseBridgeFrame("x".repeat(MAX_WS_FRAME_BYTES + 1)), null);
  assert.deepEqual(parseBridgeFrame(JSON.stringify({ type: "ping", id: 1 })), {
    type: "ping",
    id: 1,
  });
});

test("reconnect backoff grows exponentially and caps cleanly", () => {
  assert.equal(nextBackoffMs(0), 500);
  assert.equal(nextBackoffMs(1), 1000);
  assert.equal(nextBackoffMs(2), 2000);
  assert.equal(nextBackoffMs(10), 15000);
});
