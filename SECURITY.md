# Security Policy

## Supported versions

Only the latest release is supported. Releases are frequent and the app updates
itself (**About > Check for Updates**, or **Settings > Advanced > Updates**), so a
fix ships as a new release rather than as a patch to an old one.

## Reporting a vulnerability

Please open an issue on the repository you downloaded the app from if you believe
EdenExplorer, or one of the crates it uses, has a vulnerability. Include the
version shown at the left of the status bar and the steps to reproduce it. Leave
out anything secret (passwords, keys, private file contents); if the details are
themselves sensitive, say so in the issue and they can be shared privately.

## What the app does

- **Updates are verified.** A downloaded update is checked against the release's
  published `SHA256SUMS.txt` before anything is replaced, and a release without
  that file is never installed automatically.
- **No telemetry.** Nothing is collected or sent. The only network traffic is what
  you ask for: remote locations, network browsing, and the update check.
- **Credentials stay out of settings files.** Passwords and keys for network
  locations are kept in Windows Credential Manager. A portable copy can carry them
  instead, encrypted with AES-256-GCM under a key derived from your passphrase
  with Argon2id.
- **Viewers do not write.** SQLite files, server databases and archives are opened
  read-only; Git status never modifies a repository.
- **File names cannot inject arguments** into Custom Context Menu commands, and
  Windows' own tools are launched by full path, so a look-alike `.exe` beside a
  portable copy is never run.
- **Hostile archives are refused.** Extraction rejects entries that would land
  outside the target folder, and previews are size-capped against decompression
  bombs.
