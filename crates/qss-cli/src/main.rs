use clap::{Parser, Subcommand};
use qss_core::{
    DisableMonitorOptions, EnableMonitorOptions, ModeSpec, Placement, ToggleMonitorOptions,
    ToggleMonitorOutcome, list_topology, monitor_disable, monitor_enable, monitor_set_primary,
    monitor_toggle, preset_apply, preset_config_path, preset_cycle, preset_delete, preset_load_all,
    preset_save,
};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "qss",
    version,
    about = "quick-screen-switch — Universal Windows multi-monitor topology & preset switcher"
)]
struct Cli {
    /// Optional path to a custom `config.toml` file (defaults to `%APPDATA%\quick-screen-switch\config.toml`)
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// List all physically connected displays (active and disabled) with their EDID IDs and modes
    List {
        /// Display extended EDID metadata, device paths, and supported refresh rates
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

    /// Enable, disable, toggle, or set primary on any individual monitor by EDID ID or name
    Monitor {
        #[command(subcommand)]
        action: MonitorCommand,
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

        /// Optional human-readable description
        #[arg(short, long)]
        description: Option<String>,

        /// Optional global hotkey binding reserved for Step 2 Tray daemon (e.g. `Ctrl+Alt+F1`)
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

    /// Cycle through two or more presets in order (ideal for a single keyboard shortcut)
    Cycle {
        /// Ordered list of preset names to cycle through (e.g. `qss preset cycle desk gaming`)
        #[arg(required = true, num_args = 2..)]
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

fn run(cli: Cli) -> qss_core::Result<()> {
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
                        "No presets saved yet. Run `qss preset save <name>` to capture your current layout."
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
                    let hotkey = preset
                        .hotkey
                        .as_deref()
                        .map(|hk| format!(" [Hotkey: {hk}]"))
                        .unwrap_or_default();
                    let desc = preset
                        .description
                        .as_deref()
                        .map(|d| format!(" — {d}"))
                        .unwrap_or_default();

                    println!(
                        "  • {name}{active_badge}{hotkey} ({active_count}/{total_count} active){desc}"
                    );
                }
                Ok(())
            }

            PresetCommand::Show { name } => {
                let (cfg, _) = preset_load_all(cfg_path)?;
                let preset = cfg
                    .presets
                    .get(&name)
                    .ok_or_else(|| qss_core::QssError::PresetNotFound(name.clone()))?;

                println!("=== Preset '{name}' ===");
                if let Some(ref desc) = preset.description {
                    println!("Description : {desc}");
                }
                if let Some(ref hk) = preset.hotkey {
                    println!("Hotkey      : {hk}");
                }
                for m in &preset.monitors {
                    let state = if m.enabled { "Enabled" } else { "Disabled" };
                    let primary = if m.primary { " [PRIMARY]" } else { "" };
                    let details = if m.enabled {
                        let res = m
                            .resolution
                            .map(|r| r.to_string())
                            .unwrap_or_else(|| "auto".to_string());
                        let hz = m.refresh_hz.map(|h| format!("@{h}Hz")).unwrap_or_default();
                        let pos = m.position.map(|p| format!(" pos {p}")).unwrap_or_default();
                        format!(" — {res}{hz}{pos}")
                    } else {
                        String::new()
                    };
                    println!("  [{state}]{primary} {}{details}", m.label());
                }
                Ok(())
            }

            PresetCommand::Save {
                name,
                description,
                hotkey,
            } => {
                let (path, preset) = preset_save(cfg_path, &name, description, hotkey)?;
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
                let preset = preset_apply(cfg_path, &name, allow_missing, dry_run)?;
                let active_count = preset.monitors.iter().filter(|m| m.enabled).count();
                println!("{prefix}[OK] Applied preset '{name}' ({active_count} active displays)");
                Ok(())
            }

            PresetCommand::Cycle {
                names,
                allow_missing,
                dry_run,
            } => {
                let prefix = if dry_run { "[DRY-RUN] " } else { "" };
                let (chosen, preset) = preset_cycle(cfg_path, &names, allow_missing, dry_run)?;
                let active_count = preset.monitors.iter().filter(|m| m.enabled).count();
                println!(
                    "{prefix}[OK] Cycled to preset '{chosen}' ({active_count} active displays)"
                );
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
        },
    }
}
