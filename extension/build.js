const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { execSync } = require('child_process');

const root = __dirname;
const distRoot = path.join(root, 'dist');
const distChromium = path.join(distRoot, 'chromium');
const distChromiumStore = path.join(distRoot, 'chromium-store');
const distFirefox = path.join(distRoot, 'firefox');
const tempDir = path.join(distRoot, 'temp');
const tempSourceDir = path.join(distRoot, 'temp-source');

// Ensure clean dist folders
fs.rmSync(distRoot, { recursive: true, force: true });
fs.mkdirSync(distChromium, { recursive: true });
fs.mkdirSync(distChromiumStore, { recursive: true });
fs.mkdirSync(distFirefox, { recursive: true });
fs.mkdirSync(tempDir, { recursive: true });
fs.mkdirSync(tempSourceDir, { recursive: true });

console.log('[EDM] Transpiling extension scripts with esbuild (minify: false)...');
try {
  let esbuild;
  try {
    esbuild = require('esbuild');
  } catch (_e) {
    esbuild = require('../apps/desktop/node_modules/esbuild');
  }
  esbuild.buildSync({
    entryPoints: [
      path.join(root, 'src', 'background.ts'),
      path.join(root, 'src', 'content.ts'),
      path.join(root, 'src', 'social-buttons.ts'),
      path.join(root, 'src', 'popup.ts'),
      path.join(root, 'src', 'options.ts'),
      path.join(root, 'src', 'yt-main.ts')
    ],
    outdir: tempDir,
    target: 'es2020',
    bundle: true,
    minify: false
  });
  console.log('[EDM] esbuild transpile successful.');
} catch (e) {
  console.error('[EDM] esbuild failed:', e);
  process.exit(1);
}

function copyCommonAssets(targetDir, includeYtMain) {
  const htmlCssAssets = ['popup.html', 'options.html', 'logo.png'];
  for (const file of htmlCssAssets) {
    const srcPath = path.join(root, 'src', file);
    if (fs.existsSync(srcPath)) {
      fs.copyFileSync(srcPath, path.join(targetDir, file));
    }
  }
  const stylesDir = path.join(root, 'src', 'styles');
  if (fs.existsSync(stylesDir)) {
    const parts = fs.readdirSync(stylesDir).filter((f) => f.endsWith('.css')).sort();
    const combined = parts.map((f) => fs.readFileSync(path.join(stylesDir, f), 'utf8')).join('\n');
    fs.writeFileSync(path.join(targetDir, 'popup.css'), combined, 'utf8');
  } else {
    const fallbackCss = path.join(root, 'src', 'popup.css');
    if (fs.existsSync(fallbackCss)) {
      fs.copyFileSync(fallbackCss, path.join(targetDir, 'popup.css'));
    }
  }

  const scripts = ['background.js', 'content.js', 'social-buttons.js', 'popup.js', 'options.js'];
  if (includeYtMain) scripts.push('yt-main.js');
  for (const script of scripts) {
    const builtPath = path.join(tempDir, script);
    if (fs.existsSync(builtPath)) {
      fs.copyFileSync(builtPath, path.join(targetDir, script));
    }
  }

  const iconsSrcDir = path.join(root, 'icons');
  const iconsTargetDir = path.join(targetDir, 'icons');
  if (fs.existsSync(iconsSrcDir)) {
    fs.mkdirSync(iconsTargetDir, { recursive: true });
    for (const iconFile of fs.readdirSync(iconsSrcDir)) {
      fs.copyFileSync(path.join(iconsSrcDir, iconFile), path.join(iconsTargetDir, iconFile));
    }
  }
}

function computeHashes(targetDir, manifestVersion, filesList) {
  const hashes = {
    version: manifestVersion || '0.1.1',
    generated_at: new Date().toISOString(),
    files: {}
  };
  for (const file of filesList) {
    const filePath = path.join(targetDir, file);
    if (fs.existsSync(filePath)) {
      const fileBuf = fs.readFileSync(filePath);
      const hashHex = crypto.createHash('sha256').update(fileBuf).digest('hex');
      hashes.files[file] = `sha256:${hashHex}`;
    }
  }
  const hashesJson = JSON.stringify(hashes, null, 2);
  fs.writeFileSync(path.join(targetDir, 'hashes.json'), hashesJson);
  return hashes;
}

