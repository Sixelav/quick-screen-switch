use gpui::{Bounds, Pixels, Point};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use virevent_core::{
    AppConfig, CanvasRect, DisplayOrientation, DisplaySnapshot, ImportMode, ImportPreview, Locale,
    MonitorInfo, Position, Preset, PresetMonitor, Resolution, SnapGuide, Topology,
    apply_import_to_config, apply_preset_direct, capture_display_snapshot,
    compute_live_drag_placement, default_config_path, export_config_to_file,
    export_single_preset_to_file, finalize_canvas_rects, inspect_import_file, is_autostart_enabled,
    list_topology, nudge_canvas_rect, preset_delete, preset_upsert, restore_display_snapshot,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenDropdown {
    Mode,
    Resolution,
    RefreshRate,
    DpiScale,
    Orientation,
    SettingsLanguage,
    ImportRemap(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyRecordTarget {
    Preset,
    GlobalCycle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragSource {
    /// Dragging an active monitor on the 2D canvas (to reposition or drop into the standby shelf).
    Canvas,
    /// Dragging a standby monitor out of the bottom shelf onto the 2D canvas.
    Shelf,
}

#[derive(Debug, Clone, Copy)]
pub struct CanvasCamera {
    pub scale: f32,
    pub origin_px_x: f32,
    pub origin_px_y: f32,
}

#[derive(Debug, Clone)]
pub struct CanvasDragState {
    pub source: DragSource,
    pub monitor_id: String,
    pub monitor_badge: usize,
    pub monitor_name: String,
    pub res_label: String,
    pub start_mouse: Point<Pixels>,
    pub current_mouse: Point<Pixels>,
    pub has_moved: bool,
    pub start_desktop_pos: Position,
    pub dragged_size: Resolution,
    pub camera: CanvasCamera,
    pub hovering_shelf: bool,
    pub hovering_canvas: bool,
    pub preview_desktop_pos: Option<Position>,
    /// Valid snapped/docked landing slot of a canvas-dragged tile (the tile itself follows the cursor freely).
    pub landing_pos: Option<Position>,
    pub other_rects: Vec<CanvasRect>,
}

/// Right-click context menu opened on a sidebar preset row.
#[derive(Debug, Clone)]
pub struct PresetContextMenu {
    pub preset_key: String,
    pub position: Point<Pixels>,
}

#[derive(Debug, Clone)]
pub struct ConfirmRevertState {
    pub generation: u64,
    pub seconds_left: u32,
    pub snapshot: DisplaySnapshot,
    pub tested_name: String,
    pub primary_index: usize,
    pub primary_name: String,
    pub mode_summary: String,
    pub scale_orient_summary: String,
    pub revert_target_label: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ImportModalState {
    pub source_path: PathBuf,
    pub preview: ImportPreview,
    pub mode: ImportMode,
    pub remap_table: BTreeMap<String, String>,
}

/// Deferred action waiting on the user's decision in the unsaved-changes confirmation modal.
#[derive(Debug, Clone)]
pub enum PendingUnsavedAction {
    CloseWindow,
    SelectPreset(String),
    OpenPresetContextMenu {
        key: String,
        position: Point<Pixels>,
    },
    NewFromCurrent,
    NewBlank,
}

pub struct EditorData {
    pub cfg: AppConfig,
    pub config_path: PathBuf,
    pub topology: Topology,
    pub autostart: bool,

    /// Key in `cfg.presets` currently being edited (`None` if brand-new unsaved draft).
    pub selected_preset_key: Option<String>,
    pub draft_preset: Option<Preset>,
    pub baseline_preset: Option<Preset>,
    pub baseline_name: String,

    /// Currently selected monitor `short_id` in the 2D canvas & inspector.
    pub selected_monitor_id: Option<String>,

    /// UI popovers & modals
    pub new_preset_popover_open: bool,
    pub preset_context_menu: Option<PresetContextMenu>,
    pub settings_open: bool,
    pub open_dropdown: Option<OpenDropdown>,
    pub recording_hotkey: Option<HotkeyRecordTarget>,
    pub hotkey_warning: Option<String>,
    pub status_message: Option<(String, bool)>,

    /// 2D Canvas & Bidirectional Shelf Drag & Drop state
    pub canvas_zoom: f32,
    pub canvas_drag: Option<CanvasDragState>,
    pub snap_guides: Vec<SnapGuide>,
    pub stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub shelf_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub recent_drop_id: Option<String>,

    /// Safety 15s confirmation modal, Import modal & Unsaved changes guard modal
    pub confirm_modal: Option<ConfirmRevertState>,
    pub next_confirm_gen: u64,
    pub import_modal: Option<ImportModalState>,
    pub pending_unsaved_action: Option<PendingUnsavedAction>,
    pub unsaved_close_error: Option<String>,
    pub force_close_window: bool,
}

impl EditorData {
    pub fn load_initial(start_new_from_current: bool) -> Self {
        let (cfg, config_path) = AppConfig::load_default().unwrap_or_else(|_| {
            let p = default_config_path().unwrap_or_else(|_| PathBuf::from("config.toml"));
            (AppConfig::default(), p)
        });
        let topology = list_topology().unwrap_or_default();
        let autostart = is_autostart_enabled();

        let mut data = Self {
            cfg,
            config_path,
            topology,
            autostart,
            selected_preset_key: None,
            draft_preset: None,
            baseline_preset: None,
            baseline_name: String::new(),
            selected_monitor_id: None,
            new_preset_popover_open: false,
            preset_context_menu: None,
            settings_open: false,
            open_dropdown: None,
            recording_hotkey: None,
            hotkey_warning: None,
            status_message: None,
            canvas_zoom: 1.0,
            canvas_drag: None,
            snap_guides: Vec::new(),
            stage_bounds: Rc::new(Cell::new(Bounds::default())),
            shelf_bounds: Rc::new(Cell::new(Bounds::default())),
            recent_drop_id: None,
            confirm_modal: None,
            next_confirm_gen: 1,
            import_modal: None,
            pending_unsaved_action: None,
            unsaved_close_error: None,
            force_close_window: false,
        };

        if start_new_from_current {
            data.start_new_preset_from_current();
        } else if !data.cfg.presets.is_empty() {
            // Prefer selecting whichever preset currently matches the live hardware topology, else the first preset
            let active_key = data
                .cfg
                .presets
                .iter()
                .find(|(_, p)| p.matches_topology(&data.topology))
                .map(|(k, _)| k.clone())
                .or_else(|| data.cfg.presets.keys().next().cloned());
            if let Some(key) = active_key {
                data.select_saved_preset(&key);
            }
        }

        data
    }

    pub fn locale(&self) -> Locale {
        self.cfg.settings.language.resolve()
    }

    pub fn refresh_hardware(&mut self) {
        if let Ok(topo) = list_topology() {
            self.topology = topo;
        }
        self.autostart = is_autostart_enabled();
        if let Some(ref mut draft) = self.draft_preset {
            Self::merge_connected_monitors_into_preset(draft, &self.topology);
        }
    }

    /// Ensures any newly connected physical monitor not yet listed in `preset.monitors` appears in the standby shelf.
    pub fn merge_connected_monitors_into_preset(preset: &mut Preset, topology: &Topology) {
        for live in &topology.monitors {
            let exists = preset.monitors.iter().any(|pm| pm.matches_live(live));
            if !exists {
                preset.monitors.push(PresetMonitor {
                    id: live.id.short_id(),
                    name: (!live.friendly_name.is_empty()).then(|| live.friendly_name.clone()),
                    device_path: (!live.id.device_path.is_empty())
                        .then(|| live.id.device_path.clone()),
                    enabled: false,
                    primary: false,
                    position: None,
                    resolution: live.preferred_resolution.or(live.current_resolution),
                    refresh_hz: live.preferred_refresh_hz.or(live.current_refresh_hz),
                    hdr: live.hdr_supported.then_some(false),
                    scale_percent: Some(live.recommended_scale_percent),
                    orientation: None,
                    clone_of: None,
                });
            }
        }
    }

    pub fn select_saved_preset(&mut self, key: &str) {
        let Some(mut preset) = self.cfg.presets.get(key).cloned() else {
            return;
        };
        Self::merge_connected_monitors_into_preset(&mut preset, &self.topology);
        let default_mon = preset
            .monitors
            .iter()
            .find(|m| m.enabled && m.primary)
            .or_else(|| preset.monitors.iter().find(|m| m.enabled))
            .or_else(|| preset.monitors.first())
            .map(|m| m.id.clone());

        self.selected_preset_key = Some(key.to_string());
        self.baseline_name = key.to_string();
        self.baseline_preset = Some(preset.clone());
        self.draft_preset = Some(preset);
        self.selected_monitor_id = default_mon;
        self.new_preset_popover_open = false;
        self.open_dropdown = None;
        self.recording_hotkey = None;
        self.hotkey_warning = None;
        self.canvas_drag = None;
        self.recent_drop_id = None;
        self.snap_guides.clear();
    }

    pub fn suggest_unique_preset_name(&self, base: &str) -> String {
        if !self.cfg.presets.contains_key(base) {
            return base.to_string();
        }
        for i in 2..=99 {
            let candidate = format!("{base} {i}");
            if !self.cfg.presets.contains_key(&candidate) {
                return candidate;
            }
        }
        format!("{base} New")
    }

    pub fn start_new_preset_from_current(&mut self) {
        if let Ok(topo) = list_topology() {
            self.topology = topo;
        }
        let base = match self.locale() {
            Locale::Fr => "Nouveau preset",
            Locale::En => "New preset",
        };
        let suggested = self.suggest_unique_preset_name(base);
        let preset = Preset::from_topology(&self.topology, None);
        let default_mon = preset
            .monitors
            .iter()
            .find(|m| m.enabled && m.primary)
            .or_else(|| preset.monitors.first())
            .map(|m| m.id.clone());

        self.selected_preset_key = None;
        self.baseline_name = suggested;
        self.baseline_preset = None;
        self.draft_preset = Some(preset);
        self.selected_monitor_id = default_mon;
        self.new_preset_popover_open = false;
        self.open_dropdown = None;
        self.recording_hotkey = None;
        self.hotkey_warning = None;
        self.canvas_drag = None;
        self.recent_drop_id = None;
    }

    pub fn start_new_blank_preset(&mut self) {
        if let Ok(topo) = list_topology() {
            self.topology = topo;
        }
        let base = match self.locale() {
            Locale::Fr => "Preset vierge",
            Locale::En => "Blank preset",
        };
        let suggested = self.suggest_unique_preset_name(base);
        let preset = Preset::blank_from_topology(&self.topology);
        let default_mon = preset.monitors.first().map(|m| m.id.clone());

        self.selected_preset_key = None;
        self.baseline_name = suggested;
        self.baseline_preset = None;
        self.draft_preset = Some(preset);
        self.selected_monitor_id = default_mon;
        self.new_preset_popover_open = false;
        self.open_dropdown = None;
        self.recording_hotkey = None;
        self.hotkey_warning = None;
        self.canvas_drag = None;
        self.recent_drop_id = None;
    }

    pub fn duplicate_current_preset(&mut self, current_name: &str) -> Option<String> {
        let draft = self.draft_preset.clone()?;
        let base = format!(
            "{} ({})",
            current_name.trim(),
            match self.locale() {
                Locale::Fr => "Copie",
                Locale::En => "Copy",
            }
        );
        let new_name = self.suggest_unique_preset_name(&base);
        let mut copy = draft;
        copy.hotkey = None;
        let _ = preset_upsert(Some(&self.config_path), None, &new_name, copy);
        if let Ok((reloaded, _)) = AppConfig::load_default() {
            self.cfg = reloaded;
        }
        self.select_saved_preset(&new_name);
        Some(new_name)
    }

    pub fn delete_selected_preset(&mut self) -> Option<String> {
        if let Some(key) = self.selected_preset_key.clone() {
            let _ = preset_delete(Some(&self.config_path), &key);
            if let Ok((reloaded, _)) = AppConfig::load_default() {
                self.cfg = reloaded;
            }
        }
        let next_key = self.cfg.presets.keys().next().cloned();
        if let Some(ref k) = next_key {
            self.select_saved_preset(k);
        } else {
            self.selected_preset_key = None;
            self.draft_preset = None;
            self.baseline_preset = None;
            self.baseline_name.clear();
            self.selected_monitor_id = None;
        }
        next_key
    }

    pub fn reset_draft_to_baseline(&mut self) {
        if let Some(ref base) = self.baseline_preset {
            self.draft_preset = Some(base.clone());
        } else if self.draft_preset.is_some() {
            self.start_new_preset_from_current();
        }
        self.hotkey_warning = None;
        self.open_dropdown = None;
        self.recording_hotkey = None;
        self.recent_drop_id = None;
    }

    pub fn is_dirty(&self, current_name: &str) -> bool {
        let Some(ref draft) = self.draft_preset else {
            return false;
        };
        let Some(ref base) = self.baseline_preset else {
            return true;
        };
        if current_name.trim() != self.baseline_name.trim() {
            return true;
        }
        if draft.hotkey != base.hotkey || draft.in_cycle != base.in_cycle {
            return true;
        }
        toml::to_string(draft).ok() != toml::to_string(base).ok()
    }

    pub fn find_live_monitor(&self, pm: &PresetMonitor) -> Option<&MonitorInfo> {
        self.topology.monitors.iter().find(|m| pm.matches_live(m))
    }

    pub fn find_live_by_id(&self, short_id: &str) -> Option<&MonitorInfo> {
        self.topology
            .monitors
            .iter()
            .find(|m| m.id.short_id().eq_ignore_ascii_case(short_id))
    }

    /// Number of enabled monitors in `preset` whose cable is currently unplugged.
    pub fn disconnected_enabled_count(&self, preset: &Preset) -> usize {
        preset
            .monitors
            .iter()
            .filter(|pm| pm.enabled && self.find_live_monitor(pm).is_none())
            .count()
    }

    /// Returns the effective canonical unrotated panel resolution for a `PresetMonitor`.
    pub fn canonical_resolution_for(&self, pm: &PresetMonitor) -> Resolution {
        pm.resolution
            .or_else(|| {
                self.find_live_monitor(pm)
                    .and_then(|l| l.effective_resolution())
            })
            .unwrap_or(Resolution::new(1920, 1080))
    }

    /// Returns the rotated desktop bounding box (`1440x2560` when `90°`/`270°`) for a `PresetMonitor`.
    pub fn desktop_resolution_for(&self, pm: &PresetMonitor) -> Resolution {
        let base = self.canonical_resolution_for(pm);
        pm.effective_orientation().apply_to_resolution(base)
    }

    /// Builds `CanvasRect` entries for all active non-cloned monitors in `draft_preset`.
    pub fn build_master_canvas_rects(&self) -> Vec<CanvasRect> {
        let Some(ref draft) = self.draft_preset else {
            return Vec::new();
        };
        draft
            .monitors
            .iter()
            .filter(|m| m.enabled && m.clone_of.is_none())
            .map(|m| {
                let res = self.desktop_resolution_for(m);
                let pos = m.position.unwrap_or(Position::new(0, 0));
                CanvasRect {
                    id: m.id.clone(),
                    x: pos.x,
                    y: pos.y,
                    width: res.width as i32,
                    height: res.height as i32,
                    is_primary: m.primary,
                }
            })
            .collect()
    }

    /// Applies `finalize_canvas_rects` back onto `draft_preset` (anti-overlap + contiguity + `(0, 0)` primary).
    pub fn normalize_draft_canvas_layout(&mut self, moved_id: Option<&str>) {
        let mut rects = self.build_master_canvas_rects();
        if rects.is_empty() {
            return;
        }
        if !rects.iter().any(|r| r.is_primary) {
            rects[0].is_primary = true;
        }
        finalize_canvas_rects(&mut rects, moved_id);
        self.apply_rects_to_draft(&rects);
    }

    /// Updates positions (without altering `primary` flags or disabling unlisted monitors) during live drag frames.
    fn apply_live_positions_to_draft(
        &mut self,
        dragged_pos: Option<(&str, Position)>,
        other_positions: &[CanvasRect],
    ) {
        let Some(ref mut draft) = self.draft_preset else {
            return;
        };
        for pm in &mut draft.monitors {
            if !pm.enabled || pm.clone_of.is_some() {
                continue;
            }
            if let Some((drag_id, pos)) = dragged_pos
                && pm.id.eq_ignore_ascii_case(drag_id)
            {
                pm.position = Some(pos);
            } else if let Some(r) = other_positions
                .iter()
                .find(|r| r.id.eq_ignore_ascii_case(&pm.id))
            {
                pm.position = Some(Position::new(r.x, r.y));
            }
        }
        // Keep cloned monitors synced to their master positions
        let master_positions: Vec<(String, Position)> = draft
            .monitors
            .iter()
            .filter(|m| m.enabled && m.clone_of.is_none())
            .filter_map(|m| m.position.map(|p| (m.id.to_ascii_uppercase(), p)))
            .collect();
        for pm in &mut draft.monitors {
            if pm.enabled
                && let Some(ref master_id) = pm.clone_of
                && let Some((_, pos)) = master_positions
                    .iter()
                    .find(|(id, _)| id == &master_id.to_ascii_uppercase())
            {
                pm.position = Some(*pos);
            }
        }
    }

    fn apply_rects_to_draft(&mut self, rects: &[CanvasRect]) {
        let Some(ref mut draft) = self.draft_preset else {
            return;
        };
        for pm in &mut draft.monitors {
            if !pm.enabled {
                pm.primary = false;
                pm.position = None;
                pm.clone_of = None;
                continue;
            }
            if pm.clone_of.is_none()
                && let Some(r) = rects.iter().find(|r| r.id.eq_ignore_ascii_case(&pm.id))
            {
                pm.position = Some(Position::new(r.x, r.y));
                pm.primary = r.is_primary;
            }
        }
        // Sync cloned displays' positions to their master
        let master_positions: Vec<(String, Position)> = draft
            .monitors
            .iter()
            .filter(|m| m.enabled && m.clone_of.is_none())
            .filter_map(|m| m.position.map(|p| (m.id.to_ascii_uppercase(), p)))
            .collect();
        for pm in &mut draft.monitors {
            if pm.enabled
                && let Some(ref master_id) = pm.clone_of
            {
                pm.primary = false;
                if let Some((_, pos)) = master_positions
                    .iter()
                    .find(|(id, _)| id == &master_id.to_ascii_uppercase())
                {
                    pm.position = Some(*pos);
                }
            }
        }
    }

    /// Enables a monitor from the standby shelf at a specific docked desktop `Position`.
    pub fn enable_monitor_at_position(&mut self, monitor_id: &str, target_pos: Position) {
        let live_defaults = self.find_live_by_id(monitor_id).map(|l| {
            (
                l.preferred_resolution.or(l.current_resolution),
                l.preferred_refresh_hz.or(l.current_refresh_hz),
                l.recommended_scale_percent,
                l.hdr_supported,
            )
        });

        if let Some(ref mut draft) = self.draft_preset {
            let any_active = draft
                .monitors
                .iter()
                .any(|m| m.enabled && m.clone_of.is_none());
            if let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
            {
                pm.enabled = true;
                pm.clone_of = None;
                pm.primary = !any_active;
                pm.position = Some(if any_active {
                    target_pos
                } else {
                    Position::new(0, 0)
                });
                if let Some((pref_res, pref_hz, rec_scale, hdr_sup)) = live_defaults {
                    if pm.resolution.is_none() {
                        pm.resolution = pref_res;
                    }
                    if pm.refresh_hz.is_none() {
                        pm.refresh_hz = pref_hz;
                    }
                    if pm.scale_percent.is_none() {
                        pm.scale_percent = Some(rec_scale);
                    }
                    if hdr_sup && pm.hdr.is_none() {
                        pm.hdr = Some(false);
                    }
                }
            }
        }

        self.selected_monitor_id = Some(monitor_id.to_string());
        self.recent_drop_id = Some(monitor_id.to_string());
        self.normalize_draft_canvas_layout(Some(monitor_id));
    }

    /// Enables a monitor from the standby shelf onto the right edge of the 2D canvas (or `(0, 0)` if first).
    pub fn enable_monitor_on_canvas(&mut self, monitor_id: &str) {
        let right_pos = self
            .build_master_canvas_rects()
            .iter()
            .map(CanvasRect::right)
            .max()
            .map(|rx| Position::new(rx, 0))
            .unwrap_or(Position::new(0, 0));
        self.enable_monitor_at_position(monitor_id, right_pos);
    }

    /// Moves an active monitor into the bottom standby shelf (`enabled = false`), transferring `★ Primary` if needed.
    pub fn disable_monitor_to_shelf(&mut self, monitor_id: &str) {
        if let Some(ref mut draft) = self.draft_preset {
            for m in &mut draft.monitors {
                if m.clone_of
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(monitor_id))
                {
                    m.clone_of = None;
                }
            }
            if let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
            {
                pm.enabled = false;
                pm.primary = false;
                pm.position = None;
                pm.clone_of = None;
            }
            if !draft.monitors.iter().any(|m| m.enabled && m.primary)
                && let Some(next_primary) = draft
                    .monitors
                    .iter_mut()
                    .find(|m| m.enabled && m.clone_of.is_none())
            {
                next_primary.primary = true;
            }
        }
        self.recent_drop_id = Some(monitor_id.to_string());
        self.normalize_draft_canvas_layout(None);
    }

    pub fn set_monitor_duplicate_of(&mut self, monitor_id: &str, master_id: &str) {
        if monitor_id.eq_ignore_ascii_case(master_id) {
            return;
        }
        let master_res = self
            .draft_preset
            .as_ref()
            .and_then(|d| {
                d.monitors
                    .iter()
                    .find(|m| m.id.eq_ignore_ascii_case(master_id))
            })
            .map(|m| self.canonical_resolution_for(m));

        if let Some(ref mut draft) = self.draft_preset {
            // Re-point any display that was cloning `monitor_id` directly to `master_id` to prevent chains
            for m in &mut draft.monitors {
                if m.clone_of
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(monitor_id))
                {
                    m.clone_of = Some(master_id.to_string());
                }
            }
            if let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
            {
                pm.enabled = true;
                pm.primary = false;
                pm.clone_of = Some(master_id.to_string());
                if let Some(r) = master_res {
                    pm.resolution = Some(r);
                }
            }
            if !draft.monitors.iter().any(|m| m.enabled && m.primary)
                && let Some(m) = draft
                    .monitors
                    .iter_mut()
                    .find(|m| m.id.eq_ignore_ascii_case(master_id))
            {
                m.primary = true;
            }
        }
        self.normalize_draft_canvas_layout(None);
    }

    pub fn promote_monitor_to_primary(&mut self, monitor_id: &str) {
        if let Some(ref mut draft) = self.draft_preset {
            for m in &mut draft.monitors {
                if m.id.eq_ignore_ascii_case(monitor_id) {
                    m.enabled = true;
                    m.clone_of = None;
                    m.primary = true;
                    if m.position.is_none() {
                        m.position = Some(Position::new(0, 0));
                    }
                } else {
                    m.primary = false;
                }
            }
        }
        self.normalize_draft_canvas_layout(None);
    }

    pub fn set_monitor_resolution(&mut self, monitor_id: &str, res: Resolution) {
        let best_hz = self
            .find_live_by_id(monitor_id)
            .and_then(|l| l.best_refresh_for(res));
        let valid_rates = self
            .find_live_by_id(monitor_id)
            .map(|l| l.refresh_rates_for(res))
            .unwrap_or_default();

        if let Some(ref mut draft) = self.draft_preset
            && let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
        {
            pm.resolution = Some(res);
            if let Some(hz) = best_hz
                && pm.refresh_hz.is_none_or(|cur| !valid_rates.contains(&cur))
            {
                pm.refresh_hz = Some(hz);
            }
        }
        self.normalize_draft_canvas_layout(Some(monitor_id));
    }

    pub fn set_monitor_refresh_hz(&mut self, monitor_id: &str, hz: u32) {
        if let Some(ref mut draft) = self.draft_preset
            && let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
        {
            pm.refresh_hz = Some(hz);
        }
    }

    pub fn set_monitor_scale(&mut self, monitor_id: &str, scale_pct: u32) {
        if let Some(ref mut draft) = self.draft_preset
            && let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
        {
            pm.scale_percent = Some(scale_pct);
        }
    }

    pub fn set_monitor_orientation(&mut self, monitor_id: &str, orient: DisplayOrientation) {
        if let Some(ref mut draft) = self.draft_preset
            && let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
        {
            pm.orientation = (orient != DisplayOrientation::Landscape).then_some(orient);
        }
        self.normalize_draft_canvas_layout(Some(monitor_id));
    }

    pub fn toggle_monitor_hdr(&mut self, monitor_id: &str) {
        let supported = self
            .find_live_by_id(monitor_id)
            .is_some_and(|l| l.hdr_supported);
        if !supported {
            return;
        }
        if let Some(ref mut draft) = self.draft_preset
            && let Some(pm) = draft
                .monitors
                .iter_mut()
                .find(|m| m.id.eq_ignore_ascii_case(monitor_id))
        {
            let cur = pm.hdr.unwrap_or(false);
            pm.hdr = Some(!cur);
        }
    }

    pub fn nudge_selected_monitor(&mut self, dx: i32, dy: i32) -> bool {
        let Some(sel_id) = self.selected_monitor_id.clone() else {
            return false;
        };
        let mut rects = self.build_master_canvas_rects();
        if rects.len() < 2 {
            return false;
        }
        let Some(exact_id) = rects
            .iter()
            .find(|r| r.id.eq_ignore_ascii_case(&sel_id))
            .map(|r| r.id.clone())
        else {
            return false;
        };
        nudge_canvas_rect(&mut rects, &exact_id, dx, dy);
        self.apply_rects_to_draft(&rects);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn begin_canvas_drag(
        &mut self,
        monitor_id: &str,
        monitor_badge: usize,
        monitor_name: String,
        res_label: String,
        start_mouse: Point<Pixels>,
        camera: CanvasCamera,
    ) {
        self.selected_monitor_id = Some(monitor_id.to_string());
        self.open_dropdown = None;
        self.recent_drop_id = None;
        let all_rects = self.build_master_canvas_rects();
        let Some(dragged) = all_rects
            .iter()
            .find(|r| r.id.eq_ignore_ascii_case(monitor_id))
            .cloned()
        else {
            return;
        };
        let others: Vec<CanvasRect> = all_rects
            .into_iter()
            .filter(|r| !r.id.eq_ignore_ascii_case(monitor_id))
            .collect();

        self.canvas_drag = Some(CanvasDragState {
            source: DragSource::Canvas,
            monitor_id: monitor_id.to_string(),
            monitor_badge,
            monitor_name,
            res_label,
            start_mouse,
            current_mouse: start_mouse,
            has_moved: false,
            start_desktop_pos: Position::new(dragged.x, dragged.y),
            dragged_size: Resolution::new(dragged.width as u32, dragged.height as u32),
            camera,
            hovering_shelf: false,
            hovering_canvas: true,
            preview_desktop_pos: None,
            landing_pos: None,
            other_rects: others,
        });
        self.snap_guides.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn begin_shelf_drag(
        &mut self,
        monitor_id: &str,
        monitor_badge: usize,
        monitor_name: String,
        res_label: String,
        dragged_size: Resolution,
        start_mouse: Point<Pixels>,
        camera: CanvasCamera,
    ) {
        self.selected_monitor_id = Some(monitor_id.to_string());
        self.open_dropdown = None;
        self.recent_drop_id = None;
        let others = self.build_master_canvas_rects();

        self.canvas_drag = Some(CanvasDragState {
            source: DragSource::Shelf,
            monitor_id: monitor_id.to_string(),
            monitor_badge,
            monitor_name,
            res_label,
            start_mouse,
            current_mouse: start_mouse,
            has_moved: false,
            start_desktop_pos: Position::new(0, 0),
            dragged_size,
            camera,
            hovering_shelf: true,
            hovering_canvas: false,
            preview_desktop_pos: None,
            landing_pos: None,
            other_rects: others,
        });
        self.snap_guides.clear();
    }

    pub fn update_canvas_drag(&mut self, current_mouse: Point<Pixels>) -> bool {
        let stage_b = self.stage_bounds.get();
        let shelf_b = self.shelf_bounds.get();

        let (source, drag_id, start_desktop_pos, dragged_size, camera, base_others, dx_px, dy_px) = {
            let Some(ref mut drag) = self.canvas_drag else {
                return false;
            };
            drag.current_mouse = current_mouse;

            let dx_px: f32 = (current_mouse.x - drag.start_mouse.x).into();
            let dy_px: f32 = (current_mouse.y - drag.start_mouse.y).into();

            // 5px drag threshold so quick clicks select cleanly without accidental repositioning
            if !drag.has_moved {
                if dx_px.hypot(dy_px) < 5.0 {
                    return false;
                }
                drag.has_moved = true;
            }

            (
                drag.source,
                drag.monitor_id.clone(),
                drag.start_desktop_pos,
                drag.dragged_size,
                drag.camera,
                drag.other_rects.clone(),
                dx_px,
                dy_px,
            )
        };

        let cur_x: f32 = current_mouse.x.into();
        let cur_y: f32 = current_mouse.y.into();

        let shelf_h: f32 = shelf_b.size.height.into();
        let shelf_w: f32 = shelf_b.size.width.into();
        let shelf_top = if shelf_h > 1.0 {
            f32::from(shelf_b.origin.y)
        } else {
            400.0
        };
        let shelf_left = if shelf_w > 1.0 {
            f32::from(shelf_b.origin.x)
        } else {
            272.0
        };
        let shelf_right = if shelf_w > 1.0 {
            shelf_left + shelf_w
        } else {
            1220.0
        };

        let stage_x: f32 = stage_b.origin.x.into();
        let stage_y: f32 = stage_b.origin.y.into();
        let stage_w: f32 = stage_b.size.width.into();
        let stage_h: f32 = stage_b.size.height.into();

        let scale = camera.scale.max(0.01);
        let local_x = cur_x - stage_x;
        let local_y = cur_y - stage_y;
        let cursor_desk = Position::new(
            ((local_x - camera.origin_px_x) / scale).round() as i32,
            ((local_y - camera.origin_px_y) / scale).round() as i32,
        );
        let w = dragged_size.width as i32;
        let h = dragged_size.height as i32;

        match source {
            DragSource::Canvas => {
                let over_shelf = cur_y >= shelf_top - 10.0
                    && cur_x >= shelf_left - 24.0
                    && cur_x <= shelf_right + 24.0;

                if let Some(ref mut drag) = self.canvas_drag {
                    drag.hovering_shelf = over_shelf;
                    drag.hovering_canvas = !over_shelf;
                }

                if over_shelf {
                    if let Some(ref mut drag) = self.canvas_drag {
                        drag.landing_pos = None;
                    }
                    self.snap_guides.clear();
                    self.apply_live_positions_to_draft(None, &base_others);
                } else {
                    let dx_desk = (dx_px / scale).round() as i32;
                    let dy_desk = (dy_px / scale).round() as i32;
                    let proposed =
                        Position::new(start_desktop_pos.x + dx_desk, start_desktop_pos.y + dy_desk);

                    let live = compute_live_drag_placement(
                        w,
                        h,
                        proposed,
                        cursor_desk,
                        &base_others,
                        72,
                        false,
                    );
                    // Free overlay: the tile follows the cursor 1:1 (it may pass over its neighbors),
                    // while the valid snapped slot is remembered and drawn as a ghost frame.
                    if let Some(ref mut drag) = self.canvas_drag {
                        drag.landing_pos = Some(live.dragged_pos);
                    }
                    self.snap_guides = live.guides;
                    self.apply_live_positions_to_draft(
                        Some((&drag_id, proposed)),
                        &live.adjusted_others,
                    );
                }
            }
            DragSource::Shelf => {
                let over_canvas = cur_y < shelf_top - 6.0
                    && cur_y >= (stage_y - 36.0).max(54.0)
                    && cur_x >= stage_x - 64.0
                    && cur_x <= stage_x + stage_w.max(400.0) + 64.0
                    && (stage_h <= 1.0 || cur_y <= stage_y + stage_h + 36.0);

                if over_canvas {
                    let proposed = Position::new(cursor_desk.x - w / 2, cursor_desk.y - h / 2);
                    let live = compute_live_drag_placement(
                        w,
                        h,
                        proposed,
                        cursor_desk,
                        &base_others,
                        84,
                        true,
                    );
                    if let Some(ref mut drag) = self.canvas_drag {
                        drag.hovering_canvas = true;
                        drag.hovering_shelf = false;
                        drag.preview_desktop_pos = Some(live.dragged_pos);
                    }
                    self.snap_guides = live.guides;
                    self.apply_live_positions_to_draft(None, &live.adjusted_others);
                } else {
                    if let Some(ref mut drag) = self.canvas_drag {
                        drag.hovering_canvas = false;
                        drag.hovering_shelf = true;
                        drag.preview_desktop_pos = None;
                    }
                    self.snap_guides.clear();
                    self.apply_live_positions_to_draft(None, &base_others);
                }
            }
        }

        true
    }

    fn set_monitor_position(&mut self, monitor_id: &str, pos: Position) {
        if let Some(ref mut draft) = self.draft_preset {
            for pm in &mut draft.monitors {
                if pm.id.eq_ignore_ascii_case(monitor_id)
                    || pm
                        .clone_of
                        .as_deref()
                        .is_some_and(|c| c.eq_ignore_ascii_case(monitor_id))
                {
                    pm.position = Some(pos);
                }
            }
        }
    }

    pub fn end_canvas_drag(&mut self) -> bool {
        let Some(drag) = self.canvas_drag.take() else {
            return false;
        };
        self.snap_guides.clear();

        if !drag.has_moved {
            return false;
        }

        match (
            drag.source,
            drag.hovering_shelf,
            drag.hovering_canvas,
            drag.preview_desktop_pos,
        ) {
            (DragSource::Canvas, true, _, _) => {
                self.apply_live_positions_to_draft(None, &drag.other_rects);
                self.disable_monitor_to_shelf(&drag.monitor_id);
            }
            (DragSource::Canvas, false, _, _) => {
                if let Some(landing) = drag.landing_pos {
                    self.set_monitor_position(&drag.monitor_id, landing);
                }
                self.recent_drop_id = None;
                self.normalize_draft_canvas_layout(Some(&drag.monitor_id));
            }
            (DragSource::Shelf, _, true, Some(pos)) => {
                self.enable_monitor_at_position(&drag.monitor_id, pos);
            }
            _ => {
                self.apply_live_positions_to_draft(None, &drag.other_rects);
                self.normalize_draft_canvas_layout(None);
            }
        }

        true
    }

    /// Saves `draft_preset` under `preset_name` to `config.toml` and reloads `cfg`.
    pub fn save_draft(&mut self, preset_name: &str) -> Result<(), String> {
        let trimmed_name = preset_name.trim();
        if trimmed_name.is_empty() {
            return Err(match self.locale() {
                Locale::Fr => "Veuillez saisir un nom de preset.".to_string(),
                Locale::En => "Please enter a preset name.".to_string(),
            });
        }

        self.normalize_draft_canvas_layout(None);

        let Some(draft) = self.draft_preset.clone() else {
            return Err("No active draft".to_string());
        };
        if !draft.monitors.iter().any(|m| m.enabled) {
            return Err(match self.locale() {
                Locale::Fr => {
                    "Activez au moins un écran sur le canevas avant d'enregistrer.".to_string()
                }
                Locale::En => {
                    "Enable at least one display on the canvas before saving.".to_string()
                }
            });
        }

        let old_key = self.selected_preset_key.clone();
        preset_upsert(
            Some(&self.config_path),
            old_key.as_deref(),
            trimmed_name,
            draft,
        )
        .map_err(|e| e.to_string())?;

        if let Ok((reloaded, _)) = AppConfig::load_default() {
            self.cfg = reloaded;
        }
        self.select_saved_preset(trimmed_name);
        Ok(())
    }

    /// Captures a `DisplaySnapshot`, applies `preset` live to Windows, and arms the 15-second confirmation modal!
    pub fn apply_with_15s_confirmation(
        &mut self,
        tested_name: &str,
        preset: &Preset,
    ) -> Result<u64, String> {
        let snapshot = capture_display_snapshot(Some(&self.cfg)).map_err(|e| e.to_string())?;
        let report =
            apply_preset_direct(tested_name, preset, true, false).map_err(|e| e.to_string())?;

        if let Ok(topo) = list_topology() {
            self.topology = topo;
        }

        let locale = self.locale();
        let primary_entry = preset
            .monitors
            .iter()
            .enumerate()
            .find(|(_, m)| m.enabled && m.primary)
            .or_else(|| preset.monitors.iter().enumerate().find(|(_, m)| m.enabled));

        let (primary_index, primary_name, mode_summary, scale_orient_summary) =
            if let Some((idx, pm)) = primary_entry {
                let hw_index = self
                    .topology
                    .monitors
                    .iter()
                    .position(|live| pm.matches_live(live))
                    .map(|i| i + 1)
                    .unwrap_or(idx + 1);
                let p_name = pm
                    .name
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| pm.id.clone());
                let res = self.desktop_resolution_for(pm);
                let hz = pm.refresh_hz.unwrap_or(60);
                let hdr_tag = if pm.hdr == Some(true) { " · HDR" } else { "" };
                let mode_s = format!("{}×{} · {hz} Hz{hdr_tag}", res.width, res.height);
                let scale = pm.scale_percent.unwrap_or(100);
                let orient_lbl = locale.orientation_label(pm.effective_orientation());
                let sc_s = format!("{scale} % · {orient_lbl}");
                (hw_index, p_name, mode_s, sc_s)
            } else {
                (
                    1,
                    "Display".to_string(),
                    "—".to_string(),
                    "100 %".to_string(),
                )
            };

        let revert_target_label =
            snapshot
                .previous_preset_name
                .clone()
                .unwrap_or_else(|| match locale {
                    Locale::Fr => "Affichage précédent".to_string(),
                    Locale::En => "Previous display".to_string(),
                });

        let generation = self.next_confirm_gen;
        self.next_confirm_gen += 1;

        self.confirm_modal = Some(ConfirmRevertState {
            generation,
            seconds_left: 15,
            snapshot,
            tested_name: tested_name.to_string(),
            primary_index,
            primary_name,
            mode_summary,
            scale_orient_summary,
            revert_target_label,
            warnings: report.warnings.clone(),
        });

        if !report.warnings.is_empty() {
            let prefix = match locale {
                Locale::Fr => "Application partielle : ",
                Locale::En => "Partially applied: ",
            };
            self.status_message = Some((format!("{prefix}{}", report.warnings.join(" · ")), true));
        }

        Ok(generation)
    }

    pub fn confirm_keep_display_changes(&mut self) {
        self.confirm_modal = None;
        if let Ok(topo) = list_topology() {
            self.topology = topo;
        }
    }

    pub fn revert_display_changes(&mut self) {
        if let Some(modal) = self.confirm_modal.take() {
            let _ = restore_display_snapshot(&modal.snapshot);
            if let Ok(topo) = list_topology() {
                self.topology = topo;
            }
        }
    }

    pub fn prepare_import_file(&mut self, path: &Path) -> Result<(), String> {
        let preview =
            inspect_import_file(path, &self.topology.monitors).map_err(|e| e.to_string())?;
        let mut remap_table = BTreeMap::new();
        for unmapped in &preview.unmapped_monitors {
            if let Some(ref src_name) = unmapped.name
                && let Some(live) = self
                    .topology
                    .monitors
                    .iter()
                    .find(|m| m.friendly_name.eq_ignore_ascii_case(src_name))
            {
                remap_table.insert(unmapped.id.clone(), live.id.short_id());
            }
        }
        self.import_modal = Some(ImportModalState {
            source_path: path.to_path_buf(),
            preview,
            mode: ImportMode::Merge,
            remap_table,
        });
        self.settings_open = false;
        Ok(())
    }

    pub fn finalize_import_modal(&mut self) -> Result<usize, String> {
        let Some(modal) = self.import_modal.take() else {
            return Ok(0);
        };
        let count = modal.preview.imported_config.presets.len();
        apply_import_to_config(
            &mut self.cfg,
            &modal.preview,
            modal.mode,
            &modal.remap_table,
            &self.topology.monitors,
        );
        self.cfg
            .save_to(&self.config_path)
            .map_err(|e| e.to_string())?;
        if let Some(first_key) = self.cfg.presets.keys().next().cloned() {
            self.select_saved_preset(&first_key);
        }
        Ok(count)
    }

    pub fn export_all_to_path(&self, dest: &Path) -> Result<(), String> {
        export_config_to_file(&self.cfg, dest).map_err(|e| e.to_string())
    }

    pub fn export_selected_preset_to_path(&self, name: &str, dest: &Path) -> Result<(), String> {
        let Some(ref draft) = self.draft_preset else {
            return Err("No active preset".to_string());
        };
        export_single_preset_to_file(name.trim(), draft, dest).map_err(|e| e.to_string())
    }
}
