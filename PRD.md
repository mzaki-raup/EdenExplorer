# EdenExplorer — Product Requirements Document

**Status:** Public alpha · **Version:** 1.23.0 at last review (`Cargo.toml` is authoritative) · **License:** MIT
**Platform:** Windows 10/11 (x64) · **Repo:** `git.zacx.net/owner/eden-explorer`, published on GitHub as `mzaki-raup/EdenExplorer` (a fork of `mtucciarone/EdenExplorer`)

> This PRD is reverse-engineered from the current codebase (`src/`) and kept
> in step with the README's feature tables, and is meant to be a living
> document. Sections marked **[Proposed]** are ideas raised for discussion —
> they are *not* commitments. The itemized backlog lives in `ROADMAP.md`;
> this document explains what the product is and why.
>
> *Last reviewed against v1.23.0.*

---

## 1. Product overview

EdenExplorer is a standalone, no-install file manager for Windows, built in
Rust with the egui immediate-mode GUI toolkit. It reaches the filesystem
through direct NT-level APIs and Win32/Shell COM interfaces rather than
higher-level abstractions, and ships as a single executable with no
telemetry and no background services.

**One-line positioning:** a fast, modern, free alternative to Windows File
Explorer for people who spend real time in a file manager.

## 2. Problem statement

Windows File Explorer is the default for hundreds of millions of users but
has stagnated: slow directory enumeration on large folders, a UI shaped by
constraints from a different era, limited organizational tools (no real
tagging, no persistent workspaces), and increasing amounts of
non-user-serving surface area. The main third-party alternatives split into
paid closed-source tools (FilePilot, Directory Opus) or slower
managed-runtime tools (Files Community).

EdenExplorer's bet is that a native-speed, open-source file manager with
modern organizational primitives can win the users who feel that friction
daily — developers, power users, and anyone managing large media or project
directories. Since the first alpha that bet has widened: the same window
now also replaces several adjacent tools those users keep open beside a
file manager — a terminal, a disk-space analyzer, an FTP/SFTP client, an
archive tool, and a read-only database browser.

## 3. Target users

| Persona | Needs | What the product does for them |
|---|---|---|
| **Power user / developer** | Fast navigation, keyboard control, many parallel contexts | Tabs + tab groups, up to three panes per tab, a command palette, rebindable shortcuts, a docked terminal with every installed shell, Git status, SQLite and server-database browsing |
| **Media / creative worker** | Visual browsing of large image and video folders | Gallery view in five sizes, image/GIF/video/audio preview, Quick Look, column + preview layouts, hover previews |
| **Organizer / knowledge worker** | Structure beyond folder hierarchy | Tags with colors and multi-tagging, favorites with custom icons, saved searches, per-folder view memory, bulk rename |
| **Administrator / homelab user** | Reaching other machines and understanding disks | SMB discovery, SFTP/FTP/FTPS/WebDAV/S3 locations, an SSH shell beside a server's files, WSL integration, Analyze Disk Usage with a fast MFT scan |
| **Privacy-conscious user** | No telemetry, no account, no install | Single portable executable, local-only settings, verified updates, MIT-licensed and auditable |
| **Multilingual user** | Native-language UI | Fluent-based i18n in 6 locales, OS-locale auto-detection |

## 4. Product principles

1. **Speed is the feature.** NT-level enumeration, async/streaming directory
   scans, cached drive and icon metadata. The UI never blocks on I/O, and
   nothing drawn every frame may make a system call (see `CLAUDE.md` for the
   times this was got wrong).
2. **Native behavior where users expect it.** File operations go through
   `IFileOperation`, which means real Explorer progress dialogs, real
   confirmation prompts, real Recycle Bin semantics — not reimplementations.
   Even the mouse wheel follows the Windows setting.
3. **No telemetry, no lock-in.** All state is local, in a documented folder,
   exportable and importable as JSON. The only network traffic is what the
   user asks for: remote locations, network browsing, and the update check.
4. **Portable by default.** One `.exe`, no installer, no runtime dependency;
   an `EdenExplorerData` folder next to it switches on portable mode.
   Optional helpers (voidtools Everything, 7-Zip) add capability but are
   never required.
5. **Every visible string is translatable.** No hardcoded UI text.
6. **Reading someone's data must not change it.** Every database view is
   read-only by construction, archives open read-only, and Git status never
   writes to a repository. A viewer that leaves files behind is a bug.
7. **Updates are verified or not installed.** A release without a published
   SHA-256 file is never installed automatically.

