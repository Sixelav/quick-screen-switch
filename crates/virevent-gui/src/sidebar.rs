use crate::app::VireventGuiApp;
use crate::state::PresetContextMenu;
use crate::theme::VireventTheme;
use gpui::{
    Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, WindowControlArea,
    div, px,
};

impl VireventGuiApp {
    pub fn render_sidebar(
        &self,
        t: VireventTheme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();
        let presets: Vec<(String, virevent_core::Preset)> = self
            .data
            .cfg
            .presets
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let is_new_draft =
            self.data.selected_preset_key.is_none() && self.data.draft_preset.is_some();
        let current_input_name = self.name_input.read(cx).value().to_string();
        let preset_total = presets.len();

        let mut list_container = div()
            .id("sidebar-preset-list")
            .rounded(px(12.0))
            .bg(t.grouped)
            .border_1()
            .border_color(t.hairline)
            .p(px(1.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .flex()
            .flex_col();

        if is_new_draft {
            let draft_title = if current_input_name.trim().is_empty() {
                self.data.baseline_name.clone()
            } else {
                current_input_name.clone()
            };
            let en_cnt = self
                .data
                .draft_preset
                .as_ref()
                .map(|d| d.monitors.iter().filter(|m| m.enabled).count())
                .unwrap_or(0);
            let tot_cnt = self
                .data
                .draft_preset
                .as_ref()
                .map(|d| d.monitors.len())
                .unwrap_or(0);

            let mut draft_row = div()
                .px(px(11.0))
                .py(px(9.5))
                .rounded_tl(px(11.0))
                .rounded_tr(px(11.0))
                .bg(t.blue)
                .text_color(t.on_blue)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0));

            if preset_total == 0 {
                draft_row = draft_row.rounded_bl(px(11.0)).rounded_br(px(11.0));
            } else {
                draft_row = draft_row.border_b_1().border_color(t.hairline);
            }

            list_container = list_container.child(
                draft_row
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(format!("● {draft_title}")),
                    )
                    .child(
                        div()
                            .font_family("Consolas")
                            .text_size(px(10.0))
                            .text_color(t.on_blue)
                            .flex_shrink_0()
                            .child(format!("{en_cnt}/{tot_cnt} {}", s.sidebar_screens_short)),
                    ),
            );
        }

