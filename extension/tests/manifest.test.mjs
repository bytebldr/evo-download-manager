import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const extRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

test("extension manifests share consistent semver and MV3 fields", () => {
  const base = JSON.parse(fs.readFileSync(path.join(extRoot, "manifest.json"), "utf8"));
  const pkg = JSON.parse(fs.readFileSync(path.join(extRoot, "package.json"), "utf8"));
  const chromium = JSON.parse(fs.readFileSync(path.join(extRoot, "manifest.chromium.json"), "utf8"));
  const firefox = JSON.parse(fs.readFileSync(path.join(extRoot, "manifest.firefox.json"), "utf8"));

  assert.match(base.version, /^\d+\.\d+\.\d+$/);
  assert.equal(pkg.version, base.version);
  assert.equal(chromium.version, base.version);
  assert.equal(firefox.version, base.version);
  assert.equal(chromium.manifest_version, 3);
  assert.equal(firefox.manifest_version, 3);
  assert.ok(Array.isArray(base.permissions) && base.permissions.includes("downloads"));

  const chromiumSocial = chromium.content_scripts.find((cs) => Array.isArray(cs.js) && cs.js.includes("social-buttons.js"));
  const firefoxSocial = firefox.content_scripts.find((cs) => Array.isArray(cs.js) && cs.js.includes("social-buttons.js"));
  assert.ok(chromiumSocial, "chromium manifest must register social-buttons.js");
  assert.ok(firefoxSocial, "firefox manifest must register social-buttons.js");
  assert.ok(fs.existsSync(path.join(extRoot, "social-buttons.js")), "built social-buttons.js must exist");
});