## 5. Current capabilities (implemented)

The README's feature tables are the authoritative, per-feature list. This
section describes each area at the level a product decision needs.

### 5.1 Navigation & window management
- Drive-root ("This PC") startup view listing all drives with type, capacity,
  and usage.
- Back / Forward / Up with full history persisted and restored across
  sessions, including per-folder selection memory.
- Breadcrumb address bar with click-to-edit, `>` menus listing each
  segment's subfolders, environment-variable expansion, drag-and-drop onto
  segments, and `shell:` / `::{GUID}` resolution through the Windows shell
  namespace.
- Tabbed browsing with per-tab loading state, pinned tabs, a multi-row tab
  strip, and a tab context menu (close others/left/right, pin, duplicate,
  add to favorites, save as tab group).
- **Tab groups** — named sets of folders that open as a batch of tabs; an
  entry can carry up to three panes so a split tab reopens as one.
- **Up to three panes per tab** — one full-height pane on the left, one or
  two stacked on the right, each with its own folder, layout, sort,
  selection, filter and history. Only the active pane responds to the
  keyboard.
- Sidebar with ten sections (Places, Storage, Cloud, Linux, Folders,
  Favorites, Tags, Saved Searches, Recent, Network), each hideable and
  reorderable; the Folders section is an Explorer-style tree.
- **Command palette** (`Ctrl+Shift+P`) over every command, Settings page,
  and favorite or recent folder.
- Spring-loaded folders, lists that scroll while a drag is held at their
  edge, and a flat view of every file under the current folder.
- Hand-painted window chrome; position and size restored across sessions
  and monitors; fullscreen/half-screen/custom size modes; a single-instance
  CLI that opens a folder as a tab in the running window.

### 5.2 View modes (six)
`ItemViewerDisplayMode` in `containers/structs.rs`:
- **Details** — the classic sortable table.
- **DetailPreview** — Details table plus a preview pane.
- **Gallery** — thumbnail grid in five sizes.
- **Columns** — macOS Finder-style progressive column browser.
- **ColumnPreview** — column browser plus preview pane.
- **Preview** — file list beside a large preview pane.

Table columns support show/hide, drag-resize, reorder, "size column to fit" /
"size all columns to fit", and multi-column sorting (Shift+Click adds,
Ctrl+Click removes). View mode, sort and columns persist **per folder**,
compared against the user's own defaults. The three preview layouts follow
the selection, including with the arrow keys.

### 5.3 File operations
- Cut / copy / paste / rename / delete / properties, via context menu and
  keyboard, through `IFileOperation`.
- Copy and move run through `robocopy` with live progress, pause/resume and
  cancel; transfers sharing a disk are **queued**; an optional **verify after
  copy** compares every copied file with its source.
- **Conflict resolution** — a themed Replace / Skip / Keep Both dialog with
  Apply To All and Replace Only If Newer / Larger, shared by paste, drag-and-
  drop and Send To. Keep Both stages the copy so the original is never opened
  for writing; Replace recycles the existing item first.
- **Undo/Redo** for Rename, Bulk Rename, Move and Copy — in-memory, capped
  at 50 entries, covering conflict-resolved operations too.
- Delete → Recycle Bin by default; **Delete Permanently** as an explicit
  action with the native warning; full Recycle Bin browsing and restore.
- Inline rename with the Explorer click-pause-click gesture; **Bulk Rename**
  with live preview, regex and placeholders, and collision detection.
- **Checksums**, **Compress to zip**, **Create Shortcut**, **Send To**
  destination groups, and **New File** from built-in or user templates.
- Selection tools: Invert, Select By Pattern, an optional checkbox column.
- Drag and drop within and between panes, onto breadcrumbs, tabs and sidebar
  folders, and out to native Windows targets.
- Optional Windows shell context-menu integration, and **custom context-menu
  commands** with icons, submenus, and automatic refresh when a command's
  work lands in the folder (watched, not timed).

### 5.4 Preview system
`core/preview.rs` (plus `video.rs`, `audio.rs`, `mermaid.rs`,
`syntax_highlight.rs`) produces typed payloads rendered by
`containers/itemviewer_preview.rs` and by **Quick Look** (`Space`):
- Plain text with encoding sniffing, **syntax highlighting** for code, and
  rendered **Markdown** including natively drawn Mermaid flowcharts and
  sequence diagrams.
- Images (PNG, JPEG, BMP, WebP, TIFF, ICO, AVIF), **SVG**, and **animated
  GIFs** with play/pause, stop, frame stepping and a seek bar.
