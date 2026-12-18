use clap::{Parser, Subcommand};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use virevent_core::{
    DisableMonitorOptions, DisplayOrientation, EnableMonitorOptions, HdrAction, ImportMode,
    ModeSpec, Placement, ToggleMonitorOptions, ToggleMonitorOutcome, VireventError, config_export,
    config_import, list_topology, monitor_disable, monitor_enable, monitor_set_hdr,
    monitor_set_orientation, monitor_set_primary, monitor_set_scale, monitor_toggle, preset_apply,
    preset_config_path, preset_cycle, preset_delete, preset_load_all, preset_save,
};

#[derive(Debug, Parser)]
#[command(
    name = "virevent",
    version,
    about = "Virevent — Universal Windows multi-monitor topology & preset switcher"
)]
struct Cli {
    /// Optional path to a custom `config.toml` file (defaults to `%APPDATA%\virevent\config.toml`)
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// List all physically connected displays (active and disabled) with their EDID IDs, HDR, DPI, and modes
    List {
        /// Display extended EDID metadata, device paths, HDR, DPI range, and supported refresh rates
        #[arg(short, long)]
        verbose: bool,

        /// Output full topology as JSON
        #[arg(long)]
        json: bool,
    },

    /// Save, apply, cycle, or inspect multi-monitor presets stored in `config.toml`
    Preset {
        #[command(subcommand)]
        action: PresetCommand,
    },

    /// Enable, disable, toggle, set primary, HDR, DPI scale, or rotate any individual monitor
    Monitor {
        #[command(subcommand)]
        action: MonitorCommand,
    },

    /// Import or export `.toml` preset configurations
    Config {
        #[command(subcommand)]
        action: ConfigCommand,
    },
}

#[derive(Debug, Subcommand)]
enum PresetCommand {
    /// List all saved presets in `config.toml`
    List,

    /// Show the detailed monitor layout of a specific saved preset
    Show {
        /// Preset name
        name: String,
    },

    /// Capture the current Windows display layout and save it as a named preset
    Save {
        /// Preset name (e.g. `desk`, `gaming`, `cinema`)
        name: String,

        /// Optional global hotkey binding registered by `virevent-tray` (e.g. `Ctrl+Alt+1`)
        #[arg(long)]
        hotkey: Option<String>,
    },

    /// Apply a saved preset atomically
    Apply {
        /// Preset name to apply
        name: String,

        /// Ignore enabled monitors in the preset that are currently unplugged
        #[arg(long)]
        allow_missing: bool,

        /// Validate with the Windows display driver (SDC_VALIDATE) without changing screens
        #[arg(long)]
        dry_run: bool,
    },

    /// Cycle through presets in order (uses presets flagged `in_cycle` if no names are given)
    Cycle {
        /// Optional ordered list of preset names to cycle through
        #[arg(num_args = 0..)]
        names: Vec<String>,

        /// Ignore enabled monitors in the target preset that are currently unplugged
        #[arg(long)]
        allow_missing: bool,

        /// Validate with the Windows display driver (SDC_VALIDATE) without changing screens
        #[arg(long)]
        dry_run: bool,
    },

    /// Delete a saved preset from `config.toml`
    Delete {
        /// Preset name to remove
        name: String,
    },

    /// Print the resolved path to `config.toml`
    Path,
}

#[derive(Debug, Subcommand)]
enum MonitorCommand {
    /// Enable (or reconfigure) a specific monitor by EDID ID (e.g. `PHL-2F8B#0`) or name (e.g. `Philips`)
    Enable {
        /// Monitor selector: EDID short ID (`PHL-2F8B#0`), name substring (`Philips`), or `DISPLAY1`
        monitor: String,

        /// Placement relative to active desktop: `right` (default), `left`, `above`, `below`, or `X,Y`
        #[arg(short, long)]
        position: Option<Placement>,

        /// Resolution and optional refresh rate override: `WIDTHxHEIGHT` or `WIDTHxHEIGHT@HZ` (e.g. `3840x2160@144`)
        #[arg(short, long)]
        mode: Option<ModeSpec>,

        /// Also make this monitor the PRIMARY display at (0, 0)
        #[arg(long)]
        primary: bool,

        /// Validate with the Windows display driver (SDC_VALIDATE) without changing screens
        #[arg(long)]
        dry_run: bool,
    },

    /// Disable (detach from desktop) a specific monitor, restoring a fallback primary if needed
    Disable {
        /// Monitor selector: EDID short ID, name substring, or `DISPLAYx`
        monitor: String,

        /// Optional monitor selector to promote as PRIMARY if the disabled monitor was primary
        #[arg(long)]
        fallback_primary: Option<String>,

        /// Validate with the Windows display driver (SDC_VALIDATE) without changing screens
        #[arg(long)]
        dry_run: bool,
    },

