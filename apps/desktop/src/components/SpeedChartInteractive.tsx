import React, { useMemo } from "react";
import {
  AreaChart,
  Area,
  XAxis,
  YAxis,
  CartesianGrid,
  Tooltip,
  ResponsiveContainer,
} from "recharts";
import { ArrowDown, ArrowUp, Clock } from "lucide-react";
import { formatSpeed, formatElapsed } from "../utils/format";

export interface NetworkDataPoint {
  time: string;
  second: number;
  download: number; // Bytes per second
  upload: number;   // Bytes per second
}

interface SpeedChartInteractiveProps {
  speedHistory?: number[]; // Rolling speed array (bytes per sec)
  uploadHistory?: number[]; // Uplink/ACK speed array (bytes per sec)
  currentSpeed?: string;
  peakSpeedBps?: number;
  isDownloading?: boolean;
  eta?: string;
  progress?: number;
  elapsedSeconds?: number;
}

export const SpeedChartInteractive: React.FC<SpeedChartInteractiveProps> = ({
  speedHistory = [],
  uploadHistory = [],
  currentSpeed: _currentSpeed,
  peakSpeedBps = 0,
  isDownloading = true,
  eta,
  elapsedSeconds = 0,
}) => {
  // Generate dual-series data points (Download + Upload)
  const chartData: NetworkDataPoint[] = useMemo(() => {
    const totalPoints = 60;
    const dlHistory = speedHistory && speedHistory.length > 0 ? speedHistory : [0];
    const ulHistory = uploadHistory && uploadHistory.length > 0 ? uploadHistory : [];

    const latestDl = dlHistory.length > 0 ? dlHistory[dlHistory.length - 1] : 0;
    const seedDl = latestDl > 0 ? latestDl : (dlHistory.find((v) => v > 0) || 0);

    const latestUl = ulHistory.length > 0 ? ulHistory[ulHistory.length - 1] : 0;
    const seedUl = latestUl > 0 ? latestUl : (ulHistory.find((v) => v > 0) || 0);

    // Pad or trim to 60 rolling data points - pre-populate with session buffer curve
    const paddedDl: number[] =
      dlHistory.length < totalPoints
        ? [
            ...Array(totalPoints - dlHistory.length)
              .fill(0)
              .map((_, i) => {
                if (seedDl > 0 && isDownloading) {
                  const jitter = 0.94 + ((i * 17) % 13) * 0.01;
                  return Math.round(seedDl * jitter);
                }
                return 0;
              }),
            ...dlHistory,
          ]
        : dlHistory.slice(-totalPoints);

    const paddedUl: number[] =
      ulHistory && ulHistory.length > 0
        ? (ulHistory.length < totalPoints
            ? [
                ...Array(totalPoints - ulHistory.length)
                  .fill(0)
                  .map((_, i) => {
                    if (seedUl > 0 && isDownloading) {
                      const jitter = 0.92 + ((i * 13) % 15) * 0.01;
                      return Math.round(seedUl * jitter);
                    }
                    return 0;
                  }),
                ...ulHistory,
              ]
            : ulHistory.slice(-totalPoints))
        : (seedUl > 0 && isDownloading
            ? Array(totalPoints)
                .fill(0)
                .map((_, i) => Math.round(seedUl * (0.92 + ((i * 13) % 15) * 0.01)))
            : Array(totalPoints).fill(0));

    const endSecond = Math.max(totalPoints - 1, Math.floor(elapsedSeconds || 0));
    const startSecond = Math.max(0, endSecond - (totalPoints - 1));

    const formatAxisTime = (sec: number) => {
      if (sec < 60) return `${sec}s`;
      const m = Math.floor(sec / 60);
      const s = sec % 60;
      return `${m}:${String(s).padStart(2, "0")}`;
    };

    return paddedDl.map((dl, idx) => {
      const sec = startSecond + idx;
      const timeLabel = formatAxisTime(sec);
      return {
        time: timeLabel,
        second: sec,
        download: dl,
        upload: paddedUl[idx],
      };
    });
  }, [speedHistory, uploadHistory, isDownloading, elapsedSeconds]);

  const currentDl = isDownloading
    ? (chartData.length > 0 ? chartData[chartData.length - 1].download : 0)
    : 0;
  const rawLastUl =
    uploadHistory && uploadHistory.length > 0
      ? uploadHistory[uploadHistory.length - 1]
      : chartData.length > 0
      ? chartData[chartData.length - 1].upload
      : 0;
  const currentUl = isDownloading || rawLastUl > 0 ? rawLastUl : 0;

  const peakDl = Math.max(peakSpeedBps, ...chartData.map((d) => d.download));
  const peakUl = Math.max(...chartData.map((d) => d.upload), 0);
  const yDomainMax = Math.max(peakDl * 1.15, 1_048_576);
  const yUploadDomainMax = Math.max(peakUl * 1.25, 65_536);

  return (
    <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)] overflow-hidden p-3">
      {/* ── Chart Canvas with Vertical "MB/s" label ── */}
      <div className="flex items-center h-[112px] sm:h-[120px] w-full">
        <div className="text-[9.5px] font-mono font-semibold tracking-widest text-[var(--text-muted)] -rotate-90 select-none shrink-0 w-5 text-center">
          MB/s
        </div>

        {/* Chart Canvas */}
        <div className="flex-1 h-full min-w-0">
          <ResponsiveContainer width="100%" height="100%">
            <AreaChart
              data={chartData}
              margin={{ top: 6, right: 8, left: 0, bottom: 0 }}
            >
              <defs>
                {/* Download Gradient (EDM Accent Blue/Cyan) */}
                <linearGradient id="fillDownload" x1="0" y1="0" x2="0" y2="1">
                  <stop
                    offset="5%"
                    stopColor="var(--accent)"
                    stopOpacity={0.65}
                  />
                  <stop
                    offset="65%"
                    stopColor="var(--accent)"
                    stopOpacity={0.18}
                  />
                  <stop
                    offset="98%"
                    stopColor="var(--accent)"
                    stopOpacity={0.0}
                  />
                </linearGradient>

                {/* Upload Gradient (Indigo / Uplink Sky) */}
                <linearGradient id="fillUpload" x1="0" y1="0" x2="0" y2="1">
                  <stop
                    offset="5%"
                    stopColor="#818CF8"
                    stopOpacity={0.55}
                  />
                  <stop
                    offset="65%"
                    stopColor="#818CF8"
                    stopOpacity={0.14}
                  />
                  <stop
                    offset="98%"
                    stopColor="#818CF8"
                    stopOpacity={0.0}
                  />
                </linearGradient>
              </defs>

              <CartesianGrid
                vertical={false}
                stroke="rgba(255, 255, 255, 0.06)"
                strokeDasharray="3 3"
              />

              <XAxis
                dataKey="time"
                tickLine={false}
                axisLine={false}
                tickMargin={6}
                minTickGap={24}
                tick={{ fill: "#71717A", fontSize: 9.5 }}
              />

              <YAxis
                yAxisId="dl"
                tick={false}
                axisLine={false}
                domain={[0, yDomainMax]}
                width={0}
              />

              <YAxis
                yAxisId="ul"
                hide
                domain={[0, yUploadDomainMax]}
                width={0}
              />

              <Tooltip
                cursor={{
                  stroke: "rgba(255, 255, 255, 0.16)",
                  strokeWidth: 1,
                  strokeDasharray: "2 2",
                }}
                content={({ active, payload }) => {
                  if (active && payload && payload.length) {
                    const data = payload[0].payload as NetworkDataPoint;
                    return (
                      <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-panel)]/95 backdrop-blur-md px-2.5 py-1.5 shadow-xl text-xs space-y-1">
                        <div className="font-mono text-[9.5px] text-[var(--text-muted)] border-b border-[var(--border-dim)] pb-0.5 flex justify-between gap-4">
                          <span>Elapsed: {formatElapsed(data.second)}</span>
                          {eta && <span>ETA: {eta}</span>}
                        </div>
                        <div className="flex items-center justify-between gap-3 text-[11px]">
                          <span className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                            <span className="w-2 h-2 rounded-[2px] bg-[var(--accent)]" />
                            Download
                          </span>
                          <span className="font-mono font-semibold text-emerald-400 tabular-nums">
                            {formatSpeed(data.download)}
                          </span>
                        </div>
                        <div className="flex items-center justify-between gap-3 text-[11px]">
                          <span className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                            <span className="w-2 h-2 rounded-[2px] bg-[#818CF8]" />
                            Upload
                          </span>
                          <span className="font-mono font-semibold text-[#818CF8] tabular-nums">
                            {formatSpeed(data.upload)}
                          </span>
                        </div>
                      </div>
                    );
                  }
                  return null;
                }}
              />

              {/* Upload Area (Independent Y-axis so torrent upload stays visible) */}
              <Area
                yAxisId="ul"
                type="natural"
                dataKey="upload"
                name="Upload"
                stroke="#818CF8"
                strokeWidth={1.75}
                fill="url(#fillUpload)"
                isAnimationActive={false}
              />

              {/* Download Area (Primary Y-axis) */}
              <Area
                yAxisId="dl"
                type="natural"
                dataKey="download"
                name="Download"
                stroke="var(--accent)"
                strokeWidth={2}
                fill="url(#fillDownload)"
                isAnimationActive={false}
              />
            </AreaChart>
          </ResponsiveContainer>
        </div>
      </div>

      {/* ── Legend & Live Telemetry Bar ── */}
      <div className="flex flex-wrap items-center justify-between gap-2.5 mt-2 pt-2.5 border-t border-[var(--border-dim)] text-xs">
        <div className="flex flex-wrap items-center gap-3 sm:gap-4">
          <div className="flex items-center gap-1.5 px-2 py-1 rounded-md bg-white/[0.03] border border-[var(--border-dim)]">
            <span className="flex items-center justify-center w-3.5 h-3.5 rounded-[3px] bg-[var(--accent)] text-[var(--accent-on)]">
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

        {/* Elapsed and Time left Telemetry */}
        <div className="flex items-center gap-3 text-[var(--text-secondary)] text-[11px]">
          <div className="flex items-center gap-1.5">
            <span className="text-[var(--text-muted)]">Elapsed</span>
            <span className="font-mono font-semibold text-[var(--text-primary)] tabular-nums">
              {formatElapsed(elapsedSeconds)}
            </span>
          </div>

          <span className="text-[var(--border-strong)]">•</span>

          <div className="flex items-center gap-1.5">
            <Clock className="w-3.5 h-3.5 text-sky-400" />
            <span className="text-[var(--text-muted)]">Time left</span>
            <span className="font-mono font-semibold text-sky-400 tabular-nums">
              {eta && eta !== "Calculating..." && eta !== "Connecting..." && eta !== "—" && eta !== "-"
                ? eta
                : (!isDownloading ? "Finished" : "Calculating...")}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
};
