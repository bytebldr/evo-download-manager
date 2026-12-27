import { AnimatePresence, motion } from "motion/react";
import { LayoutList, Trash2, X } from "lucide-react";
import { backdropVariants, modalVariants } from "../../utils/motion";

interface DeleteConfirmModalProps {
  target: { id: string; name: string } | null;
  dontAsk: boolean;
  onChangeDontAsk: (checked: boolean) => void;
  onConfirm: (deleteFile: boolean) => void;
  onClose: () => void;
}

export function DeleteConfirmModal({
  target: deleteModalTarget,
  dontAsk: deleteModalDontAsk,
  onChangeDontAsk: setDeleteModalDontAsk,
  onConfirm: handleConfirmDelete,
  onClose,
}: DeleteConfirmModalProps) {
  const setDeleteModalTarget = (v: null) => {
    if (v === null) onClose();
  };
  return (      <AnimatePresence>
        {deleteModalTarget && (
          <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
            {/* Backdrop */}
            <motion.div
              variants={backdropVariants}
              initial="initial"
              animate="animate"
              exit="exit"
              onClick={() => {
                setDeleteModalTarget(null);
                setDeleteModalDontAsk(false);
              }}
              className="fixed inset-0 bg-black/60 backdrop-blur-sm"
            />

            {/* Modal Window */}
            <motion.div
              variants={modalVariants}
              initial="initial"
              animate="animate"
              exit="exit"
              className="relative w-full max-w-md rounded-2xl panel-3d shadow-2xl overflow-hidden flex flex-col z-10 border border-[var(--border-subtle)] bg-[var(--bg-card)]/95 backdrop-blur-xl"
            >
              {/* Header */}
              <div className="px-5 py-4 border-b border-[var(--border-subtle)] flex items-center justify-between bg-[var(--bg-panel)]">
                <div className="flex items-center gap-2.5">
                  <div className="p-2 rounded-xl bg-rose-500/10 text-rose-400">
                    <Trash2 className="w-4 h-4" />
                  </div>
                  <div>
                    <h3 className="text-sm font-semibold tracking-tight text-[var(--text-primary)]">
                      Remove Download
                    </h3>
                    <p className="text-xs text-[var(--text-muted)] truncate max-w-[280px]">
                      Are you sure you want to remove <span className="text-[var(--text-primary)] font-medium">{deleteModalTarget.name}</span>?
                    </p>
                  </div>
                </div>
                <button
                  onClick={() => {
                    setDeleteModalTarget(null);
                    setDeleteModalDontAsk(false);
                  }}
                  className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition-colors cursor-pointer"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>

              {/* Body */}
              <div className="p-5 space-y-4">
                <div className="space-y-2.5">
                  {/* Choice 1: Remove from List Only */}
                  <button
                    type="button"
                    onClick={() => handleConfirmDelete(false)}
                    className="w-full p-3.5 rounded-xl border border-[var(--border-subtle)] hover:border-[var(--accent)] hover:bg-[var(--bg-active)] flex items-start gap-3 text-left transition-all cursor-pointer group"
                  >
                    <div className="p-2 rounded-lg bg-[var(--bg-chassis)] group-hover:bg-[var(--accent)]/10 text-[var(--text-secondary)] group-hover:text-[var(--accent)] mt-0.5 shrink-0 transition-colors">
                      <LayoutList className="w-4 h-4" />
                    </div>
                    <div className="flex-1 min-w-0">
                      <span className="text-xs font-semibold text-[var(--text-primary)] block">
                        Remove from List Only
                      </span>
                      <span className="text-[11px] text-[var(--text-muted)] block mt-0.5">
                        Keeps file on disk
                      </span>
                    </div>
                  </button>

                  {/* Choice 2: Delete File & Remove */}
                  <button
                    type="button"
                    onClick={() => handleConfirmDelete(true)}
                    className="w-full p-3.5 rounded-xl border border-rose-500/20 hover:border-rose-500/60 hover:bg-rose-500/5 flex items-start gap-3 text-left transition-all cursor-pointer group"
                  >
                    <div className="p-2 rounded-lg bg-rose-500/10 text-rose-400 group-hover:bg-rose-500/20 mt-0.5 shrink-0 transition-colors">
                      <Trash2 className="w-4 h-4" />
                    </div>
                    <div className="flex-1 min-w-0">
                      <span className="text-xs font-semibold text-rose-300 block">
                        Delete File &amp; Remove from List
                      </span>
                      <span className="text-[11px] text-[var(--text-muted)] block mt-0.5">
                        Safely moves to Recycle Bin (permanent delete fallback)
                      </span>
                    </div>
                  </button>
                </div>

                {/* Don't ask again checkbox */}
                <div className="pt-2 border-t border-[var(--border-subtle)]">
                  <label className="flex items-center gap-2.5 cursor-pointer select-none">
                    <input
                      type="checkbox"
                      checked={deleteModalDontAsk}
                      onChange={(e) => setDeleteModalDontAsk(e.target.checked)}
                      className="edm-checkbox"
                    />
                    <span className="text-xs text-[var(--text-secondary)]">
                      Don't ask again (You can change this anytime in Settings)
                    </span>
                  </label>
                </div>
              </div>

              {/* Footer */}
              <div className="px-5 py-3 border-t border-[var(--border-subtle)] bg-[var(--bg-panel)] flex justify-end">
                <button
                  type="button"
                  onClick={() => {
                    setDeleteModalTarget(null);
                    setDeleteModalDontAsk(false);
                  }}
                  className="btn-3d px-4 py-2 rounded-xl text-xs font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
                >
                  Cancel
                </button>
              </div>
            </motion.div>
          </div>
        )}
      </AnimatePresence>
  );
}

