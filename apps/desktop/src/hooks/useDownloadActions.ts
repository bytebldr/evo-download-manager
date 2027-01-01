import React from "react";
import {
  DEFAULT_MAX_CONNECTIONS,
  inferCategoryFromExtension,
  resolveCategoryDestination,
} from "../config/constants";
import { saveSettings, EdmSettings } from "../types/settings";
import {
  tauriCancelDownload,
  tauriCheckDuplicateDownload,
  tauriDeleteDownload,
  tauriOpenFile,
  tauriPauseDownload,
  tauriResumeDownload,
  tauriSaveSettings,
  tauriStartDownload,
} from "../services/tauriBridge";
import type { DownloadItem, WorkerInfo } from "../App";
import type { TorrentPowerConfig } from "../features/torrent-options";
import { removePersistedTelemetryEntry } from "../features/download-status";

interface UseDownloadActionsParams {
  downloads: DownloadItem[];
  setDownloads: React.Dispatch<React.SetStateAction<DownloadItem[]>>;
  selectedIds: string[];
  setSelectedIds: React.Dispatch<React.SetStateAction<string[]>>;
  selectedDownload: DownloadItem | null;
  setSelectedDownload: React.Dispatch<React.SetStateAction<DownloadItem | null>>;
  settings: EdmSettings;
  setSettings: React.Dispatch<React.SetStateAction<EdmSettings>>;
  setIsAddModalOpen: React.Dispatch<React.SetStateAction<boolean>>;
  deleteModalTarget: { id: string; name: string } | null;
  setDeleteModalTarget: React.Dispatch<React.SetStateAction<{ id: string; name: string } | null>>;
  deleteModalDontAsk: boolean;
  setDeleteModalDontAsk: React.Dispatch<React.SetStateAction<boolean>>;
  telemetrySmoothingRef: React.MutableRefObject<Map<string, any>>;
  notifiedCompletedIdsRef: React.MutableRefObject<Set<string>>;
}