    /// Toggle a monitor: enable it if disabled, or disable it if active
    Toggle {
        /// Monitor selector: EDID short ID, name substring, or `DISPLAYx`
        monitor: String,

        /// Placement when enabling: `right` (default), `left`, `above`, `below`, or `X,Y`
        #[arg(short, long)]
        position: Option<Placement>,

        /// Resolution and optional refresh rate when enabling (e.g. `3840x2160@144`)
        #[arg(short, long)]
        mode: Option<ModeSpec>,

        /// Make this monitor PRIMARY when enabling it
        #[arg(long)]
        primary: bool,

        /// Optional monitor selector to promote as PRIMARY when disabling it
        #[arg(long)]
        fallback_primary: Option<String>,

        /// Validate with the Windows display driver (SDC_VALIDATE) without changing screens
        #[arg(long)]
        dry_run: bool,
    },

    /// Make an active monitor the PRIMARY display at (0, 0), shifting all other monitors accordingly
    Primary {
        /// Monitor selector: EDID short ID, name substring, or `DISPLAYx`
        monitor: String,

        /// Validate with the Windows display driver (SDC_VALIDATE) without changing screens
        #[arg(long)]
        dry_run: bool,
    },

    /// Enable, disable, or toggle HDR (High Dynamic Range) on an active HDR-capable display
    Hdr {
        /// Monitor selector: EDID short ID, name substring, or `DISPLAYx`
        monitor: String,

        /// HDR state: `on`, `off`, or `toggle` (defaults to `toggle`)
        #[arg(default_value = "toggle")]
        state: HdrAction,

        /// Validate without changing hardware HDR state
        #[arg(long)]
        dry_run: bool,
    },

    /// Set the per-monitor DPI scaling percentage (`100` to `500`) without signing out
    Scale {
        /// Monitor selector: EDID short ID, name substring, or `DISPLAYx`
        monitor: String,

        /// Scale percentage (e.g. `100`, `125`, `150`, `175`, `200`)
        percent: u32,

        /// Validate without changing DPI scale
        #[arg(long)]
        dry_run: bool,
    },

