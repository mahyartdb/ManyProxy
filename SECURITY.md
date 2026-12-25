# Security

ManyProxy is a local-only proxy library. It stores configurations and
serves each one on its own loopback endpoint (`127.0.0.1`); it has no server
component, no telemetry, and never changes the system proxy, DNS, routes, or
installs a service or driver. Imported configurations, subscription bodies, and
local files are still untrusted input, and the app handles proxy credentials.

## Supported versions

Only the current GitHub release is supported. The beta ships portable ZIPs and
has no long-term support branches; reproduce a report on the latest release
before sending it.

## Reporting a vulnerability

Do not open a public issue for a security bug.

Use GitHub's private vulnerability reporting:
<https://github.com/mahyartdb/ManyProxy/security/advisories/new>
(the repository's **Security** tab → **Report a vulnerability**). The report
stays private between you and the maintainer.

Include, as far as you can:

- the ManyProxy version (the footer of Settings) and your OS and architecture;
- what you did, what happened, and what you expected instead;
- the smallest input or configuration that reproduces it — synthetic
  credentials are fine; do not send real server addresses, UUIDs, passwords,
  or private keys;
- the impact you believe it has, plus any logs or screenshots that help.

## What to expect

This is a best-effort project with no hard SLA. The maintainer aims to
acknowledge a report within a week and to follow up with a fix or a decision
after triage. Please leave a reasonable window before any public write-up.

## Beta limits, stated honestly

- **Unsigned binaries.** Releases are not code-signed or notarized, so
  SmartScreen, Gatekeeper, and antivirus heuristics routinely flag a fresh
  executable that starts engines and listens on loopback.
- **Hashes and attestations, not signatures.** Every release publishes per-arch
  `SHA256SUMS*.txt` over every published file for that target. Verify it first;
  it is the integrity floor. Releases cut after v0.2.1 also carry a Sigstore
  build-provenance attestation and an SPDX SBOM attestation, signed by the
  GitHub Actions run that built each bundle, which tie the archive to the
  workflow and commit in this repository (the v0.2.1 release predates the
  attestation workflow and carries hashes only):

  ```text
  gh attestation verify manyproxy-v<version>-windows-amd64.zip --repo mahyartdb/ManyProxy
  ```

  Pass the archive you downloaded (`.zip` on Windows, `.tar.gz` on Linux or
  macOS). That proves where a file was built. It is not a signature from the
  maintainer, and it does not replace checking `SHA256SUMS*.txt`.
- **No auto-update.** This build reads no release feed and has no update
  check. It never downloads or replaces an executable; updating means
  replacing the folder by hand.