- **Video** through Media Foundation and **audio** with a drawn waveform;
  neither ever starts or loops on its own.
- **Documents** — PDF (first page rendered, text fallback), Word, Excel,
  PowerPoint, and EPUB chapters in reading order.
- **Fonts**, and **archives** shown as a collapsible tree with VS Code's
  Material Icon Theme icons.
- **Find in preview**, selectable text, and right-click to copy.
- Previews are size-capped so a decompression bomb is refused rather than
  exhausting memory.

### 5.5 Search, filter & sorting
- **Type-to-filter** in the current folder: plain text, wildcards, or a
  regular expression, with Hide Matches and kind chips.
- **Global search** (`Ctrl+F`) with a "This folder" / "Everywhere" scope,
  powered by voidtools Everything when available with a built-in fallback
  that accepts the same syntax: wildcards, keywords, and `ext:` / `size:` /
  `modified:` / `content:` filters. Results open as an ordinary tab.
- **Saved Searches** in the sidebar (capped at 50).

### 5.6 Organization
- **Favorites** — reorderable, with custom icons (1,500+ Phosphor glyphs or
  an image file), managed on their own Settings page.
- **Tags, including multi-tagging** — colored tag groups, row tints, a Tags
  column of chips, a dedicated tab per tag (combinable with other tags,
  Match all or Match any), and optional **portable tags**
  stored with the files themselves (an NTFS stream, or a hidden sidecar on
  other drives).
- **Recent locations** (20), custom folder colors.

### 5.7 Archives and databases
- **Archives** — extract zip, 7z, tar and the common compressed variants
  natively (rar, ISO and CAB through 7-Zip when installed), with progress,
  cancel, no overwriting, and path-escape refusal; browse an archive like a
  read-only folder in every view.
- **SQLite** — a `.db`/`.sqlite` file opens as a folder of tables and views
  with paged row grids. Strictly read-only, and a read leaves the folder
  byte-identical even for WAL-mode databases.
- **Server stores as folders**, all read-only: Redis (keys split on `:`),
  CouchDB, MongoDB, Elasticsearch/OpenSearch, Meilisearch, Qdrant and Apache
  Solr — stores are folders, documents are `.json` files, so preview, Quick
  Look and syntax highlighting work unchanged. Every listing pages by cursor
  or key rather than offset.

### 5.8 Network & remote locations
- SMB by address (`\\SERVER\Share`) or from the sidebar, with discovery over
  NetBIOS, a subnet sweep, **mDNS** and **WS-Discovery**; every candidate is
  verified over SMB before it is shown, and an unlistable server says why.
- **Remote locations** — SFTP, FTP, FTPS, WebDAV and S3-compatible storage,
  browsed like folders with preview, open, upload, download, rename, delete
  and new folders.
- **SSH shell** beside an SFTP location's files, following the folder.
- Credentials live in Windows Credential Manager; a portable copy can carry
  them sealed with AES-256-GCM under an Argon2id passphrase key.
- Settings > Network adds, edits and orders locations and protocol groups.

### 5.9 Terminal & developer tools
- A **terminal pane** docked under or beside the file view, one set of
  session tabs per tab, offering every installed shell — Command Prompt,
  Windows PowerShell, PowerShell 7, Git Bash, Nushell, MSYS2/Cygwin and each
  WSL distribution — starting in and optionally following the current
  folder. Right-click copies or pastes; drag-selection scrolls the history.
- **Open Terminal** starts a separate window in the chosen program,
  optionally elevated.
- **WSL layout** — inside a distribution, files and that distribution's
  shell sit side by side.
- **Git status** — branch and change count in the status bar, per-file
  letters in the list; read-only, no Git installation needed.

### 5.10 Disk usage & performance tooling
- **Analyze Disk Usage** for any folder or drive: size tree, cushion
  treemap, sunburst, file types, largest files and folders, age breakdown,
  filters, duplicate finder, snapshots and compare, CSV/HTML/JSON export,
  cleanup actions with undo, and Storage Sense-style cleanup shortcuts.
- A **fast MFT scan** for whole NTFS drives, run in a small elevated helper
  after one UAC prompt, falling back to a parallel folder scan.
- A **Performance panel** (`Ctrl+K`) with live load time, frame time and
  memory, **Benchmark This Folder** and **Benchmark This Drive**.

### 5.11 Theming & appearance
- Dark/light modes, each with its own fully independent palette.
- Twelve prebuilt two-color presets, 19 accent swatches, and **custom
  themes** that save and restore the *entire* edited palette.