        for (idx, (name, preset)) in presets.iter().enumerate() {
            let is_selected = self.data.selected_preset_key.as_deref() == Some(name.as_str());
            let is_live_active = preset.matches_topology(&self.data.topology);
            let unplugged = self.data.disconnected_enabled_count(preset);
            let enabled_cnt = preset.monitors.iter().filter(|m| m.enabled).count();
            let total_cnt = preset.monitors.len();
            let is_first_visible = !is_new_draft && idx == 0;
            let is_last_visible = idx + 1 == preset_total;

            let preset_key_click = name.clone();
            let preset_key_menu = name.clone();
            let menu_open_here = self
                .data
                .preset_context_menu
                .as_ref()
                .is_some_and(|m| m.preset_key == *name);
            let mut row = div()
                .id(("preset-card", idx))
                .px(px(11.0))
                .py(px(9.5))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .bg(if is_selected { t.blue } else { t.grouped })
                .text_color(if is_selected { t.on_blue } else { t.text })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_preset(&preset_key_click, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.open_preset_context_menu(&preset_key_menu, ev.position, window, cx);
                    }),
                );

            if is_first_visible {
                row = row.rounded_tl(px(11.0)).rounded_tr(px(11.0));
            }
            if is_last_visible {
                row = row.rounded_bl(px(11.0)).rounded_br(px(11.0));
            } else {
                row = row.border_b_1().border_color(t.hairline);
            }
            if !is_selected {
                row = row.hover(move |st| st.bg(t.hover));
                if menu_open_here {
                    row = row.bg(t.hover);
                }
            }

            let mut right_meta = div().flex().items_center().gap(px(6.0)).flex_shrink_0();

            if unplugged > 0 {
                right_meta = right_meta.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.5))
                        .rounded_full()
                        .bg(t.orange_bg)
                        .border_1()
                        .border_color(t.orange)
                        .text_color(t.orange)
                        .text_size(px(9.5))
                        .font_weight(FontWeight::BOLD)
                        .child(format!("{unplugged} {}", s.sidebar_off_short)),
                );
            }

            if is_live_active {
                right_meta = right_meta.child(
                    div()
                        .px(px(6.5))
                        .py(px(1.5))
                        .rounded_full()
                        .bg(if is_selected { t.on_blue } else { t.green_bg })
                        .text_color(if is_selected { t.blue } else { t.green_text })
                        .text_size(px(9.5))
                        .font_weight(FontWeight::BOLD)
                        .child(s.active_badge),
                );
            } else if preset.in_cycle {
                right_meta = right_meta.child(
                    div()
                        .text_size(px(10.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if is_selected {
                            t.on_blue
                        } else {
                            t.blue_bright
                        })
                        .child(s.cycle_badge),
                );
            }

            if let Some(ref hk) = preset.hotkey {
                let mut hk_el = div()
                    .font_family("Consolas")
                    .text_size(px(10.0))
                    .child(hk.clone());
                if is_selected {
                    hk_el = hk_el
                        .px(px(5.5))
                        .py(px(1.5))
                        .rounded(px(4.0))
                        .bg(t.blue_tint)
                        .text_color(t.on_blue);
                } else {
                    hk_el = hk_el.text_color(t.muted);
                }
                right_meta = right_meta.child(hk_el);
            } else if !is_live_active && !preset.in_cycle && unplugged == 0 {
                right_meta = right_meta.child(
                    div()
                        .font_family("Consolas")
                        .text_size(px(10.0))
                        .text_color(if is_selected { t.on_blue } else { t.muted })
                        .child(format!(
                            "{enabled_cnt}/{total_cnt} {}",
                            s.sidebar_screens_short
                        )),
                );
            }

            let left_name = div()
                .text_size(px(13.0))
                .font_weight(if is_selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .truncate()
                .child(name.clone());

            list_container = list_container.child(row.child(left_name).child(right_meta));
        }

        let mut top_col = div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .id("sidebar-window-drag-header")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_shrink_0()
                    .px(px(4.0))
                    .pt(px(2.0))
                    .pb(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(s.app_name),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(t.muted)
                            .child(s.app_subtitle),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .child(s.my_presets.to_uppercase()),
                    )
                    .child(
                        div()
                            .font_family("Consolas")
                            .text_size(px(11.0))
                            .text_color(t.muted)
                            .child(presets.len().to_string()),
                    ),
            );

        if !presets.is_empty() || is_new_draft {
            top_col = top_col.child(list_container);
        }

        // Bottom `+ Nouveau preset` unified button + 2-option popover
        let mut bottom_col = div().flex_shrink_0().flex().flex_col().gap(px(8.0));

        if self.data.new_preset_popover_open {
            let pop = div()
                .rounded(px(12.0))
                .bg(t.grouped)
                .border_1()
                .border_color(t.border)
                .p(px(1.0))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("new-preset-from-current")
                        .px(px(11.0))
                        .py(px(9.0))
                        .rounded_tl(px(11.0))
                        .rounded_tr(px(11.0))
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(t.hairline)
                        .hover(move |st| st.bg(t.hover))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.create_new_from_current(window, cx);
                        }))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(s.new_from_current_title),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(t.muted)
                                .child(s.new_from_current_desc),
                        ),
                )
                .child(
                    div()
                        .id("new-preset-blank")
                        .px(px(11.0))
                        .py(px(9.0))
                        .rounded_bl(px(11.0))
                        .rounded_br(px(11.0))
                        .cursor_pointer()
                        .hover(move |st| st.bg(t.hover))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.create_new_blank(window, cx);
                        }))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(s.new_blank_title),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(t.muted)
                                .child(s.new_blank_desc),
                        ),
                );
            bottom_col = bottom_col.child(pop);
        }

        bottom_col = bottom_col.child(
            div()
                .id("btn-new-preset-toggle")
                .w_full()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(px(12.0))
                .bg(t.blue)
                .text_color(t.on_blue)
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.data.new_preset_popover_open = !this.data.new_preset_popover_open;
                    this.data.open_dropdown = None;
                    cx.notify();
                }))
                .child(s.new_preset_btn),
        );

        div()
            .w(px(272.0))
            .h_full()
            .flex_shrink_0()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(16.0))
            .child(top_col)
            .child(bottom_col)
    }

    /// Floating right-click preset menu (`menu_contextuel_preset_isol/code.html`).
    pub fn render_preset_context_menu(
        &self,
        menu: &PresetContextMenu,
        t: VireventTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let s = self.data.locale().strings();
        let can_delete = self.data.selected_preset_key.as_deref() == Some(menu.preset_key.as_str());

        const MENU_W: f32 = 224.0;
        let menu_h: f32 = if can_delete { 112.0 } else { 74.0 };
        let vp = window.viewport_size();
        let left = f32::from(menu.position.x)
            .min(f32::from(vp.width) - MENU_W - 8.0)
            .max(8.0);
        let top = f32::from(menu.position.y)
            .min(f32::from(vp.height) - menu_h - 8.0)
            .max(8.0);

        let item = |id: &'static str, label: &'static str, shortcut: &'static str| {
            div()
                .id(id)
                .group(id)
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .child(div().child(label))
                .child(
                    div()
                        .font_family("Consolas")
                        .text_size(px(10.0))
                        .child(shortcut),
                )
        };

        let dup = item("ctx-preset-duplicate", s.duplicate_btn, "Ctrl+D")
            .text_color(t.text)
            .hover(move |st| st.bg(t.blue).text_color(t.on_blue))
            .on_click(cx.listener(|this, _, window, cx| {
                this.duplicate_open_preset(window, cx);
            }));
        let export = item("ctx-preset-export", s.export_preset_btn, "Ctrl+E")
            .text_color(t.text)
            .hover(move |st| st.bg(t.blue).text_color(t.on_blue))
            .on_click(cx.listener(|this, _, _, cx| {
                this.export_open_preset(cx);
            }));

        let mut card = div()
            .id("preset-context-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(MENU_W))
            .rounded(px(12.0))
            .bg(t.card)
            .border_1()
            .border_color(t.border)
            .shadow_lg()
            .p(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(dup)
            .child(export);

        if can_delete {
            let red_soft = gpui::Rgba { a: 0.15, ..t.red };
            card = card
                .child(div().my(px(4.0)).h(px(1.0)).bg(t.hairline))
                .child(
                    item("ctx-preset-delete", s.delete_btn, s.delete_key_label)
                        .text_color(t.red)
                        .hover(move |st| st.bg(red_soft))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.delete_open_preset(window, cx);
                        })),
                );
        }

        let close =
            |this: &mut Self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.data.preset_context_menu = None;
                cx.notify();
            };

        // Transparent full-window catcher: any click outside the card dismisses the menu.
        div()
            .id("preset-context-menu-layer")
            .absolute()
            .inset_0()
            .on_mouse_down(MouseButton::Left, cx.listener(close))
            .on_mouse_down(MouseButton::Right, cx.listener(close))
            .child(card)
    }
}
