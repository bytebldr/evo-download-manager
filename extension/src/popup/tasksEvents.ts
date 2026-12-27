import { setSafeHtml, appendSvgMarkup, SVG_ICONS, CATEGORY_SVGS, formatBytes, escapeHtml, sanitizeUrl } from "./helpers";

export function attachTasksEvents(this: any) {
  // Filter pills
  document.querySelectorAll(".filter-pill").forEach((pill) => {
    pill.addEventListener("click", () => {
      this.taskFilter = pill.getAttribute("data-filter") as any;
      document.querySelectorAll(".filter-pill").forEach((p) => p.classList.remove("active"));
      pill.classList.add("active");
      this.renderTasksListOnly();
    });
  });

  // Search input
  const searchInp = document.getElementById("taskSearch") as HTMLInputElement;
  if (searchInp) {
    searchInp.addEventListener("input", (e) => {
      this.searchQuery = (e.target as HTMLInputElement).value;
      this.renderTasksListOnly();
    });
  }

  // Cancel Add form
  const cancelAddBtn = document.getElementById("cancelAddBtn");
  if (cancelAddBtn) {
    cancelAddBtn.addEventListener("click", () => {
      this.isAddFormOpen = false;
      this.newUrlInput = "";
      this.newFileNameInput = "";
      this.render();
    });
  }

  // Start Add
  const startAddBtn = document.getElementById("startAddBtn");
  if (startAddBtn) {
    startAddBtn.addEventListener("click", () => {
      const urlInp = document.getElementById("newUrlInput") as HTMLInputElement;
      const fileInp = document.getElementById("newFileNameInput") as HTMLInputElement;
      const url = urlInp?.value.trim();
      const filename = fileInp?.value.trim();
      if (!url) return;

      if (this.port) {
        this.port.postMessage({
          type: "create_task",
          url,
          filename: filename || undefined,
          created_at: Date.now(),
        });
      }

      this.isAddFormOpen = false;
      this.newUrlInput = "";
      this.newFileNameInput = "";
      this.render();
    });
  }

  // Retry connection button
  const retryBtn = document.getElementById("retryConnectBtn");
  if (retryBtn) {
    retryBtn.addEventListener("click", () => {
      if (this.port) {
        this.port.postMessage({ type: "reconnect" });
      }
      this.connectionState = "reconnecting";
      this.updateConnectionPill();
    });
  }

  this.attachCardActions();
}

export function attachCardActions(this: any) {
  // Pause
  document.querySelectorAll(".act-pause").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      if (id) {
        this.sendTaskAction(id, "pause");
      }
    });
  });

  // Resume
  document.querySelectorAll(".act-resume").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      if (id) {
        this.sendTaskAction(id, "resume");
      }
    });
  });

  // Cancel (inline confirmation)
  document.querySelectorAll(".act-cancel").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      const card = btn.closest(".download-card") as HTMLElement | null;
      if (!id || !card) return;

      document.querySelectorAll(".inline-action-bar").forEach((el) => el.remove());
      const bar = document.createElement("div");
      bar.className = "inline-action-bar";
      setSafeHtml(
        bar,
        `<span class="inline-action-label">Cancel this download?</span>
        <div class="inline-action-btns">
          <button type="button" class="inline-btn inline-btn-danger" data-inline="confirm">Confirm</button>
          <button type="button" class="inline-btn" data-inline="dismiss">Keep</button>
        </div>`
      );
      bar.addEventListener("click", (ev) => ev.stopPropagation());
      bar.querySelector('[data-inline="confirm"]')?.addEventListener("click", () => {
        bar.remove();
        this.sendTaskAction(id, "cancel");
      });
      bar.querySelector('[data-inline="dismiss"]')?.addEventListener("click", () => {
        bar.remove();
      });
      card.appendChild(bar);
    });
  });

  // Retry
  document.querySelectorAll(".act-retry").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      if (id) {
        this.sendTaskAction(id, "resume");
      }
    });
  });

  // Open File
  document.querySelectorAll(".act-open-file").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      if (id) this.sendTaskAction(id, "open_file");
    });
  });

  // Open Folder
  document.querySelectorAll(".act-open-folder").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      if (id) this.sendTaskAction(id, "open_folder");
    });
  });

  // Copy URL
  document.querySelectorAll(".act-copy").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const url = btn.getAttribute("data-url");
      if (url) {
        navigator.clipboard.writeText(url);
        const origNodes = Array.from(btn.childNodes).map((n) => n.cloneNode(true));
        btn.textContent = "✓";
        setTimeout(() => { btn.replaceChildren(...origNodes); }, 1200);
      }
    });
  });

  // Refresh Expired Link (inline URL input)
  document.querySelectorAll(".act-refresh-link").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      const card = btn.closest(".download-card") as HTMLElement | null;
      if (!id || !card) return;

      document.querySelectorAll(".inline-action-bar").forEach((el) => el.remove());
      const bar = document.createElement("div");
      bar.className = "inline-action-bar inline-action-refresh";
      setSafeHtml(
        bar,
        `<input type="url" class="inline-url-input" placeholder="https://... (new download URL)" />
        <div class="inline-action-btns">
          <button type="button" class="inline-btn inline-btn-primary" data-inline="submit">Update</button>
          <button type="button" class="inline-btn" data-inline="dismiss">Cancel</button>
        </div>`
      );
      bar.addEventListener("click", (ev) => ev.stopPropagation());
      const urlInput = bar.querySelector(".inline-url-input") as HTMLInputElement;
      const submitRefresh = () => {
        const freshUrl = urlInput.value.trim();
        if (!/^https?:\/\//i.test(freshUrl)) {
          urlInput.style.borderColor = "#EF4444";
          urlInput.focus();
          return;
        }
        chrome.runtime.sendMessage({
          action: "refresh_task",
          task_id: id,
          new_url: freshUrl,
        });
        bar.remove();
      };
      bar.querySelector('[data-inline="submit"]')?.addEventListener("click", submitRefresh);
      bar.querySelector('[data-inline="dismiss"]')?.addEventListener("click", () => bar.remove());
      urlInput.addEventListener("keydown", (ev) => {
        if (ev.key === "Enter") submitRefresh();
        if (ev.key === "Escape") bar.remove();
      });
      card.appendChild(bar);
      urlInput.focus();
    });
  });

  // Remove from list
  document.querySelectorAll(".act-delete").forEach((btn) => {
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      const id = btn.getAttribute("data-id");
      if (!id) return;

      const task = this.downloads.find((d) => d.id === id);
      const isIncomplete = !task || task.state !== "completed";
      this.sendTaskAction(id, "remove", isIncomplete || this.deletePreference === "delete_file");
    });
  });
}

// ─────────────────────────────────────────────────────────────
// 2. UNIFIED SETTINGS TAB