- **Granular per-surface color overrides** with hex/RGB/HSL input, and a
  **Live Preview** panel mocking up every themed surface.
- Layout options: row density, sidebar width, tab gap, tab corner radius,
  minimum tab width, and a configurable preview frame.
- Any installed font, adjustable text size, themes exported/imported as JSON.

### 5.12 Customization
- **Rebindable keyboard shortcuts** (Settings > Shortcuts) with conflict
  detection and per-row reset.
- **Customizable toolbar** — reorder, add and remove buttons and separators.
- **Context menu order** — rearrange the sections of the right-click menu.
- Behavior settings covering double-click-to-go-up, middle-click-new-tab,
  session restore, default view and search scope, notification and toast
  behavior, transfer queueing and verification, the terminal program, and
  mouse wheel lines per notch.

### 5.13 System integration
- Portable devices (iPhone/Android/MTP) and raw/unmounted drive detection.
- Cloud folders (OneDrive, Dropbox, Google Drive, iCloud Drive, Box) and WSL
  distributions listed automatically; Eject for mounted ISO/VHD images.
- CLI accepts real paths plus `::MY_PC::`, `::RECYCLE_BIN::` and `shell:`
  monikers, forwarded to the running instance.
- Real per-file shell icons and the genuine "This PC" icon.

