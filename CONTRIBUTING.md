# Contributing to Evo Download Manager (EDM)

Contributions of all kinds are welcome! Anyone can fork this repository, propose ideas, report bugs, improve documentation, or submit code changes.

## Discuss Before Implementing New Features

If you have a new feature idea or want to make a significant architectural/UI change:
1. **Open a GitHub Issue or Discussion first** describing the problem, proposed solution, and scope.
2. Let's align on the design and requirements together **before** you invest time writing code.
3. For small bug fixes, typos, tests, or documentation improvements, you can open a Pull Request directly.

## How to Contribute (Fork & PR Workflow)

1. **Fork** the repository on GitHub (`https://github.com/bytebldr/evo-download-manager`).
2. **Clone** your fork and create a branch from `main`:
   ```powershell
   git clone https://github.com/<your-username>/evo-download-manager.git
   cd evo-download-manager
   git checkout -b feat/your-feature-name
   ```
3. **Make your changes** and run the relevant checks locally:
   - **Core Engine (`core/**`)**:
     ```powershell
     cargo fmt --all -- --check
     cargo clippy -p edm-core -p edm-store -p edm-ipc --all-targets
     cargo test -p edm-core --lib
     ```
   - **Desktop UI (`apps/desktop/src/**`)**:
     ```powershell
     cd apps/desktop
     npm install
     npx tsc --noEmit
     npm run build
     ```
   - **Browser Extension (`extension/**`)**:
     ```powershell
     cd extension
     npm install
     npx tsc --noEmit
     npm run build
     npm test
     ```
   - **Architectural & Version Invariants**:
     ```powershell
     .\scripts\verify-invariants.ps1
     ```
4. **Commit & Push** to your fork, then open a **Pull Request** against `main` with a clear summary of what changed and why.

## Project Notes
- **Independent Versioning**: The Desktop App and Browser Extension are versioned independently (`scripts/bump-version.mjs --target app|extension`).
- **Path-Filtered CI**: CI workflows run only on the components you modify (`core/`, `apps/desktop/src/`, `apps/desktop/src-tauri/`, `extension/`). Documentation-only PRs do not trigger full builds.
- **License**: By contributing, you agree that your contributions will be licensed under the **GNU General Public License v3.0 (GPL-3.0)** (see [LICENSE](LICENSE)).
