import React, { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Clock } from "lucide-react";
import { formatSpeed, formatElapsed } from "../../utils/format";
import { generateSpeedSvgPath } from "./telemetryStore";

export interface NetworkDataPoint {
  time: string;
  second: number;
  download: number;
  upload: number;
}

interface SpeedChartProps {
  speedHistory?: number[];
  uploadHistory?: number[];
  currentSpeed?: string;
  peakSpeedBps?: number;
  isDownloading?: boolean;
  state?: "downloading" | "paused" | "queued" | "completed" | "failed";
  eta?: string;
  progress?: number;
  elapsedSeconds?: number;
}

function formatAxisTime(sec: number): string {
  if (sec < 60) return `${sec}s`;
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

export const SpeedChart: React.FC<SpeedChartProps> = ({
  speedHistory = [],
  uploadHistory = [],
  currentSpeed: _currentSpeed,
  peakSpeedBps = 0,
  isDownloading = true,
  state,
  eta,
  elapsedSeconds = 0,
}) => {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);

  const hasRealHistory = useMemo(
    () =>
      speedHistory.some((v) => v > 0) ||
      uploadHistory.some((v) => v > 0) ||
      peakSpeedBps > 0,
    [speedHistory, uploadHistory, peakSpeedBps]
  );

  // Strictly real recorded samples — zero synthetic jitter padding.
  const chartData: NetworkDataPoint[] = useMemo(() => {
    const dlSamples = speedHistory.slice(-60);
    const ulSamples = uploadHistory.slice(-60);
    const count = Math.max(dlSamples.length, ulSamples.length);
    if (count === 0) return [];

    const endSecond = Math.max(count - 1, Math.floor(elapsedSeconds || 0));
    const startSecond = Math.max(0, endSecond - (count - 1));
    const dlOffset = count - dlSamples.length;
    const ulOffset = count - ulSamples.length;

    return Array.from({ length: count }, (_, idx) => {
      const sec = startSecond + idx;
      return {
        time: formatAxisTime(sec),
        second: sec,
        download: idx >= dlOffset ? dlSamples[idx - dlOffset] : 0,
        upload: idx >= ulOffset ? ulSamples[idx - ulOffset] : 0,
      };
    });
  }, [speedHistory, uploadHistory, elapsedSeconds]);

  const peakDl = Math.max(peakSpeedBps, ...speedHistory, 0);
  const peakUl = Math.max(...uploadHistory, 0);
  // Floor at 64 KiB/s so slow downloads still display a readable curve.
  const dlScaleMax = Math.max(peakDl * 1.15, 65_536);
  const ulScaleMax = Math.max(peakUl * 1.25, 16_384);

  const dlPaths = useMemo(
    () => generateSpeedSvgPath(chartData.map((d) => d.download), dlScaleMax),
    [chartData, dlScaleMax]
  );
  const ulPaths = useMemo(
    () => generateSpeedSvgPath(chartData.map((d) => d.upload), ulScaleMax),
    [chartData, ulScaleMax]
  );

  const currentDl = isDownloading && chartData.length > 0 ? chartData[chartData.length - 1].download : 0;
  const currentUl =
    isDownloading && uploadHistory.length > 0 ? uploadHistory[uploadHistory.length - 1] : 0;

  const hovered = hoverIdx !== null && chartData[hoverIdx] ? chartData[hoverIdx] : null;
  const hoverPct =
    hovered && chartData.length > 1 && hoverIdx !== null
      ? (hoverIdx / (chartData.length - 1)) * 100
      : 50;

  const handleMouseMove = (e: React.MouseEvent<HTMLDivElement>) => {
    if (chartData.length === 0) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
    const idx = chartData.length === 1 ? 0 : Math.round(ratio * (chartData.length - 1));
    setHoverIdx(idx);
  };

  const axisLabels = useMemo(() => {
    if (chartData.length === 0) return [];
    if (chartData.length === 1) return [chartData[0].time];
    const mid = Math.floor((chartData.length - 1) / 2);
    return [chartData[0].time, chartData[mid].time, chartData[chartData.length - 1].time];
  }, [chartData]);

  return (
    <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)] overflow-hidden p-3">
      {/* Chart Canvas with Vertical "MB/s" label */}
      <div className="flex items-center h-[112px] sm:h-[120px] w-full">
        <div className="text-[9.5px] font-mono font-semibold tracking-widest text-[var(--text-muted)] -rotate-90 select-none shrink-0 w-5 text-center">
          MB/s
        </div>

        <div className="flex-1 h-full min-w-0 flex flex-col">
          {!isDownloading && !hasRealHistory ? (
            <div className="h-full w-full flex items-center justify-center rounded-lg border border-dashed border-[var(--border-dim)] text-xs text-[var(--text-muted)]">
              No speed history recorded for this download
            </div>
          ) : (
            <>
              <div
                className="flex-1 relative min-h-0 cursor-crosshair"
                onMouseMove={handleMouseMove}
                onMouseLeave={() => setHoverIdx(null)}
              >
                <svg
                  viewBox="0 0 100 40"
                  preserveAspectRatio="none"
                  className="w-full h-full block overflow-hidden"
                  role="img"
                  aria-label="Download and upload speed history chart"
                >
                  <defs>
                    <linearGradient id="fillDownload" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="#10B981" stopOpacity={0.35} />
                      <stop offset="70%" stopColor="#10B981" stopOpacity={0.08} />
                      <stop offset="100%" stopColor="#10B981" stopOpacity={0.0} />
                    </linearGradient>

                    <linearGradient id="fillUpload" x1="0" y1="0" x2="0" y2="1">
                      <stop offset="5%" stopColor="#818CF8" stopOpacity={0.3} />
                      <stop offset="70%" stopColor="#818CF8" stopOpacity={0.06} />
                      <stop offset="100%" stopColor="#818CF8" stopOpacity={0.0} />
                    </linearGradient>
                  </defs>

                  {[11, 22, 33].map((y) => (
                    <line
                      key={y}
                      x1="0"
                      y1={y}
                      x2="100"
                      y2={y}
                      stroke="rgba(255, 255, 255, 0.06)"
                      strokeDasharray="1.5 1.5"
                      strokeWidth="0.3"
                      vectorEffect="non-scaling-stroke"
                    />
                  ))}

                  {chartData.length > 0 && (
                    <>
                      {peakUl > 0 && (
                        <path d={ulPaths.areaPath} fill="url(#fillUpload)" />
                      )}
                      <path
                        d={ulPaths.linePath}
                        fill="none"
                        stroke="#818CF8"
                        strokeOpacity={peakUl > 0 ? 1 : 0.45}
                        strokeWidth={peakUl > 0 ? 1.5 : 1}
                        vectorEffect="non-scaling-stroke"
                      />
                      {peakDl > 0 && (
                        <path d={dlPaths.areaPath} fill="url(#fillDownload)" />
                      )}
                      <path
                        d={dlPaths.linePath}
                        fill="none"
                        stroke="#10B981"
                        strokeWidth={2}
                        vectorEffect="non-scaling-stroke"
                      />
                    </>
                  )}
                </svg>

                {hovered && (
                  <>
                    <div
                      className="pointer-events-none absolute top-0 bottom-0 border-l border-dashed border-white/25"
                      style={{ left: `${hoverPct}%` }}
                    />
                    <div
                      className="pointer-events-none absolute top-1 z-10 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-panel)]/95 backdrop-blur-md px-2.5 py-1.5 shadow-xl text-xs space-y-1 whitespace-nowrap"
                      style={{
                        left: hoverPct > 65 ? undefined : `${Math.min(68, hoverPct + 2)}%`,
                        right: hoverPct > 65 ? `${Math.max(2, 100 - hoverPct + 2)}%` : undefined,
                      }}
                    >
                      <div className="font-mono text-[9.5px] text-[var(--text-muted)] border-b border-[var(--border-dim)] pb-0.5 flex justify-between gap-4">
                        <span>Elapsed: {formatElapsed(hovered.second)}</span>
                        {eta && <span>ETA: {eta}</span>}
                      </div>
                      <div className="flex items-center justify-between gap-3 text-[11px]">
                        <span className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                          <span className="w-2 h-2 rounded-[2px] bg-[#10B981]" />
                          Download
                        </span>
                        <span className="font-mono font-semibold text-emerald-400 tabular-nums">
                          {formatSpeed(hovered.download)}
                        </span>
                      </div>
                      <div className="flex items-center justify-between gap-3 text-[11px]">
                        <span className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                          <span className="w-2 h-2 rounded-[2px] bg-[#818CF8]" />
                          Upload
                        </span>
                        <span className="font-mono font-semibold text-[#818CF8] tabular-nums">
                          {formatSpeed(hovered.upload)}
                        </span>
                      </div>
                    </div>
                  </>
                )}
              </div>

              {axisLabels.length > 0 && (
                <div className="flex justify-between items-center text-[9.5px] text-[#71717A] font-mono tabular-nums pt-1 px-0.5">
                  {axisLabels.map((lbl, idx) => (
                    <span key={`${lbl}-${idx}`}>{lbl}</span>
                  ))}
                </div>
              )}
            </>
          )}
        </div>
      </div>

      {/* Legend & Live Telemetry Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2.5 mt-2 pt-2.5 border-t border-[var(--border-dim)] text-xs">
        <div className="flex flex-wrap items-center gap-3 sm:gap-4">
          <div className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-white/[0.03] border border-[var(--border-dim)]">
            <span className="flex items-center justify-center w-3.5 h-3.5 rounded-[3px] bg-[#10B981] text-white">
              <ArrowDown className="w-2.5 h-2.5 stroke-[2.5]" />
            </span>
            <span className="text-[var(--text-secondary)] font-medium text-[11px]">Download</span>
            <span className="font-mono font-semibold text-emerald-400 tabular-nums text-[11px]">
              {formatSpeed(currentDl)}
            </span>
            <span className="text-[10px] text-[var(--text-muted)] font-mono tabular-nums">
              · {formatSpeed(peakDl)} peak
            </span>
          </div>

          <div className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-white/[0.03] border border-[var(--border-dim)]">
            <span className="flex items-center justify-center w-3.5 h-3.5 rounded-[3px] bg-[#818CF8] text-white">
              <ArrowUp className="w-2.5 h-2.5 stroke-[2.5]" />
            </span>
            <span className="text-[var(--text-secondary)] font-medium text-[11px]">Upload</span>
            <span className="font-mono font-semibold text-[#818CF8] tabular-nums text-[11px]">
              {formatSpeed(currentUl)}
            </span>
            <span className="text-[10px] text-[var(--text-muted)] font-mono tabular-nums">
              · {formatSpeed(peakUl)} peak
            </span>
          </div>
        </div>

        <div className="flex items-center gap-3 text-[var(--text-secondary)] text-[11px]">
          <div className="flex items-center gap-1.5">
            <span className="text-[var(--text-muted)]">Elapsed</span>
            <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
              {elapsedSeconds > 0 ? formatElapsed(elapsedSeconds) : "—"}
            </span>
          </div>

          <span className="text-[var(--border-strong)]">•</span>

          <div className="flex items-center gap-1.5">
            <Clock className="w-3.5 h-3.5 text-sky-400" />
            <span className="text-[var(--text-muted)]">Time left</span>
            <span className="font-mono font-semibold text-sky-400 tabular-nums">
              {eta && eta !== "Calculating..." && eta !== "Connecting..." && eta !== "—" && eta !== "-"
                ? eta
                : state === "completed"
                ? "Finished"
                : state === "paused"
                ? "Paused"
                : state === "queued"
                ? "Queued"
                : state === "failed"
                ? "Stopped"
                : !isDownloading
                ? "Finished"
                : "Calculating..."}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
};
