import { AnimatePresence, motion } from "motion/react";
import { X } from "lucide-react";
import { APP_VERSION } from "../../config/constants";
import { Tooltip } from "../ui/Tooltip";
import { backdropVariants, modalVariants } from "../../utils/motion";

interface AboutEdmModalProps {
  isOpen: boolean;
  onClose: () => void;
}

export function AboutEdmModal({ isOpen: isAboutOpen, onClose }: AboutEdmModalProps) {
  const setIsAboutOpen = (v: boolean) => {
    if (!v) onClose();
  };
  return (      <AnimatePresence>
        {isAboutOpen && (
          <motion.div
            variants={backdropVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            onClick={() => setIsAboutOpen(false)}
            className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4"
          >
            <motion.div
              variants={modalVariants}
              initial="initial"
              animate="animate"
              exit="exit"
              onClick={(e) => e.stopPropagation()}
              role="dialog"
              aria-modal="true"
              aria-label="About Evo Download Manager"
              className="w-full max-w-sm rounded-xl bg-[var(--bg-panel)] border border-[var(--border-subtle)] shadow-[0_24px_48px_-12px_rgba(0,0,0,0.7)] p-5 space-y-4 select-none"
            >
              <div className="flex items-start justify-between gap-3">
                <div className="flex items-center gap-3">
                  <img
                    src="/logo.png"
                    alt="EDM Logo"
                    className="w-10 h-10 object-contain shrink-0 pointer-events-none"
                  />
                  <div>
                    <div className="flex items-center gap-2">
                      <h2 className="text-sm font-semibold tracking-tight text-[var(--text-primary)]">
                        Evo Download Manager
                      </h2>
                      <span className="px-1.5 py-0.5 rounded bg-[var(--accent)]/15 border border-[var(--accent)]/30 text-[11px] font-medium tabular-nums text-[var(--accent)]">
                        v{APP_VERSION}
                      </span>
                    </div>
                    <p className="text-xs text-[var(--text-secondary)] mt-0.5">
                      Built by <span className="font-medium text-[var(--text-primary)]">bytebldr</span>
                    </p>
                  </div>
                </div>
                <button
                  onClick={() => setIsAboutOpen(false)}
                  aria-label="Close About dialog"
                  className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-white/[0.06] transition-colors cursor-pointer"
                >
                  <X className="w-4 h-4 stroke-[1.75]" />
                </button>
              </div>

              <p className="text-xs leading-relaxed text-[var(--text-secondary)]">
                Evo Download Manager is an open-source download manager built with a focus on speed, reliability, and simplicity. Our goal is to make downloading files faster and more seamless. Contributions, feedback, and suggestions are always welcome. If you'd like to get involved, feel free to share your ideas or submit a pull request.
              </p>

              <div className="pt-2 border-t border-[var(--border-dim)] flex items-center justify-between gap-2 text-xs">
                <span className="text-[var(--text-muted)]">GPL-3.0 License</span>
                <Tooltip content="GitHub Repository" side="top" align="end">
                  <a
                    href="https://github.com/bytebldr/evo-download-manager"
                    target="_blank"
                    rel="noreferrer"
                    aria-label="Open EDM GitHub Repository"
                    className="w-8 h-8 rounded-lg bg-white/[0.04] border border-[var(--border-dim)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/[0.08] flex items-center justify-center transition-colors"
                  >
                    <svg viewBox="0 0 24 24" className="w-4 h-4 fill-current" aria-hidden="true">
                      <path d="M12 0C5.37 0 0 5.37 0 12c0 5.31 3.435 9.795 8.205 11.385.6.105.825-.255.825-.57 0-.285-.015-1.23-.015-2.235-3.015.555-3.795-.735-4.035-1.41-.135-.345-.72-1.41-1.23-1.695-.42-.225-1.02-.78-.015-.795.945-.015 1.62.87 1.845 1.23 1.08 1.815 2.805 1.305 3.495.99.105-.78.42-1.305.765-1.605-2.67-.3-5.46-1.335-5.46-5.925 0-1.305.465-2.385 1.23-3.225-.12-.3-.54-1.53.12-3.18 0 0 1.005-.315 3.3 1.23.96-.27 1.98-.405 3-.405s2.04.135 3 .405c2.295-1.56 3.3-1.23 3.3-1.23.66 1.65.24 2.88.12 3.18.765.84 1.23 1.905 1.23 3.225 0 4.605-2.805 5.625-5.475 5.925.435.375.81 1.095.81 2.22 0 1.605-.015 2.895-.015 3.3 0 .315.225.69.825.57A12.02 12.02 0 0024 12c0-6.63-5.37-12-12-12z" />
                    </svg>
                  </a>
                </Tooltip>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
  );
}

