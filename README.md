# `quick-screen-switch` (`qss`)

Universal, native Windows 11 multi-monitor topology and preset switcher written in **Rust** using the Windows **CCD (`QueryDisplayConfig` / `SetDisplayConfig`)** and **GDI** APIs.

## Highlights

- **100% Hardware-Agnostic** — Works with any combination of monitors, TVs, drawing tablets, projectors, or laptop docks (any resolution, refresh rate, or desktop arrangement).
- **True EDID Hardware Discovery** — Detects all physically connected displays (both **active** and **disabled/disconnected** in Windows Settings), extracting real EDID monitor names, stable PnP hardware IDs (`SAM-75CB#0`, `PHL-2F8B#0`), output technologies (`HDMI`, `DisplayPort`), and native resolutions.
- **TOML Multi-Monitor Presets** — Capture your exact active/disabled displays, `(x, y)` coordinates, resolutions, refresh rates, and primary monitor into human-readable TOML presets (`%APPDATA%\quick-screen-switch\config.toml`), then apply or cycle through them in milliseconds.
- **Ad-Hoc Per-Monitor Controls** — Enable, disable, toggle, or promote any individual display by its EDID ID or friendly name without needing a full preset.
- **Atomic & Validated Switching** — Pre-validates every layout change with the GPU driver (`SDC_VALIDATE`) before committing atomically (`SDC_APPLY | SDC_SAVE_TO_DATABASE`), automatically translating coordinates so the primary display always sits at `(0, 0)`.
- **Zero Runtime Dependencies** — Single standalone `qss.exe` binary (~1 MB), no admin privileges required.

## Workspace Structure

```text
quick-screen-switch/
├── Cargo.toml          # Cargo workspace
└── crates/
    ├── qss-core/       # Reusable display topology, TOML preset engine & Win32 CCD/GDI bindings
    └── qss-cli/        # Command-line binary (`qss.exe`)
```

## Build

```powershell
cargo build --release
```

The optimized binary is produced at `target/release/qss.exe`.

## Usage

### 1. Discover Connected Displays

```powershell
qss list
qss list --verbose
qss list --json
```

### 2. Multi-Monitor Presets (`config.toml`)

Configure your screens once (via Windows Settings or `qss monitor ...`), save named presets, and switch or cycle instantaneously:

```powershell
# Capture your current screen setup into named presets
qss preset save desk --description "Triple monitor desk setup"
qss preset save salon --description "Living-room TV primary"

# List or inspect saved presets
qss preset list
qss preset show desk
qss preset path

# Apply a specific preset
qss preset apply salon
qss preset apply desk

# Cycle between 2 or more presets with a single command / shortcut
qss preset cycle desk salon
```

### 3. Individual Monitor Commands

Target any monitor by its EDID short ID (e.g. `PHL-2F8B#0`), friendly name substring (e.g. `Philips`, `Odyssey`), or GDI name (`DISPLAY1`):

```powershell
# Toggle a monitor on the right edge of the desktop
qss monitor toggle Philips

# Toggle a monitor and automatically make it PRIMARY when enabled (restoring previous primary when disabled)
qss monitor toggle Philips --primary

# Enable a monitor with explicit placement and mode
qss monitor enable PHL-2F8B#0 --position right --mode 3840x2160@144 --primary

# Disable a specific monitor
qss monitor disable Philips

# Promote an already-active monitor to PRIMARY at (0, 0)
qss monitor primary Odyssey
```

Add `--dry-run` to any `preset apply`, `preset cycle`, or `monitor` subcommand to validate the configuration with the Windows display driver (`SDC_VALIDATE`) without changing your active screens.

## Roadmap

- **Visual 2D Preset Editor (`qss-gui`)** — Interactive Direct3D GPUI multi-monitor canvas reading and writing `config.toml`.
- **Lightweight System Tray Agent (`qss-tray`)** — One-click preset switching from the Windows notification area and optional anti-cheat-friendly native global hotkeys (`RegisterHotKey`).
