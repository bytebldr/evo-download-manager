import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, "..");

const args = process.argv.slice(2);
const isCheck = args.includes("--check");

let target = "app";
const targetIdx = args.indexOf("--target");
if (targetIdx !== -1 && args[targetIdx + 1]) {
  target = args[targetIdx + 1].toLowerCase();
}
if (!["app", "extension", "all"].includes(target)) {
  console.error(`Invalid --target "${target}". Expected: app, extension, or all.`);
  process.exit(1);
}

const positionalVersion = args.find(
  (a, idx) => !a.startsWith("--") && (targetIdx === -1 || idx !== targetIdx + 1)
);

const tauriConfPath = path.join(rootDir, "apps", "desktop", "src-tauri", "tauri.conf.json");
const tauriConf = JSON.parse(fs.readFileSync(tauriConfPath, "utf-8"));
const extManifestPath = path.join(rootDir, "extension", "manifest.json");
const extManifest = JSON.parse(fs.readFileSync(extManifestPath, "utf-8"));

const checkJson = (filePath, name, expected) => {
  if (!fs.existsSync(filePath)) return false;
  const data = JSON.parse(fs.readFileSync(filePath, "utf-8"));
  if (data.version !== expected) {
    console.error(`  ✗ ${name} mismatch: expected ${expected}, found ${data.version}`);
    return true;
  }
  console.log(`  ✓ ${name} matches (${expected})`);
  return false;
};

if (isCheck) {
  const appVer = tauriConf.version;
  const extVer = extManifest.version;
  console.log(`[bump-version] Checking independent version parity (app: v${appVer}, extension: v${extVer})...`);
  let hasMismatch = false;

  const cargoTomlPath = path.join(rootDir, "Cargo.toml");
  const cargoToml = fs.readFileSync(cargoTomlPath, "utf-8");
  const cargoMatch = cargoToml.match(/\[workspace\.package\][\s\S]*?version\s*=\s*"([^"]+)"/);
  if (!cargoMatch || cargoMatch[1] !== appVer) {
    console.error(`  ✗ Cargo.toml mismatch: expected ${appVer}, found ${cargoMatch ? cargoMatch[1] : "none"}`);
    hasMismatch = true;
  } else {
    console.log(`  ✓ Cargo.toml matches (${appVer})`);
  }

  const desktopCargoPath = path.join(rootDir, "apps", "desktop", "src-tauri", "Cargo.toml");
  const desktopCargo = fs.readFileSync(desktopCargoPath, "utf-8");
  if (!desktopCargo.includes("version.workspace = true")) {
    console.error(`  ✗ apps/desktop/src-tauri/Cargo.toml must have version.workspace = true`);
    hasMismatch = true;
  } else {
    console.log(`  ✓ apps/desktop/src-tauri/Cargo.toml inherits workspace version`);
  }

  hasMismatch = checkJson(path.join(rootDir, "apps", "desktop", "package.json"), "apps/desktop/package.json", appVer) || hasMismatch;
  hasMismatch = checkJson(path.join(rootDir, "extension", "package.json"), "extension/package.json", extVer) || hasMismatch;
  hasMismatch = checkJson(extManifestPath, "extension/manifest.json", extVer) || hasMismatch;
  hasMismatch = checkJson(path.join(rootDir, "extension", "manifest.chromium.json"), "extension/manifest.chromium.json", extVer) || hasMismatch;
  hasMismatch = checkJson(path.join(rootDir, "extension", "manifest.firefox.json"), "extension/manifest.firefox.json", extVer) || hasMismatch;

  if (hasMismatch) {
    console.error(`[bump-version] Version parity check FAILED!`);
    process.exit(1);
  }
  console.log(`[bump-version] App (v${appVer}) and Extension (v${extVer}) versions are in sync.`);
  process.exit(0);
}

