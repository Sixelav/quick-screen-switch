use crate::error::{Result, VireventError};
use crate::model::{
    AdapterTargetKey, DisplayOrientation, MonitorId, Placement, Position, Resolution, Topology,
};
use crate::preset::Preset;

struct DesktopBounds {
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
}

fn active_bounds(topology: &Topology, exclude: Option<AdapterTargetKey>) -> Option<DesktopBounds> {
    let mut bounds: Option<DesktopBounds> = None;

    for m in topology
        .monitors
        .iter()
        .filter(|m| m.is_active && m.clone_of.is_none() && Some(m.ccd_key) != exclude)
    {
        let res = m
            .desktop_resolution()
            .unwrap_or(Resolution::new(1920, 1080));
        let left = m.position.x;
        let right = m.position.x + res.width as i32;
        let top = m.position.y;
        let bottom = m.position.y + res.height as i32;

        bounds = Some(match bounds {
            None => DesktopBounds {
                min_x: left,
                max_x: right,
                min_y: top,
                max_y: bottom,
            },
            Some(b) => DesktopBounds {
                min_x: b.min_x.min(left),
                max_x: b.max_x.max(right),
                min_y: b.min_y.min(top),
                max_y: b.max_y.max(bottom),
            },
        });
    }

    bounds
}

/// Enables (or repositions/resizes) `target` using `placement`, canonical `resolution`, and optional `refresh_hz`.
/// Does not alter the primary monitor unless no other active monitor exists.
pub fn enable_monitor(
    topology: &mut Topology,
    target: AdapterTargetKey,
    placement: Placement,
    resolution: Resolution,
    refresh_hz: Option<u32>,
    reposition_if_active: bool,
) -> Result<Position> {
    let bounds = active_bounds(topology, Some(target));
    let other_active_exists = bounds.is_some();

    let target_orientation = topology
        .find_by_key(target)
        .map(|m| m.orientation)
        .unwrap_or(DisplayOrientation::Landscape);
    let desktop_res = target_orientation.apply_to_resolution(resolution);

    let computed_pos = match (bounds, placement) {
        (None, Placement::Exact(pos)) => pos,
        (None, _) => Position::new(0, 0),
        (Some(_), Placement::Exact(pos)) => pos,
        (Some(b), Placement::Right) => Position::new(b.max_x, 0),
        (Some(b), Placement::Left) => Position::new(b.min_x - desktop_res.width as i32, 0),
        (Some(b), Placement::Above) => Position::new(0, b.min_y - desktop_res.height as i32),
        (Some(b), Placement::Below) => Position::new(0, b.max_y),
    };

    let mon = topology
        .find_by_key_mut(target)
        .ok_or_else(|| VireventError::MonitorNotFound(format!("{target:?}")))?;

    mon.clone_of = None;
    if !mon.is_active {
        mon.is_active = true;
        mon.position = computed_pos;
        mon.is_primary = !other_active_exists;
    } else if reposition_if_active {
        mon.position = computed_pos;
    }

    mon.current_resolution = Some(resolution);
    if let Some(hz) = refresh_hz {
        mon.current_refresh_hz = Some(hz);
    } else if mon.current_refresh_hz.is_none() {
        mon.current_refresh_hz = mon.best_refresh_for(resolution);
    }

    let final_pos = mon.position;
    if !other_active_exists && !final_pos.is_origin() {
        set_primary(topology, target)?;
        return Ok(Position::new(0, 0));
    }

    Ok(final_pos)
}

/// Sets `target` (which must be active) as the primary monitor by translating all active
/// monitors by `(-target.position.x, -target.position.y)` so `target` sits at `(0, 0)`.
pub fn set_primary(topology: &mut Topology, target: AdapterTargetKey) -> Result<()> {
    let (target_pos, target_short_id) = {
        let mon = topology
            .find_by_key(target)
            .ok_or_else(|| VireventError::MonitorNotFound(format!("{target:?}")))?;
        if !mon.is_active {
            return Err(VireventError::MonitorNotFound(format!(
                "{} is disabled and cannot be primary",
                mon.display_label()
            )));
        }
        (mon.position, mon.id.short_id())
    };

    // If `target` was cloning another display, promote `target` to master of that clone pair
    let prev_master_id = topology
        .find_by_key(target)
        .and_then(|m| m.clone_of.clone());
    if let Some(old_master) = prev_master_id {
        for m in &mut topology.monitors {
            if m.ccd_key == target {
                m.clone_of = None;
            } else if m.id.short_id().eq_ignore_ascii_case(&old_master)
                || m.clone_of
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&old_master))
            {
                m.clone_of = Some(target_short_id.clone());
            }
        }
    }

    let offset_x = -target_pos.x;
    let offset_y = -target_pos.y;

    for mon in topology.monitors.iter_mut().filter(|m| m.is_active) {
        mon.position.x += offset_x;
        mon.position.y += offset_y;
        mon.is_primary = mon.ccd_key == target;
    }

    Ok(())
}

