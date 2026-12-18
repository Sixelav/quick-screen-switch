use crate::app::VireventGuiApp;
use crate::state::{CanvasCamera, DragSource};
use crate::theme::VireventTheme;
use gpui::{
    AnimationExt as _, AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, SharedString, SpringAnimation, SpringConfig, SpringPlayback,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};
use virevent_core::{Locale, Position, PresetMonitor, SnapAxis, show_identify_osd_pills};

impl VireventGuiApp {
    pub fn monitor_badge_number(&self, pm: &PresetMonitor, fallback_one_based: usize) -> usize {
        self.data
            .topology
            .monitors
            .iter()
            .position(|live| pm.matches_live(live))
            .map(|idx| idx + 1)
            .unwrap_or(fallback_one_based)
    }

    fn resolve_stage_dimensions(&self, window: &Window) -> (f32, f32) {
        let sb = self.data.stage_bounds.get();
        let measured_w = f32::from(sb.size.width);
        let measured_h = f32::from(sb.size.height);
        if measured_w >= 64.0 && measured_h >= 64.0 {
            (measured_w, measured_h)
        } else {
            let vp = window.viewport_size();
            let est_w = (f32::from(vp.width) - 356.0).max(400.0);
            let est_h = (f32::from(vp.height) - 478.0).max(180.0);
            (est_w, est_h)
        }
    }

    fn compute_live_camera(&self, stage_w: f32, stage_h: f32) -> CanvasCamera {
        if let Some(ref drag) = self.data.canvas_drag
            && drag.has_moved
        {
            return drag.camera;
        }

        let master_rects = self.data.build_master_canvas_rects();
        if master_rects.is_empty() {
            let fit = ((stage_w - 36.0).max(120.0) / 2560.0)
                .min((stage_h - 28.0).max(90.0) / 1440.0)
                .clamp(0.015, 0.14);
            let scale = (fit * self.data.canvas_zoom).clamp(0.012, 0.22);
            return CanvasCamera {
                scale,
                origin_px_x: (stage_w - 2560.0 * scale) * 0.5,
                origin_px_y: (stage_h - 1440.0 * scale) * 0.5,
            };
        }

        let min_x = master_rects.iter().map(|r| r.x).min().unwrap_or(0);
        let min_y = master_rects.iter().map(|r| r.y).min().unwrap_or(0);
        let max_x = master_rects.iter().map(|r| r.right()).max().unwrap_or(1920);
        let max_y = master_rects
            .iter()
            .map(|r| r.bottom())
            .max()
            .unwrap_or(1080);

        let bbox_w = ((max_x - min_x).max(1000)) as f32;
        let bbox_h = ((max_y - min_y).max(800)) as f32;

        let fit_scale = ((stage_w - 32.0).max(100.0) / bbox_w)
            .min((stage_h - 24.0).max(80.0) / bbox_h)
            .clamp(0.012, 0.18);
        let scale = (fit_scale * self.data.canvas_zoom).clamp(0.010, 0.25);

        let cluster_px_w = bbox_w * scale;
        let cluster_px_h = bbox_h * scale;
        let origin_px_x = (stage_w - cluster_px_w) * 0.5 - (min_x as f32) * scale;
        let origin_px_y = (stage_h - cluster_px_h) * 0.5 - (min_y as f32) * scale;

        CanvasCamera {
            scale,
            origin_px_x,
            origin_px_y,
        }
    }