const updateJsonVersion = (filePath, label, version) => {
  if (!fs.existsSync(filePath)) return;
  const data = JSON.parse(fs.readFileSync(filePath, "utf-8"));
  data.version = version;
  fs.writeFileSync(filePath, JSON.stringify(data, null, 2) + "\n", "utf-8");
  console.log(`  ✓ Updated ${label}`);
};

if (target === "app" || target === "all") {
  const appVer = (positionalVersion || tauriConf.version).replace(/^v/, "");
  if (!/^\d+\.\d+\.\d+/.test(appVer)) {
    console.error(`Invalid app version format: ${appVer}. Expected semver (e.g. 0.1.6)`);
    process.exit(1);
  }
  console.log(`[bump-version] Syncing APP version to: ${appVer}`);

  tauriConf.version = appVer;
  if (tauriConf.app?.windows?.[0]?.title) {
    tauriConf.app.windows[0].title = `EDM — Evo Download Manager v${appVer}`;
  }
  fs.writeFileSync(tauriConfPath, JSON.stringify(tauriConf, null, 2) + "\n", "utf-8");
  console.log(`  ✓ Updated apps/desktop/src-tauri/tauri.conf.json`);

  const cargoTomlPath = path.join(rootDir, "Cargo.toml");
  let cargoToml = fs.readFileSync(cargoTomlPath, "utf-8");
  cargoToml = cargoToml.replace(
    /(\[workspace\.package\][\s\S]*?version\s*=\s*")[^"]+(")/,
    `$1${appVer}$2`
  );
  fs.writeFileSync(cargoTomlPath, cargoToml, "utf-8");
  console.log(`  ✓ Updated Cargo.toml`);

  const desktopCargoPath = path.join(rootDir, "apps", "desktop", "src-tauri", "Cargo.toml");
  let desktopCargo = fs.readFileSync(desktopCargoPath, "utf-8");
  if (!desktopCargo.includes("version.workspace = true")) {
    desktopCargo = desktopCargo.replace(/version\s*=\s*"[^"]+"/, "version.workspace = true");
    fs.writeFileSync(desktopCargoPath, desktopCargo, "utf-8");
    console.log(`  ✓ Enforced version.workspace = true in apps/desktop/src-tauri/Cargo.toml`);
  }

  updateJsonVersion(path.join(rootDir, "apps", "desktop", "package.json"), "apps/desktop/package.json", appVer);

  const hooksNshPath = path.join(rootDir, "apps", "desktop", "src-tauri", "windows", "hooks.nsh");
  if (fs.existsSync(hooksNshPath)) {
    let hooksNsh = fs.readFileSync(hooksNshPath, "utf-8");
    hooksNsh = hooksNsh.replace(
      /(WriteRegStr HKCU "Software\\EDM" "Version" ")[^"]+(")/,
      `$1${appVer}$2`
    );
    fs.writeFileSync(hooksNshPath, hooksNsh, "utf-8");
    console.log(`  ✓ Updated apps/desktop/src-tauri/windows/hooks.nsh`);
  }
}

if (target === "extension" || target === "all") {
  const extVer = (positionalVersion || extManifest.version).replace(/^(ext-)?v/, "");
  if (!/^\d+\.\d+\.\d+/.test(extVer)) {
    console.error(`Invalid extension version format: ${extVer}. Expected semver (e.g. 0.1.5)`);
    process.exit(1);
  }
  console.log(`[bump-version] Syncing EXTENSION version to: ${extVer}`);
  updateJsonVersion(path.join(rootDir, "extension", "package.json"), "extension/package.json", extVer);
  updateJsonVersion(path.join(rootDir, "extension", "manifest.chromium.json"), "extension/manifest.chromium.json", extVer);
  updateJsonVersion(path.join(rootDir, "extension", "manifest.firefox.json"), "extension/manifest.firefox.json", extVer);
  updateJsonVersion(extManifestPath, "extension/manifest.json", extVer);
}

console.log(`[bump-version] Version synchronization complete.`);
