use crate::app::VireventGuiApp;
use crate::state::OpenDropdown;
use crate::theme::{VireventTheme, apple_dropdown_popover, apple_select_trigger, apple_switch};
use gpui::{
    ClickEvent, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};
use virevent_core::{DisplayOrientation, Resolution};

type DropdownItem = (
    ElementId,
    SharedString,
    bool,
    Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
);

impl VireventGuiApp {
    pub fn render_inspector_and_footer(
        &self,
        t: VireventTheme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();

        let Some(ref draft) = self.data.draft_preset else {
            return div();
        };

        let selected_pm = self
            .data
            .selected_monitor_id
            .as_deref()
            .and_then(|sel| {
                draft
                    .monitors
                    .iter()
                    .find(|m| m.id.eq_ignore_ascii_case(sel))
            })
            .or_else(|| draft.monitors.first())
            .cloned();

        let mut inspector_card = div()
            .rounded(px(16.0))
            .bg(t.card)
            .border_1()
            .border_color(t.border)
            .flex()
            .flex_col();

        let mut header_title = s.app_name.to_string();

        if let Some(pm) = selected_pm {
            let live_opt = self.data.find_live_monitor(&pm);
            header_title = pm.label();
            if pm.name.is_none()
                && let Some(live) = live_opt
                && !live.friendly_name.is_empty()
            {
                header_title = format!("{} ({})", live.friendly_name, pm.id);
            }

            let mon_id = pm.id.clone();
            let is_enabled = pm.enabled;
            let is_primary = pm.enabled && pm.primary && pm.clone_of.is_none();
            let hdr_supported = live_opt.is_some_and(|l| l.hdr_supported);
            let hdr_on = pm.hdr == Some(true);

            // --- Row 1: Mode + Primary + HDR ---
            let current_mode_label = if !pm.enabled {
                s.mode_disabled.to_string()
            } else if let Some(ref master_id) = pm.clone_of {
                let master_name = draft
                    .monitors
                    .iter()
                    .find(|m| m.id.eq_ignore_ascii_case(master_id))
                    .and_then(|m| m.name.clone())
                    .unwrap_or_else(|| master_id.clone());
                format!("{}{master_name}", s.mode_clone_prefix)
            } else {
                s.mode_extend.to_string()
            };

            let mode_is_open = self.data.open_dropdown == Some(OpenDropdown::Mode);
            let mut mode_col = div()
                .relative()
                .flex()
                .flex_col()
                .child(apple_select_trigger(
                    "insp-mode-trigger",
                    current_mode_label,
                    false,
                    mode_is_open,
                    false,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_dropdown(OpenDropdown::Mode, cx);
                    }),
                ));