### 5.14 Persistence, settings & updates
Each concern is stored as its own small file under
`%LOCALAPPDATA%\ExplorerEden\` (or `EdenExplorerData` beside the executable
in portable mode) rather than one settings blob, so unrelated features never
share a positional struct. Settings are organized into fifteen categories:
General, Behavior, Startup & Window, Appearance, Sidebar, Toolbar,
Favorites, Context Menu, Context Menu Order, Send To, Tab Groups, Tags,
Network, Shortcuts and Advanced. **Export/Import Settings** moves everything
as one JSON file; custom commands, Tab Groups, Send To and themes each have
their own scoped export; **Reset Data** clears one data set at a time.

**Updates.** The app checks the forge it was downloaded from (at most once a
day automatically, or on demand from About, Settings > Advanced, or the
status bar), downloads the new executable over HTTPS, verifies it against
the release's `SHA256SUMS.txt`, installs it in place with the old copy kept
aside until the next start, and restarts. Releases are cut automatically
from commits on `main` (see README, **Releases & CI/CD**).

### 5.15 Internationalization
Fluent (`.ftl`) bundles for `en-US`, `id-ID`, `ja-JP`, `zh-CN`, `zh-HK`,
`zh-TW`, embedded via `rust-embed`, with OS-locale detection at startup.

## 6. Non-goals

- **Cross-platform support (macOS/Linux).** The product depends deeply on
  Win32/NT/Shell APIs; portability would mean a different product.
- **Cloud storage sync as a first-party feature.** Cloud *folders* are
  listed in the sidebar; syncing stays with each provider's own client.
- **Being a file editor** — preview is read-only by design.
- **Being a database client.** Stores are browsed read-only; writing to a
  live database through file-manager gestures (select all, Delete) with no
  Recycle Bin is a risk the product declines.
- **Telemetry or analytics of any kind**, including opt-in.
- **Changing Windows itself** — registering as the default file manager
  means rewriting shell registry keys that, if left dangling, stop folders
  opening system-wide. Not planned.

## 7. Known gaps & quality risks

These are real, verified issues in the current build, not speculation:

1. **Shift+Delete's modifier is not reliably observed** — `i.modifiers.shift`
   has been measured as unset at the moment the `Delete` keypress is
   processed. The context-menu "Delete Permanently" entry is the reliable
   path. Root cause undiagnosed.
2. **Markdown right-click-copy over-includes** — the paragraph under the
   pointer contributes its whole text rather than only the selected portion,
   because egui collapses a label's selection on any button press. A clean
   fix needs a custom rich-text widget or upstream egui changes.
3. **No automated UI coverage.** About 490 unit tests cover the
   platform-independent logic (path models, protocol clients against
   stand-in servers, persistence round-trips, release/version logic) and run
   in CI on every branch, but nothing exercises the egui widget tree; UI
   regressions are caught by hand through the `eden-explorer-ui-test` skill,
   whose synthetic input is itself fragile (focus stealing, stale
   coordinates — documented at length in `CLAUDE.md`).
4. **`postcard`-persisted structs have no per-field migration.** Appending a
   field makes an old file fail to decode as a whole. Structs with real user
   data behind them (`CustomThemeEntry`, tab groups) have explicit frozen
   legacy shapes to fall back on; `ThemePalette` and `AppSettingsSnapshot`
   do not, so a new field in either resets that file once for existing
   users. New settings therefore go into their own small files or
   `ui_prefs.json`.
5. **i18n completeness is unenforced** — a key missing from a non-English
   locale fails silently. A checker script exists
   (`.claude/skills/i18n-sync-check/`) but isn't wired into CI.
6. **Lint debt.** The codebase carries roughly 300 clippy warnings and has
   never been run through rustfmt, so CI reports both without failing on
   them.
7. **Find in preview misses matches inside Markdown code blocks and table
   cells**, which render through a different path than the one the
   highlighter walks.
8. **No Accessibility tree.** Every surface is hand-drawn by egui and
   nothing is exposed to screen readers.

## 8. Proposed enhancements **[Proposed]**

The itemized backlog, with effort estimates, is `ROADMAP.md`. The themes
that matter most:

### 8.1 Reliability & engineering health
- **Diagnose the Shift+Delete modifier issue properly**, or document it as
  an upstream limitation and give every modifier-dependent shortcut a menu
  equivalent.
- **Wire `i18n-sync-check` into CI** so an untranslated key fails the build.
- **A migration path for `ThemePalette` / `AppSettingsSnapshot`** — decode
  into versioned shapes and upgrade field by field, so adding a setting
  stops resetting anyone's colors.
- **A scripted UI regression suite** on top of the ui-test skill.
- **Local-only crash logging** — write panics to a file in app data with a
  "copy diagnostics" button, no network involved.
- **Clear the clippy backlog and adopt rustfmt**, each as its own deliberate
  change, so CI can start denying warnings.

### 8.2 Organization & workflow
- **Workspaces** — extend tab groups to capture view mode, sort and sidebar
  state as well as folders and panes.
- **Folder compare and synchronized browsing** across panes.
- **Smart folders** — saved searches with rules that behave like folders.

### 8.3 File operations
- **Copy To / Move To** with a folder picker and recent destinations.
- **Undo for Delete**, restoring the last deletion from the Recycle Bin.
- **Open With…**, symbolic links and junctions, batch attributes and
  timestamps, split/join, secure delete.

### 8.4 Metadata & preview
- **Extra columns** — dimensions, duration, EXIF date, author, page count.
- **Rich `.docx` preview** — currently text extraction only.
- **A persistent index for the built-in search engine**, at the cost of a
  background process the "no background services" principle would have to
  explicitly accept.

### 8.5 Accessibility & extensibility
- **AccessKit / screen-reader support**, which would also give UI automation
  something sturdier than screen coordinates.
- **A high-contrast theme and a UI scale control.**
- **A documented plugin manifest** (command + icon + match rules + optional
  preview handler), growing out of custom context-menu commands, or user
  scripting.

## 9. Success metrics **[Proposed]**

No telemetry means these have to be observable externally or measured
locally:
- **Adoption:** release download counts on both forges, stars, issue volume.
- **Performance (measured locally, per release):** cold-start to first
  interactive frame; time to list a 10k-entry directory; memory at idle with
  5 tabs open. The Performance panel and Benchmark This Folder / Drive
  already produce these numbers on demand; what is missing is recording them
  per release so they are comparable over time.
- **Quality:** open bug count and median time-to-close; number of releases
  needing a same-week patch release.
- **Reach:** locale coverage (currently 6) and share of untranslated keys
  (target: zero, enforced by CI).

## 10. Open questions

1. Is cross-platform support genuinely out of scope forever, or deferred?
   It affects how much Win32-specific coupling is acceptable in `core/`.
2. Should search grow into a persistent index (fast, but a background
   service and disk cost) or stay on-demand?
3. Is a plugin model desirable, or does it conflict with the "no lock-in,
   minimal surface" principle?
4. What is the intended Windows 10 support commitment? The README hedges
   ("users reported no issues... cautious in declaring official support").
5. Should the app ever offer an installer/Store presence, or is portable-only
   a permanent stance?
6. Should any database store ever become writable, and if so behind what
   confirmation?
7. Is "public alpha" still the right label for a 1.x version that updates
   itself, or is it time to state a stability commitment?

---

*Companion documents: `README.md` (the per-feature list and changelog),
`ROADMAP.md` (the backlog), `CHECKLIST.md` (delivery status), `CLAUDE.md`
(engineering conventions and known traps), `.claude/skills/` (project
skills for testing, patterns, design review, i18n).*
