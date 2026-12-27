export function detectCurrentBrowser(): string {
  const ua = navigator.userAgent;
  if (ua.includes("Edg/")) return "edge";
  if (ua.includes("Firefox/")) return "firefox";
  if ((navigator as any).brave && typeof (navigator as any).brave.isBrave === "function") return "brave";
  return "chrome";
}


export function mapNmhStateToWs(state: string): string {
  switch (state) {
    case "downloading":
    case "probing":
    case "verifying":
      return "downloading";
    case "paused":
      return "paused";
    case "completed":
      return "completed";
    case "failed":
    case "cancelled":
    case "link_expired":
    case "needs_attention":
      return "failed";
    default:
      return "queued";
  }
}

export const ACTIVE_TASK_STATUSES = new Set(["downloading", "probing", "connecting", "allocating", "queued", "finishing"]);

export function hasActiveTasks(tasks: Array<{ status: string }>): boolean {
  return tasks.some((t) => ACTIVE_TASK_STATUSES.has(t.status));
}