    pub fn render_canvas_section(
        &self,
        t: VireventTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();

        // Top toolbar inside the canvas card (`Drag & Drop 360° ⇄ Tiroir ...` | `Recadrer` | `Identifier`)
        let toolbar = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(t.muted)
                    .truncate()
                    .child(s.canvas_hint),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("btn-canvas-zoom-fit")
                            .px(px(11.0))
                            .py(px(4.5))
                            .rounded(px(8.0))
                            .bg(t.card)
                            .border_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .hover(move |st| st.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.canvas_zoom = 1.0;
                                this.data.recent_drop_id = None;
                                this.data.normalize_draft_canvas_layout(None);
                                cx.notify();
                            }))
                            .child(s.zoom_fit_btn),
                    )
                    .child(
                        div()
                            .id("btn-canvas-identify")
                            .px(px(11.0))
                            .py(px(4.5))
                            .rounded(px(8.0))
                            .bg(t.blue_tint)
                            .border_1()
                            .border_color(t.blue_bright)
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.blue_bright)
                            .hover(move |st| st.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, _| {
                                show_identify_osd_pills(&this.data.topology, this.data.locale());
                            }))
                            .child(s.identify_btn),
                    ),
            );

        // 2D Viewport & Live Responsive Camera
        let master_rects = self.data.build_master_canvas_rects();
        let (stage_w, stage_h) = self.resolve_stage_dimensions(window);
        let camera = self.compute_live_camera(stage_w, stage_h);
        let scale = camera.scale;
        let origin_px_x = camera.origin_px_x;
        let origin_px_y = camera.origin_px_y;

        let shelf_drag_preview = self
            .data
            .canvas_drag
            .as_ref()
            .filter(|d| d.source == DragSource::Shelf && d.has_moved && d.hovering_canvas)
            .cloned();
        let shelf_hovering_canvas = shelf_drag_preview.is_some();

        let stage_bounds_cell = self.data.stage_bounds.clone();
        let mut stage = div().size_full().relative().overflow_hidden().child(
            div().absolute().inset_0().child(
                canvas(
                    move |bounds, window, _| {
                        let prev = stage_bounds_cell.get();
                        stage_bounds_cell.set(bounds);
                        if (f32::from(bounds.size.width) - f32::from(prev.size.width)).abs() > 0.5
                            || (f32::from(bounds.size.height) - f32::from(prev.size.height)).abs()
                                > 0.5
                        {
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            ),
        );

        if master_rects.is_empty() && !shelf_hovering_canvas {
            stage = stage.child(
                div()
                    .size_full()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(s.empty_canvas_title),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(t.muted)
                            .child(s.empty_canvas_desc),
                    ),
            );
        } else {
            // Subtle baseline alignment axis through `(0, 0)` center
            let zero_mid_y = (origin_px_y + 720.0 * scale).clamp(16.0, (stage_h - 16.0).max(16.0));
            stage = stage.child(
                div()
                    .absolute()
                    .left(px(16.0))
                    .right(px(16.0))
                    .top(px(zero_mid_y))
                    .h(px(1.0))
                    .bg(t.hairline),
            );

            // Live magnetic snap guide lines while dragging
            for guide in &self.data.snap_guides {
                match guide.axis {
                    SnapAxis::Vertical => {
                        let gx = origin_px_x + (guide.coord as f32) * scale;
                        if (0.0..=stage_w).contains(&gx) {
                            stage = stage.child(
                                div()
                                    .absolute()
                                    .top(px(4.0))
                                    .bottom(px(4.0))
                                    .left(px(gx))
                                    .w(px(1.5))
                                    .bg(t.blue_bright),
                            );
                        }
                    }
                    SnapAxis::Horizontal => {
                        let gy = origin_px_y + (guide.coord as f32) * scale;
                        if (0.0..=stage_h).contains(&gy) {
                            stage = stage.child(
                                div()
                                    .absolute()
                                    .left(px(4.0))
                                    .right(px(4.0))
                                    .top(px(gy))
                                    .h(px(1.5))
                                    .bg(t.blue_bright),
                            );
                        }
                    }
                }
            }

            let spring_cfg = SpringConfig::new(400.0, 33.0, 1.0);

            if let Some(ref draft) = self.data.draft_preset {
                // Render the canvas-dragged tile last so it floats above every other tile (top Z-order).
                let dragged_canvas_id = self
                    .data
                    .canvas_drag
                    .as_ref()
                    .filter(|d| d.source == DragSource::Canvas && d.has_moved)
                    .map(|d| d.monitor_id.clone());
                let mut render_order: Vec<usize> = (0..draft.monitors.len()).collect();
                render_order.sort_by_key(|&i| {
                    dragged_canvas_id
                        .as_deref()
                        .is_some_and(|id| draft.monitors[i].id.eq_ignore_ascii_case(id))
                });
                for idx in render_order {
                    let pm = &draft.monitors[idx];
                    if !pm.enabled || pm.clone_of.is_some() {
                        continue;
                    }

                    let desk_res = self.data.desktop_resolution_for(pm);
                    let pos = pm.position.unwrap_or(Position::new(0, 0));

                    // Strict proportional geometry: ZERO artificial `.max(118)` / `.max(86)` size clamping!
                    // Inset by `1.5 px` on every side so touching monitors always have a crisp `3.0 px` gap and NEVER overlap.
                    let raw_left = origin_px_x + (pos.x as f32) * scale;
                    let raw_top = origin_px_y + (pos.y as f32) * scale;
                    let raw_w = (desk_res.width as f32) * scale;
                    let raw_h = (desk_res.height as f32) * scale;

                    let tile_left = raw_left + 1.5;
                    let tile_top = raw_top + 1.5;
                    let tile_w = (raw_w - 3.0).max(16.0);
                    let tile_h = (raw_h - 3.0).max(14.0);

                    // Collect any active monitors cloning this master monitor
                    let clones: Vec<(usize, PresetMonitor)> = draft
                        .monitors
                        .iter()
                        .enumerate()
                        .filter(|(_, m)| {
                            m.enabled
                                && m.clone_of
                                    .as_deref()
                                    .is_some_and(|c| c.eq_ignore_ascii_case(&pm.id))
                        })
                        .map(|(ci, m)| (self.monitor_badge_number(m, ci + 1), m.clone()))
                        .collect();

                    let is_selected = self
                        .data
                        .selected_monitor_id
                        .as_deref()
                        .is_some_and(|sel| sel.eq_ignore_ascii_case(&pm.id));
                    let clone_selected = clones.iter().any(|(_, cm)| {
                        self.data
                            .selected_monitor_id
                            .as_deref()
                            .is_some_and(|sel| sel.eq_ignore_ascii_case(&cm.id))
                    });
                    let live_opt = self.data.find_live_monitor(pm);
                    let is_unplugged = live_opt.is_none();

                    let badge_num = self.monitor_badge_number(pm, idx + 1);
                    let badge_text = if clones.is_empty() {
                        badge_num.to_string()
                    } else {
                        let mut nums = vec![badge_num.to_string()];
                        for (cn, _) in &clones {
                            nums.push(cn.to_string());
                        }
                        nums.join("+")
                    };

                    let disp_name = pm
                        .name
                        .clone()
                        .filter(|n| !n.is_empty())
                        .or_else(|| {
                            live_opt
                                .map(|l| l.friendly_name.clone())
                                .filter(|n| !n.is_empty())
                        })
                        .unwrap_or_else(|| pm.id.clone());

                    let connector_tag = live_opt
                        .map(|l| l.short_connector().to_string())
                        .unwrap_or_else(|| "OFF".to_string());

                    let hz = pm
                        .refresh_hz
                        .or_else(|| live_opt.and_then(|l| l.effective_refresh_hz()))
                        .unwrap_or(60);
                    let scale_pct = pm
                        .scale_percent
                        .or_else(|| live_opt.map(|l| l.scale_percent))
                        .unwrap_or(100);
                    let deg = pm.effective_orientation().degrees();
                    let res_label_drag =
                        format!("{}×{} · {hz} Hz", desk_res.width, desk_res.height);
                    let disp_name_drag = disp_name.clone();

                    // Adaptive Level-of-Detail (LOD) based on available rendered pixel dimensions `(tile_w, tile_h)`
                    let is_full_lod = tile_h >= 94.0 && tile_w >= 138.0;
                    let is_medium_lod = !is_full_lod && tile_h >= 62.0 && tile_w >= 96.0;
                    let is_compact_lod =
                        !is_full_lod && !is_medium_lod && tile_h >= 38.0 && tile_w >= 64.0;

                    let (pad_x, pad_y, radius) = if is_full_lod {
                        (10.5, 9.5, 13.0)
                    } else if is_medium_lod {
                        (8.0, 6.5, 10.5)
                    } else if is_compact_lod {
                        (5.5, 4.0, 8.0)
                    } else {
                        (2.5, 2.0, 6.0)
                    };

                    let is_dragged_this = self.data.canvas_drag.as_ref().is_some_and(|d| {
                        d.source == DragSource::Canvas
                            && d.has_moved
                            && d.monitor_id.eq_ignore_ascii_case(&pm.id)
                    });
                    let is_hovering_shelf_this = is_dragged_this
                        && self
                            .data
                            .canvas_drag
                            .as_ref()
                            .is_some_and(|d| d.hovering_shelf);
                    let is_recent_drop = self
                        .data
                        .recent_drop_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(&pm.id));

                    let mon_id_drag = pm.id.clone();
                    let card_elem_id = SharedString::from(format!("canvas-mon-card-{}", pm.id));
                    let mut card = div()
                        .id(card_elem_id)
                        .w(px(tile_w))
                        .h(px(tile_h))
                        .rounded(px(radius))
                        .px(px(pad_x))
                        .py(px(pad_y))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                this.data.begin_canvas_drag(
                                    &mon_id_drag,
                                    badge_num,
                                    disp_name_drag.clone(),
                                    res_label_drag.clone(),
                                    ev.position,
                                    camera,
                                );
                                cx.notify();
                            }),
                        );

                    if is_full_lod || is_medium_lod || is_compact_lod {
                        card = card.justify_between();
                    } else {
                        card = card.items_center().justify_center();
                    }

                    if is_selected {
                        card = card.bg(t.blue_tint).border_2().border_color(t.blue_bright);
                    } else if is_unplugged {
                        card = card.bg(t.orange_bg).border_1().border_color(t.orange);
                    } else {
                        card = card
                            .bg(t.card)
                            .border_1()
                            .border_color(t.border)
                            .hover(move |st| st.bg(t.hover));
                    }

                    let badge_active = is_selected || clone_selected;
                    let make_badge = |h_px: f32, font_px: f32| {
                        div()
                            .px(px((h_px * 0.3).max(4.5)))
                            .h(px(h_px))
                            .rounded(px((h_px * 0.3).max(4.0)))
                            .bg(if badge_active { t.blue } else { t.grouped })
                            .border_1()
                            .border_color(if badge_active {
                                t.blue_bright
                            } else {
                                t.border
                            })
                            .font_family("Consolas")
                            .text_size(px(font_px))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if badge_active { t.on_blue } else { t.text })
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(badge_text.clone())
                    };

                    if is_full_lod {
                        let mut top_right_tags =
                            div().flex_shrink_0().flex().items_center().gap(px(4.0));
                        if pm.hdr == Some(true) {
                            top_right_tags = top_right_tags.child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.5))
                                    .rounded(px(5.0))
                                    .bg(t.green_bg)
                                    .text_color(t.green_text)
                                    .font_family("Consolas")
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("HDR"),
                            );
                        }
                        if deg != 0 {
                            top_right_tags = top_right_tags.child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.5))
                                    .rounded(px(5.0))
                                    .bg(t.grouped)
                                    .text_color(t.muted)
                                    .font_family("Consolas")
                                    .text_size(px(10.0))
                                    .child(format!("{deg}°")),
                            );
                        } else {
                            top_right_tags = top_right_tags.child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.5))
                                    .rounded(px(5.0))
                                    .bg(if is_selected { t.blue } else { t.grouped })
                                    .text_color(if is_selected { t.on_blue } else { t.muted })
                                    .font_family("Consolas")
                                    .text_size(px(10.0))
                                    .child(connector_tag),
                            );
                        }

                        let top_row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .w_full()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w(px(0.0))
                                    .child(make_badge(20.0, 11.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .truncate()
                                            .child(disp_name),
                                    ),
                            )
                            .child(top_right_tags);

                        let mut mid_col = div().flex().flex_col().gap(px(3.0));
                        mid_col = mid_col.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .font_family("Consolas")
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child(format!("{}×{}", desk_res.width, desk_res.height)),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded_full()
                                        .bg(if is_selected { t.blue } else { t.grouped })
                                        .text_color(if is_selected { t.on_blue } else { t.muted })
                                        .font_family("Consolas")
                                        .text_size(px(10.0))
                                        .child(format!("{hz} Hz")),
                                ),
                        );

                        if !clones.is_empty() {
                            mid_col =
                                mid_col.child(self.render_clone_chip_bar(idx, &clones, t, cx));
                        }

                        let left_meta = if pm.primary {
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.blue_bright)
                                .truncate()
                                .child(format!("{} · {scale_pct} % · {deg}°", s.primary_badge))
                        } else {
                            div()
                                .font_family("Consolas")
                                .text_size(px(10.5))
                                .text_color(t.muted)
                                .truncate()
                                .child(format!("{scale_pct} % · {deg}°"))
                        };

                        let bottom_row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .w_full()
                            .child(left_meta)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family("Consolas")
                                    .text_size(px(10.0))
                                    .text_color(if is_unplugged { t.orange } else { t.muted })
                                    .child(format!("({}, {})", pos.x, pos.y)),
                            );

                        card = card.child(top_row).child(mid_col).child(bottom_row);
                    } else if is_medium_lod {
                        // Medium LOD (e.g. 148x82px 1440p tile in a 3-tier vertical 4-monitor stack):
                        // Clean 2-row layout with zero text collision!
                        let mut compact_tag =
                            div().flex_shrink_0().flex().items_center().gap(px(3.0));
                        if pm.hdr == Some(true) {
                            compact_tag = compact_tag.child(
                                div()
                                    .px(px(4.5))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.green_bg)
                                    .text_color(t.green_text)
                                    .font_family("Consolas")
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("HDR"),
                            );
                        } else {
                            compact_tag = compact_tag.child(
                                div()
                                    .px(px(4.5))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(if is_selected { t.blue } else { t.grouped })
                                    .text_color(if is_selected { t.on_blue } else { t.muted })
                                    .font_family("Consolas")
                                    .text_size(px(9.5))
                                    .child(if deg != 0 {
                                        format!("{deg}°")
                                    } else {
                                        connector_tag
                                    }),
                            );
                        }

                        let top_row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(5.0))
                            .w_full()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .min_w(px(0.0))
                                    .child(make_badge(18.0, 10.5))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .truncate()
                                            .child(disp_name),
                                    ),
                            )
                            .child(compact_tag);

                        let right_status = if pm.primary {
                            div()
                                .flex_shrink_0()
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.blue_bright)
                                .child(s.primary_badge)
                        } else {
                            div()
                                .flex_shrink_0()
                                .font_family("Consolas")
                                .text_size(px(9.5))
                                .text_color(t.muted)
                                .child(format!("{scale_pct}%"))
                        };

                        let bottom_row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .w_full()
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .truncate()
                                    .child(format!(
                                        "{}×{} · {hz}Hz",
                                        desk_res.width, desk_res.height
                                    )),
                            )
                            .child(right_status);

                        card = card.child(top_row);
                        if !clones.is_empty() && tile_h >= 78.0 {
                            card = card.child(self.render_clone_chip_bar(idx, &clones, t, cx));
                        }
                        card = card.child(bottom_row);
                    } else if is_compact_lod {
                        let top_row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .w_full()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .min_w(px(0.0))
                                    .child(make_badge(16.0, 9.5))
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .truncate()
                                            .child(disp_name),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.blue_bright)
                                    .child(if pm.primary { "★" } else { "" }),
                            );

                        card = card.child(top_row);
                        if tile_h >= 50.0 {
                            card = card.child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(9.5))
                                    .text_color(t.muted)
                                    .truncate()
                                    .child(format!("{}×{}", desk_res.width, desk_res.height)),
                            );
                        }
                    } else {
                        card = card.child(make_badge(15.0, 9.0));
                    }

                    let pos_playback = if is_dragged_this {
                        SpringPlayback::Completed
                    } else {
                        SpringPlayback::Running
                    };

                    let x_key = SharedString::from(format!("spring-mon-x-{}", pm.id));
                    let y_key = SharedString::from(format!("spring-mon-y-{}", pm.id));
                    let op_key = SharedString::from(format!("spring-mon-op-{}", pm.id));

                    let x_anim = SpringAnimation::new(spring_cfg)
                        .to(px(tile_left))
                        .with_epsilon(0.25)
                        .playback(pos_playback);

                    let mut y_anim = SpringAnimation::new(spring_cfg)
                        .to(px(tile_top))
                        .with_epsilon(0.25)
                        .playback(pos_playback);
                    if is_recent_drop {
                        y_anim = y_anim.from(px(tile_top + 28.0));
                    }

                    let target_opacity = if is_hovering_shelf_this {
                        0.24_f32
                    } else if is_dragged_this {
                        0.92_f32
                    } else {
                        1.0_f32
                    };
                    let mut op_anim = SpringAnimation::new(spring_cfg)
                        .to(target_opacity)
                        .with_epsilon(0.01);
                    if is_recent_drop {
                        op_anim = op_anim.from(0.15_f32);
                    }

                    let animated_card = if is_dragged_this && !is_hovering_shelf_this {
                        card.shadow_lg()
                    } else {
                        card
                    }
                    .with_spring(op_key, op_anim, |el, op| el.opacity(op.clamp(0.0, 1.0)));

                    // Ghost landing frame: where the dragged tile will spring to once released.
                    if is_dragged_this
                        && !is_hovering_shelf_this
                        && let Some(landing) =
                            self.data.canvas_drag.as_ref().and_then(|d| d.landing_pos)
                    {
                        let ghost_left = origin_px_x + (landing.x as f32) * scale + 1.5;
                        let ghost_top = origin_px_y + (landing.y as f32) * scale + 1.5;
                        let ghost_cfg = SpringConfig::new(520.0, 38.0, 1.0);
                        let gx_anim = SpringAnimation::new(ghost_cfg)
                            .to(px(ghost_left))
                            .with_epsilon(0.3);
                        let gy_anim = SpringAnimation::new(ghost_cfg)
                            .to(px(ghost_top))
                            .with_epsilon(0.3);
                        let ghost = div()
                            .w(px(tile_w))
                            .h(px(tile_h))
                            .rounded(px(radius))
                            .bg(t.blue_tint)
                            .border_2()
                            .border_color(t.blue_bright)
                            .opacity(0.55);
                        let gy_wrap = div().absolute().left(px(0.0)).child(ghost).with_spring(
                            "canvas-landing-ghost-y",
                            gy_anim,
                            |el, y| el.top(y),
                        );
                        let gx_wrap = div().absolute().top(px(0.0)).child(gy_wrap).with_spring(
                            "canvas-landing-ghost-x",
                            gx_anim,
                            |el, x| el.left(x),
                        );
                        stage = stage.child(gx_wrap);
                    }

                    let y_wrapper = div()
                        .absolute()
                        .left(px(0.0))
                        .child(animated_card)
                        .with_spring(y_key, y_anim, |el, y| el.top(y));

                    let x_wrapper = div().absolute().top(px(0.0)).child(y_wrapper).with_spring(
                        x_key,
                        x_anim,
                        |el, x| el.left(x),
                    );

                    stage = stage.child(x_wrapper);
                }
            }

            // Live glowing docking preview card when dragging a monitor out of the shelf onto the 2D canvas
            if let Some(ref drag) = shelf_drag_preview
                && let Some(dock_pos) = drag.preview_desktop_pos
            {
                let prev_left = origin_px_x + (dock_pos.x as f32) * scale + 1.5;
                let prev_top = origin_px_y + (dock_pos.y as f32) * scale + 1.5;
                let prev_w = ((drag.dragged_size.width as f32) * scale - 3.0).max(16.0);
                let prev_h = ((drag.dragged_size.height as f32) * scale - 3.0).max(14.0);

                let drop_hint = match locale {
                    Locale::Fr => format!("Relâcher · ({}, {})", dock_pos.x, dock_pos.y),
                    Locale::En => format!("Drop · ({}, {})", dock_pos.x, dock_pos.y),
                };

                let preview_cfg = SpringConfig::new(460.0, 35.0, 1.0);
                let px_anim = SpringAnimation::new(preview_cfg)
                    .to(px(prev_left))
                    .with_epsilon(0.3);
                let py_anim = SpringAnimation::new(preview_cfg)
                    .to(px(prev_top))
                    .with_epsilon(0.3);

                let is_full_prev = prev_h >= 78.0 && prev_w >= 110.0;
                let mut preview_card = div()
                    .w(px(prev_w))
                    .h(px(prev_h))
                    .rounded(px(if is_full_prev { 12.0 } else { 8.0 }))
                    .px(px(if is_full_prev { 9.5 } else { 6.0 }))
                    .py(px(if is_full_prev { 8.0 } else { 4.5 }))
                    .bg(t.blue_tint)
                    .border_2()
                    .border_color(t.blue_bright)
                    .opacity(0.92)
                    .flex()
                    .flex_col()
                    .justify_between()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .px(px(5.0))
                                    .h(px(18.0))
                                    .rounded(px(5.0))
                                    .bg(t.blue)
                                    .border_1()
                                    .border_color(t.blue_bright)
                                    .font_family("Consolas")
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.on_blue)
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(drag.monitor_badge.to_string()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .truncate()
                                    .child(drag.monitor_name.clone()),
                            ),
                    );

                if is_full_prev {
                    preview_card = preview_card
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.blue_bright)
                                .truncate()
                                .child(format!(
                                    "{}×{}",
                                    drag.dragged_size.width, drag.dragged_size.height
                                )),
                        )
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.blue_bright)
                                .truncate()
                                .child(drop_hint),
                        );
                } else if prev_h >= 46.0 {
                    preview_card = preview_card.child(
                        div()
                            .font_family("Consolas")
                            .text_size(px(9.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.blue_bright)
                            .truncate()
                            .child(drop_hint),
                    );
                }

                let py_wrap = div()
                    .absolute()
                    .left(px(0.0))
                    .child(preview_card)
                    .with_spring("shelf-preview-y", py_anim, |el, y| el.top(y));
                let px_wrap = div().absolute().top(px(0.0)).child(py_wrap).with_spring(
                    "shelf-preview-x",
                    px_anim,
                    |el, x| el.left(x),
                );

                stage = stage.child(px_wrap);
            }
        }

        let mut viewport = div()
            .flex_1()
            .min_h(px(160.0))
            .w_full()
            .rounded(px(12.0))
            .bg(t.bg)
            .p(px(8.0))
            .flex()
            .items_center()
            .justify_center()
            .child(stage);

        if shelf_hovering_canvas {
            viewport = viewport.border_2().border_color(t.blue_bright);
        } else {
            viewport = viewport.border_1().border_color(t.border);
        }

        // Bottom Standby & Unplugged Horizontal Shelf (`tiroir` — fixed height to prevent vertical layout jumps)
        let shelf_items: Vec<(usize, PresetMonitor, bool)> = self
            .data
            .draft_preset
            .as_ref()
            .map(|draft| {
                draft
                    .monitors
                    .iter()
                    .enumerate()
                    .filter_map(|(i, pm)| {
                        let connected = self.data.find_live_monitor(pm).is_some();
                        if !pm.enabled || !connected {
                            Some((i, pm.clone(), connected))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let canvas_drag_into_shelf = self
            .data
            .canvas_drag
            .as_ref()
            .filter(|d| d.source == DragSource::Canvas && d.has_moved && d.hovering_shelf)
            .cloned();
        let hovering_shelf = canvas_drag_into_shelf.is_some();

        let mut shelf_row = div()
            .id("standby-shelf-row")
            .min_h(px(46.0))
            .overflow_x_scroll()
            .flex()
            .items_center()
            .gap(px(10.0))
            .py(px(2.0));

        // Live drop-target pill inside the shelf when dragging an active screen down from the 2D canvas
        if let Some(ref drag) = canvas_drag_into_shelf {
            let drop_title = match locale {
                Locale::Fr => format!("Mettre « {} » en veille", drag.monitor_name),
                Locale::En => format!("Put \"{}\" in standby", drag.monitor_name),
            };
            let drop_sub = match locale {
                Locale::Fr => "Relâcher ici pour ranger dans le tiroir",
                Locale::En => "Release here to move into shelf",
            };

            shelf_row = shelf_row.child(
                div()
                    .flex_shrink_0()
                    .px(px(12.0))
                    .py(px(7.5))
                    .rounded(px(11.0))
                    .bg(t.card)
                    .border_2()
                    .border_color(t.blue_bright)
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(6.0))
                            .bg(t.blue)
                            .border_1()
                            .border_color(t.blue_bright)
                            .font_family("Consolas")
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(t.on_blue)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(drag.monitor_badge.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.blue_bright)
                                    .child(drop_title),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(t.muted)
                                    .child(drop_sub),
                            ),
                    ),
            );
        }

        let shelf_spring_cfg = SpringConfig::new(340.0, 30.0, 1.0);

        for (idx, pm, connected) in &shelf_items {
            let live_opt = self.data.find_live_monitor(pm);
            let mon_name = pm
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .or_else(|| {
                    live_opt
                        .map(|l| l.friendly_name.clone())
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_else(|| pm.id.clone());

            let is_sel = self
                .data
                .selected_monitor_id
                .as_deref()
                .is_some_and(|sel| sel.eq_ignore_ascii_case(&pm.id));
            let mon_id_select = pm.id.clone();

            if *connected {
                let badge_num = self.monitor_badge_number(pm, *idx + 1);
                let desk_res = self.data.desktop_resolution_for(pm);
                let res = self.data.canonical_resolution_for(pm);
                let hz = pm
                    .refresh_hz
                    .or_else(|| live_opt.and_then(|l| l.effective_refresh_hz()))
                    .unwrap_or(60);
                let res_label = format!("{}×{} · {hz} Hz", res.width, res.height);
                let mon_id_enable = pm.id.clone();
                let mon_id_drag = pm.id.clone();
                let mon_name_drag = mon_name.clone();
                let res_label_drag = res_label.clone();

                let is_being_dragged_from_shelf = self.data.canvas_drag.as_ref().is_some_and(|d| {
                    d.source == DragSource::Shelf
                        && d.has_moved
                        && d.monitor_id.eq_ignore_ascii_case(&pm.id)
                });
                let is_recent_shelf_drop = self
                    .data
                    .recent_drop_id
                    .as_deref()
                    .is_some_and(|id| id.eq_ignore_ascii_case(&pm.id));

                let shelf_card_id = SharedString::from(format!("shelf-card-{}", pm.id));
                let shelf_op_key = SharedString::from(format!("spring-shelf-op-{}", pm.id));
                let target_op = if is_being_dragged_from_shelf {
                    0.38_f32
                } else {
                    1.0_f32
                };
                let mut shelf_op_anim = SpringAnimation::new(shelf_spring_cfg)
                    .to(target_op)
                    .with_epsilon(0.01);
                if is_recent_shelf_drop {
                    shelf_op_anim = shelf_op_anim.from(0.15_f32);
                }

                let card_el = div()
                    .id(shelf_card_id)
                    .flex_shrink_0()
                    .px(px(12.0))
                    .py(px(7.5))
                    .rounded(px(11.0))
                    .bg(if is_sel { t.blue_tint } else { t.card })
                    .border_1()
                    .border_color(if is_sel || is_being_dragged_from_shelf {
                        t.blue_bright
                    } else {
                        t.border
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            this.data.begin_shelf_drag(
                                &mon_id_drag,
                                badge_num,
                                mon_name_drag.clone(),
                                res_label_drag.clone(),
                                desk_res,
                                ev.position,
                                camera,
                            );
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.selected_monitor_id = Some(mon_id_select.clone());
                        this.data.open_dropdown = None;
                        cx.notify();
                    }))
                    .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(t.muted))
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded(px(6.0))
                            .bg(if is_sel { t.blue } else { t.grouped })
                            .border_1()
                            .border_color(if is_sel { t.blue_bright } else { t.border })
                            .font_family("Consolas")
                            .text_size(px(11.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(if is_sel { t.on_blue } else { t.text })
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(badge_num.to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(mon_name),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(10.0))
                                    .text_color(t.muted)
                                    .child(res_label),
                            ),
                    )
                    .child(
                        div()
                            .id(("shelf-extend-btn", *idx))
                            .px(px(9.5))
                            .py(px(3.5))
                            .rounded_full()
                            .bg(t.blue_tint)
                            .text_color(t.blue_bright)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(move |st| st.bg(t.blue).text_color(t.on_blue))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.data.enable_monitor_on_canvas(&mon_id_enable);
                                cx.notify();
                            }))
                            .child(s.extend_btn),
                    )
                    .with_spring(shelf_op_key, shelf_op_anim, |el, op| {
                        el.opacity(op.clamp(0.0, 1.0))
                    });

                shelf_row = shelf_row.child(card_el);
            } else {
                shelf_row = shelf_row.child(
                    div()
                        .id(("shelf-unplugged", *idx))
                        .flex_shrink_0()
                        .px(px(12.0))
                        .py(px(7.5))
                        .rounded(px(11.0))
                        .bg(t.orange_bg)
                        .border_1()
                        .border_color(t.orange)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.data.selected_monitor_id = Some(mon_id_select.clone());
                            this.data.open_dropdown = None;
                            cx.notify();
                        }))
                        .child(div().w(px(8.0)).h(px(8.0)).rounded_full().bg(t.orange))
                        .child(
                            div()
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(6.0))
                                .bg(t.orange_bg)
                                .border_1()
                                .border_color(t.orange)
                                .font_family("Consolas")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(t.orange)
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child("—"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .child(mon_name),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.orange)
                                        .child(s.cable_unplugged),
                                ),
                        ),
                );
            }
        }

        if shelf_items.is_empty() && !hovering_shelf {
            shelf_row = shelf_row.child(
                div()
                    .w_full()
                    .px(px(6.0))
                    .text_size(px(11.5))
                    .text_color(t.muted)
                    .child(s.shelf_empty_placeholder),
            );
        }

        let shelf_bounds_cell = self.data.shelf_bounds.clone();
        let mut shelf_box = div()
            .flex_shrink_0()
            .relative()
            .rounded(px(12.0))
            .bg(if hovering_shelf { t.blue_tint } else { t.bg })
            .p(px(11.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div().absolute().inset_0().child(
                    canvas(
                        move |bounds, _, _| {
                            shelf_bounds_cell.set(bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if hovering_shelf {
                                t.blue_bright
                            } else {
                                t.muted
                            })
                            .child(format!("{} ({})", s.shelf_title, shelf_items.len())),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(if hovering_shelf {
                                t.blue_bright
                            } else {
                                t.muted
                            })
                            .child(s.shelf_hint),
                    ),
            )
            .child(shelf_row);

        if hovering_shelf {
            shelf_box = shelf_box.border_2().border_color(t.blue_bright);
        } else {
            shelf_box = shelf_box.border_1().border_color(t.hairline);
        }

        div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .rounded(px(16.0))
            .bg(t.grouped)
            .border_1()
            .border_color(t.border)
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(11.0))
            .child(toolbar)
            .child(viewport)
            .child(shelf_box)
    }

    fn render_clone_chip_bar(
        &self,
        master_idx: usize,
        clones: &[(usize, PresetMonitor)],
        t: VireventTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut clone_bar = div().flex().flex_wrap().items_center().gap(px(4.0));
        for (c_idx, (_, cm)) in clones.iter().enumerate() {
            let cm_id = cm.id.clone();
            let cm_sel = self
                .data
                .selected_monitor_id
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(&cm_id));
            let cm_label = cm
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| cm.id.clone());
            clone_bar = clone_bar.child(
                div()
                    .id(("clone-chip", master_idx * 16 + c_idx))
                    .px(px(5.5))
                    .py(px(1.0))
                    .rounded(px(5.0))
                    .bg(if cm_sel { t.blue } else { t.grouped })
                    .border_1()
                    .border_color(if cm_sel { t.blue_bright } else { t.border })
                    .text_color(if cm_sel { t.on_blue } else { t.blue_bright })
                    .text_size(px(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.selected_monitor_id = Some(cm_id.clone());
                        this.data.open_dropdown = None;
                        cx.notify();
                    }))
                    .child(format!("⇄ {cm_label}")),
            );
        }
        clone_bar
    }

    /// Renders an unclipped floating Apple Sequoia pill following the cursor during bidirectional Shelf <-> Canvas drags.
    pub fn render_drag_ghost(&self, t: VireventTheme) -> Option<AnyElement> {
        let drag = self.data.canvas_drag.as_ref()?;
        if !drag.has_moved {
            return None;
        }

        // Only show floating cursor pill when pulling a screen out of the shelf, or when hovering a canvas screen over the shelf
        let show_ghost = match drag.source {
            DragSource::Shelf => true,
            DragSource::Canvas => drag.hovering_shelf,
        };
        if !show_ghost {
            return None;
        }

        let locale = self.data.locale();
        let (action_label, accent_active) = match (drag.source, drag.hovering_canvas, locale) {
            (DragSource::Shelf, true, Locale::Fr) => ("Déposer sur le canevas", true),
            (DragSource::Shelf, true, Locale::En) => ("Drop onto canvas", true),
            (DragSource::Shelf, false, Locale::Fr) => ("Glisser vers le canevas ↑", false),
            (DragSource::Shelf, false, Locale::En) => ("Drag up to canvas ↑", false),
            (DragSource::Canvas, _, Locale::Fr) => ("Mettre en veille (Tiroir)", true),
            (DragSource::Canvas, _, Locale::En) => ("Put in standby (Shelf)", true),
        };

        let cur_x: f32 = drag.current_mouse.x.into();
        let cur_y: f32 = drag.current_mouse.y.into();
        let ghost_x = (cur_x + 14.0).max(8.0);
        let ghost_y = (cur_y - 24.0).max(8.0);

        Some(
            div()
                .absolute()
                .left(px(ghost_x))
                .top(px(ghost_y))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(12.0))
                .bg(t.card)
                .border_2()
                .border_color(if accent_active {
                    t.blue_bright
                } else {
                    t.border
                })
                .opacity(0.96)
                .flex()
                .items_center()
                .gap(px(9.0))
                .child(
                    div()
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(px(6.0))
                        .bg(t.blue)
                        .border_1()
                        .border_color(t.blue_bright)
                        .font_family("Consolas")
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.on_blue)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(drag.monitor_badge.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(drag.monitor_name.clone()),
                        )
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_size(px(10.0))
                                .text_color(t.muted)
                                .child(drag.res_label.clone()),
                        ),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded_full()
                        .bg(if accent_active { t.blue } else { t.grouped })
                        .text_color(if accent_active { t.on_blue } else { t.muted })
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(action_label),
                )
                .into_any_element(),
        )
    }
}
