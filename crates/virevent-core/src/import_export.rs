use crate::error::{Result, VireventError};
use crate::fs_atomic::{atomic_write_str, read_bounded_utf8};
use crate::model::MonitorInfo;
use crate::preset::{AppConfig, MAX_TOML_FILE_BYTES, Preset};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Merge,
    Replace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmappedMonitor {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ImportPreview {
    pub imported_config: AppConfig,
    pub has_settings_section: bool,
    pub unmapped_monitors: Vec<UnmappedMonitor>,
}

/// Serializes the full `AppConfig` to a formatted `.toml` string.
pub fn export_config_to_string(cfg: &AppConfig) -> Result<String> {
    toml::to_string_pretty(cfg)
        .map_err(Box::new)
        .map_err(VireventError::from)
}

/// Exports the full `AppConfig` to `dest_path` atomically.
pub fn export_config_to_file(cfg: &AppConfig, dest_path: &Path) -> Result<()> {
    cfg.validate_limits(dest_path)?;
    let text = export_config_to_string(cfg)?;
    atomic_write_str(dest_path, &text)
}

/// Exports a single named `Preset` as a valid standalone `.toml` file compatible with `inspect_import_file`.
pub fn export_single_preset_to_file(
    preset_name: &str,
    preset: &Preset,
    dest_path: &Path,
) -> Result<()> {
    let mut mini = AppConfig::default();
    mini.presets.insert(preset_name.to_string(), preset.clone());
    mini.validate_limits(dest_path)?;
    let text = toml::to_string_pretty(&mini).map_err(Box::new)?;
    atomic_write_str(dest_path, &text)
}

/// Parses an imported `.toml` file (bounded to `MAX_TOML_FILE_BYTES`) and compares its monitor hardware IDs
/// against `connected_monitors` to identify any foreign/changed monitors requiring hardware remapping.
pub fn inspect_import_file(
    source_path: &Path,
    connected_monitors: &[MonitorInfo],
) -> Result<ImportPreview> {
    let raw = read_bounded_utf8(source_path, MAX_TOML_FILE_BYTES)?;
    inspect_import_str(&raw, source_path, connected_monitors)
}

pub fn inspect_import_str(
    raw: &str,
    source_path: &Path,
    connected_monitors: &[MonitorInfo],
) -> Result<ImportPreview> {
    if (raw.len() as u64) > MAX_TOML_FILE_BYTES {
        return Err(VireventError::FileTooLarge {
            path: source_path.to_path_buf(),
            size_bytes: raw.len() as u64,
            max_bytes: MAX_TOML_FILE_BYTES,
        });
    }

    let imported_config: AppConfig =
        toml::from_str(raw).map_err(|source| VireventError::TomlParse {
            path: source_path.to_path_buf(),
            source: Box::new(source),
        })?;
    imported_config.validate_limits(source_path)?;

    let has_settings_section = raw.contains("[settings]");
    let mut unmapped_monitors: Vec<UnmappedMonitor> = Vec::new();

    for preset in imported_config.presets.values() {
        for mon in &preset.monitors {
            let matched = connected_monitors.iter().any(|live| mon.matches_live(live));
            if !matched && !unmapped_monitors.iter().any(|u| u.id == mon.id) {
                unmapped_monitors.push(UnmappedMonitor {
                    id: mon.id.clone(),
                    name: mon.name.clone(),
                });
            }
        }
    }

    Ok(ImportPreview {
        imported_config,
        has_settings_section,
        unmapped_monitors,
    })
}

/// Applies an `ImportPreview` onto `target_cfg` using `mode` (`Merge` or `Replace`) and an optional
/// hardware ID remapping table (`source_short_id -> target_short_id`), updating `name`, `device_path`,
/// and `clone_of` references cleanly.
pub fn apply_import_to_config(
    target_cfg: &mut AppConfig,
    preview: &ImportPreview,
    mode: ImportMode,
    remap_table: &BTreeMap<String, String>,
    connected_monitors: &[MonitorInfo],
) {
    if mode == ImportMode::Replace {
        target_cfg.presets.clear();
        if preview.has_settings_section {
            target_cfg.settings = preview.imported_config.settings.clone();
        }
    }

    for (preset_name, preset) in &preview.imported_config.presets {
        let mut remapped_preset = preset.clone();

        for mon in &mut remapped_preset.monitors {
            if let Some(new_short_id) = remap_table.get(&mon.id)
                && !new_short_id.is_empty()
                && new_short_id != &mon.id
            {
                mon.id = new_short_id.clone();
                if let Some(live) = connected_monitors
                    .iter()
                    .find(|m| m.id.short_id().eq_ignore_ascii_case(new_short_id))
                {
                    mon.name = (!live.friendly_name.is_empty()).then(|| live.friendly_name.clone());
                    mon.device_path =
                        (!live.id.device_path.is_empty()).then(|| live.id.device_path.clone());
                } else {
                    mon.device_path = None;
                }
            }

            if let Some(ref clone_src) = mon.clone_of
                && let Some(new_clone_src) = remap_table.get(clone_src)
                && !new_clone_src.is_empty()
            {
                mon.clone_of = Some(new_clone_src.clone());
            }
        }

        // Deduplicate entries if two source monitors were remapped to the same target monitor
        let mut seen_ids = std::collections::HashSet::new();
        remapped_preset
            .monitors
            .retain(|m| seen_ids.insert(m.id.to_ascii_uppercase()));

        target_cfg
            .presets
            .insert(preset_name.clone(), remapped_preset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_remap_rewrites_ids_and_merges_cleanly() {
        let sample_toml = r#"
[presets.Gaming]
hotkey = "Ctrl+Alt+2"
in_cycle = true

[[presets.Gaming.monitors]]
id = "OLD-1111#0"
name = "Old OLED TV"
enabled = true
primary = true
hdr = true
scale_percent = 150
"#;
        let preview =
            inspect_import_str(sample_toml, Path::new("import.toml"), &[]).expect("valid toml");
        assert_eq!(preview.unmapped_monitors.len(), 1);
        assert_eq!(preview.unmapped_monitors[0].id, "OLD-1111#0");

        let mut cfg = AppConfig::default();
        let mut remap = BTreeMap::new();
        remap.insert("OLD-1111#0".to_string(), "PHL-2F8B#0".to_string());

        apply_import_to_config(&mut cfg, &preview, ImportMode::Merge, &remap, &[]);
        let gaming = cfg.presets.get("Gaming").unwrap();
        assert_eq!(gaming.monitors[0].id, "PHL-2F8B#0");
        assert_eq!(gaming.monitors[0].hdr, Some(true));
        assert_eq!(gaming.monitors[0].scale_percent, Some(150));
    }

    #[test]
    fn rejects_oversized_and_out_of_bounds_toml_imports() {
        let oversized = "a".repeat((MAX_TOML_FILE_BYTES as usize) + 64);
        let err = inspect_import_str(&oversized, Path::new("huge.toml"), &[])
            .expect_err("oversized TOML must be rejected");
        assert!(matches!(err, VireventError::FileTooLarge { .. }));

        let bad_scale = r#"
[presets.BadScale]
[[presets.BadScale.monitors]]
id = "SAM-75CB#0"
enabled = true
primary = true
scale_percent = 999
"#;
        let err_scale = inspect_import_str(bad_scale, Path::new("bad_scale.toml"), &[])
            .expect_err("invalid DPI scale must be rejected");
        assert!(matches!(
            err_scale,
            VireventError::ConfigLimitExceeded { .. }
        ));

        let long_name = format!(
            "[presets.{}]\n[[presets.{}.monitors]]\nid = \"SAM-75CB#0\"\nenabled = true\n",
            "X".repeat(300),
            "X".repeat(300)
        );
        let err_name = inspect_import_str(&long_name, Path::new("long_name.toml"), &[])
            .expect_err("overly long preset name must be rejected");
        assert!(matches!(
            err_name,
            VireventError::ConfigLimitExceeded { .. }
        ));
    }
}
