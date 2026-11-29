# Security policy

## Reporting a vulnerability

Please report security issues privately through GitHub's
[private vulnerability reporting](https://github.com/bygourou/matrix-lattice/security/advisories/new),
not in a public issue. Include the Lattice version, your OS, and the steps to reproduce.

You'll get an answer within a week. Once a fix is released, the advisory is published with credit
to the reporter, unless you prefer otherwise.

## Scope

Lattice relies on [matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk) for encryption.
A vulnerability in the SDK itself should go to the Matrix.org Foundation's
[security disclosure policy](https://matrix.org/security-disclosure-policy/); tell us too, so we can
ship the fixed SDK quickly.

## Supported versions

Only the latest release gets security fixes.

## How we watch our dependencies

- `tools/security` (CI: the `Security` workflow, on dependency changes and every Monday) checks the
  whole Cargo.lock against the RustSec advisory database, rejects yanked crates, licences that
  don't fit AGPL-3.0-or-later, crates from unknown registries or git hosts, and a second copy of
  the crypto, TLS, SQLite and HTML-sanitiser crates. It also scans every commit for secrets and
  audits the GitHub Actions workflows (third-party actions are pinned by commit).
- Dependabot opens one grouped pull request a month for Cargo.lock and one for the actions
  (`.github/dependabot.yml`).
- Advisories that cannot be fixed yet, and why they don't reach Lattice, are listed with a date in
  `deny.toml`.
- GStreamer (bundled in the Windows and macOS installers) and libwebrtc are native libraries that
  Cargo advisories don't cover: they are checked by hand at each release (CONTRIBUTING.md).
