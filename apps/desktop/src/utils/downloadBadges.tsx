import { Archive, CheckCircle2, Clock, FileCode, FileText, Film, Image, Music, Pause, RotateCcw, X } from "lucide-react";
export const getCategoryIcon = (category: string) => {
  switch (category.toLowerCase()) {
    case "video":
      return <Film className="w-4 h-4 text-purple-400" />;
    case "music":
    case "audio":
      return <Music className="w-4 h-4 text-amber-400" />;
    case "compressed":
    case "archives":
      return <Archive className="w-4 h-4 text-orange-400" />;
    case "documents":
      return <FileText className="w-4 h-4 text-emerald-400" />;
    case "pictures":
    case "images":
      return <Image className="w-4 h-4 text-cyan-400" />;
    case "programs":
    default:
      return <FileCode className="w-4 h-4 text-[var(--accent)]" />;
  }
};

export const getStatusBadge = (state: string, errorMsg?: string | null) => {
  switch (state) {
    case "downloading":
      return (
        <span
          className="inline-flex items-center justify-center w-5 h-5"
          title="Downloading"
        >
          <span className="w-2.5 h-2.5 rounded-full bg-[var(--accent)] animate-pulse shadow-[0_0_8px_var(--accent-glow)]" />
        </span>
      );
    case "completed":
      return (
        <span className="inline-flex items-center justify-center w-5 h-5 text-emerald-400" title="Completed">
          <CheckCircle2 className="w-4 h-4" />
        </span>
      );
    case "paused":
      return (
        <span className="inline-flex items-center justify-center w-5 h-5 text-amber-400" title="Paused">
          <Pause className="w-4 h-4" />
        </span>
      );
    case "failed":
      if (errorMsg?.toLowerCase().includes("expire") || errorMsg?.includes("401") || errorMsg?.includes("403") || errorMsg?.includes("410")) {
        return (
          <span className="inline-flex items-center justify-center w-5 h-5 text-amber-400" title="Download Link Expired - Click Refresh">
            <RotateCcw className="w-4 h-4" />
          </span>
        );
      }
      return (
        <span className="inline-flex items-center justify-center w-5 h-5 text-rose-400" title={errorMsg || "Download Failed"}>
          <X className="w-4 h-4" />
        </span>
      );
    case "link_expired":
      return (
        <span className="inline-flex items-center justify-center w-5 h-5 text-amber-400" title="Download Link Expired - Click Refresh">
          <RotateCcw className="w-4 h-4" />
        </span>
      );
    default:
      return (
        <span className="inline-flex items-center justify-center w-5 h-5 text-zinc-400" title="Queued">
          <Clock className="w-4 h-4" />
        </span>
      );
  }
};
