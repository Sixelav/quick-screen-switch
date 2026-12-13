# Security Policy

## Local-Only Privacy & Security Model

`quick-screen-switch` (`qss.exe`, `qss-tray.exe`, `qss-gui.exe`) is a **100% local, offline Windows utility**:

- **Zero network access & zero telemetry**: none of the binaries open network sockets, contact external servers, or collect analytics.
- **No elevated privileges required**: runs entirely under your standard Windows user account (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` when optional autostart is enabled).
- **Anti-cheat safe global shortcuts**: uses standard Win32 `RegisterHotKey` rather than low-level `WH_KEYBOARD_LL` keyboard hooks.
- **Local user files only**:
  - `%APPDATA%\quick-screen-switch\config.toml` — saved display presets and UI preferences.
  - `%LOCALAPPDATA%\quick-screen-switch\known_monitors.json` — cached EDID display capabilities for standby monitors.
  - `%LOCALAPPDATA%\quick-screen-switch\state.json` — last applied preset and fallback primary display state.

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.2.x` | Yes |
| `< 0.2.0` | No |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report suspected vulnerabilities privately via **GitHub Private Vulnerability Reporting** on the repository (`Security` tab → `Report a vulnerability`). Include:

1. Affected version and Windows build (`winver`).
2. Minimal steps or `.toml` payload to reproduce the issue.
3. Expected vs. actual impact.
