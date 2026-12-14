# MediaHub

A native media engine for Windows — browsing, streaming, and downloading
media without the Electron bloat. Rebuilt from scratch.

## Status

Fresh start. The previous codebase was cleared in December 2026, and the
new implementation will land here piece by piece. Until the first code
drop, this repository holds only this README and the landing page.

The landing page is live at
[marwanmohsenahmed.github.io/media-hub](https://marwanmohsenahmed.github.io/media-hub/),
and earlier builds remain on the
[Releases](https://github.com/MarwanMohsenAhmed/media-hub/releases) page.

## Direction

What the rebuild is aiming for:

- **Native Rust, no Electron** — a small, fast Windows desktop app.
- **Parallel download engine** — byte-range chunks and HLS playlists,
  merged with FFmpeg into a clean MP4/MKV.
- **Built-in browser with stream sniffing** — catch live media streams
  from the pages you are already looking at.
- **Local library** — downloads, watch-later, and subscriptions stored
  on your machine, not in someone else's cloud.

These are goals for the new codebase, not shipped features. Sections for
installation and usage will appear here as the rebuild lands.

## Repository layout

| Path | What it is |
| --- | --- |
| `docs/` | Landing page, served by GitHub Pages |
| `README.md` | This file |

Source directories will be added as the new implementation takes shape.

## Development

Nothing to build yet. Setup and build instructions will be added together
with the first code drop, and every command listed here will be one that
actually runs.
