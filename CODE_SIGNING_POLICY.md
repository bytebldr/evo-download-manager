# Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io), using a certificate by the [SignPath Foundation](https://signpath.org).

## Scope of Signed Artifacts

Official Windows release binaries built by GitHub Actions from the `main` branch and release tags (`v*`) in [`bytebldr/evo-download-manager`](https://github.com/bytebldr/evo-download-manager) are submitted to SignPath for Authenticode signing:

- `EDM.exe` (Desktop application executable)
- `edm-nmh.exe` (Browser Native Messaging Host executable)
- `EDM_<version>_x64-setup.exe` (Windows NSIS installer)

## Roles & Approval Policy

- **Committers & Reviewers**: Project maintainers (`bytebldr`) who review and merge changes to `main` and trigger tagged releases.
- **Approvers**: Designated project maintainers in SignPath who approve signing requests for official releases.
- **Build & Provenance**: All signed artifacts are built exclusively on GitHub-hosted Windows runners via [`.github/workflows/release-app.yml`](.github/workflows/release-app.yml) with GitHub Actions build provenance attestations (`actions/attest-build-provenance`). Local developer builds are never submitted for signing.

## Privacy Policy

Evo Download Manager collects zero telemetry and transmits no user data. See [PRIVACY.md](PRIVACY.md) for the full privacy policy.

## Verification

Users can verify downloaded release binaries via their Authenticode digital signature and the `SHA256SUMS.txt` manifest published on the [GitHub Releases](https://github.com/bytebldr/evo-download-manager/releases) page.
