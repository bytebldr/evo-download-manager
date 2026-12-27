let cachedOffIconImageData: Record<number, ImageData> | null = null;

export async function getOffIconImageData(): Promise<Record<number, ImageData> | null> {
  if (cachedOffIconImageData) return cachedOffIconImageData;
  if (typeof OffscreenCanvas === "undefined" || typeof createImageBitmap === "undefined") {
    return null;
  }
  try {
    const out: Record<number, ImageData> = {};
    for (const size of [16, 32, 48] as const) {
      const resp = await fetch(chrome.runtime.getURL(`icons/icon-${size}.png`));
      const bitmap = await createImageBitmap(await resp.blob());
      const canvas = new OffscreenCanvas(size, size);
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.drawImage(bitmap, 0, 0, size, size);

      // Draw a crisp red status dot in the top-right corner instead of covering the icon with "OFF".
      const r = Math.max(3, Math.round(size * 0.22));
      const ring = Math.max(1, Math.round(size * 0.06));
      const cx = size - r - Math.max(0, Math.floor(ring * 0.5));
      const cy = r + Math.max(0, Math.floor(ring * 0.5));

      ctx.beginPath();
      ctx.arc(cx, cy, r + ring, 0, Math.PI * 2);
      ctx.fillStyle = "#0F172A";
      ctx.fill();

      ctx.beginPath();
      ctx.arc(cx, cy, r, 0, Math.PI * 2);
      ctx.fillStyle = "#EF4444";
      ctx.fill();

      out[size] = ctx.getImageData(0, 0, size, size);
    }
    cachedOffIconImageData = out;
    return out;
  } catch {
    return null;
  }
}

const DEFAULT_ICON_PATHS = { 16: "logo.png", 32: "logo.png", 48: "logo.png", 128: "logo.png" };

export function syncExtensionPowerBadge(
  enabled: boolean,
  onEnabled?: () => void,
  isStillEnabled?: () => boolean
) {
  try {
    if (enabled) {
      chrome.action.setIcon({ path: DEFAULT_ICON_PATHS });
      onEnabled?.();
      return;
    }
    // Always clear any text badge so only the corner dot indicates OFF.
    chrome.action.setBadgeText({ text: "" });
    getOffIconImageData().then((imageData) => {
      if (isStillEnabled?.()) return;
      if (imageData) {
        chrome.action.setIcon({ imageData });
      }
    });
  } catch {}
}
