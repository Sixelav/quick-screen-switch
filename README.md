<div align="center">

# Virevent

**Instant multi-monitor topology, HDR, per-monitor DPI scaling, refresh rate, and orientation switcher for Windows 10/11.**

[![CI](https://github.com/Sixelav/virevent/actions/workflows/ci.yml/badge.svg)](https://github.com/Sixelav/virevent/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Sixelav/virevent?display_name=tag&color=0071e3)](https://github.com/Sixelav/virevent/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20x64-0078D6?logo=windows)](https://github.com/Sixelav/virevent/releases/latest)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-dea584?logo=rust)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)

[Why Virevent?](#why-virevent) •
[Features](#features) •
[Quick Start](#installation--quick-start) •
[How It Works](#how-it-works) •
[CLI Reference](#cli-reference-vireventexe) •
[Build from Source](#building-from-source) •
[Privacy & Security](#privacy-security--anti-cheat-safety)

</div>

---

## Why Virevent?

If you regularly switch between a **multi-monitor desk setup**, a **single high-refresh gaming display**, a **living-room TV**, or a **vertical coding monitor**, Windows Display Settings quickly becomes tedious—especially when you also need to toggle **HDR**, change **DPI scaling**, adjust **refresh rates**, or re-enable a monitor left in standby.

**Virevent** lets you design named display presets visually (or capture your current setup in one click) and switch between them instantaneously via:

- a **System Tray Control Center** (`~2–3 MB RAM`, `0% CPU` idle),
- **global keyboard shortcuts** (anti-cheat safe), or
- a **fast CLI** built for **Stream Deck**, **AutoHotkey**, and scripts.

Written natively in **Rust** directly on top of the Windows **CCD**, **Direct2D**, and **GPUI** APIs—no Electron, no background browser engine, no admin rights required.

---

## Features

### Visual 2D Preset Editor (`virevent-gui.exe`)
- **Interactive 2D Monitor Canvas** — Arrange displays with 360° magnetic edge/corner/center snapping, live alignment guides, arrow-key nudging (`32px`, `Shift` for `4px`), and automatic anti-overlap & contiguity enforcement.
- **Standby & Unplugged Shelf** — Drag active monitors down to disable them, or drag disabled/standby displays back onto the canvas to enable them.
- **Complete Per-Monitor Controls** — Configure **Active / Standby**, **Primary display**, **Extend or Duplicate (Clone)**, **Resolution & Refresh Rate (Hz)**, **Per-Monitor HDR** (Windows 10/11 & Windows 11 24H2+), **Live Per-Monitor DPI Scaling (`100%`–`500%`)**, and **Rotation (`0°`, `90°`, `180°`, `270°`)**.
- **Unsaved Changes Protection** — Contextual confirmation modal prevents losing edits when closing the window or switching presets.
- **Portable Presets & Hardware Remapping** — Import/export `.toml` preset bundles and remap monitor IDs when migrating to another PC or replacing a screen.
- **Native Look & Localization** — Built-in **English** and **Français** UI (auto-detected from Windows) with **Dark**, **Light**, and **System Auto** themes.

### Built-in Safety Nets
- **15-Second Anti-Black-Screen Confirmation** — Testing a layout captures a full hardware snapshot first. Press `Enter` to keep, `Esc` to revert immediately, or let the 15s timer automatically restore your previous display state.
- **8-Second Clickable `Undo` Pill** — When switching from the System Tray moves your primary display to another room or TV, a floating Direct2D **Undo** pill appears on your *previous* primary monitor for 8 seconds.
- **6-Second `Identify` OSD Pills** — Displays sleek, click-through monitor number overlays simultaneously on every active physical screen.

### Hardware-Agnostic EDID Detection
- Identifies every physically connected monitor—**even when disabled/standby in Windows Settings**—using stable EDID hardware IDs (e.g. `SAM-75CB#0`, `PHL-2F8B#0`), friendly names, and connector types (`DP`, `HDMI`, `USB-C`).
- Caches supported resolutions, refresh rates, HDR capabilities, and DPI ranges in `known_monitors.json` so you can edit standby monitors offline.

### System Tray & Global Hotkeys (`virevent-tray.exe`)
- Ultra-lightweight pure-Win32 resident app with a **Direct2D Control Center popover** for 1-click preset switching.
- Supports **per-preset hotkeys** (e.g. `Ctrl+Alt+1`) and a **global favorite-cycle hotkey** to step through your selected presets.
- Optional **Start with Windows** toggle (per-user registry key, no UAC prompt).

---

## Installation & Quick Start

### 1. Download (Portable — No Installer Needed)

1. Go to the [**Latest Release**](https://github.com/Sixelav/virevent/releases/latest) page.
2. Download **`virevent-vX.Y.Z-windows-x64.zip`**.
3. Extract the archive into any folder of your choice (e.g. `C:\Tools\Virevent\`).

> [!NOTE]
> **Windows SmartScreen:** Because these open-source binaries are not yet signed with a commercial EV Authenticode certificate, Windows Defender SmartScreen may show a warning on first launch (*More info* → *Run anyway*).
>
> You can verify the integrity of the archive and executables against the release's `SHA256SUMS.txt`:
> ```powershell
> Get-FileHash .\virevent-v*-windows-x64.zip -Algorithm SHA256
> ```

### 2. First 60 Seconds

1. **Launch `virevent-tray.exe`** — A monitor icon appears in your Windows System Tray (enable *Start with Windows* in Settings if you want it ready at login).
2. **Create your first presets** — Click the tray icon and open the **Preset Editor** (`virevent-gui.exe`), then click **`+ New preset` → `From current display`** to snapshot your current layout, assign a hotkey, and save.
3. **Switch effortlessly** — Arrange a second preset (e.g. disable side monitors, enable HDR on your gaming screen or TV, change DPI), click **Test** (protected by the 15s revert modal), then **Save**. You can now switch anytime via the tray popover, your hotkeys, or `virevent.exe`.

---

## How It Works

**Virevent** is intentionally split into **three dedicated binaries** so that background responsiveness stays near-zero in memory while the visual editor can leverage full GPU acceleration only when you open it:

```text
                       ┌──────────────────────────────────────────┐
                       │    %APPDATA%\virevent\config.toml        │
                       │    + Win32 IPC instant synchronization   │
                       └───────┬─────────────┬──────────────┬─────┘
                               │             │              │
                 ┌─────────────▼────┐ ┌──────▼─────────┐ ┌──▼─────────────┐
                 │ virevent-tray.exe│ │virevent-gui.exe│ │  virevent.exe  │
                 │   System Tray    │ │   2D Editor    │ │   CLI Engine   │
                 │   ~2–3 MB idle   │ │  0 MB closed   │ │  Runs & exits  │
                 └──────────────────┘ └────────────────┘ └────────────────┘
```

| Binary | Role | Idle Footprint |
| --- | --- | --- |
| **`virevent-tray.exe`** | Pure-Win32 System Tray agent, Direct2D Control Center popover, global `RegisterHotKey` listener & 8s safety `Undo` pill | ~2–3 MB RAM, 0% CPU |
| **`virevent-gui.exe`** | On-demand GPU-accelerated 2D Visual Preset Editor (GPUI), 15s test modal, 6s Identify OSD & `.toml` Import/Export | 0 MB when closed |
| **`virevent.exe`** | Instant command-line engine for Stream Deck, AutoHotkey, batch scripts & terminal power users | Runs & exits in ms |

---

## Configuration & Local Files

All settings and presets live in a single, human-readable TOML file so you can back it up, version-control it, or edit it directly:

- **`%APPDATA%\virevent\config.toml`** — Presets, hotkeys, language, and theme preferences (written atomically with an inter-process lock to prevent corruption).
- **`%LOCALAPPDATA%\virevent\known_monitors.json`** — Cached EDID display capabilities for editing standby/offline monitors.
- **`%LOCALAPPDATA%\virevent\state.json`** — Last active preset and previous primary display fallback.

<details>
<summary><strong>Example <code>config.toml</code></strong></summary>

```toml
[settings]
language = "auto"   # "auto" | "en" | "fr"
theme = "auto"      # "auto" | "dark" | "light"
cycle_hotkey = "Ctrl+Alt+Space"

[presets.gaming]
hotkey = "Ctrl+Alt+2"
in_cycle = true

[[presets.gaming.monitors]]
id = "SAM-75CB#0"
name = "Odyssey OLED G8"
enabled = true
primary = true
position = { x = 0, y = 0 }
resolution = { width = 3440, height = 1440 }
refresh_hz = 175
hdr = true
scale_percent = 100

[[presets.gaming.monitors]]
id = "PHL-2F8B#0"
name = "Philips 272E"
enabled = false
```

</details>

---

## CLI Reference (`virevent.exe`)

`virevent.exe` accepts `--config <path>` globally if you want to target a custom `config.toml`, and `--dry-run` on topology commands to validate changes with the Windows display driver (`SDC_VALIDATE`) without altering active screens.

### Quick Examples

```powershell
# Inspect all connected displays (active & standby)
virevent list
virevent list --verbose

# Capture your current display layout as a preset
virevent preset save desk --hotkey "Ctrl+Alt+1"

# Apply or cycle presets (great for Stream Deck / AutoHotkey)
virevent preset apply gaming
virevent preset cycle

# Control an individual monitor by EDID ID, name substring, or GDI name
virevent monitor toggle Philips --primary
virevent monitor hdr Odyssey toggle
virevent monitor scale Philips 150
```

<details>
<summary><strong>Full CLI Command Cheatsheet</strong></summary>

#### 1. Inspect Connected Displays
```powershell
virevent list                  # Summary of active & standby displays with EDID IDs
virevent list --verbose        # Extended EDID metadata, device paths, HDR, DPI & modes
virevent list --json           # Machine-readable JSON output
```

#### 2. Manage & Switch Presets
```powershell
virevent preset save desk --hotkey "Ctrl+Alt+1"
virevent preset save gaming --hotkey "Ctrl+Alt+2"
virevent preset list
virevent preset show desk
virevent preset path
virevent preset apply gaming
virevent preset apply desk --allow-missing
virevent preset apply desk --dry-run
virevent preset cycle                      # Cycles through presets with `in_cycle = true`
virevent preset cycle desk gaming          # Cycles through an explicit list
virevent preset delete gaming
```

#### 3. Individual Monitor Controls
Target any monitor by its EDID short ID (`PHL-2F8B#0`), friendly name substring (`Philips`, `Odyssey`), or GDI name (`DISPLAY1`):

```powershell
# Power & topology
virevent monitor toggle Philips
virevent monitor toggle Philips --primary
virevent monitor enable PHL-2F8B#0 --position right --mode 3840x2160@144 --primary
virevent monitor disable Philips
virevent monitor primary Odyssey

# Per-monitor HDR
virevent monitor hdr Odyssey toggle
virevent monitor hdr Philips on
virevent monitor hdr Philips off

# Per-monitor DPI scaling (applied live without signing out)
virevent monitor scale Philips 150
virevent monitor scale Odyssey 100

# Display orientation (0, 90, 180, 270)
virevent monitor rotate PL2783Q 90
virevent monitor rotate PL2783Q 0
```

#### 4. Configuration Import & Export (`.toml`)
```powershell
# Export all presets & settings, or a single preset
virevent config export backup.toml
virevent config export gaming-preset.toml --preset gaming

# Merge or replace presets (with optional EDID hardware ID remapping)
virevent config import backup.toml
virevent config import backup.toml --replace --remap OLD-1111#0=PHL-2F8B#0
```

</details>

---

## Building from Source

### Prerequisites
- **Windows 10 or Windows 11 (x64)**
- **Rust stable toolchain** (Rust 2024 edition) + MSVC Build Tools

### Build & Verify

```powershell
# Clone the repository
git clone https://github.com/Sixelav/virevent.git
cd virevent

# Build optimized release binaries
cargo build --workspace --release

# Run tests & linter
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The compiled binaries are placed in `target/release/`:
- `target/release/virevent.exe`
- `target/release/virevent-tray.exe`
- `target/release/virevent-gui.exe`

<details>
<summary><strong>Workspace Structure</strong></summary>

```text
virevent/
├── Cargo.toml                  # Cargo workspace
└── crates/
    ├── virevent-core/          # CCD/HDR/DPI/Rotation, EDID cache, 2D layout, atomic storage, i18n, IPC & Direct2D overlays
    ├── virevent-cli/           # Command-line binary (`virevent.exe`)
    ├── virevent-tray/          # Lightweight Win32 + Direct2D System Tray agent (`virevent-tray.exe`)
    └── virevent-gui/           # On-demand GPUI 2D Visual Preset Editor (`virevent-gui.exe`)
```

</details>

---

## Privacy, Security & Anti-Cheat Safety

- **100% Offline** — Zero network access, zero telemetry, zero background updaters.
- **No Administrator Privileges Required** — Runs entirely in standard user space.
- **Anti-Cheat Safe Hotkeys** — Uses the standard Win32 `RegisterHotKey` API with **zero low-level keyboard hooks** (`WH_KEYBOARD_LL`), avoiding conflicts with kernel anti-cheat systems.
- **Crash-Safe Atomic Storage** — Configuration writes use temporary sibling files, flush/sync, an inter-process mutex, and Win32 atomic replacement (`MoveFileExW`) so crashes or power cuts never corrupt `config.toml`.
- **Vulnerability Reporting** — See [SECURITY.md](SECURITY.md) for our security policy and responsible disclosure process.

---

## License

Released under the [MIT License](LICENSE). See [CHANGELOG.md](CHANGELOG.md) for release history. Contributions, bug reports, and feature ideas are welcome via [GitHub Issues](https://github.com/Sixelav/virevent/issues).
