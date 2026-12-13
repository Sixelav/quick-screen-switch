# `quick-screen-switch` (`qss`)

Universal, native Windows 10/11 multi-monitor topology, HDR, per-monitor DPI, rotation, and visual preset switcher written in **Rust** using the Windows **CCD (`QueryDisplayConfig` / `SetDisplayConfig` / `DisplayConfigGetDeviceInfo`)**, **Direct2D**, and **GPUI** APIs.

## Architecture (3 Dedicated Binaries)

`quick-screen-switch` separates background responsiveness from rich GPU-accelerated visual editing so idle resource usage stays negligible:

| Binary | Role | Idle Footprint |
| --- | --- | --- |
| **`qss.exe`** (`qss-cli`) | Instant command-line & Stream Deck / AutoHotkey automation engine | Runs & exits in milliseconds |
| **`qss-tray.exe`** (`qss-tray`) | Pure-Win32 System Tray resident agent with `RegisterHotKey` & Direct2D Control Center popover | ~2–3 MB RAM, 0% CPU idle |
| **`qss-gui.exe`** (`qss-gui`) | On-demand GPU-accelerated 2D Visual Preset Editor (GPUI, Dark & Light themes, FR/EN) | 0 MB when closed |

All three binaries share the same human-readable `%APPDATA%\quick-screen-switch\config.toml` file and synchronize instantaneously via Win32 IPC.

## Key Capabilities

- **100% Hardware-Agnostic EDID Discovery** — Detects all physically connected displays (both **active** and **disabled/standby** in Windows Settings), extracting real EDID monitor names, stable PnP hardware IDs (`SAM-75CB#0`, `PHL-2F8B#0`), connector types (`DP`, `HDMI`, `USB-C`), HDR capabilities, and native modes (`known_monitors.json` capability cache preserves modes & DPI ranges even while a display is powered down in standby).
- **Complete Display State per Preset**:
  - Active / Disabled (Standby) topology & exact `(x, y)` virtual desktop coordinates
  - Primary display (`(0, 0)`) automatic coordinate translation
  - **Extend** & **Duplicate / Clone** display source-group pairing
  - Resolution & Refresh Rate (`Hz`)
  - **Per-Monitor HDR** (`on` / `off` / `toggle`, supporting both Windows 10/11 legacy `SET_ADVANCED_COLOR_STATE` and Windows 11 24H2+ `SET_HDR_STATE`)
  - **Per-Monitor DPI Scaling (`100%`–`500%`)** applied live without signing out
  - **Display Orientation (`0°`, `90°`, `180°`, `270°`)**
- **Interactive 2D Visual Preset Editor (`qss-gui.exe`)**:
  - Full-window responsive proportional 2D monitor canvas with 360° magnetic edge/corner/center snapping, live alignment guides, arrow-key nudging (`32px`, `Shift` for `4px`), and automatic anti-overlap + contiguity enforcement
  - Bidirectional Drag & Drop between the 2D canvas and the numbered Standby & Unplugged display shelf (with live spring-animated docking preview)
  - Compact 1-row Apple Inset Grouped preset sidebar and inline header preset bar (name, global shortcut recorder, and quick-cycle toggle)
  - Unified **`+ New preset`** workflow (*From current display* or *Blank preset*)
  - **15-Second Anti-Black-Screen Confirmation Modal** when testing or applying display changes (`Esc` to revert immediately, `Enter` to keep, automatic full hardware snapshot revert at `0s`)
  - **`.toml` Import / Export & Hardware Display Remapping** when migrating presets across PCs or replacing a monitor
- **Direct2D Per-Pixel-Alpha Dynamic Island Overlays**:
  - **6-Second Click-Through `Identify` OSD Pills** simultaneously displayed on every active physical monitor
  - **8-Second Clickable `Undo` Safety Pill** anchored on the *previous* primary monitor whenever a System Tray switch moves `Primary` to another room/TV