    /// Rotate an active display (`0`, `90`, `180`, or `270` degrees)
    Rotate {
        /// Monitor selector: EDID short ID, name substring, or `DISPLAYx`
        monitor: String,

        /// Orientation (`0` / `landscape`, `90` / `portrait`, `180`, `270`)
        orientation: DisplayOrientation,

        /// Validate with the Windows display driver without changing screens
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Export all presets (or a single preset via `--preset`) to a `.toml` file
    Export {
        /// Destination `.toml` file path
        file: PathBuf,

        /// Export only this specific preset name
        #[arg(long)]
        preset: Option<String>,
    },

    /// Import presets from a `.toml` file (merges by default, or replaces with `--replace`)
    Import {
        /// Source `.toml` file path
        file: PathBuf,

        /// Replace all existing presets instead of merging
        #[arg(long)]
        replace: bool,

        /// Optional hardware ID remapping pairs (`OLD_ID=NEW_ID`, repeatable)
        #[arg(long = "remap")]
        remaps: Vec<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("[ERROR] {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> virevent_core::Result<()> {
    let cfg_path = cli.config.as_deref();

    match cli.command {
        Commands::List { verbose, json } => {
            let topology = list_topology()?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&topology).unwrap_or_default()
                );
                return Ok(());
            }

            println!("=== Connected Displays ({}) ===", topology.monitors.len());
            for mon in &topology.monitors {
                println!("  {mon}");
                if verbose {
                    println!("      EDID ID      : {}", mon.id.short_id());
                    if !mon.id.device_path.is_empty() {
                        println!("      Device Path  : {}", mon.id.device_path);
                    }
                    if let Some(pref) = mon.preferred_resolution {
                        let hz = mon
                            .preferred_refresh_hz
                            .map(|h| format!(" @ {h}Hz"))
                            .unwrap_or_default();
                        println!("      Native Mode  : {pref}{hz}");
                    }
                    println!(
                        "      HDR          : {}",
                        if !mon.hdr_supported {
                            "Unsupported"
                        } else if mon.hdr_enabled {
                            "Supported (ON)"
                        } else {
                            "Supported (OFF)"
                        }
                    );
                    println!(
                        "      DPI Scale    : {}% (Recommended: {}%)",
                        mon.scale_percent, mon.recommended_scale_percent
                    );
                    println!("      Orientation  : {}", mon.orientation);
                    if !mon.supported_modes.is_empty() {
                        let top_modes: Vec<String> = mon
                            .supported_modes
                            .iter()
                            .take(6)
                            .map(|m| format!("{}x{}@{}Hz", m.width, m.height, m.refresh_hz))
                            .collect();
                        println!("      Top Modes    : {}", top_modes.join(", "));
                    }
                }
            }
            Ok(())
        }

        Commands::Preset { action } => match action {
            PresetCommand::Path => {
                let path = preset_config_path(cfg_path)?;
                println!("{}", path.display());
                Ok(())
            }

            PresetCommand::List => {
                let (cfg, path) = preset_load_all(cfg_path)?;
                let live = list_topology().ok();
                println!("Config file: {}", path.display());
                if cfg.presets.is_empty() {
                    println!(
                        "No presets saved yet. Run `virevent preset save <name>` to capture your current layout."
                    );
                    return Ok(());
                }

                println!("=== Saved Presets ({}) ===", cfg.presets.len());
                for (name, preset) in &cfg.presets {
                    let active_count = preset.monitors.iter().filter(|m| m.enabled).count();
                    let total_count = preset.monitors.len();
                    let is_current = live
                        .as_ref()
                        .is_some_and(|topo| preset.matches_topology(topo));
                    let active_badge = if is_current { " [CURRENT]" } else { "" };
                    let cycle_badge = if preset.in_cycle { " [CYCLE]" } else { "" };
                    let hotkey = preset
                        .hotkey
                        .as_deref()
                        .map(|hk| format!(" [Hotkey: {hk}]"))
                        .unwrap_or_default();

                    println!(
                        "  • {name}{active_badge}{cycle_badge}{hotkey} ({active_count}/{total_count} active)"
                    );
                }
                Ok(())
            }

            PresetCommand::Show { name } => {
                let (cfg, _) = preset_load_all(cfg_path)?;
                let preset = cfg
                    .presets
                    .get(&name)
                    .ok_or_else(|| VireventError::PresetNotFound(name.clone()))?;

                println!("=== Preset '{name}' ===");
                if let Some(ref hk) = preset.hotkey {
                    println!("Hotkey      : {hk}");
                }
                println!("Quick Cycle : {}", preset.in_cycle);
                for m in &preset.monitors {
                    let state = if m.enabled { "Enabled" } else { "Disabled" };
                    let primary = if m.primary { " [PRIMARY]" } else { "" };
                    let hdr = match m.hdr {
                        Some(true) => " [HDR:ON]",
                        Some(false) => " [HDR:OFF]",
                        None => "",
                    };
                    let details = if m.enabled {
                        let res = m
                            .resolution
                            .map(|r| r.to_string())
                            .unwrap_or_else(|| "auto".to_string());
                        let hz = m.refresh_hz.map(|h| format!("@{h}Hz")).unwrap_or_default();
                        let scale = m
                            .scale_percent
                            .map(|s| format!(" {s}%"))
                            .unwrap_or_default();
                        let rot = m.orientation.map(|o| format!(" {o}")).unwrap_or_default();
                        let pos = m.position.map(|p| format!(" pos {p}")).unwrap_or_default();
                        format!(" — {res}{hz}{scale}{rot}{pos}")
                    } else {
                        String::new()
                    };
                    println!("  [{state}]{primary}{hdr} {}{details}", m.label());
                }
                Ok(())
            }

            PresetCommand::Save { name, hotkey } => {
                let (path, preset) = preset_save(cfg_path, &name, hotkey)?;
                let active_count = preset.monitors.iter().filter(|m| m.enabled).count();
                println!(
                    "[OK] Saved preset '{name}' ({active_count}/{} monitors active) to {}",
                    preset.monitors.len(),
                    path.display()
                );
                Ok(())
            }

            PresetCommand::Apply {
                name,
                allow_missing,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let (preset, report) = preset_apply(cfg_path, &name, allow_missing, dry_run)?;
                let active_count = preset.monitors.iter().filter(|m| m.enabled).count();
                println!("{prefix}[OK] Applied preset '{name}' ({active_count} active displays)");
                for warn in &report.warnings {
                    eprintln!("[WARN] {warn}");
                }
                Ok(())
            }

            PresetCommand::Cycle {
                names,
                allow_missing,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let (chosen, preset, report) =
                    preset_cycle(cfg_path, &names, allow_missing, dry_run)?;
                let active_count = preset.monitors.iter().filter(|m| m.enabled).count();
                println!(
                    "{prefix}[OK] Cycled to preset '{chosen}' ({active_count} active displays)"
                );
                for warn in &report.warnings {
                    eprintln!("[WARN] {warn}");
                }
                Ok(())
            }

            PresetCommand::Delete { name } => {
                let path = preset_delete(cfg_path, &name)?;
                println!("[OK] Deleted preset '{name}' from {}", path.display());
                Ok(())
            }
        },

        Commands::Monitor { action } => match action {
            MonitorCommand::Enable {
                monitor,
                position,
                mode,
                primary,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let out = monitor_enable(&EnableMonitorOptions {
                    selector: monitor,
                    placement: position,
                    mode,
                    make_primary: primary,
                    dry_run,
                })?;
                if let Some(prev) = out.saved_previous_primary {
                    println!("{prefix}Saved previous primary: {prev}");
                }
                let prim_tag = if out.is_primary { " as PRIMARY" } else { "" };
                println!(
                    "{prefix}[OK] Enabled {} at {}{prim_tag}",
                    out.monitor_label, out.position
                );
                Ok(())
            }

            MonitorCommand::Disable {
                monitor,
                fallback_primary,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let out = monitor_disable(&DisableMonitorOptions {
                    selector: monitor,
                    fallback_primary,
                    dry_run,
                })?;
                if out.was_already_disabled {
                    println!("{prefix}[OK] {} was already disabled", out.monitor_label);
                } else {
                    if let Some(restored) = out.restored_primary_label {
                        println!("{prefix}Restored primary: {restored}");
                    }
                    println!("{prefix}[OK] Disabled {}", out.monitor_label);
                }
                Ok(())
            }

            MonitorCommand::Toggle {
                monitor,
                position,
                mode,
                primary,
                fallback_primary,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                match monitor_toggle(&ToggleMonitorOptions {
                    selector: monitor,
                    placement: position,
                    mode,
                    make_primary_on_enable: primary,
                    fallback_primary_on_disable: fallback_primary,
                    dry_run,
                })? {
                    ToggleMonitorOutcome::Enabled(out) => {
                        if let Some(prev) = out.saved_previous_primary {
                            println!("{prefix}Saved previous primary: {prev}");
                        }
                        let prim_tag = if out.is_primary { " as PRIMARY" } else { "" };
                        println!(
                            "{prefix}[OK] Enabled {} at {}{prim_tag}",
                            out.monitor_label, out.position
                        );
                    }
                    ToggleMonitorOutcome::Disabled(out) => {
                        if let Some(restored) = out.restored_primary_label {
                            println!("{prefix}Restored primary: {restored}");
                        }
                        println!("{prefix}[OK] Disabled {}", out.monitor_label);
                    }
                }
                Ok(())
            }

            MonitorCommand::Primary { monitor, dry_run } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let label = monitor_set_primary(&monitor, dry_run)?;
                println!("{prefix}[OK] Set {label} as PRIMARY at (0, 0)");
                Ok(())
            }

            MonitorCommand::Hdr {
                monitor,
                state,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let (label, enabled) = monitor_set_hdr(&monitor, state, dry_run)?;
                let tag = if enabled { "ON" } else { "OFF" };
                println!("{prefix}[OK] HDR {tag} on {label}");
                Ok(())
            }

            MonitorCommand::Scale {
                monitor,
                percent,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let (label, applied) = monitor_set_scale(&monitor, percent, dry_run)?;
                println!("{prefix}[OK] Set DPI scale to {applied}% on {label}");
                Ok(())
            }

            MonitorCommand::Rotate {
                monitor,
                orientation,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let (label, applied) = monitor_set_orientation(&monitor, orientation, dry_run)?;
                println!("{prefix}[OK] Set orientation to {applied} on {label}");
                Ok(())
            }
        },

        Commands::Config { action } => match action {
            ConfigCommand::Export { file, preset } => {
                config_export(cfg_path, &file, preset.as_deref())?;
                println!("[OK] Exported configuration to {}", file.display());
                Ok(())
            }

            ConfigCommand::Import {
                file,
                replace,
                remaps,
            } => {
                let mut remap_table = BTreeMap::new();
                for pair in remaps {
                    let (old_id, new_id) =
                        pair.split_once('=')
                            .ok_or_else(|| VireventError::InvalidFormat {
                                field: "remap",
                                value: pair.clone(),
                                expected: "OLD_ID=NEW_ID (e.g. OLD-1234#0=PHL-2F8B#0)",
                            })?;
                    remap_table.insert(old_id.trim().to_string(), new_id.trim().to_string());
                }

                let mode = if replace {
                    ImportMode::Replace
                } else {
                    ImportMode::Merge
                };
                let (saved_path, count) = config_import(cfg_path, &file, mode, &remap_table)?;
                println!(
                    "[OK] Imported {count} preset(s) into {}",
                    saved_path.display()
                );
                Ok(())
            }
        },
    }
}
