# Changelog

All notable changes to **Virevent** are documented in this file.
Format based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.3.0] - 2026-12-18

### Changed
- Rebranded the application, crates, and executables to **Virevent** (`virevent.exe`, `virevent-tray.exe`, `virevent-gui.exe`).
- Moved local configuration and capability cache directories to `%APPDATA%\virevent` and `%LOCALAPPDATA%\virevent`, and updated the Windows startup registry entry to `Virevent`.
- Simplified GitHub Release titles to the version number only and switched release notes to curated per-release changelogs without commit links.

## [0.2.1] - 2026-12-17

### Added
- Unsaved-changes confirmation modal in the visual preset editor when closing the window, switching presets in the sidebar, or creating a new preset.

### Changed
- Rewrote `README.md` with an architecture overview, quick-start instructions, SmartScreen SHA256 verification, and a collapsible CLI reference.
- Updated CI security audit step to run `cargo-audit` directly under least-privilege `contents: read` permissions.

## [0.2.0] - 2026-12-17

### Added
- Ultra-lightweight pure-Win32 System Tray agent (`virevent-tray.exe`) with Direct2D Control Center popover, global `RegisterHotKey` shortcuts, and 8-second clickable `Undo` safety pill.
- GPU-accelerated 2D Visual Preset Editor (`virevent-gui.exe`) with 360° magnetic snapping, standby display shelf, 6-second `Identify` OSD overlays, 15-second anti-black-screen confirmation modal, Dark/Light/System themes, and English/French localization.
- `.toml` configuration import/export with hardware EDID display remapping.
- Crash-safe atomic file writes with inter-process mutex locking and bounded TOML validation.
- Automated GitHub Actions CI and portable Windows x64 ZIP release pipeline with `SHA256SUMS.txt`.