            if mode_is_open {
                let mut items: Vec<DropdownItem> = Vec::new();
                let id_ext = mon_id.clone();
                let is_ext_sel = pm.enabled && pm.clone_of.is_none();
                items.push((
                    ElementId::Name("mode-opt-extend".into()),
                    s.mode_extend.into(),
                    is_ext_sel,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.enable_monitor_on_canvas(&id_ext);
                        this.data.open_dropdown = None;
                        cx.notify();
                    })),
                ));

                // Duplicate options for every other active master monitor
                let other_masters: Vec<(String, String)> = draft
                    .monitors
                    .iter()
                    .filter(|m| {
                        m.enabled && m.clone_of.is_none() && !m.id.eq_ignore_ascii_case(&mon_id)
                    })
                    .map(|m| {
                        let label = m
                            .name
                            .clone()
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| m.id.clone());
                        (m.id.clone(), label)
                    })
                    .collect();

                for (m_idx, (master_id, master_label)) in other_masters.into_iter().enumerate() {
                    let id_clone_target = mon_id.clone();
                    let is_dup_sel = pm.enabled
                        && pm
                            .clone_of
                            .as_deref()
                            .is_some_and(|c| c.eq_ignore_ascii_case(&master_id));
                    let text = format!("{}{master_label}", s.mode_clone_prefix);
                    items.push((
                        ElementId::Name(format!("mode-opt-clone-{m_idx}").into()),
                        text.into(),
                        is_dup_sel,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data
                                .set_monitor_duplicate_of(&id_clone_target, &master_id);
                            this.data.open_dropdown = None;
                            cx.notify();
                        })),
                    ));
                }

                let id_dis = mon_id.clone();
                items.push((
                    ElementId::Name("mode-opt-disable".into()),
                    s.mode_disabled.into(),
                    !pm.enabled,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.disable_monitor_to_shelf(&id_dis);
                        this.data.open_dropdown = None;
                        cx.notify();
                    })),
                ));

                mode_col =
                    mode_col.child(apple_dropdown_popover("insp-mode-popover", 220.0, t, items));
            }

            let primary_pill = if is_primary {
                div()
                    .id("insp-primary-active")
                    .px(px(11.0))
                    .py(px(4.5))
                    .rounded_full()
                    .bg(t.blue_tint)
                    .text_color(t.blue_bright)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(s.is_primary_btn)
            } else {
                let id_prim = mon_id.clone();
                let mut btn = div()
                    .id("insp-make-primary")
                    .px(px(11.0))
                    .py(px(4.5))
                    .rounded_full()
                    .bg(t.grouped)
                    .border_1()
                    .border_color(t.border)
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if is_enabled { t.text } else { t.muted })
                    .child(s.make_primary_btn);
                if is_enabled {
                    btn = btn
                        .cursor_pointer()
                        .hover(move |st| st.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.data.promote_monitor_to_primary(&id_prim);
                            cx.notify();
                        }));
                }
                btn
            };

            let id_hdr = mon_id.clone();
            let hdr_group = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if !hdr_supported {
                            t.muted
                        } else if hdr_on {
                            t.green
                        } else {
                            t.text
                        })
                        .child(if hdr_supported {
                            s.hdr_label
                        } else {
                            s.hdr_unsupported
                        }),
                )
                .child(apple_switch(
                    "insp-hdr-switch",
                    hdr_on && hdr_supported,
                    true,
                    !hdr_supported || !is_enabled,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.data.toggle_monitor_hdr(&id_hdr);
                        cx.notify();
                    }),
                ));

            let row1 = div()
                .px(px(16.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(t.hairline)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(t.muted)
                                .child(s.mode_label),
                        )
                        .child(mode_col),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(14.0))
                        .child(primary_pill)
                        .child(hdr_group),
                );

            // --- Row 2: Resolution | Refresh Rate | DPI Scale | Orientation ---
            let canonical_res = self.data.canonical_resolution_for(&pm);
            let mut resolutions = live_opt.map(|l| l.unique_resolutions()).unwrap_or_default();
            if resolutions.is_empty() {
                resolutions = vec![
                    Resolution::new(3840, 2160),
                    Resolution::new(2560, 1440),
                    Resolution::new(1920, 1080),
                ];
            }
            if !resolutions.contains(&canonical_res) {
                resolutions.insert(0, canonical_res);
            }

            let mut rates = live_opt
                .map(|l| l.refresh_rates_for(canonical_res))
                .unwrap_or_else(|| vec![144, 120, 60]);
            let cur_hz = pm
                .refresh_hz
                .or_else(|| live_opt.and_then(|l| l.effective_refresh_hz()))
                .unwrap_or_else(|| rates.first().copied().unwrap_or(60));
            if !rates.contains(&cur_hz) {
                rates.insert(0, cur_hz);
            }

            let rec_scale = live_opt.map(|l| l.recommended_scale_percent).unwrap_or(100);
            let mut scales = live_opt
                .map(|l| l.available_scales())
                .unwrap_or_else(|| vec![100, 125, 150, 175, 200, 225, 250]);
            let cur_scale = pm
                .scale_percent
                .or_else(|| live_opt.map(|l| l.scale_percent))
                .unwrap_or(rec_scale);
            if !scales.contains(&cur_scale) {
                scales.push(cur_scale);
                scales.sort_unstable();
            }

            let cur_orient = pm.effective_orientation();

            // Column 1: Resolution
            let res_open = self.data.open_dropdown == Some(OpenDropdown::Resolution);
            let mut col_res = div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.muted)
                        .child(s.resolution_label),
                )
                .child(apple_select_trigger(
                    "insp-res-trigger",
                    format!("{} × {}", canonical_res.width, canonical_res.height),
                    true,
                    res_open,
                    !is_enabled,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_dropdown(OpenDropdown::Resolution, cx);
                    }),
                ));
            if res_open {
                let items: Vec<DropdownItem> = resolutions
                    .into_iter()
                    .take(12)
                    .enumerate()
                    .map(|(i, r)| {
                        let id_r = mon_id.clone();
                        (
                            ElementId::Name(format!("res-opt-{i}").into()),
                            format!("{} × {}", r.width, r.height).into(),
                            r == canonical_res,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.set_monitor_resolution(&id_r, r);
                                this.data.open_dropdown = None;
                                cx.notify();
                            }))
                                as Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect();
                col_res =
                    col_res.child(apple_dropdown_popover("insp-res-popover", 170.0, t, items));
            }

            // Column 2: Refresh Rate
            let hz_open = self.data.open_dropdown == Some(OpenDropdown::RefreshRate);
            let mut col_hz = div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.muted)
                        .child(s.refresh_rate_label),
                )
                .child(apple_select_trigger(
                    "insp-hz-trigger",
                    format!("{cur_hz} Hz"),
                    true,
                    hz_open,
                    !is_enabled,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_dropdown(OpenDropdown::RefreshRate, cx);
                    }),
                ));
            if hz_open {
                let items: Vec<DropdownItem> = rates
                    .into_iter()
                    .take(12)
                    .enumerate()
                    .map(|(i, hz)| {
                        let id_h = mon_id.clone();
                        (
                            ElementId::Name(format!("hz-opt-{i}").into()),
                            format!("{hz} Hz").into(),
                            hz == cur_hz,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.set_monitor_refresh_hz(&id_h, hz);
                                this.data.open_dropdown = None;
                                cx.notify();
                            }))
                                as Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect();
                col_hz = col_hz.child(apple_dropdown_popover("insp-hz-popover", 150.0, t, items));
            }

            // Column 3: Per-Monitor DPI Scale
            let scale_open = self.data.open_dropdown == Some(OpenDropdown::DpiScale);
            let scale_label = if cur_scale == rec_scale {
                format!("{cur_scale} % ({})", s.recommended_short)
            } else {
                format!("{cur_scale} %")
            };
            let mut col_scale = div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.muted)
                        .child(s.dpi_scale_label),
                )
                .child(apple_select_trigger(
                    "insp-scale-trigger",
                    scale_label,
                    true,
                    scale_open,
                    !is_enabled,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_dropdown(OpenDropdown::DpiScale, cx);
                    }),
                ));
            if scale_open {
                let rec_s = s.recommended_short;
                let items: Vec<DropdownItem> = scales
                    .into_iter()
                    .enumerate()
                    .map(|(i, sc)| {
                        let id_s = mon_id.clone();
                        let txt = if sc == rec_scale {
                            format!("{sc} % ({rec_s})")
                        } else {
                            format!("{sc} %")
                        };
                        (
                            ElementId::Name(format!("scale-opt-{i}").into()),
                            txt.into(),
                            sc == cur_scale,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.set_monitor_scale(&id_s, sc);
                                this.data.open_dropdown = None;
                                cx.notify();
                            }))
                                as Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect();
                col_scale = col_scale.child(apple_dropdown_popover(
                    "insp-scale-popover",
                    165.0,
                    t,
                    items,
                ));
            }

            // Column 4: Orientation
            let orient_open = self.data.open_dropdown == Some(OpenDropdown::Orientation);
            let mut col_orient = div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.muted)
                        .child(s.orientation_label),
                )
                .child(apple_select_trigger(
                    "insp-orient-trigger",
                    locale.orientation_label(cur_orient),
                    false,
                    orient_open,
                    !is_enabled,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_dropdown(OpenDropdown::Orientation, cx);
                    }),
                ));
            if orient_open {
                let items: Vec<DropdownItem> = DisplayOrientation::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(i, o)| {
                        let id_o = mon_id.clone();
                        (
                            ElementId::Name(format!("orient-opt-{i}").into()),
                            locale.orientation_label(o).into(),
                            o == cur_orient,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.set_monitor_orientation(&id_o, o);
                                this.data.open_dropdown = None;
                                cx.notify();
                            }))
                                as Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect();
                col_orient = col_orient.child(apple_dropdown_popover(
                    "insp-orient-popover",
                    185.0,
                    t,
                    items,
                ));
            }

            let row2 = div()
                .px(px(16.0))
                .py(px(10.0))
                .flex()
                .items_start()
                .gap(px(14.0))
                .child(col_res)
                .child(col_hz)
                .child(col_scale)
                .child(col_orient);

            inspector_card = inspector_card.child(row1).child(row2);
        }

        // --- Footer Action Bar (Anchored bottom-right) ---
        let cur_name = self.name_input.read(cx).value().to_string();
        let dirty = self.data.is_dirty(&cur_name);

        let footer_status = if let Some((ref msg, is_err)) = self.data.status_message {
            div()
                .text_size(px(11.5))
                .text_color(if is_err { t.red } else { t.green })
                .child(msg.clone())
        } else if dirty {
            div()
                .text_size(px(11.5))
                .text_color(t.orange)
                .child(s.unsaved_changes)
        } else {
            div()
                .text_size(px(11.5))
                .text_color(t.muted)
                .child(s.saved_synced)
        };

        let footer = div()
            .pt(px(2.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(footer_status)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .id("btn-footer-reset")
                            .px(px(14.0))
                            .py(px(6.5))
                            .rounded(px(9.0))
                            .bg(t.card)
                            .border_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .hover(move |st| st.bg(t.hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.data.reset_draft_to_baseline();
                                let bname = this.data.baseline_name.clone();
                                this.sync_inputs_from_draft(&bname, window, cx);
                                this.data.status_message = None;
                                cx.notify();
                            }))
                            .child(s.reset_btn),
                    )
                    .child(
                        div()
                            .id("btn-footer-test")
                            .px(px(14.0))
                            .py(px(6.5))
                            .rounded(px(9.0))
                            .bg(t.card)
                            .border_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.blue_bright)
                            .hover(move |st| st.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.trigger_test_on_screens(cx);
                            }))
                            .child(s.test_screens_btn),
                    )
                    .child(
                        div()
                            .id("btn-footer-save")
                            .px(px(16.0))
                            .py(px(6.5))
                            .rounded(px(9.0))
                            .bg(t.card)
                            .border_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .hover(move |st| st.bg(t.hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let _ = this.save_current_draft(window, cx);
                            }))
                            .child(s.save_btn),
                    )
                    .child(
                        div()
                            .id("btn-footer-save-apply")
                            .px(px(16.0))
                            .py(px(6.5))
                            .rounded(px(9.0))
                            .bg(t.blue)
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.on_blue)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.save_current_draft(window, cx) {
                                    this.trigger_test_on_screens(cx);
                                }
                            }))
                            .child(s.save_and_apply_btn),
                    ),
            );

        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(
                div()
                    .px(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(header_title),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.muted)
                            .child(s.inspector_subtitle),
                    ),
            )
            .child(inspector_card)
            .child(footer)
    }
}