/// Disables `target`. If `target` was the primary monitor (or if after disabling no active monitor
/// sits at `(0, 0)`), selects a fallback active monitor (preferring `preferred_fallback`, otherwise
/// the monitor closest to the horizontal center of the remaining desktop) and shifts remaining
/// active monitors so the fallback primary sits at `(0, 0)`.
pub fn disable_and_restore_primary(
    topology: &mut Topology,
    target: AdapterTargetKey,
    preferred_fallback: Option<&MonitorId>,
) -> Result<Option<AdapterTargetKey>> {
    let (was_primary, disabled_short_id) = {
        let mon = topology
            .find_by_key(target)
            .ok_or_else(|| VireventError::MonitorNotFound(format!("{target:?}")))?;
        (mon.is_primary, mon.id.short_id())
    };

    let remaining_active_count = topology
        .monitors
        .iter()
        .filter(|m| m.is_active && m.ccd_key != target)
        .count();

    if remaining_active_count == 0 {
        return Err(VireventError::NoFallbackPrimary);
    }

    // Break any clone links referencing the disabled monitor
    for m in &mut topology.monitors {
        if m.clone_of
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case(&disabled_short_id))
        {
            m.clone_of = None;
        }
    }

    let has_other_origin = topology.monitors.iter().any(|m| {
        m.is_active && m.ccd_key != target && m.clone_of.is_none() && m.position.is_origin()
    });

    let mut chosen_fallback: Option<AdapterTargetKey> = None;

    if was_primary || !has_other_origin {
        if let Some(pref_id) = preferred_fallback {
            chosen_fallback = topology
                .monitors
                .iter()
                .find(|m| {
                    m.is_active
                        && m.ccd_key != target
                        && m.clone_of.is_none()
                        && (m.id == *pref_id || m.id.short_id() == pref_id.short_id())
                })
                .map(|m| m.ccd_key);
        }

        if chosen_fallback.is_none() {
            let bounds =
                active_bounds(topology, Some(target)).ok_or(VireventError::NoFallbackPrimary)?;
            let mid_x_twice = i64::from(bounds.min_x) + i64::from(bounds.max_x);

            chosen_fallback = topology
                .monitors
                .iter()
                .filter(|m| m.is_active && m.ccd_key != target && m.clone_of.is_none())
                .min_by_key(|m| {
                    let w = m
                        .desktop_resolution()
                        .map(|r| i64::from(r.width))
                        .unwrap_or(1920);
                    let mon_center_twice = 2 * i64::from(m.position.x) + w;
                    let center_dist = (mon_center_twice - mid_x_twice).abs();
                    let origin_dist = i64::from(m.position.x.abs()) + i64::from(m.position.y.abs());
                    (center_dist, origin_dist)
                })
                .map(|m| m.ccd_key);
        }

        let fallback_key = chosen_fallback.ok_or(VireventError::NoFallbackPrimary)?;
        set_primary(topology, fallback_key)?;
    }

    if let Some(mon) = topology.find_by_key_mut(target) {
        mon.is_active = false;
        mon.is_primary = false;
        mon.clone_of = None;
        mon.position = Position::default();
    }

    Ok(chosen_fallback)
}

/// Applies a user-defined `Preset` onto a mutable `Topology`, validating physical presence
/// and ensuring at least one active monitor and a valid `(0, 0)` primary display.
pub fn stage_preset(
    topology: &mut Topology,
    preset_name: &str,
    preset: &Preset,
    allow_missing: bool,
) -> Result<()> {
    for entry in &preset.monitors {
        let connected = topology.monitors.iter().any(|m| entry.matches_live(m));
        if !connected && entry.enabled && !allow_missing {
            return Err(VireventError::PresetMonitorDisconnected {
                preset: preset_name.to_string(),
                monitor: entry.label(),
            });
        }
    }

    let mut primary_candidate: Option<AdapterTargetKey> = None;
    let mut next_auto_x: i32 = 0;

    for mon in &mut topology.monitors {
        if let Some(entry) = preset.monitors.iter().find(|e| e.matches_live(mon)) {
            mon.is_active = entry.enabled;
            if entry.enabled {
                mon.orientation = entry.effective_orientation();
                let res = entry
                    .resolution
                    .or(mon.current_resolution)
                    .or(mon.preferred_resolution)
                    .unwrap_or(Resolution::new(1920, 1080));
                mon.current_resolution = Some(res);

                if let Some(hz) = entry.refresh_hz {
                    mon.current_refresh_hz = Some(hz);
                } else if mon.current_refresh_hz.is_none() {
                    mon.current_refresh_hz = mon.best_refresh_for(res);
                }

                if let Some(hdr) = entry.hdr
                    && mon.hdr_supported
                {
                    mon.hdr_enabled = hdr;
                }
                if let Some(scale) = entry.scale_percent
                    && scale >= 100
                {
                    mon.scale_percent = scale;
                }
                mon.clone_of = entry.clone_of.clone();

                let desktop_w = mon.orientation.apply_to_resolution(res).width as i32;
                let pos = entry.position.unwrap_or_else(|| {
                    let p = Position::new(next_auto_x, 0);
                    if mon.clone_of.is_none() {
                        next_auto_x += desktop_w;
                    }
                    p
                });
                mon.position = pos;
                mon.is_primary = entry.primary && mon.clone_of.is_none();

                if mon.is_primary && primary_candidate.is_none() {
                    primary_candidate = Some(mon.ccd_key);
                }
            } else {
                mon.is_primary = false;
                mon.clone_of = None;
                mon.position = Position::default();
            }
        } else {
            mon.is_active = false;
            mon.is_primary = false;
            mon.clone_of = None;
            mon.position = Position::default();
        }
    }

    // Align cloned monitors' positions to their master monitor
    let master_positions: Vec<(String, Position)> = topology
        .monitors
        .iter()
        .filter(|m| m.is_active && m.clone_of.is_none())
        .map(|m| (m.id.short_id(), m.position))
        .collect();
    for mon in topology.monitors.iter_mut().filter(|m| m.is_active) {
        if let Some(ref master_id) = mon.clone_of {
            if let Some((_, master_pos)) = master_positions
                .iter()
                .find(|(id, _)| id.eq_ignore_ascii_case(master_id))
            {
                mon.position = *master_pos;
            } else {
                // Master monitor missing/disabled -> promote clone to standalone active screen
                mon.clone_of = None;
            }
        }
    }

    let active_monitors: Vec<AdapterTargetKey> = topology
        .monitors
        .iter()
        .filter(|m| m.is_active && m.clone_of.is_none())
        .map(|m| m.ccd_key)
        .collect();

    if active_monitors.is_empty() {
        return Err(VireventError::NoActiveDisplays);
    }

    let primary_key = primary_candidate
        .or_else(|| {
            topology
                .monitors
                .iter()
                .find(|m| m.is_active && m.clone_of.is_none() && m.position.is_origin())
                .map(|m| m.ccd_key)
        })
        .unwrap_or(active_monitors[0]);

    set_primary(topology, primary_key)?;
    Ok(())
}

