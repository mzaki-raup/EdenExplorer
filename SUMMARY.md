# EdenExplorer — Project Summary

## What it is
EdenExplorer is an open-source, high-performance file manager for Windows 10/11, built in Rust with [egui](https://github.com/emilk/egui/) (immediate-mode GUI). It's positioned as a fast, modern, FOSS alternative to Windows File Explorer, using direct NT-level filesystem APIs for performance instead of relying on higher-level Windows shell abstractions.

- **License:** MIT
- **Current version:** 1.23.0 when this file was last reviewed — `Cargo.toml` is authoritative, and is bumped automatically by the release pipeline, never by hand
- **Status:** Public alpha, actively developed
- **Size:** about 109,000 lines of Rust across 155 source files, with 490+ unit tests (`cargo test`)
- **Repo owner:** mtucciarone/EdenExplorer (upstream); this fork lives on a self-hosted Forgejo instance (`git.zacx.net/owner/eden-explorer`) and is published on GitHub as `mzaki-raup/EdenExplorer`

## Core technology
- **Language:** Rust (edition 2024)
- **GUI:** egui / eframe 0.35, egui_extras, egui-phosphor (icon set), plus VS Code's Material Icon Theme for archive previews
- **Windows integration:** `windows` crate (0.62) with an extensive Win32 feature set (Shell, filesystem, registry, DWM/GDI, portable devices, DirectWrite, Credential Manager, Media Foundation, PDF rendering, etc.), plus `ntapi` for direct NT-level filesystem access
- **Concurrency:** `rayon` (parallelism), `crossbeam-channel` (background communication), `tokio` (current-thread runtime, only for SSH/SFTP)
- **Persistence:** `postcard` (binary settings files, with `bincode` kept for migrating old ones), `serde` / `serde_json`
- **Terminal:** `alacritty_terminal` (grid, parser, pseudo console) drawn by the app's own egui renderer
- **Remote protocols:** `russh` / `russh-sftp` (SFTP and SSH shells), `suppaftp` (FTP/FTPS), `ureq` with native TLS (WebDAV, S3, the update check, and every HTTP/JSON store); Redis and MongoDB are spoken with hand-written clients
- **Databases and archives:** `rusqlite` (bundled SQLite, read-only), `zip`, `sevenz-rust2`, `flate2`, `bzip2`, `lzma-rust2`
- **Previews:** `image`, `resvg`, `syntect`, `pulldown-cmark`, `pdf-extract`, `quick-xml`, `ttf-parser` / `ab_glyph`
- **Other:** `gix` (read-only Git status), `everything-ipc` (voidtools Everything), `regex`, `argon2` + `aes-gcm` (portable secrets), `sha2` / `sha1` / `md-5` / `crc32fast` (checksums), `rfd` (native dialogs), `chrono`, `dirs`
- **i18n:** `fluent` + `fluent-bundle` + `unic-langid`, with embedded locale assets via `rust-embed` and OS locale detection via `sys-locale`

## Project layout (`src/`)
- **`main.rs` / `build.rs`** — entry point (single-instance handling, CLI paths, window restore) and the Windows resource/icon build script (`winres`)
- **`core/`** — logic with no egui dependency:
  - **Listing and navigation:** `fs.rs` (NT-level listing, `FileItem`, search matching), `drives.rs`, `places.rs` (cloud folders, WSL distributions, mounted images), `portable.rs` (iPhone/Android/MTP devices), `dir_watch.rs` (folder change notifications), `folder_size_cache.rs`, `filter.rs` / `pattern.rs` / `fuzzy.rs`, `git.rs`, `launch.rs` (CLI and `shell:`/CLSID resolution), `system_paths.rs`, `lookup.rs` (slow questions answered in the background for draw code)
  - **File operations:** `robocopy.rs` (the copy/move engine), `verify.rs` (verify after copy), `checksum.rs`, `compress.rs`, `extract.rs`, `archive_view.rs` (browse an archive like a folder), `spring_load.rs`, `templates.rs` (New File), `shortcuts.rs` (`.lnk` creation)
  - **Preview:** `preview.rs`, `video.rs`, `audio.rs`, `mermaid.rs`, `syntax_highlight.rs`, `material_icons.rs` (+ generated `material_icons_data.rs`)
  - **Disk usage:** `disk_usage.rs`, `disk_usage_stats.rs`, `disk_usage_export.rs`, `disk_usage_snapshot.rs`, `treemap.rs`, `duplicates.rs`, `cleanup.rs`, `ntfs_mft.rs` + `mft_helper.rs` (fast MFT scan, elevated helper), `drive_bench.rs`, `perf.rs`
  - **Network and remote:** `network.rs` / `network_mdns.rs` / `network_wsd.rs` (SMB browsing and discovery), `network_groups.rs` (sidebar ordering), and `remote/` — `sftp.rs`, `ftp.rs`, `webdav.rs`, `s3.rs`, `redis.rs`, `couchdb.rs`, `mongodb/` (OP_MSG, BSON, SCRAM-SHA-256), `elasticsearch.rs`, `meilisearch.rs`, `qdrant.rs`, `solr.rs`, the shared `http_json.rs`, and `credentials.rs` (Windows Credential Manager)
  - **Databases:** `sqlite.rs` — read-only SQLite access (tables/views, paged rows)
  - **Terminal:** `terminal.rs`, `terminal_shells.rs` (finding installed shells), `ssh_shell.rs` (a shell on an SFTP server), `wheel.rs` (lines per wheel notch)
  - **Search:** `everything.rs` — voidtools Everything plus the built-in engine
  - **Settings and persistence:** `indexer.rs` (settings, tags, favorites, session — one small file each), `app_data.rs` (where data lives, including portable mode), `ui_prefs.rs`, `sidebar_sections.rs`, `tab_groups.rs`, `send_to.rs`, `context_menu_settings.rs`, `context_menu_order.rs`, `toolbar.rs`, `keymap.rs`, `portable_tags.rs`, `portable_secrets.rs`
  - **Updates:** `release.rs` (which published release is newer, checksum parsing) and `update.rs` (download, verify, install in place, restart)
  - **`utils/`** — clipboard, colors, dialogs, file helpers, fonts, sorting, tabs, text, thumbnails, widgets
- **`gui/`** — UI layer:
  - `mod.rs`, `theme.rs`, `icons.rs`, `material_icons.rs`, `i18n.rs`, `utils.rs`, `dragdrop.rs`
  - `windows/` — the main window (`mainwindow.rs` + `mainwindow_imp.rs`, with `archive_ops.rs`, `remote_ops.rs`, `transfer_ops.rs` split out), `navigation.rs`, `command_palette.rs`, `quick_look.rs`, `terminal_panel.rs`, `performance_ui.rs`, `update_ui.rs`, `about.rs`, the Disk Usage dashboard (`disk_usage_ui.rs`, `_views`, `_charts`, `_tools`, `_cleanup`), `network_location.rs`, `shell_context_menu.rs`, `windowsoverrides.rs` (window chrome, DWM, DPI), and the Settings pages (`settings.rs`, `customizetheme.rs`, `sidebar_ui.rs`, `toolbar_ui.rs`, `favorites_ui.rs`, `context_menu_settings_ui.rs`, `context_menu_order_ui.rs`, `send_to_ui.rs`, `tab_groups_ui.rs`, `network_ui.rs`, `shortcuts_ui.rs`, `icon_picker_ui.rs`)
  - `windows/containers/` — explorer view, item viewer (Details, Columns, Gallery, Preview + shared helper and navbar), `sqlite_ui.rs`, `folder_tree.rs`, `bulk_rename.rs`, `notifications.rs`, sidebar, tabs, tags, topbar, shared structs/enums
- **`locales/`** — Fluent translation files for six locales (`en-US`, `id-ID`, `ja-JP`, `zh-CN`, `zh-HK`, `zh-TW`)
- **`scripts/`** — release helpers (`next-release.ps1`, `update-version.ps1`, `build-and-package.ps1`, `sync-from-github.ps1`) and `gen_material_icons.py`
- **`.forgejo/workflows/`, `.github/workflows/`** — CI and release pipelines for the two forges
- **`Screenshots/`** — 103 numbered feature screenshots and 19 GIFs, indexed by `Screenshots/README.md`
- **`.claude/skills/`** — project skills capturing reusable project knowledge:
  `eden-explorer-ui-test` (build/launch/drive the app for live verification),
  `egui-patterns-reference` (documented egui techniques used here),
  `egui-design-review` (UI/UX consistency checklist),
  `i18n-sync-check` (locale-parity checker script)

## Project documentation
- **`README.md`** — public-facing overview, the full feature tables, the complete development changelog, keyboard shortcuts, the Bulk Rename guide, updating, building, and the release/CI rules
- **`FEATURES.md`** — the feature list as a two-column HTML block (a condensed copy of the README's tables)
- **`ROADMAP.md`** — ideas gathered from other file managers, with what has shipped ticked off
- **`PRD.md`** — product requirements: positioning, personas, principles, capability inventory, known gaps, proposed enhancements, open questions
- **`CHECKLIST.md`** — phase-by-phase delivery tracking (`Completed` / `In-Progress` / `Pending`)
- **`CLAUDE.md`** — engineering guide: architecture map, conventions, safety rules, recorded mistakes, release workflow, operational instructions
- **`SUMMARY.md`** — this file
- **`SECURITY.md`** — security policy
- **`PULL_REQUEST_DESCRIPTIONS.md`, `PULL_REQUEST_DESCRIPTIONS_v2.md`** — historical descriptions written for upstream pull requests; not maintained

## Key features
The README's feature tables are the authoritative list. In outline:

**Browsing**
- Root-level drive view on startup with detailed storage info; asynchronous/streaming directory scanning that never blocks the UI
- Tabbed browsing with pinned tabs, a multi-row tab strip, Tab Groups (an entry can hold up to three panes), and full navigation history (back/forward/up) restored across sessions
- Up to three panes per tab (one full-height pane in the left column, one or two stacked in the right), each with its own folder, layout, sort, selection and history; the arrow keys move the selection in the active pane only, and a three-pane tab is restored on the next launch
- Breadcrumb address bar with inline editing, `>` folder menus, environment-variable expansion, and `shell:` URI / CLSID resolution through the real Windows shell namespace
- Sidebar with ten sections (Places, Storage, Cloud, Linux, Folders, Favorites, Tags, Saved Searches, Recent, Network), each of which can be hidden or rearranged in Settings > Sidebar; the Folders section is an expandable drive-and-folder tree
- Command palette (`Ctrl+Shift+P`), Quick Look (`Space`), Flat view (`Ctrl+Shift+L`), spring-loaded folders, and lists that scroll while a drag is held at their edge
- The mouse wheel follows Windows' lines-per-notch setting by default; Settings > Behavior can instead set separate counts for the file list and the terminal pane
- Single-instance CLI: `EdenExplorer.exe <folder>` opens a tab in the running window

**Views**
- Six view layouts (Details, Gallery, Columns, Column + Preview, Preview, Details + Preview) with per-folder view memory, column fit-to-content and reordering, multi-column sorting; double-clicking a view's empty background goes up a level in every one of them
- Preview, Details + Preview and Column + Preview follow the selection — clicking, or walking the list with the arrow keys, previews each file as it is reached
- Status bar with item counts, selection size, free space, the active filter, Git branch, and the running version

**File operations**
- Cut/copy/paste/rename/delete through `IFileOperation` (real Explorer progress and confirmations), Recycle Bin browsing and restore, and an explicit Delete Permanently
- Copy/move through `robocopy` with live progress, pause/resume, queued transfers per disk, optional verify-after-copy, and a themed conflict dialog (Replace / Skip / Keep Both, Apply To All, Replace Only If Newer / Larger) that never overwrites the original mid-operation
- Undo/Redo (`Ctrl+Z` / `Ctrl+Y`) for Rename, Bulk Rename, Move and Copy — in-memory, capped at 50 entries; a Replace is non-destructive (the overwritten item is recycled) and fully undoable
- Bulk Rename with live preview (find/replace or regex, placeholders, collision detection), Explorer-style click-pause-click inline rename
- Checksums (CRC32/MD5/SHA-1/SHA-256 with paste-to-verify), Compress to zip, Create Shortcut, Send To groups, New File templates
- Selection tools: Invert, Select By Pattern, an optional checkbox column, Shift/Ctrl+click to deselect
- Drag and drop within and between panes, onto breadcrumbs/tabs/sidebar folders, and to/from native Windows applications (files from another program go into the folder under the pointer, copied when that program allows no move; the app registers its own OLE drop target, `gui/windows/dragdrop.rs`, in place of winit's)

**Search**
- Global search (`Ctrl+F`) with a "This folder" / "Everywhere" scope, powered by voidtools Everything with a built-in fallback; both accept wildcards and `ext:` / `size:` / `modified:` / `content:` filters
- Saved Searches in the sidebar; type-to-filter with wildcards, regex, Hide Matches and kind chips

**Preview**
- Text with syntax highlighting, Markdown (including natively rendered Mermaid diagrams), images, SVG, animated GIFs with frame controls, video and audio (never auto-playing), PDF/Office/EPUB, fonts, and archive listings as an icon tree — with selectable text, right-click copy and Find in preview

**Archives and databases**
- Extract zip, 7z, tar and the common compressed variants natively (rar, ISO and CAB through 7-Zip), and browse archives like read-only folders
- SQLite files open as folders of tables and views with paged row grids, strictly read-only (a read leaves the database's folder byte-identical)
- Redis, CouchDB, MongoDB, Elasticsearch/OpenSearch, Meilisearch, Qdrant and Apache Solr browsed like folders, read-only: stores are folders, documents are JSON files

**Network**
- SMB shares by address or from the sidebar, with discovery over NetBIOS, mDNS and WS-Discovery (every device verified over SMB before it is shown)
- Remote locations — SFTP, FTP, FTPS, WebDAV and S3 — browsed like folders with upload, download, rename, delete and preview; passwords live in Windows Credential Manager, or sealed under a passphrase beside a portable copy
- Settings > Network adds, edits and reorders locations and protocol groups

**Terminal and developer tools**
- A terminal pane docked under or beside the file view, offering every installed shell (Command Prompt, Windows PowerShell, PowerShell 7, Git Bash, Nushell, MSYS2/Cygwin, each WSL distribution) and a real SSH shell beside an SFTP location
- Open Terminal starts a separate terminal window in the current folder, in the program chosen in Settings > Behavior, optionally elevated
- Read-only Git status: the branch in the status bar and per-file change letters

**Disk usage**
- Analyze Disk Usage for any folder or drive: size tree, treemap, sunburst, file types, largest files and folders, age breakdown, filters, duplicate finder, snapshots and compare, CSV/HTML/JSON export, Storage Sense-style cleanup, and a fast MFT scan for whole NTFS drives
- Performance panel (`Ctrl+K`) with live metrics, Benchmark This Folder and Benchmark This Drive

**Customization**
- Dark/light themes with a full palette editor, twelve presets, custom themes that save the entire palette, and a live preview of every themed surface
- Fifteen Settings categories, an editable toolbar, rebindable keyboard shortcuts, a custom context menu with its own ordering page, tags with colors and multi-tagging (optionally stored with the files as portable tags), custom folder colors
- Multi-language UI in six locales; settings export/import as JSON; portable mode keeping all data next to the executable

## Roadmap
What is still open is in `ROADMAP.md`; the largest remaining items are folder compare and synchronized browsing, workspaces, multi-tag AND/OR filtering in the tag view, and metadata columns. Detailed delivery status lives in `CHECKLIST.md`; rationale in `PRD.md`.

## Distribution
Distributed as a standalone Windows executable (no install), published as a release on the
self-hosted Forgejo instance that owns this repository and republished on GitHub. The two
forges share one history; Forgejo's release workflow is the only thing that decides a version
and cuts a tag, and (given a `MIRROR_GITHUB_TOKEN` secret) pushes that tag to GitHub, where
`.github/workflows/release.yml` builds and publishes the same version. Each binary is told at
build time which forge to update from (`EDEN_RELEASES_API`/`EDEN_REPO_URL`, read by
`core::release`), so a copy from GitHub updates from GitHub and one from Forgejo from Forgejo.
Commits made on GitHub are brought back with `scripts/sync-from-github.ps1` (fast-forward only). `.github/workflows/build.yml` runs the lint/test/build checks on every GitHub push and is what the README's Build badge reports; the README badges each link to their source (releases, latest release, `LICENSE`, workflow runs, stargazers).

Releases are fully automated by Forgejo Actions (`.forgejo/workflows/`): pushing to `main`
works out the next version from the commits since the last `v*` tag (`Add …` = minor,
`Fix …`/other = patch, a `BREAKING CHANGE:` footer = major, docs/chore/refactor = no
release), bumps `Cargo.toml` and `Cargo.lock`, runs the tests, builds, tags the bumped
commit, and publishes three assets:

- `EdenExplorer.exe` — the program, downloaded in place by the in-app update check
- `SHA256SUMS.txt` — verified before anything is replaced (a release without it must not be installed)
- `EdenExplorer-<version>-windows-x64.zip` — program plus docs, for updating by hand

The app checks for its own updates against that same forge: `core::release` decides whether a
published release is newer than the running copy, `core::update` fetches it, verifies it against
`SHA256SUMS.txt` and installs it in place, and `gui::windows::update_ui` provides the status-bar
indicator and the offer/download/install modal. The running version is shown at the far left of
the status bar in every view, and both About and Settings > Advanced > Updates have "Check for
Updates" plus a "check automatically" toggle (at most one automatic check a day, persisted in its
own `update_state.bin`). All three surfaces drive the same check and the same modal - the Advanced
page reads what the last check found from the context-memory flag the status-bar indicator already
publishes, so it can never disagree with it.

Supporting scripts live in `scripts/`: `next-release.ps1` (decide the version and write the
release notes; `-Tag` writes the notes for an existing tag, which is what GitHub's workflow
runs), `update-version.ps1` (bump `Cargo.toml` + `Cargo.lock` together), `build-and-package.ps1`
(build and assemble the assets above), and `sync-from-github.ps1` (bring GitHub commits back to
Forgejo). See **Releases & CI/CD** in
`README.md` for the full rules.