export function useDownloadActions({
  downloads,
  setDownloads,
  selectedIds,
  setSelectedIds,
  selectedDownload,
  setSelectedDownload,
  settings,
  setSettings,
  setIsAddModalOpen,
  deleteModalTarget,
  setDeleteModalTarget,
  deleteModalDontAsk,
  setDeleteModalDontAsk,
  telemetrySmoothingRef,
  notifiedCompletedIdsRef,
}: UseDownloadActionsParams) {
  const resumeSelected = () => {
    if (selectedIds.length === 0) return;
    selectedIds.forEach((id) => {
      const item = downloads.find((d) => d.id === id);
      if (item && (item.state === "paused" || item.state === "queued" || item.state === "failed")) {
        tauriResumeDownload(id);
      }
    });
    setDownloads((prev) =>
      prev.map((d) =>
        selectedIds.includes(d.id) && (d.state === "paused" || d.state === "queued" || d.state === "failed")
          ? { ...d, state: "downloading", eta: "Connecting..." }
          : d
      )
    );
  };

  const pauseSelected = () => {
    if (selectedIds.length === 0) return;
    selectedIds.forEach((id) => {
      const item = downloads.find((d) => d.id === id);
      if (item && item.state === "downloading") {
        tauriPauseDownload(id);
      }
    });
    setDownloads((prev) =>
      prev.map((d) =>
        selectedIds.includes(d.id) && d.state === "downloading"
          ? { ...d, state: "paused", speed: "0 B/s", eta: "Paused", connections: 0 }
          : d
      )
    );
  };

  const stopSelected = () => {
    if (selectedIds.length === 0) return;
    selectedIds.forEach((id) => {
      const item = downloads.find((d) => d.id === id);
      if (item && item.state === "downloading") {
        tauriCancelDownload(id);
      }
    });
    setDownloads((prev) =>
      prev.map((d) =>
        selectedIds.includes(d.id) && d.state === "downloading"
          ? { ...d, state: "paused", speed: "0 B/s", eta: "Paused", connections: 0 }
          : d
      )
    );
  };

  const handleAddDownload = async (
    customUrl?: string,
    customFilename?: string,
    customCategory?: string,
    customConns?: number,
    customSaveDir?: string,
    selectedFiles?: number[],
    queueOnly?: boolean,
    scheduleQueueId?: string,
    torrentPower?: TorrentPowerConfig
  ) => {
    const targetUrl = customUrl || "";
    if (!targetUrl.trim()) return;
    const isYouTubeUrl = targetUrl.includes("youtube.com") || targetUrl.includes("youtu.be");
    let initialName = (customFilename && customFilename.trim()) || targetUrl.split("/").pop()?.split("?")[0] || "download.bin";
    if (isYouTubeUrl && (!customFilename || !customFilename.trim() || initialName === "watch" || initialName === "watch.mp4")) {
      initialName = "";
    }
    const name = initialName ? initialName.replace(/[\\/:*?"<>|]/g, "_") : (isYouTubeUrl ? "YouTube_Video.mp4" : "download.bin");
    const ext = name.split(".").pop()?.toLowerCase() || "";
    const categoryName = inferCategoryFromExtension(ext, settings.categories);

    let hostname = "source.net";
    try {
      hostname = new URL(targetUrl.startsWith("http") ? targetUrl : `https://${targetUrl}`).hostname;
    } catch {
      hostname = "download.net";
    }

    const dupCheck = await tauriCheckDuplicateDownload(targetUrl, name, 0);
    if (dupCheck.is_duplicate) {
      const proceed = confirm(
        `Duplicate Download Detected:\n${dupCheck.existing_filename ? `File already exists as ${dupCheck.existing_filename} (${dupCheck.existing_state})` : "This download already exists in tasks."}\n\nDo you still wish to add it again?`
      );
      if (!proceed) return;
    }

    const isSingleStream =
      customConns === 1 ||
      (customConns === undefined &&
        (settings.downloads.segmentedDownloads === "disabled" ||
          (settings.downloads.autoAdaptiveStreams === false &&
            settings.downloads.maxConnectionsPerFile === 1)));
    const ceilingConns = isSingleStream
      ? 1
      : customConns && customConns > 0
      ? customConns
      : settings.downloads.maxConnectionsPerFile || DEFAULT_MAX_CONNECTIONS;
    const initialConns = isSingleStream ? 1 : Math.min(4, ceilingConns);
    const backendMaxConnections =
      customConns !== undefined
        ? customConns
        : settings.downloads.segmentedDownloads === "disabled"
        ? 1
        : settings.downloads.autoAdaptiveStreams !== false
        ? 0
        : settings.downloads.maxConnectionsPerFile;
    const finalCategory = (customCategory && customCategory !== "auto") ? (customCategory as DownloadItem["category"]) : categoryName;

    let targetDir = (customSaveDir && customSaveDir.trim()) || "";
    if (!targetDir || targetDir === settings.downloads.defaultDirectory) {
      targetDir = resolveCategoryDestination(settings, finalCategory);
    }
    if (!targetDir) {
      targetDir = settings.downloads.defaultDirectory;
    }

    const backendRes = await tauriStartDownload({
      url: targetUrl,
      filename: name,
      saveDir: targetDir,
      maxConnections: backendMaxConnections,
      selectedFiles,
      queueOnly,
      queueId: scheduleQueueId,
      torrentPower,
    });

    const isQueued = backendRes?.status === "queued";
    const realTotal = 0;

    const initialWorkers: WorkerInfo[] = isQueued
      ? []
      : Array.from({ length: initialConns }).map((_, idx) => {
          const chunkBytes = Math.floor(realTotal / initialConns);
          const start = idx * chunkBytes;
          const end = idx === initialConns - 1 ? realTotal : (idx + 1) * chunkBytes;
          return {
            idx: idx + 1,
            start,
            end,
            pos: start,
            speed: "0 B/s",
            status: "Connecting socket...",
          };
        });

    const newItem: DownloadItem = {
      id: backendRes.id || Date.now().toString(),
      name,
      category: finalCategory,
      sizeTotal: realTotal,
      sizeDone: 0,
      speed: "0 B/s",
      speedBps: 0,
      eta: isQueued ? "Queued" : "Connecting...",
      connections: isQueued ? 0 : initialConns,
      state: isQueued ? "queued" : "downloading",
      progress: 0,
      url: targetUrl,
      domain: hostname,
      createdAt: Date.now(),
      dateAdded: "Just now",
      workers: initialWorkers,
      speedHistory: [0],
      uploadHistory: [],
      uploadedBytes: 0,
      peakSpeedBps: 0,
      elapsedSeconds: 0,
    };
    setDownloads((prev) => [newItem, ...prev]);
    setSelectedDownload(newItem);
    setSelectedIds([newItem.id]);
    setIsAddModalOpen(false);
  };

  const toggleDownloadState = (id: string, e?: React.MouseEvent) => {
    if (e) e.stopPropagation();
    const target = downloads.find((d) => d.id === id);
    if (!target) return;
    if (target.state === "completed") {
      tauriOpenFile(id);
      return;
    }
    const nextState = target.state === "downloading" ? "paused" : "downloading";
    if (nextState === "paused") {
      tauriPauseDownload(id);
    } else {
      tauriResumeDownload(id);
    }
    const patch = {
      state: nextState as DownloadItem["state"],
      speed: nextState === "downloading" ? target.speed : "0 B/s",
      eta: nextState === "paused" ? "Paused" : "Connecting...",
      connections: nextState === "paused" ? 0 : target.connections || 1,
    };
    setDownloads((prev) => prev.map((d) => (d.id === id ? { ...d, ...patch } : d)));
    setSelectedDownload((prev) => (prev && prev.id === id ? { ...prev, ...patch } : prev));
  };

  const handleRequestDelete = (id: string, name: string) => {
    const target = downloads.find((d) => d.id === id);
    const isIncomplete = !target || target.state !== "completed";
    const pref = settings.general?.deletePreference || "always_ask";
    if (isIncomplete || pref === "delete_file") {
      tauriDeleteDownload(id, true);
      setDownloads((prev) => prev.filter((d) => d.id !== id));
      setSelectedIds((prev) => prev.filter((item) => item !== id));
      if (selectedDownload?.id === id) setSelectedDownload(null);
    } else if (pref === "list_only") {
      tauriDeleteDownload(id, false);
      setDownloads((prev) => prev.filter((d) => d.id !== id));
      setSelectedIds((prev) => prev.filter((item) => item !== id));
      if (selectedDownload?.id === id) setSelectedDownload(null);
    } else {
      setDeleteModalDontAsk(false);
      setDeleteModalTarget({ id, name });
    }
  };

  const handleConfirmDelete = (deleteFile: boolean) => {
    if (!deleteModalTarget) return;
    const { id } = deleteModalTarget;
    tauriDeleteDownload(id, deleteFile);
    setDownloads((prev) => prev.filter((d) => d.id !== id));
    setSelectedIds((prev) => prev.filter((item) => item !== id));
    telemetrySmoothingRef.current.delete(id);
    removePersistedTelemetryEntry(id);
    notifiedCompletedIdsRef.current.delete(id);
    if (selectedDownload?.id === id) setSelectedDownload(null);

    if (deleteModalDontAsk) {
      const newPref = deleteFile ? "delete_file" : "list_only";
      const updatedSettings: EdmSettings = {
        ...settings,
        general: {
          ...settings.general,
          deletePreference: newPref,
        },
      };
      setSettings(updatedSettings);
      saveSettings(updatedSettings);
      tauriSaveSettings(updatedSettings).catch(() => {});
    }

    setDeleteModalTarget(null);
    setDeleteModalDontAsk(false);
  };

  const deleteSelected = () => {
    if (selectedIds.length === 0) return;
    if (selectedIds.length === 1) {
      const item = downloads.find((d) => d.id === selectedIds[0]);
      if (item) {
        handleRequestDelete(item.id, item.name);
        return;
      }
    }
    const pref = settings.general?.deletePreference || "always_ask";
    if (pref === "always_ask" && !window.confirm(`Delete ${selectedIds.length} selected downloads?`)) {
      return;
    }
    selectedIds.forEach((id) => {
      const item = downloads.find((d) => d.id === id);
      const deleteFile = pref === "delete_file" || (pref !== "list_only" && !!item && item.state !== "completed");
      tauriDeleteDownload(id, deleteFile);
      telemetrySmoothingRef.current.delete(id);
      notifiedCompletedIdsRef.current.delete(id);
    });
    setDownloads((prev) => prev.filter((d) => !selectedIds.includes(d.id)));
    setSelectedIds([]);
    setSelectedDownload(null);
  };

  return {
    resumeSelected,
    pauseSelected,
    stopSelected,
    handleAddDownload,
    toggleDownloadState,
    handleRequestDelete,
    handleConfirmDelete,
    deleteSelected,
  };
}