function zipDirectory(sourceDir, outZipPath) {
  if (fs.existsSync(outZipPath)) fs.unlinkSync(outZipPath);
  if (process.platform === 'win32') {
    const psScript = [
      "Add-Type -AssemblyName System.IO.Compression.FileSystem",
      `$src = (Resolve-Path '${sourceDir}').Path`,
      `$zip = [System.IO.Compression.ZipFile]::Open('${outZipPath}', 'Create')`,
      "Get-ChildItem -Path $src -Recurse -File | ForEach-Object {",
      "  $rel = $_.FullName.Substring($src.Length + 1).Replace([char]92, [char]47)",
      "  [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $rel) | Out-Null",
      "}",
      "$zip.Dispose()"
    ].join('; ');
    execSync(`powershell -NoProfile -Command "${psScript}"`, { stdio: 'ignore' });
  } else {
    execSync(`cd "${sourceDir}" && zip -r "${outZipPath}" ./*`, { stdio: 'ignore' });
  }
}

// 1. Chromium unpacked/dev build (dist/chromium)
const chromiumManifest = JSON.parse(fs.readFileSync(path.join(root, 'manifest.chromium.json'), 'utf8'));
fs.writeFileSync(path.join(distChromium, 'manifest.json'), JSON.stringify(chromiumManifest, null, 2));
copyCommonAssets(distChromium, true);

const allChromiumFiles = [
  'manifest.json', 'background.js', 'content.js', 'social-buttons.js', 'popup.html',
  'popup.css', 'popup.js', 'options.html', 'options.js', 'yt-main.js', 'logo.png',
  'icons/icon-16.png', 'icons/icon-32.png', 'icons/icon-48.png', 'icons/icon-128.png'
];
const chromiumHashes = computeHashes(distChromium, chromiumManifest.version, allChromiumFiles);

// Sync unpacked Chromium bundle to extension/ root (and provisioned Windows EDM folders if present)
const syncTargets = [root];
if (process.platform === 'win32') {
  for (const envVar of ['APPDATA', 'LOCALAPPDATA']) {
    const base = process.env[envVar];
    if (base) {
      const candidate = path.join(base, 'EDM', 'extension');
      if (fs.existsSync(candidate)) syncTargets.push(candidate);
    }
  }
}
for (const dir of syncTargets) {
  for (const file of [...allChromiumFiles, 'hashes.json']) {
    const srcFile = path.join(distChromium, file);
    if (fs.existsSync(srcFile)) {
      const destFile = path.join(dir, file);
      fs.mkdirSync(path.dirname(destFile), { recursive: true });
      fs.copyFileSync(srcFile, destFile);
    }
  }
}

// 2. Chromium Web Store & Edge Add-ons store build (strips "key" and yt-main.js / *://*.youtube.com/*)
const storeManifest = JSON.parse(JSON.stringify(chromiumManifest));
delete storeManifest.key;
if (Array.isArray(storeManifest.content_scripts)) {
  storeManifest.content_scripts = storeManifest.content_scripts.filter(
    (cs) => !(Array.isArray(cs.js) && cs.js.includes('yt-main.js')) &&
            !(Array.isArray(cs.matches) && cs.matches.some((m) => m.includes('youtube.com')))
  );
}
if (Array.isArray(storeManifest.web_accessible_resources)) {
  storeManifest.web_accessible_resources = storeManifest.web_accessible_resources.filter(
    (war) => !(Array.isArray(war.resources) && war.resources.includes('yt-main.js')) &&
             !(Array.isArray(war.matches) && war.matches.some((m) => m.includes('youtube.com')))
  );
  if (storeManifest.web_accessible_resources.length === 0) {
    delete storeManifest.web_accessible_resources;
  }
}
fs.writeFileSync(path.join(distChromiumStore, 'manifest.json'), JSON.stringify(storeManifest, null, 2));
copyCommonAssets(distChromiumStore, false);
computeHashes(distChromiumStore, storeManifest.version, allChromiumFiles.filter((f) => f !== 'yt-main.js'));

