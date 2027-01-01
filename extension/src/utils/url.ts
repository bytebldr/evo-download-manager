const KNOWN_DOMAIN_ALIASES: Record<string, string> = {
  "twitter.com": "x.com",
  "twimg.com": "x.com",
  "fb.com": "facebook.com",
  "fbcdn.net": "facebook.com",
  "cdninstagram.com": "instagram.com",
  "redd.it": "reddit.com",
  "youtu.be": "youtube.com",
};

const MULTI_PART_PUBLIC_SUFFIXES = new Set([
  "co.uk",
  "org.uk",
  "gov.uk",
  "ac.uk",
  "com.au",
  "net.au",
  "org.au",
  "co.nz",
  "co.jp",
  "ne.jp",
  "or.jp",
  "co.in",
  "net.in",
  "org.in",
  "com.br",
  "com.mx",
  "co.za",
  "com.cn",
  "com.hk",
  "com.sg",
  "com.tw",
]);

function normalizeHost(hostname: string): string {
  return hostname.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.+$/, "");
}

export function isPrivateOrLoopbackHostname(rawUrl: string): boolean {
  if (typeof rawUrl !== "string" || !rawUrl.trim() || /[\x00-\x1f\x7f]/.test(rawUrl)) {
    return true;
  }
  try {
    const u = new URL(rawUrl.trim());
    if (u.protocol !== "http:" && u.protocol !== "https:") return true;
    const h = normalizeHost(u.hostname);
    if (!h) return true;
    if (
      h === "localhost" ||
      h.endsWith(".localhost") ||
      h.endsWith(".local") ||
      h.endsWith(".internal") ||
      h === "metadata.google.internal" ||
      h === "metadata.goog" ||
      h === "0:0:0:0:0:0:0:1" ||
      h === "0:0:0:0:0:0:0:0" ||
      /^::/.test(h) ||
      /^f[cd][0-9a-f]{0,2}:/i.test(h) ||
      /^fe[89ab][0-9a-f]?:/i.test(h) ||
      /^64:ff9b:/i.test(h) ||
      /^100::/i.test(h) ||
      /^2001:db8:/i.test(h) ||
      /^0\./.test(h) ||
      /^127\./.test(h) ||
      /^10\./.test(h) ||
      /^172\.(1[6-9]|2\d|3[01])\./.test(h) ||
      /^192\.168\./.test(h) ||
      /^169\.254\./.test(h) ||
      /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(h) ||
      /^192\.0\.0\./.test(h) ||
      /^198\.1[89]\./.test(h) ||
      /^(22[4-9]|23\d|24\d|25[0-5])\./.test(h)
    ) {
      return true;
    }
    return false;
  } catch {
    return true;
  }
}

export function isSafeRemoteMediaUrl(rawUrl: string): boolean {
  return !isPrivateOrLoopbackHostname(rawUrl);
}

export function isAllowedDownloadUrl(rawUrl: string, allowMagnet = true): boolean {
  if (typeof rawUrl !== "string") return false;
  const trimmed = rawUrl.trim();
  if (!trimmed || /[\x00-\x1f\x7f]/.test(trimmed)) return false;
  try {
    const u = new URL(trimmed);
    const proto = u.protocol.toLowerCase();
    if (allowMagnet && proto === "magnet:") return true;
    return (
      proto === "http:" ||
      proto === "https:" ||
      proto === "ftp:" ||
      proto === "ftps:" ||
      proto === "sftp:"
    );
  } catch {
    return false;
  }
}

function getRegistrableSite(hostname: string): string {
  const h = normalizeHost(hostname);
  if (!h) return "";
  if (KNOWN_DOMAIN_ALIASES[h]) return KNOWN_DOMAIN_ALIASES[h];
  const parts = h.split(".").filter(Boolean);
  if (parts.length <= 2) return h;
  const lastTwo = parts.slice(-2).join(".");
  if (KNOWN_DOMAIN_ALIASES[lastTwo]) return KNOWN_DOMAIN_ALIASES[lastTwo];
  if (MULTI_PART_PUBLIC_SUFFIXES.has(lastTwo) && parts.length >= 3) {
    return parts.slice(-3).join(".");
  }
  return lastTwo;
}

export function isSameSiteOrKnownAlias(targetUrl: string, senderTabUrl?: string): boolean {
  if (!senderTabUrl) return false;
  try {
    const target = new URL(targetUrl);
    const tab = new URL(senderTabUrl);
    if (target.protocol !== "http:" && target.protocol !== "https:") return false;
    if (tab.protocol !== "http:" && tab.protocol !== "https:") return false;
    const tSite = getRegistrableSite(target.hostname);
    const sSite = getRegistrableSite(tab.hostname);
    return Boolean(tSite && sSite && tSite === sSite);
  } catch {
    return false;
  }
}

export function shouldAttachCookies(
  targetUrl: string,
  isExtensionSender: boolean,
  senderTabUrl?: string
): boolean {
  if (!isSafeRemoteMediaUrl(targetUrl)) return false;
  if (isExtensionSender) return true;
  return isSameSiteOrKnownAlias(targetUrl, senderTabUrl);
}