// ============================================================================
// Windows 11-Style 2D Visual Drag & Drop Snapping, Seam Insertion & Contiguity
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasRect {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

impl CanvasRect {
    pub const fn right(&self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub const fn center_x(&self) -> i32 {
        self.x + self.width / 2
    }

    pub const fn center_y(&self) -> i32 {
        self.y + self.height / 2
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }

    /// True when two non-overlapping rectangles touch along a shared vertical or horizontal segment
    /// (or at least a corner point `>= 0` so Windows allows mouse traversal).
    pub fn touches(&self, other: &Self) -> bool {
        if self.overlaps(other) {
            return false;
        }
        let touch_x = self.right() == other.x || other.right() == self.x;
        let overlap_y = self.y.max(other.y) <= self.bottom().min(other.bottom());

        let touch_y = self.bottom() == other.y || other.bottom() == self.y;
        let overlap_x = self.x.max(other.x) <= self.right().min(other.right());

        (touch_x && overlap_y) || (touch_y && overlap_x)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapAxis {
    /// Vertical alignment line `x = coord`
    Vertical,
    /// Horizontal alignment line `y = coord`
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapGuide {
    pub axis: SnapAxis,
    pub coord: i32,
}

#[derive(Debug, Clone)]
pub struct LiveDragPlacement {
    pub dragged_pos: Position,
    pub adjusted_others: Vec<CanvasRect>,
    pub guides: Vec<SnapGuide>,
    pub is_inserted: bool,
}

#[derive(Debug, Clone, Copy)]
enum SeamCandidate {
    /// Side-by-side monitors touching along `x = seam_x` over `y in [seg_top, seg_bottom]`.
    Vertical {
        left_idx: usize,
        right_idx: usize,
        seam_x: i32,
        seg_top: i32,
        seg_bottom: i32,
        score: f32,
    },
    /// Stacked monitors touching along `y = seam_y` over `x in [seg_left, seg_right]`.
    Horizontal {
        top_idx: usize,
        bottom_idx: usize,
        seam_y: i32,
        seg_left: i32,
        seg_right: i32,
        score: f32,
    },
}

impl SeamCandidate {
    fn score(&self) -> f32 {
        match *self {
            Self::Vertical { score, .. } | Self::Horizontal { score, .. } => score,
        }
    }
}

fn detect_seam_candidate(
    cursor_desk: Position,
    base_others: &[CanvasRect],
) -> Option<SeamCandidate> {
    if base_others.len() < 2 {
        return None;
    }

    let mut best: Option<SeamCandidate> = None;

    for i in 0..base_others.len() {
        for j in (i + 1)..base_others.len() {
            let a = &base_others[i];
            let b = &base_others[j];

            // 1. Check Vertical Seam (`left | right`)
            let v_pair = if a.right() == b.x {
                Some((i, j, a.right()))
            } else if b.right() == a.x {
                Some((j, i, b.right()))
            } else {
                None
            };

            if let Some((left_idx, right_idx, seam_x)) = v_pair {
                let left = &base_others[left_idx];
                let right = &base_others[right_idx];
                let seg_top = left.y.max(right.y);
                let seg_bottom = left.bottom().min(right.bottom());
                let seg_len = seg_bottom - seg_top;

                if seg_len >= 120 {
                    let margin_y = (seg_len / 7).clamp(80, 220);
                    let zone_x = (left.width.min(right.width) * 30 / 100).clamp(220, 760);
                    let dx = (cursor_desk.x - seam_x).abs();

                    if dx <= zone_x
                        && cursor_desk.y >= seg_top + margin_y
                        && cursor_desk.y <= seg_bottom - margin_y
                    {
                        let score = (dx as f32) / (zone_x as f32);
                        if best.is_none_or(|prev| score < prev.score()) {
                            best = Some(SeamCandidate::Vertical {
                                left_idx,
                                right_idx,
                                seam_x,
                                seg_top,
                                seg_bottom,
                                score,
                            });
                        }
                    }
                }
            }

            // 2. Check Horizontal Seam (`top / bottom`)
            let h_pair = if a.bottom() == b.y {
                Some((i, j, a.bottom()))
            } else if b.bottom() == a.y {
                Some((j, i, b.bottom()))
            } else {
                None
            };

            if let Some((top_idx, bottom_idx, seam_y)) = h_pair {
                let top = &base_others[top_idx];
                let bottom = &base_others[bottom_idx];
                let seg_left = top.x.max(bottom.x);
                let seg_right = top.right().min(bottom.right());
                let seg_len = seg_right - seg_left;

                if seg_len >= 120 {
                    let margin_x = (seg_len / 7).clamp(80, 260);
                    let zone_y = (top.height.min(bottom.height) * 30 / 100).clamp(180, 500);
                    let dy = (cursor_desk.y - seam_y).abs();

                    if dy <= zone_y
                        && cursor_desk.x >= seg_left + margin_x
                        && cursor_desk.x <= seg_right - margin_x
                    {
                        let score = (dy as f32) / (zone_y as f32);
                        if best.is_none_or(|prev| score < prev.score()) {
                            best = Some(SeamCandidate::Horizontal {
                                top_idx,
                                bottom_idx,
                                seam_y,
                                seg_left,
                                seg_right,
                                score,
                            });
                        }
                    }
                }
            }
        }
    }

    best
}

/// Computes live 2D monitor placement during interactive canvas or shelf drag-and-drop:
/// - Automatically parts touching monitors when `cursor_desk` hovers over their shared seam
///   so a monitor can be smoothly inserted between two existing monitors without pre-moving them.
/// - Reverts neighbors cleanly back to `base_others` when the cursor leaves the seam.
pub fn compute_live_drag_placement(
    width: i32,
    height: i32,
    proposed: Position,
    cursor_desk: Position,
    base_others: &[CanvasRect],
    snap_threshold: i32,
    dock_to_perimeter: bool,
) -> LiveDragPlacement {
    if base_others.is_empty() {
        return LiveDragPlacement {
            dragged_pos: Position::new(0, 0),
            adjusted_others: Vec::new(),
            guides: Vec::new(),
            is_inserted: false,
        };
    }

    if let Some(seam) = detect_seam_candidate(cursor_desk, base_others) {
        let mut adjusted = base_others.to_vec();
        let mut guides = Vec::new();

        match seam {
            SeamCandidate::Vertical {
                left_idx,
                right_idx,
                seam_x,
                seg_top,
                seg_bottom,
                ..
            } => {
                let left_shift = width / 2;
                let right_shift = width - left_shift;
                let slot_x = seam_x - left_shift;

                for r in &mut adjusted {
                    if r.center_x() < seam_x {
                        r.x -= left_shift;
                    } else {
                        r.x += right_shift;
                    }
                }

                let mut slot_y = proposed.y;
                let mut best_dy: Option<(i32, i32)> = None;
                for &idx in &[left_idx, right_idx] {
                    let n = &adjusted[idx];
                    for (src, dst) in [
                        (slot_y, n.y),
                        (slot_y + height, n.bottom()),
                        (slot_y + height / 2, n.center_y()),
                    ] {
                        let delta = dst - src;
                        if delta.abs() <= snap_threshold
                            && best_dy.is_none_or(|(b, _)| delta.abs() < b.abs())
                        {
                            best_dy = Some((delta, dst));
                        }
                    }
                }
                if let Some((dy, gy)) = best_dy {
                    slot_y += dy;
                    guides.push(SnapGuide {
                        axis: SnapAxis::Horizontal,
                        coord: gy,
                    });
                }

                let min_y = seg_top - height + 64;
                let max_y = seg_bottom - 64;
                slot_y = slot_y.clamp(min_y.min(max_y), min_y.max(max_y));

                let seam_mid_y = (seg_top + seg_bottom) / 2;
                for _ in 0..4 {
                    let probe = CanvasRect {
                        id: String::new(),
                        x: slot_x,
                        y: slot_y,
                        width,
                        height,
                        is_primary: false,
                    };
                    let Some(hit_idx) = adjusted.iter().position(|r| probe.overlaps(r)) else {
                        break;
                    };
                    let hit = adjusted[hit_idx].clone();
                    if hit.center_y() <= seam_mid_y {
                        let candidate_y = hit.bottom();
                        if candidate_y <= min_y.max(max_y) {
                            slot_y = candidate_y;
                        } else {
                            let shift_up = slot_y - hit.bottom();
                            for r in &mut adjusted {
                                if r.bottom() <= hit.bottom() {
                                    r.y += shift_up;
                                }
                            }
                        }
                    } else {
                        let candidate_y = hit.y - height;
                        if candidate_y >= min_y.min(max_y) {
                            slot_y = candidate_y;
                        } else {
                            let shift_down = (slot_y + height) - hit.y;
                            for r in &mut adjusted {
                                if r.y >= hit.y {
                                    r.y += shift_down;
                                }
                            }
                        }
                    }
                }

                guides.push(SnapGuide {
                    axis: SnapAxis::Vertical,
                    coord: slot_x,
                });
                guides.push(SnapGuide {
                    axis: SnapAxis::Vertical,
                    coord: slot_x + width,
                });

                return LiveDragPlacement {
                    dragged_pos: Position::new(slot_x, slot_y),
                    adjusted_others: adjusted,
                    guides,
                    is_inserted: true,
                };
            }
            SeamCandidate::Horizontal {
                top_idx,
                bottom_idx,
                seam_y,
                seg_left,
                seg_right,
                ..
            } => {
                let top_shift = height / 2;
                let bottom_shift = height - top_shift;
                let slot_y = seam_y - top_shift;

                for r in &mut adjusted {
                    if r.center_y() < seam_y {
                        r.y -= top_shift;
                    } else {
                        r.y += bottom_shift;
                    }
                }

                let mut slot_x = proposed.x;
                let mut best_dx: Option<(i32, i32)> = None;
                for &idx in &[top_idx, bottom_idx] {
                    let n = &adjusted[idx];
                    for (src, dst) in [
                        (slot_x, n.x),
                        (slot_x + width, n.right()),
                        (slot_x + width / 2, n.center_x()),
                    ] {
                        let delta = dst - src;
                        if delta.abs() <= snap_threshold
                            && best_dx.is_none_or(|(b, _)| delta.abs() < b.abs())
                        {
                            best_dx = Some((delta, dst));
                        }
                    }
                }
                if let Some((dx, gx)) = best_dx {
                    slot_x += dx;
                    guides.push(SnapGuide {
                        axis: SnapAxis::Vertical,
                        coord: gx,
                    });
                }

                let min_x = seg_left - width + 64;
                let max_x = seg_right - 64;
                slot_x = slot_x.clamp(min_x.min(max_x), min_x.max(max_x));

                let seam_mid_x = (seg_left + seg_right) / 2;
                for _ in 0..4 {
                    let probe = CanvasRect {
                        id: String::new(),
                        x: slot_x,
                        y: slot_y,
                        width,
                        height,
                        is_primary: false,
                    };
                    let Some(hit_idx) = adjusted.iter().position(|r| probe.overlaps(r)) else {
                        break;
                    };
                    let hit = adjusted[hit_idx].clone();
                    if hit.center_x() <= seam_mid_x {
                        let candidate_x = hit.right();
                        if candidate_x <= min_x.max(max_x) {
                            slot_x = candidate_x;
                        } else {
                            let shift_left = slot_x - hit.right();
                            for r in &mut adjusted {
                                if r.right() <= hit.right() {
                                    r.x += shift_left;
                                }
                            }
                        }
                    } else {
                        let candidate_x = hit.x - width;
                        if candidate_x >= min_x.min(max_x) {
                            slot_x = candidate_x;
                        } else {
                            let shift_right = (slot_x + width) - hit.x;
                            for r in &mut adjusted {
                                if r.x >= hit.x {
                                    r.x += shift_right;
                                }
                            }
                        }
                    }
                }

                guides.push(SnapGuide {
                    axis: SnapAxis::Horizontal,
                    coord: slot_y,
                });
                guides.push(SnapGuide {
                    axis: SnapAxis::Horizontal,
                    coord: slot_y + height,
                });

                return LiveDragPlacement {
                    dragged_pos: Position::new(slot_x, slot_y),
                    adjusted_others: adjusted,
                    guides,
                    is_inserted: true,
                };
            }
        }
    }

    let (dragged_pos, guides) = if dock_to_perimeter {
        dock_rect_to_cluster(width, height, proposed, base_others, snap_threshold)
    } else {
        snap_dragged_rect(width, height, proposed, base_others, snap_threshold)
    };

    LiveDragPlacement {
        dragged_pos,
        adjusted_others: base_others.to_vec(),
        guides,
        is_inserted: false,
    }
}

/// Computes magnetic edge, corner, and center snapping during live 360° mouse dragging,
/// pushing out of interior overlaps onto the nearest neighbor edge for smooth perimeter sliding.
pub fn snap_dragged_rect(
    width: i32,
    height: i32,
    proposed: Position,
    neighbors: &[CanvasRect],
    snap_threshold: i32,
) -> (Position, Vec<SnapGuide>) {
    if neighbors.is_empty() {
        return (Position::new(0, 0), Vec::new());
    }

    let mut x = proposed.x;
    let mut y = proposed.y;
    let mut guides = Vec::new();

    // 1. Magnetic X snapping (left, right, center against neighbors' left, right, center)
    let mut best_dx: Option<(i32, i32)> = None; // (delta_x, guide_coord)
    for n in neighbors {
        let x_pairs = [
            (x, n.x),
            (x, n.right()),
            (x + width, n.x),
            (x + width, n.right()),
            (x + width / 2, n.center_x()),
        ];
        for (src, dst) in x_pairs {
            let delta = dst - src;
            if delta.abs() <= snap_threshold && best_dx.is_none_or(|(b, _)| delta.abs() < b.abs()) {
                best_dx = Some((delta, dst));
            }
        }
    }
    if let Some((dx, gx)) = best_dx {
        x += dx;
        guides.push(SnapGuide {
            axis: SnapAxis::Vertical,
            coord: gx,
        });
    }

    // 2. Magnetic Y snapping (top, bottom, center against neighbors' top, bottom, center)
    let mut best_dy: Option<(i32, i32)> = None;
    for n in neighbors {
        let y_pairs = [
            (y, n.y),
            (y, n.bottom()),
            (y + height, n.y),
            (y + height, n.bottom()),
            (y + height / 2, n.center_y()),
        ];
        for (src, dst) in y_pairs {
            let delta = dst - src;
            if delta.abs() <= snap_threshold && best_dy.is_none_or(|(b, _)| delta.abs() < b.abs()) {
                best_dy = Some((delta, dst));
            }
        }
    }
    if let Some((dy, gy)) = best_dy {
        y += dy;
        guides.push(SnapGuide {
            axis: SnapAxis::Horizontal,
            coord: gy,
        });
    }

    // 3. Push out of direct overlap along shortest escape vector so dragged monitor glides along edges
    for _ in 0..4 {
        let candidate = CanvasRect {
            id: String::new(),
            x,
            y,
            width,
            height,
            is_primary: false,
        };
        let Some(hit) = neighbors.iter().find(|n| candidate.overlaps(n)) else {
            break;
        };

        let push_left = hit.x - (x + width);
        let push_right = hit.right() - x;
        let push_up = hit.y - (y + height);
        let push_down = hit.bottom() - y;

        let escapes = [
            (push_left.abs(), push_left, 0),
            (push_right.abs(), push_right, 0),
            (push_up.abs(), 0, push_up),
            (push_down.abs(), 0, push_down),
        ];
        if let Some(&(_, dx, dy)) = escapes.iter().min_by_key(|e| e.0) {
            x += dx;
            y += dy;
        }
    }

    (Position::new(x, y), guides)
}

/// Docks a monitor `(width, height)` pulled out of the standby shelf onto the nearest contiguous
/// perimeter edge of `neighbors` (or `(0, 0)` when the canvas is blank), applying magnetic
/// edge/center alignment along the docked face and returning `(docked_position, snap_guides)`.
pub fn dock_rect_to_cluster(
    width: i32,
    height: i32,
    proposed: Position,
    neighbors: &[CanvasRect],
    snap_threshold: i32,
) -> (Position, Vec<SnapGuide>) {
    if neighbors.is_empty() {
        return (Position::new(0, 0), Vec::new());
    }

    let (snapped_prop, _) = snap_dragged_rect(width, height, proposed, neighbors, snap_threshold);
    let docked = find_nearest_dock_position(width, height, snapped_prop, neighbors);

    let mut guides = Vec::new();
    for n in neighbors {
        for (src, dst) in [
            (docked.x, n.x),
            (docked.x, n.right()),
            (docked.x + width, n.x),
            (docked.x + width, n.right()),
            (docked.x + width / 2, n.center_x()),
        ] {
            if src == dst
                && !guides
                    .iter()
                    .any(|g: &SnapGuide| g.axis == SnapAxis::Vertical && g.coord == dst)
            {
                guides.push(SnapGuide {
                    axis: SnapAxis::Vertical,
                    coord: dst,
                });
            }
        }
        for (src, dst) in [
            (docked.y, n.y),
            (docked.y, n.bottom()),
            (docked.y + height, n.y),
            (docked.y + height, n.bottom()),
            (docked.y + height / 2, n.center_y()),
        ] {
            if src == dst
                && !guides
                    .iter()
                    .any(|g: &SnapGuide| g.axis == SnapAxis::Horizontal && g.coord == dst)
            {
                guides.push(SnapGuide {
                    axis: SnapAxis::Horizontal,
                    coord: dst,
                });
            }
        }
    }

    (docked, guides)
}

/// Finalizes a set of active non-cloned 2D canvas monitors (on mouse drop, arrow nudge, or shelf toggle):
/// - Guarantees zero overlapping screens.
/// - Guarantees mandatory desktop contiguity (translating disconnected sub-clusters rigidly when possible so
///   relative monitor insertion orders like `A | C | B | D` are preserved intact).
/// - Translates all coordinates so the `is_primary` screen sits at `(0, 0)`.
pub fn finalize_canvas_rects(rects: &mut [CanvasRect], moved_id: Option<&str>) {
    if rects.is_empty() {
        return;
    }

    if !rects.iter().any(|r| r.is_primary) {
        rects[0].is_primary = true;
    }

    let anchor_idx = rects
        .iter()
        .position(|r| r.is_primary && moved_id != Some(r.id.as_str()))
        .or_else(|| rects.iter().position(|r| moved_id != Some(r.id.as_str())))
        .unwrap_or(0);

    // 1. If any pair overlaps (e.g. after arrow-key nudging or resolution/orientation change), resolve overlaps first
    let has_any_overlap =
        (0..rects.len()).any(|i| ((i + 1)..rects.len()).any(|j| rects[i].overlaps(&rects[j])));

    if has_any_overlap {
        let mut placed_indices: Vec<usize> = Vec::with_capacity(rects.len());
        placed_indices.push(anchor_idx);

        let mut remaining: Vec<usize> = (0..rects.len()).filter(|&i| i != anchor_idx).collect();
        remaining.sort_by_key(|&i| moved_id == Some(rects[i].id.as_str()));

        for idx in remaining {
            let placed_snapshot: Vec<CanvasRect> =
                placed_indices.iter().map(|&pi| rects[pi].clone()).collect();
            let current = &rects[idx];

            let overlaps_any = placed_snapshot.iter().any(|p| current.overlaps(p));
            let touches_any = placed_snapshot.iter().any(|p| current.touches(p));

            if !overlaps_any && touches_any {
                placed_indices.push(idx);
                continue;
            }

            let best_pos = find_nearest_dock_position(
                current.width,
                current.height,
                Position::new(current.x, current.y),
                &placed_snapshot,
            );
            rects[idx].x = best_pos.x;
            rects[idx].y = best_pos.y;
            placed_indices.push(idx);
        }
    } else {
        // 2. Overlap-free layout: merge any disconnected islands onto the anchor component rigidly
        //    so multi-monitor sub-clusters (such as `{C | B | D}` after inserting `B` between `C` and `D`)
        //    keep their exact relative order when closing a gap.
        let mut in_main = vec![false; rects.len()];
        expand_touching_component(rects, anchor_idx, &mut in_main);

        for _ in 0..rects.len() {
            if in_main.iter().all(|&b| b) {
                break;
            }

            // Collect connected components among remaining unattached monitors
            let mut visited = in_main.clone();
            let mut islands: Vec<Vec<usize>> = Vec::new();
            for start in 0..rects.len() {
                if !visited[start] {
                    let mut comp = vec![false; rects.len()];
                    expand_touching_component(rects, start, &mut comp);
                    let members: Vec<usize> = (0..rects.len())
                        .filter(|&k| comp[k] && !in_main[k])
                        .collect();
                    for &m in &members {
                        visited[m] = true;
                    }
                    if !members.is_empty() {
                        islands.push(members);
                    }
                }
            }

            if islands.is_empty() {
                break;
            }

            let main_indices: Vec<usize> = (0..rects.len()).filter(|&i| in_main[i]).collect();

            // Find the shortest rigid `(dx, dy)` translation across all islands that docks an island cleanly
            let mut best_rigid: Option<(usize, i32, i32, i64)> = None; // (island_idx, dx, dy, dist_sq)
            for (isl_idx, members) in islands.iter().enumerate() {
                if let Some((dx, dy, dist_sq)) =
                    find_rigid_island_dock_delta(rects, members, &main_indices)
                    && best_rigid.is_none_or(|(_, _, _, best_d)| dist_sq < best_d)
                {
                    best_rigid = Some((isl_idx, dx, dy, dist_sq));
                }
            }

            if let Some((isl_idx, dx, dy, _)) = best_rigid {
                for &m in &islands[isl_idx] {
                    rects[m].x += dx;
                    rects[m].y += dy;
                }
            } else {
                // Fallback: dock the single closest monitor to `main_indices`
                let placed_snapshot: Vec<CanvasRect> =
                    main_indices.iter().map(|&pi| rects[pi].clone()).collect();
                let next_idx = islands[0][0];
                let cur = &rects[next_idx];
                let pos = find_nearest_dock_position(
                    cur.width,
                    cur.height,
                    Position::new(cur.x, cur.y),
                    &placed_snapshot,
                );
                rects[next_idx].x = pos.x;
                rects[next_idx].y = pos.y;
            }

            in_main.fill(false);
            expand_touching_component(rects, anchor_idx, &mut in_main);
        }
    }

    // 3. Normalize coordinates so `is_primary` sits at `(0, 0)`
    if let Some(prim) = rects.iter().find(|r| r.is_primary) {
        let ox = prim.x;
        let oy = prim.y;
        if ox != 0 || oy != 0 {
            for r in rects.iter_mut() {
                r.x -= ox;
                r.y -= oy;
            }
        }
    }
}

fn expand_touching_component(rects: &[CanvasRect], seed: usize, mark: &mut [bool]) {
    let mut stack = vec![seed];
    mark[seed] = true;
    while let Some(cur) = stack.pop() {
        for other in 0..rects.len() {
            if !mark[other] && rects[cur].touches(&rects[other]) {
                mark[other] = true;
                stack.push(other);
            }
        }
    }
}

fn find_rigid_island_dock_delta(
    rects: &[CanvasRect],
    island_members: &[usize],
    main_indices: &[usize],
) -> Option<(i32, i32, i64)> {
    let mut deltas: Vec<(i32, i32)> = Vec::new();

    for &m_idx in island_members {
        let m = &rects[m_idx];
        for &p_idx in main_indices {
            let p = &rects[p_idx];
            let clamped_y = m.y.clamp(p.y - m.height, p.bottom());
            let clamped_x = m.x.clamp(p.x - m.width, p.right());

            for &cy in &[
                clamped_y,
                p.y,
                p.bottom() - m.height,
                p.center_y() - m.height / 2,
            ] {
                deltas.push(((p.x - m.width) - m.x, cy - m.y));
                deltas.push((p.right() - m.x, cy - m.y));
            }
            for &cx in &[
                clamped_x,
                p.x,
                p.right() - m.width,
                p.center_x() - m.width / 2,
            ] {
                deltas.push((cx - m.x, (p.y - m.height) - m.y));
                deltas.push((cx - m.x, p.bottom() - m.y));
            }
        }
    }

    let mut best: Option<(i32, i32, i64)> = None;

    for (dx, dy) in deltas {
        let dist_sq = i64::from(dx) * i64::from(dx) + i64::from(dy) * i64::from(dy);
        if best.is_some_and(|(_, _, bd)| dist_sq >= bd) {
            continue;
        }

        let mut touches_main = false;
        let mut overlaps_outside = false;

        for &m_idx in island_members {
            let moved = CanvasRect {
                id: String::new(),
                x: rects[m_idx].x + dx,
                y: rects[m_idx].y + dy,
                width: rects[m_idx].width,
                height: rects[m_idx].height,
                is_primary: false,
            };

            for (o_idx, other) in rects.iter().enumerate() {
                if island_members.contains(&o_idx) {
                    continue;
                }
                if moved.overlaps(other) {
                    overlaps_outside = true;
                    break;
                }
                if main_indices.contains(&o_idx) && moved.touches(other) {
                    touches_main = true;
                }
            }
            if overlaps_outside {
                break;
            }
        }

        if !overlaps_outside && touches_main {
            best = Some((dx, dy, dist_sq));
        }
    }

    best
}

fn find_nearest_dock_position(w: i32, h: i32, target: Position, placed: &[CanvasRect]) -> Position {
    let mut candidates: Vec<Position> = Vec::new();

    for p in placed {
        // Clamp projection along the 4 edges of `p` so `(target.x, target.y)` snaps continuously anywhere along `p`'s border,
        // plus explicit corner/center alignments
        let clamped_y = target.y.clamp(p.y - h, p.bottom());
        let clamped_x = target.x.clamp(p.x - w, p.right());

        // Left & Right faces of `p`
        for &cy in &[clamped_y, p.y, p.bottom() - h, p.center_y() - h / 2] {
            candidates.push(Position::new(p.x - w, cy));
            candidates.push(Position::new(p.right(), cy));
        }

        // Top & Bottom faces of `p`
        for &cx in &[clamped_x, p.x, p.right() - w, p.center_x() - w / 2] {
            candidates.push(Position::new(cx, p.y - h));
            candidates.push(Position::new(cx, p.bottom()));
        }
    }

    candidates
        .into_iter()
        .filter(|pos| {
            let probe = CanvasRect {
                id: String::new(),
                x: pos.x,
                y: pos.y,
                width: w,
                height: h,
                is_primary: false,
            };
            !placed.iter().any(|p| probe.overlaps(p)) && placed.iter().any(|p| probe.touches(p))
        })
        .min_by_key(|pos| {
            let dx = i64::from(pos.x - target.x);
            let dy = i64::from(pos.y - target.y);
            dx * dx + dy * dy
        })
        .unwrap_or_else(|| {
            let max_x = placed.iter().map(CanvasRect::right).max().unwrap_or(0);
            Position::new(max_x, 0)
        })
}

/// Nudges a selected monitor by `(dx, dy)` desktop pixels (e.g. `±32px` via arrow keys)
/// while keeping the desktop contiguous and overlap-free.
pub fn nudge_canvas_rect(rects: &mut [CanvasRect], target_id: &str, dx: i32, dy: i32) {
    if rects.len() <= 1 {
        return;
    }
    if let Some(r) = rects.iter_mut().find(|r| r.id == target_id) {
        r.x += dx;
        r.y += dy;
    }
    finalize_canvas_rects(rects, Some(target_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MonitorInfo;
    use crate::preset::PresetMonitor;

    fn dummy_monitor(
        idx: u32,
        name: &str,
        width: u32,
        height: u32,
        active: bool,
        pos: (i32, i32),
    ) -> MonitorInfo {
        let res = Resolution::new(width, height);
        MonitorInfo {
            id: MonitorId {
                manufacturer_id: 0x1E6D,
                product_code_id: idx as u16,
                connector_instance: idx,
                device_path: format!("\\\\?\\DISPLAY#TEST{idx}"),
            },
            friendly_name: name.to_string(),
            gdi_device_name: active.then(|| format!("\\\\.\\DISPLAY{idx}")),
            output_technology: "DisplayPort".to_string(),
            is_active: active,
            is_primary: active && pos == (0, 0),
            is_connected: true,
            position: Position::new(pos.0, pos.1),
            current_resolution: active.then_some(res),
            preferred_resolution: Some(res),
            current_refresh_hz: active.then_some(120),
            preferred_refresh_hz: Some(120),
            supported_modes: Vec::new(),
            orientation: DisplayOrientation::Landscape,
            hdr_supported: true,
            hdr_enabled: false,
            scale_percent: 100,
            recommended_scale_percent: 100,
            supported_scales: vec![100, 125, 150, 200],
            clone_of: None,
            ccd_key: AdapterTargetKey {
                adapter_low: 1,
                adapter_high: 0,
                target_id: idx,
            },
            ccd_source_id: active.then_some(idx),
        }
    }

    #[test]
    fn enable_primary_then_disable_restores_center_monitor_in_triple_setup() {
        let m_left = dummy_monitor(1, "Left 1440p", 2560, 1440, true, (-2560, 0));
        let m_center = dummy_monitor(2, "Center 1440p", 2560, 1440, true, (0, 0));
        let m_right = dummy_monitor(3, "Right 1440p", 2560, 1440, true, (2560, 0));
        let extra = dummy_monitor(4, "Extra Screen", 3840, 2160, false, (0, 0));

        let extra_key = extra.ccd_key;
        let mut topo = Topology {
            monitors: vec![m_left, m_center, m_right, extra],
        };

        let pos = enable_monitor(
            &mut topo,
            extra_key,
            Placement::Right,
            Resolution::new(3840, 2160),
            Some(144),
            false,
        )
        .unwrap();
        assert_eq!(pos, Position::new(5120, 0));
        set_primary(&mut topo, extra_key).unwrap();

        assert_eq!(topo.monitors[0].position, Position::new(-7680, 0));
        assert_eq!(topo.monitors[1].position, Position::new(-5120, 0));
        assert_eq!(topo.monitors[2].position, Position::new(-2560, 0));
        assert_eq!(topo.monitors[3].position, Position::new(0, 0));

        disable_and_restore_primary(&mut topo, extra_key, None).unwrap();

        assert!(!topo.monitors[3].is_active);
        assert!(topo.monitors[1].is_primary);
        assert_eq!(topo.monitors[0].position, Position::new(-2560, 0));
        assert_eq!(topo.monitors[1].position, Position::new(0, 0));
        assert_eq!(topo.monitors[2].position, Position::new(2560, 0));
    }

    #[test]
    fn stage_preset_normalizes_coordinates_and_stages_hdr_dpi_and_rotation() {
        let m1 = dummy_monitor(1, "Monitor A", 2560, 1440, true, (0, 0));
        let m2 = dummy_monitor(2, "Monitor B", 1920, 1080, true, (2560, 0));
        let m3 = dummy_monitor(3, "Projector", 3840, 2160, false, (0, 0));

        let id1 = m1.id.short_id();
        let id3 = m3.id.short_id();

        let mut topo = Topology {
            monitors: vec![m1, m2, m3],
        };

        let preset = Preset {
            hotkey: None,
            in_cycle: true,
            monitors: vec![
                PresetMonitor {
                    id: id1,
                    name: None,
                    device_path: None,
                    enabled: true,
                    primary: false,
                    position: Some(Position::new(0, 0)),
                    resolution: Some(Resolution::new(2560, 1440)),
                    refresh_hz: Some(120),
                    hdr: Some(false),
                    scale_percent: Some(125),
                    orientation: Some(DisplayOrientation::Portrait),
                    clone_of: None,
                },
                PresetMonitor {
                    id: id3,
                    name: None,
                    device_path: None,
                    enabled: true,
                    primary: true,
                    position: Some(Position::new(1440, 0)),
                    resolution: Some(Resolution::new(3840, 2160)),
                    refresh_hz: Some(144),
                    hdr: Some(true),
                    scale_percent: Some(150),
                    orientation: None,
                    clone_of: None,
                },
            ],
        };

        stage_preset(&mut topo, "cinema", &preset, false).unwrap();

        assert!(topo.monitors[0].is_active && !topo.monitors[0].is_primary);
        assert_eq!(topo.monitors[0].position, Position::new(-1440, 0));
        assert_eq!(topo.monitors[0].orientation, DisplayOrientation::Portrait);
        assert_eq!(topo.monitors[0].scale_percent, 125);
        assert!(!topo.monitors[1].is_active);
        assert!(topo.monitors[2].is_active && topo.monitors[2].is_primary);
        assert_eq!(topo.monitors[2].position, Position::new(0, 0));
        assert!(topo.monitors[2].hdr_enabled);
        assert_eq!(topo.monitors[2].scale_percent, 150);
    }

    #[test]
    fn canvas_snapping_and_contiguity_prevents_floating_or_overlapping_monitors() {
        let mut rects = vec![
            CanvasRect {
                id: "PRIMARY".to_string(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
            CanvasRect {
                id: "FLOATING".to_string(),
                x: 4000, // floating in space with a gap!
                y: 12,
                width: 2560,
                height: 1440,
                is_primary: false,
            },
        ];

        let (snapped, guides) =
            snap_dragged_rect(2560, 1440, Position::new(2575, 10), &rects[..1], 48);
        assert_eq!(snapped, Position::new(2560, 0));
        assert_eq!(guides.len(), 2);

        finalize_canvas_rects(&mut rects, Some("FLOATING"));
        assert_eq!(rects[0].x, 0);
        assert_eq!(rects[0].y, 0);
        assert_eq!(rects[1].x, 2560);
        assert!(rects[0].touches(&rects[1]));
    }

    #[test]
    fn dock_rect_to_cluster_docks_cleanly_from_shelf_on_all_sides() {
        let empty: Vec<CanvasRect> = Vec::new();
        assert_eq!(
            dock_rect_to_cluster(1920, 1080, Position::new(500, 300), &empty, 64).0,
            Position::new(0, 0)
        );

        let cluster = vec![CanvasRect {
            id: "MAIN".to_string(),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            is_primary: true,
        }];

        // Far right -> docks cleanly at x = 2560, y = 0
        let (right_pos, _) =
            dock_rect_to_cluster(1920, 1080, Position::new(3400, 18), &cluster, 80);
        assert_eq!(right_pos, Position::new(2560, 0));

        // Far left -> docks cleanly at x = -1920, y = 0
        let (left_pos, _) =
            dock_rect_to_cluster(1920, 1080, Position::new(-2600, -10), &cluster, 80);
        assert_eq!(left_pos, Position::new(-1920, 0));

        // Above center -> docks cleanly at y = -1080, centered at x = (2560 - 1920)/2 = 320
        let (top_pos, _) =
            dock_rect_to_cluster(1920, 1080, Position::new(335, -1500), &cluster, 80);
        assert_eq!(top_pos, Position::new(320, -1080));
    }

    #[test]
    fn seam_insertion_wedges_monitor_between_side_by_side_and_stacked_neighbors() {
        // 1. Horizontal row `A (-2560..0) | B (0..2560)`: insert `C (1920x1080)` onto `seam_x = 0`
        let base_ab = vec![
            CanvasRect {
                id: "A".to_string(),
                x: -2560,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: false,
            },
            CanvasRect {
                id: "B".to_string(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
        ];

        let live = compute_live_drag_placement(
            1920,
            1080,
            Position::new(-900, 10),
            Position::new(40, 720), // Cursor right near vertical seam `x = 0`
            &base_ab,
            72,
            false,
        );
        assert!(live.is_inserted);
        assert_eq!(live.dragged_pos, Position::new(-960, 0));
        assert_eq!(live.adjusted_others[0].right(), -960);
        assert_eq!(live.adjusted_others[1].x, 960);

        let mut all = live.adjusted_others.clone();
        all.push(CanvasRect {
            id: "C".to_string(),
            x: live.dragged_pos.x,
            y: live.dragged_pos.y,
            width: 1920,
            height: 1080,
            is_primary: false,
        });
        finalize_canvas_rects(&mut all, Some("C"));
        // Primary `B` normalized to `(0, 0)`, `C` sits at `-1920..0`, `A` sits at `-4480..-1920` (`A | C | B`)
        assert_eq!(all[0].x, -4480);
        assert_eq!(all[2].x, -1920);
        assert_eq!(all[1].x, 0);

        // 2. Vertical stack `TOP (0, -1440) / BOTTOM (0, 0)`: insert `MID (2560x1080)` onto `seam_y = 0`
        let base_tb = vec![
            CanvasRect {
                id: "TOP".to_string(),
                x: 0,
                y: -1440,
                width: 2560,
                height: 1440,
                is_primary: false,
            },
            CanvasRect {
                id: "BOTTOM".to_string(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
        ];
        let v_live = compute_live_drag_placement(
            2560,
            1080,
            Position::new(8, -500),
            Position::new(1280, -30), // Cursor near horizontal seam `y = 0`
            &base_tb,
            72,
            false,
        );
        assert!(v_live.is_inserted);
        assert_eq!(v_live.dragged_pos, Position::new(0, -540));
        assert_eq!(v_live.adjusted_others[0].bottom(), -540);
        assert_eq!(v_live.adjusted_others[1].y, 540);
    }

    #[test]
    fn reordering_middle_monitor_into_far_seam_preserves_inserted_order() {
        // Pull `B` out of `A (0..2560) | B (2560..5120) | C (5120..7680) | D (7680..10240)`
        // and drop `B` into the seam `x = 7680` between `C` and `D` -> final order must be `A | C | B | D`.
        let others = vec![
            CanvasRect {
                id: "A".to_string(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: true,
            },
            CanvasRect {
                id: "C".to_string(),
                x: 5120,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: false,
            },
            CanvasRect {
                id: "D".to_string(),
                x: 7680,
                y: 0,
                width: 2560,
                height: 1440,
                is_primary: false,
            },
        ];

        let live = compute_live_drag_placement(
            2560,
            1440,
            Position::new(6400, 0),
            Position::new(7680, 720), // Seam between `C` and `D`
            &others,
            72,
            false,
        );
        assert!(live.is_inserted);

        let mut final_rects = live.adjusted_others;
        final_rects.push(CanvasRect {
            id: "B".to_string(),
            x: live.dragged_pos.x,
            y: live.dragged_pos.y,
            width: 2560,
            height: 1440,
            is_primary: false,
        });
        finalize_canvas_rects(&mut final_rects, Some("B"));

        let x_of = |id: &str| final_rects.iter().find(|r| r.id == id).unwrap().x;
        assert_eq!(x_of("A"), 0);
        assert_eq!(x_of("C"), 2560);
        assert_eq!(x_of("B"), 5120);
        assert_eq!(x_of("D"), 7680);
    }
}