// 3. Firefox AMO build (dist/firefox)
const firefoxManifest = JSON.parse(fs.readFileSync(path.join(root, 'manifest.firefox.json'), 'utf8'));
fs.writeFileSync(path.join(distFirefox, 'manifest.json'), JSON.stringify(firefoxManifest, null, 2));
copyCommonAssets(distFirefox, false);
computeHashes(distFirefox, firefoxManifest.version, allChromiumFiles.filter((f) => f !== 'yt-main.js'));

// 4. Package Chromium store zip (for Chrome Web Store & Edge Add-ons)
const zipPath = path.join(distRoot, 'edm-extension-chromium.zip');
let packagingFailed = false;
try {
  zipDirectory(distChromiumStore, zipPath);
  if (!fs.existsSync(zipPath)) throw new Error('Expected Chromium zip missing after packaging');
  console.log(`[EDM] Packaged Chromium store zip: ${path.relative(root, zipPath)}`);
} catch (e) {
  packagingFailed = true;
  console.error(`[EDM] Chromium store zip creation failed: ${e.message}`);
}

// 5. Package Firefox XPI (for web-ext sign or AMO upload)
const xpiZipPath = path.join(distRoot, 'edm-firefox.zip');
const xpiDistPath = path.join(distRoot, 'edm-firefox.xpi');
const xpiTargetInFirefox = path.join(distFirefox, 'edm-firefox.xpi');
try {
  if (fs.existsSync(xpiDistPath)) fs.unlinkSync(xpiDistPath);
  if (fs.existsSync(xpiTargetInFirefox)) fs.unlinkSync(xpiTargetInFirefox);

  zipDirectory(distFirefox, xpiZipPath);
  if (fs.existsSync(xpiZipPath)) {
    fs.renameSync(xpiZipPath, xpiDistPath);
  }
  if (!fs.existsSync(xpiDistPath)) throw new Error('Expected Firefox XPI missing after packaging');
  // Do not copy edm-firefox.xpi back into dist/firefox/ (avoids double-bundling during web-ext sign).
  console.log(`[EDM] Packaged Firefox XPI: ${path.relative(root, xpiDistPath)}`);
} catch (e) {
  packagingFailed = true;
  console.error(`[EDM] Firefox XPI creation failed: ${e.message}`);
}

// 6. Package clean Firefox AMO source zip (for AMO reviewers)
const sourceZipPath = path.join(distRoot, 'edm-firefox-source.zip');
try {
  const sourceFiles = [
    'package.json',
    'package-lock.json',
    'tsconfig.json',
    'build.js',
    'manifest.firefox.json',
    'manifest.chromium.json',
    'BUILD.md'
  ];
  for (const file of sourceFiles) {
    const srcPath = path.join(root, file);
    if (fs.existsSync(srcPath)) {
      fs.copyFileSync(srcPath, path.join(tempSourceDir, file));
    }
  }
  fs.cpSync(path.join(root, 'src'), path.join(tempSourceDir, 'src'), { recursive: true });
  if (fs.existsSync(path.join(root, 'icons'))) {
    fs.cpSync(path.join(root, 'icons'), path.join(tempSourceDir, 'icons'), { recursive: true });
  }
  zipDirectory(tempSourceDir, sourceZipPath);
  if (!fs.existsSync(sourceZipPath)) throw new Error('Expected Firefox source zip missing after packaging');
  console.log(`[EDM] Packaged Firefox AMO source zip: ${path.relative(root, sourceZipPath)}`);
} catch (e) {
  packagingFailed = true;
  console.error(`[EDM] Firefox source zip creation failed: ${e.message}`);
}

// Clean up temporary staging directories
fs.rmSync(tempDir, { recursive: true, force: true });
fs.rmSync(distChromiumStore, { recursive: true, force: true });
fs.rmSync(tempSourceDir, { recursive: true, force: true });
if (packagingFailed) {
  console.error('[EDM] Extension packaging failed.');
  process.exit(1);
}
console.log(`[EDM] Extension built successfully! Computed hashes for ${Object.keys(chromiumHashes.files).length} files.`);
