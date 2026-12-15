# MediaHub v3

A native Rust media app for browsing YouTube and downloading media from
YouTube and 1,000+ other sites — no Electron, designed to run well even
on weak devices without a modern GPU.

The landing page is live at
[marwanmohsenahmed.github.io/media-hub](https://marwanmohsenahmed.github.io/media-hub/),
and earlier builds remain on the
[Releases](https://github.com/MarwanMohsenAhmed/media-hub/releases) page.

## What ships today

**Desktop app** (`apps/mh-desktop`, GPUI) with nine real screens:

- **Home** — category feeds (Trending, Music, Gaming, Tech, News,
  Sports, Education) with cursor pagination
- **Search** — videos, channels, and playlists with filter pills
- **Channel** — header, subscribe toggle, video grid
- **Playlist** — header, download-all, video grid
- **Watch** — metadata, 1-click quality presets, optional exact-format
  probe, related videos, watch-history recording
- **External URL** — paste any TikTok/X/Twitch/Vimeo/direct link and
  download it through yt-dlp
- **Downloads** — live progress, speed/ETA, filter tabs, full
  pause/resume/cancel/play/folder/remove controls
- **Library** — watch history and subscriptions
- **Settings** — 1-click toolchain setup (yt-dlp/FFmpeg/Deno) with live
  progress and hot-reload, download preferences, Dark/Light theme,
  English/Arabic UI switching, cache and history maintenance

Design rules: semantic color tokens only (custom themes are data, not
code), every user-visible string in one catalog (Arabic included),
unified stroke icons, coral/amber identity.

**CLI** (`apps/mh-cli`): `doctor`, `setup`, `feed`, `search`, `probe`,
`download`, plus smart routing — paste a URL to download, type words to
search. Ctrl+C pauses leaving a resumable `.part` file.

## Architecture

Six standalone engines under `engines/`, each with **zero dependencies
on any other workspace crate**. Only apps compose them.

| Engine | Responsibility |
| --- | --- |
| `mh-router` | Classify omni-bar input: YouTube video/playlist/channel, external media URL, search query |
| `mh-tools` | Detect and 1-click install yt-dlp, FFmpeg, Deno |
| `mh-storage` | SQLite (sqlx, runtime queries only): settings, downloads, history, subscriptions, search history; self-heals schema conflicts by backing up the old DB |
| `mh-thumbnails` | Disk thumbnail cache: coalesced fetches, 6-parallel cap, atomic writes, pruning |
| `mh-youtube` | Fast browsing via rustypipe (git-pinned) with an oxipipe fallback backend behind one API; TTL caches, panic recovery |
| `mh-downloader` | yt-dlp probe + runner: codec-aware presets (capped presets prefer H.264 for weak devices), exact progress, queue with pause/resume/cancel |

## Build and run

```sh
cargo run --release -p mh-desktop   # desktop app (binary: media-hub)
cargo run --release -p mh-cli -- doctor
cargo test --workspace
cargo clippy --all-targets -- -D warnings
```

External crates are pinned once in root `[workspace.dependencies]` and
inherited with `workspace = true`. Release profile: `opt-level = 3`,
thin LTO, one codegen unit, stripped symbols.

## Known deferred hardening

Honest list, scheduled with later modifications rather than hidden:

- Tool readiness probe can false-report MISSING when a version probe
  exceeds its 4s timeout on slow devices (confirmed live; fix planned)
- Download progress can reset between video/audio streams; no stall
  watchdog/retry yet; probe and download each re-extract
- No playlist batching/download-archive, cookies, proxy, SponsorBlock,
  or metadata embedding yet
- YouTube auto-dub/subtitle/translated-title handling designed, not built
- Watch view has no in-app playback or duration (upstream metadata
  limitation); Watch in Browser covers playback
- Feed merge quality and English category queries need tuning
- Text input has no IME composition or mouse selection yet
- No Windows icon embedded yet; no backdrop blur in GPUI 0.3

## Repository layout

| Path | What it is |
| --- | --- |
| `Cargo.toml` | Workspace manifest: shared pins, release profile |
| `engines/` | The six standalone engine crates |
| `apps/mh-cli` | Command-line app |
| `apps/mh-desktop` | GPUI desktop app |
| `docs/` | Landing page, served by GitHub Pages |
