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