- **Anti-Cheat Safe Global Hotkeys** — Uses standard Win32 `RegisterHotKey` (zero low-level `WH_KEYBOARD_LL` hooks), supporting per-preset shortcuts and a global favorite-presets cycle shortcut.
- **Bilingual & Theme-Aware** — Native **Français** and **English** UI (with Windows language auto-detection) and **Dark / Light / System Auto** themes.

## Workspace Structure

```text
quick-screen-switch/
├── Cargo.toml              # Cargo workspace
└── crates/
    ├── qss-core/           # Display topology, CCD/HDR/DPI/Rotation, 2D layout, i18n, IPC & Direct2D overlays
    ├── qss-cli/            # Command-line binary (`qss.exe`)
    ├── qss-tray/           # Lightweight Win32 + Direct2D System Tray agent (`qss-tray.exe`)
    └── qss-gui/            # On-demand GPUI 2D Visual Preset Editor (`qss-gui.exe`)
```

## Build

```powershell
cargo build --workspace --release
```

The optimized binaries are produced in `target/release/`:
- `target/release/qss.exe`
- `target/release/qss-tray.exe`
- `target/release/qss-gui.exe`

## CLI Usage (`qss.exe`)

### 1. Inspect Connected Displays

```powershell
qss list
qss list --verbose
qss list --json
```

### 2. Multi-Monitor Presets (`config.toml`)

```powershell
# Save your current screen setup (including HDR, DPI scale, orientation & refresh rates)
qss preset save desk --hotkey "Ctrl+Alt+1"
qss preset save gaming --hotkey "Ctrl+Alt+2"

# List, inspect, or locate presets
qss preset list
qss preset show desk
qss preset path

# Apply a specific preset atomically
qss preset apply gaming
qss preset apply desk --allow-missing

# Cycle across presets (uses presets flagged `in_cycle = true`, or explicit names)
qss preset cycle
qss preset cycle desk gaming
```

### 3. Individual Monitor Controls

Target any display by its EDID short ID (`PHL-2F8B#0`), friendly name substring (`Philips`, `Odyssey`), or GDI name (`DISPLAY1`):

```powershell
# Toggle, enable, disable, or promote a monitor to Primary (0, 0)
qss monitor toggle Philips
qss monitor toggle Philips --primary
qss monitor enable PHL-2F8B#0 --position right --mode 3840x2160@144 --primary
qss monitor disable Philips
qss monitor primary Odyssey

# Toggle or set Per-Monitor HDR
qss monitor hdr Odyssey toggle
qss monitor hdr Philips on

# Change Per-Monitor DPI scaling live (without signing out)
qss monitor scale Philips 150
qss monitor scale Odyssey 100

# Rotate an active display (0, 90, 180, 270)
qss monitor rotate PL2783Q 90
qss monitor rotate PL2783Q 0
```

Add `--dry-run` to validate topology changes with the Windows display driver (`SDC_VALIDATE`) without altering active screens.

### 4. Configuration Import & Export (`.toml`)

```powershell
# Export all presets & settings, or export a single preset
qss config export backup.toml
qss config export gaming-preset.toml --preset gaming

# Merge or replace presets from a .toml file (with optional hardware ID remapping)
qss config import backup.toml
qss config import backup.toml --replace --remap OLD-1111#0=PHL-2F8B#0
```

## Privacy & Local Storage

`quick-screen-switch` runs **100% offline** with **zero network access, zero telemetry, and no administrator privileges required**:

- `%APPDATA%\quick-screen-switch\config.toml` — presets, hotkeys, language, and theme preferences.
- `%LOCALAPPDATA%\quick-screen-switch\known_monitors.json` — cached EDID monitor capabilities for offline/standby editing.
- `%LOCALAPPDATA%\quick-screen-switch\state.json` — last active preset and previous primary display fallback.

## License

Released under the [MIT License](LICENSE). See [SECURITY.md](SECURITY.md) for vulnerability reporting.
