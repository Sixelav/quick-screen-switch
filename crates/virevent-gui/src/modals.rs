use crate::app::VireventGuiApp;
use crate::state::{
    ConfirmRevertState, HotkeyRecordTarget, ImportModalState, OpenDropdown, PendingUnsavedAction,
};
use crate::theme::{
    VireventTheme, apple_dropdown_menu, apple_select_trigger, apple_switch,
    sync_gpui_component_theme,
};
use gpui::{
    ClickEvent, Context, ElementId, FontWeight, HighlightStyle, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Rgba, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, Window, div, px,
};
use std::process::Command;
use std::str::FromStr;
use virevent_core::{
    HotkeySpec, ImportMode, LanguagePref, Locale, ThemePref, default_config_dir,
    set_autostart_enabled,
};

type DropdownItem = (
    ElementId,
    SharedString,
    bool,
    Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
);

impl VireventGuiApp {
    /// First-launch onboarding card (`premier_lancement_style_apple/code.html`) when `presets` is empty and no draft is open.
    pub fn render_onboarding(
        &self,
        t: VireventTheme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();

        let mut grid = div()
            .w_full()
            .p(px(18.0))
            .rounded(px(12.0))
            .bg(t.bg)
            .border_1()
            .border_color(t.hairline)
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(12.0));

        for (idx, mon) in self.data.topology.monitors.iter().enumerate() {
            let num = idx + 1;
            let is_prim = mon.is_active && mon.is_primary;
            let name = if mon.friendly_name.is_empty() {
                mon.id.short_id()
            } else {
                mon.friendly_name.clone()
            };
            let res_txt = match (mon.desktop_resolution(), mon.effective_refresh_hz()) {
                (Some(r), Some(hz)) => format!("{}×{} · {hz} Hz", r.width, r.height),
                (Some(r), None) => format!("{}×{}", r.width, r.height),
                _ => "EDID".to_string(),
            };
            let right_tag = if is_prim {
                div()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(5.0))
                    .bg(t.blue)
                    .text_color(t.on_blue)
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(s.primary_badge)
            } else if !mon.is_active {
                div()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(5.0))
                    .bg(t.grouped)
                    .border_1()
                    .border_color(t.border)
                    .font_family("Consolas")
                    .text_size(px(10.0))
                    .text_color(t.muted)
                    .child(s.tray_off_tag)
            } else {
                div()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(5.0))
                    .bg(t.grouped)
                    .border_1()
                    .border_color(t.border)
                    .font_family("Consolas")
                    .text_size(px(10.0))
                    .text_color(t.muted)
                    .child(mon.short_connector().to_string())
            };

            let mut card = div()
                .w(px(184.0))
                .p(px(13.0))
                .rounded(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0));

            if is_prim {
                card = card.bg(t.blue_tint).border_2().border_color(t.blue_bright);
            } else {
                card = card.bg(t.card).border_1().border_color(t.border);
            }

            card = card
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(6.0))
                                .bg(if is_prim { t.blue } else { t.grouped })
                                .border_1()
                                .border_color(if is_prim { t.blue_bright } else { t.border })
                                .font_family("Consolas")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if is_prim { t.on_blue } else { t.text })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(num.to_string()),
                        )
                        .child(right_tag),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .truncate()
                                .child(name),
                        )
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_size(px(11.0))
                                .text_color(if is_prim { t.blue_bright } else { t.muted })
                                .child(res_txt),
                        ),
                );

            grid = grid.child(card);
        }

        div()
            .flex_1()
            .p(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(672.0))
                    .rounded(px(16.0))
                    .bg(t.sidebar)
                    .border_1()
                    .border_color(t.border)
                    .p(px(32.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(22.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.blue_bright)
                                    .child(s.onboarding_eyebrow.to_uppercase()),
                            )
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(s.onboarding_title),
                            )
                            .child(
                                div()
                                    .max_w(px(510.0))
                                    .text_size(px(13.0))
                                    .text_color(t.muted)
                                    .child(s.onboarding_desc),
                            ),
                    )
                    .child(grid)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("onboarding-cta-current")
                                    .px(px(20.0))
                                    .py(px(9.0))
                                    .rounded(px(10.0))
                                    .bg(t.blue)
                                    .text_color(t.on_blue)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_new_from_current(window, cx);
                                    }))
                                    .child(s.onboarding_cta_current),
                            )
                            .child(
                                div()
                                    .id("onboarding-cta-blank")
                                    .px(px(18.0))
                                    .py(px(7.5))
                                    .rounded(px(10.0))
                                    .bg(t.card)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_color(t.text)
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(move |st| st.bg(t.hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_new_blank(window, cx);
                                    }))
                                    .child(s.onboarding_cta_blank),
                            )
                            .child(
                                div()
                                    .id("onboarding-cta-import")
                                    .pt(px(2.0))
                                    .text_size(px(12.0))
                                    .text_color(t.blue_bright)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.prompt_import_toml(cx);
                                    }))
                                    .child(s.onboarding_import_link),
                            ),
                    ),
            )
    }

    /// Floating Settings popover (`param_tres_r_glages_style_apple/code.html`) anchored top-right.
    pub fn render_settings_popover(
        &self,
        t: VireventTheme,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();
        let cur_lang = self.data.cfg.settings.language;
        let cur_theme = self.data.cfg.settings.theme;

        let close_lbl = match locale {
            Locale::Fr => "Fermer",
            Locale::En => "Close",
        };

        // --- 1. Appearance & Language ---
        let lang_lbl = match cur_lang {
            LanguagePref::Auto => s.lang_auto,
            LanguagePref::Fr => "Français",
            LanguagePref::En => "English",
        };
        let lang_open = self.data.open_dropdown == Some(OpenDropdown::SettingsLanguage);
        let mut lang_col = div().flex().flex_col().child(apple_select_trigger(
            "settings-lang-trigger",
            lang_lbl,
            false,
            lang_open,
            false,
            t,
            cx.listener(|this, _, _, cx| {
                this.toggle_dropdown(OpenDropdown::SettingsLanguage, cx);
            }),
        ));

        if lang_open {
            let lang_choices = [
                ("lang-auto", LanguagePref::Auto, s.lang_auto),
                ("lang-fr", LanguagePref::Fr, "Français"),
                ("lang-en", LanguagePref::En, "English"),
            ];
            let items: Vec<DropdownItem> = lang_choices
                .into_iter()
                .map(|(eid, pref, txt)| {
                    (
                        ElementId::Name(eid.into()),
                        txt.into(),
                        cur_lang == pref,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.cfg.settings.language = pref;
                            let _ = this.data.cfg.save_to(&this.data.config_path);
                            this.data.open_dropdown = None;
                            cx.notify();
                        }))
                            as Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect();
            lang_col = lang_col.child(apple_dropdown_menu(t, items));
        }

        let theme_lbl_word = match locale {
            Locale::Fr => "Thème",
            Locale::En => "Theme",
        };
        let theme_segments = [
            ("theme-seg-auto", ThemePref::Auto, s.theme_auto),
            ("theme-seg-dark", ThemePref::Dark, s.theme_dark),
            ("theme-seg-light", ThemePref::Light, s.theme_light),
        ];
        let mut seg_bar = div()
            .p(px(2.5))
            .rounded(px(8.0))
            .bg(t.bg)
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .gap(px(2.0));

        for (eid, pref, label) in theme_segments {
            let active = cur_theme == pref;
            seg_bar = seg_bar.child(
                div()
                    .id(eid)
                    .flex_1()
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(if active { t.card } else { t.bg })
                    .text_color(if active { t.text } else { t.muted })
                    .text_size(px(11.0))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.data.cfg.settings.theme = pref;
                        sync_gpui_component_theme(pref, Some(window), cx);
                        let _ = this.data.cfg.save_to(&this.data.config_path);
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        let sec1 = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(s.settings_sec_appearance.to_uppercase()),
            )
            .child(
                div()
                    .rounded(px(12.0))
                    .bg(t.grouped)
                    .border_1()
                    .border_color(t.hairline)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .border_b_1()
                            .border_color(t.hairline)
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .text_size(px(12.5))
                                    .text_color(t.text)
                                    .child(s.settings_language),
                            )
                            .child(lang_col),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(t.text)
                                    .child(theme_lbl_word),
                            )
                            .child(seg_bar),
                    ),
            );

        // --- 2. Behavior & Background ---
        let is_rec_cycle = self.data.recording_hotkey == Some(HotkeyRecordTarget::GlobalCycle);
        let cycle_hk_str = if is_rec_cycle {
            s.recording_hotkey_prompt.to_string()
        } else if let Some(ref raw) = self.data.cfg.settings.cycle_hotkey {
            HotkeySpec::from_str(raw)
                .map(|h| h.ui_label())
                .unwrap_or_else(|_| raw.clone())
        } else {
            s.record_hotkey_placeholder.to_string()
        };
        let has_cycle_hk = self.data.cfg.settings.cycle_hotkey.is_some();

        let mut cycle_hk_pill = div()
            .id("settings-cycle-hk-recorder")
            .px(px(9.0))
            .py(px(4.0))
            .rounded(px(7.0))
            .bg(if is_rec_cycle { t.blue_tint } else { t.card })
            .border_1()
            .border_color(if is_rec_cycle {
                t.blue_bright
            } else {
                t.border
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(6.0))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus_handle.focus(window, cx);
                if this.data.recording_hotkey == Some(HotkeyRecordTarget::GlobalCycle) {
                    this.data.recording_hotkey = None;
                } else {
                    this.data.recording_hotkey = Some(HotkeyRecordTarget::GlobalCycle);
                }
                cx.notify();
            }))
            .child(
                div()
                    .font_family("Consolas")
                    .text_size(px(11.0))
                    .text_color(if is_rec_cycle {
                        t.blue_bright
                    } else if has_cycle_hk {
                        t.text
                    } else {
                        t.muted
                    })
                    .child(cycle_hk_str),
            );

        if has_cycle_hk && !is_rec_cycle {
            cycle_hk_pill = cycle_hk_pill.child(
                div()
                    .id("settings-cycle-hk-clear")
                    .px(px(2.0))
                    .font_family("Consolas")
                    .text_size(px(11.5))
                    .text_color(t.muted)
                    .hover(move |st| st.text_color(t.red))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.data.cfg.settings.cycle_hotkey = None;
                        let _ = this.data.cfg.save_to(&this.data.config_path);
                        cx.notify();
                    }))
                    .child("×"),
            );
        }

        let sec2 = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(s.settings_sec_behavior.to_uppercase()),
            )
            .child(
                div()
                    .rounded(px(12.0))
                    .bg(t.grouped)
                    .border_1()
                    .border_color(t.hairline)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .border_b_1()
                            .border_color(t.hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(t.text)
                                    .child(s.settings_autostart),
                            )
                            .child(apple_switch(
                                "settings-autostart-sw",
                                self.data.autostart,
                                true,
                                false,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    let target = !this.data.autostart;
                                    if set_autostart_enabled(target, None).is_ok() {
                                        this.data.autostart = target;
                                        virevent_core::notify_tray_reload();
                                    }
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .border_b_1()
                            .border_color(t.hairline)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(t.text)
                                    .child(s.settings_notifications),
                            )
                            .child(apple_switch(
                                "settings-notif-sw",
                                self.data.cfg.settings.notifications,
                                true,
                                false,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.data.cfg.settings.notifications =
                                        !this.data.cfg.settings.notifications;
                                    let _ = this.data.cfg.save_to(&this.data.config_path);
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(9.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(t.text)
                                    .child(s.settings_cycle_hotkey),
                            )
                            .child(cycle_hk_pill),
                    ),
            );

        // --- 3. Backup & Configuration ---
        let sec3 = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(s.settings_sec_backup.to_uppercase()),
            )
            .child(
                div()
                    .rounded(px(12.0))
                    .bg(t.grouped)
                    .border_1()
                    .border_color(t.hairline)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .border_b_1()
                            .border_color(t.hairline)
                            .flex()
                            .child(
                                div()
                                    .id("settings-btn-import")
                                    .flex_1()
                                    .py(px(8.5))
                                    .border_r_1()
                                    .border_color(t.hairline)
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .hover(move |st| st.bg(t.hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.prompt_import_toml(cx);
                                    }))
                                    .child(s.settings_import_btn),
                            )
                            .child(
                                div()
                                    .id("settings-btn-export")
                                    .flex_1()
                                    .py(px(8.5))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .hover(move |st| st.bg(t.hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.prompt_export_all_toml(cx);
                                    }))
                                    .child(s.settings_export_btn),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-btn-open-appdata")
                            .px(px(12.0))
                            .py(px(8.5))
                            .cursor_pointer()
                            .hover(move |st| st.bg(t.hover))
                            .flex()
                            .items_center()
                            .justify_between()
                            .on_click(cx.listener(|_, _, _, _| {
                                if let Ok(dir) = default_config_dir() {
                                    let _ = std::fs::create_dir_all(&dir);
                                    let _ = Command::new("explorer.exe").arg(dir).spawn();
                                }
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(t.blue_bright)
                                    .child(s.settings_open_folder),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(10.5))
                                    .text_color(t.muted)
                                    .child("virevent/"),
                            ),
                    ),
            );

        // --- Version Footer (`Virevent v0.2.0` | `GitHub`) ---
        let version_str = format!("Virevent v{}", env!("CARGO_PKG_VERSION"));
        let footer = div()
            .pt(px(2.0))
            .px(px(4.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(t.muted)
                    .child(version_str),
            )
            .child(
                div()
                    .id("settings-github-link")
                    .text_size(px(11.0))
                    .text_color(t.blue_bright)
                    .cursor_pointer()
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.open_url("https://github.com/Sixelav/virevent");
                    }))
                    .child("GitHub"),
            );

        div()
            .id("settings-popover-card")
            .absolute()
            .top(px(58.0))
            .right(px(20.0))
            .w(px(384.0))
            .rounded(px(16.0))
            .bg(t.card)
            .border_1()
            .border_color(t.border)
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .px(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(s.settings_title),
                    )
                    .child(
                        div()
                            .id("settings-close-btn")
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.blue_bright)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.settings_open = false;
                                this.data.open_dropdown = None;
                                cx.notify();
                            }))
                            .child(close_lbl),
                    ),
            )
            .child(sec1)
            .child(sec2)
            .child(sec3)
            .child(footer)
    }

    /// 15-second anti-black-screen safety confirmation modal (`modale_15s_style_apple/code.html`).
    pub fn render_confirm_15s_modal(
        &self,
        modal: &ConfirmRevertState,
        t: VireventTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();

        let (lbl_preset, lbl_primary, lbl_mode, lbl_scale_orient) = match locale {
            Locale::Fr => (
                "Preset testé",
                "Écran principal",
                "Mode d'affichage",
                "Échelle & orientation",
            ),
            Locale::En => (
                "Tested preset",
                "Primary display",
                "Display mode",
                "Scale & orientation",
            ),
        };

        let progress_ratio = (modal.seconds_left as f32 / 15.0).clamp(0.0, 1.0);
        let bar_full_w = 390.0;
        let bar_fill_w = (bar_full_w * progress_ratio).max(4.0);

        div()
            .id("confirm-15s-backdrop")
            .absolute()
            .inset_0()
            .bg(t.backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .w(px(440.0))
                    .rounded(px(16.0))
                    .bg(t.card)
                    .border_1()
                    .border_color(t.border)
                    .p(px(24.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    // Header with countdown badge
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .w(px(44.0))
                                    .h(px(44.0))
                                    .rounded_full()
                                    .bg(t.orange_bg)
                                    .border_2()
                                    .border_color(t.orange)
                                    .font_family("Consolas")
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.orange)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(modal.seconds_left.to_string()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(s.confirm_modal_title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.muted)
                                            .child(format!(
                                                "{} ({})",
                                                s.confirm_modal_auto_revert,
                                                modal.revert_target_label
                                            )),
                                    ),
                            ),
                    )
                    // Draining amber progress bar
                    .child(
                        div()
                            .w(px(bar_full_w))
                            .h(px(4.0))
                            .rounded_full()
                            .bg(t.grouped)
                            .overflow_hidden()
                            .child(
                                div()
                                    .w(px(bar_fill_w))
                                    .h_full()
                                    .rounded_full()
                                    .bg(t.orange),
                            ),
                    )
                    // 4-row Inset Grouped summary
                    .child(
                        div()
                            .rounded(px(12.0))
                            .bg(t.grouped)
                            .border_1()
                            .border_color(t.hairline)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .border_b_1()
                                    .border_color(t.hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.muted)
                                            .child(lbl_preset),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(modal.tested_name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .border_b_1()
                                    .border_color(t.hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.muted)
                                            .child(lbl_primary),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(7.0))
                                            .child(
                                                div()
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.blue)
                                                    .text_color(t.on_blue)
                                                    .font_family("Consolas")
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(modal.primary_index.to_string()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(t.text)
                                                    .child(modal.primary_name.clone()),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .border_b_1()
                                    .border_color(t.hairline)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.muted)
                                            .child(lbl_mode),
                                    )
                                    .child(
                                        div()
                                            .font_family("Consolas")
                                            .text_size(px(11.5))
                                            .text_color(t.text)
                                            .child(modal.mode_summary.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(t.muted)
                                            .child(lbl_scale_orient),
                                    )
                                    .child(
                                        div()
                                            .font_family("Consolas")
                                            .text_size(px(11.5))
                                            .text_color(t.muted)
                                            .child(modal.scale_orient_summary.clone()),
                                    ),
                            ),
                    )
                    // Safety note (+ optional partial-apply warning banner)
                    .child({
                        let mut note_col = div().flex().flex_col().gap(px(8.0));
                        if !modal.warnings.is_empty() {
                            let warn_title = match locale {
                                Locale::Fr => {
                                    "Certains paramètres secondaires ont été refusés par le pilote :"
                                }
                                Locale::En => {
                                    "Some secondary display settings were rejected by the driver:"
                                }
                            };
                            note_col = note_col.child(
                                div()
                                    .rounded(px(10.0))
                                    .bg(t.orange_bg)
                                    .border_1()
                                    .border_color(t.orange)
                                    .px(px(11.0))
                                    .py(px(8.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.orange)
                                            .child(warn_title),
                                    )
                                    .child(
                                        div()
                                            .font_family("Consolas")
                                            .text_size(px(10.5))
                                            .text_color(t.text)
                                            .child(modal.warnings.join("\n")),
                                    ),
                            );
                        }
                        note_col.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child(s.confirm_modal_hint),
                        )
                    })
                    // 2-column action buttons
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("confirm-btn-revert")
                                    .flex_1()
                                    .py(px(8.5))
                                    .rounded(px(9.0))
                                    .bg(t.grouped)
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .hover(move |st| st.bg(t.hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.revert_display_changes();
                                        cx.notify();
                                    }))
                                    .child(s.confirm_revert_btn),
                            )
                            .child(
                                div()
                                    .id("confirm-btn-keep")
                                    .flex_1()
                                    .py(px(8.5))
                                    .rounded(px(9.0))
                                    .bg(t.blue)
                                    .cursor_pointer()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.on_blue)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.confirm_keep_display_changes();
                                        cx.notify();
                                    }))
                                    .child(s.confirm_keep_btn),
                            ),
                    ),
            )
    }

    /// `.toml` Import & Hardware Display Remapping modal.
    pub fn render_import_modal(
        &self,
        modal: &ImportModalState,
        t: VireventTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();

        let file_name = modal
            .source_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml")
            .to_string();
        let preset_cnt = modal.preview.imported_config.presets.len();
        let summary_txt = match locale {
            Locale::Fr => format!("{file_name} · {preset_cnt} preset(s) détecté(s)"),
            Locale::En => format!("{file_name} · {preset_cnt} preset(s) detected"),
        };

        let is_merge = modal.mode == ImportMode::Merge;
        let mode_bar = div()
            .p(px(3.0))
            .rounded(px(9.0))
            .bg(t.bg)
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .gap(px(3.0))
            .child(
                div()
                    .id("import-mode-merge")
                    .flex_1()
                    .py(px(5.5))
                    .rounded(px(7.0))
                    .bg(if is_merge { t.card } else { t.bg })
                    .text_color(if is_merge { t.text } else { t.muted })
                    .text_size(px(11.5))
                    .font_weight(if is_merge {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ref mut m) = this.data.import_modal {
                            m.mode = ImportMode::Merge;
                        }
                        cx.notify();
                    }))
                    .child(s.import_mode_merge),
            )
            .child(
                div()
                    .id("import-mode-replace")
                    .flex_1()
                    .py(px(5.5))
                    .rounded(px(7.0))
                    .bg(if !is_merge { t.card } else { t.bg })
                    .text_color(if !is_merge { t.text } else { t.muted })
                    .text_size(px(11.5))
                    .font_weight(if !is_merge {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ref mut m) = this.data.import_modal {
                            m.mode = ImportMode::Replace;
                        }
                        cx.notify();
                    }))
                    .child(s.import_mode_replace),
            );

        let mut body_col = div().flex().flex_col().gap(px(14.0)).child(mode_bar);

        if !modal.preview.unmapped_monitors.is_empty() {
            let mut remap_box = div()
                .rounded(px(12.0))
                .bg(t.grouped)
                .border_1()
                .border_color(t.hairline)
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.orange)
                        .child(s.import_remap_title),
                );

            for (u_idx, unmapped) in modal.preview.unmapped_monitors.iter().enumerate() {
                let src_id = unmapped.id.clone();
                let src_label = match &unmapped.name {
                    Some(n) if !n.is_empty() => format!("{n} ({src_id})"),
                    _ => src_id.clone(),
                };

                let current_target = modal.remap_table.get(&src_id).cloned();
                let trigger_text = match &current_target {
                    Some(tid) => self
                        .data
                        .find_live_by_id(tid)
                        .map(|l| l.display_label())
                        .unwrap_or_else(|| tid.clone()),
                    None => s.import_remap_keep_original.to_string(),
                };

                let dd_variant = OpenDropdown::ImportRemap(src_id.clone());
                let is_open = self.data.open_dropdown == Some(dd_variant.clone());

                let mut sel_col = div().flex().flex_col().child(apple_select_trigger(
                    ("import-remap-trig", u_idx),
                    trigger_text,
                    false,
                    is_open,
                    false,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_dropdown(dd_variant.clone(), cx);
                    }),
                ));

                if is_open {
                    let mut items: Vec<DropdownItem> = Vec::new();
                    let src_keep = src_id.clone();
                    items.push((
                        ElementId::Name(format!("remap-keep-{u_idx}").into()),
                        s.import_remap_keep_original.into(),
                        current_target.is_none(),
                        Box::new(cx.listener(move |this, _, _, cx| {
                            if let Some(ref mut m) = this.data.import_modal {
                                m.remap_table.remove(&src_keep);
                            }
                            this.data.open_dropdown = None;
                            cx.notify();
                        })),
                    ));

                    for (l_idx, live) in self.data.topology.monitors.iter().enumerate() {
                        let live_short = live.id.short_id();
                        let live_lbl = live.display_label();
                        let is_sel = current_target.as_deref() == Some(live_short.as_str());
                        let src_map = src_id.clone();
                        items.push((
                            ElementId::Name(format!("remap-opt-{u_idx}-{l_idx}").into()),
                            live_lbl.into(),
                            is_sel,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                if let Some(ref mut m) = this.data.import_modal {
                                    m.remap_table.insert(src_map.clone(), live_short.clone());
                                }
                                this.data.open_dropdown = None;
                                cx.notify();
                            })),
                        ));
                    }

                    sel_col = sel_col.child(apple_dropdown_menu(t, items));
                }

                remap_box = remap_box.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .font_family("Consolas")
                                .text_size(px(11.0))
                                .text_color(t.muted)
                                .child(format!("{src_label} →")),
                        )
                        .child(sel_col),
                );
            }

            body_col = body_col.child(remap_box);
        }

        div()
            .id("import-modal-backdrop")
            .absolute()
            .inset_0()
            .bg(t.backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .w(px(480.0))
                    .rounded(px(16.0))
                    .bg(t.card)
                    .border_1()
                    .border_color(t.border)
                    .p(px(22.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(s.import_modal_title),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_size(px(11.5))
                                    .text_color(t.muted)
                                    .child(summary_txt),
                            ),
                    )
                    .child(body_col)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("import-btn-cancel")
                                    .px(px(16.0))
                                    .py(px(7.0))
                                    .rounded(px(9.0))
                                    .bg(t.grouped)
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .hover(move |st| st.bg(t.hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.import_modal = None;
                                        this.data.open_dropdown = None;
                                        cx.notify();
                                    }))
                                    .child(s.cancel_btn),
                            )
                            .child(
                                div()
                                    .id("import-btn-confirm")
                                    .px(px(18.0))
                                    .py(px(7.0))
                                    .rounded(px(9.0))
                                    .bg(t.blue)
                                    .cursor_pointer()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.on_blue)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        match this.data.finalize_import_modal() {
                                            Ok(cnt) => {
                                                let bname = this.data.baseline_name.clone();
                                                this.sync_inputs_from_draft(&bname, window, cx);
                                                let msg = match this.data.locale() {
                                                    Locale::Fr => {
                                                        format!("{cnt} preset(s) importé(s).")
                                                    }
                                                    Locale::En => {
                                                        format!("Imported {cnt} preset(s).")
                                                    }
                                                };
                                                this.data.status_message = Some((msg, false));
                                            }
                                            Err(err) => {
                                                this.data.status_message = Some((err, true));
                                            }
                                        }
                                        this.data.open_dropdown = None;
                                        cx.notify();
                                    }))
                                    .child(s.import_confirm_btn),
                            ),
                    ),
            )
    }

    /// Unsaved changes confirmation modal (`popup_quitter_modifications_non_sauvegard_es/code.html`).
    pub fn render_unsaved_close_modal(
        &self,
        action: &PendingUnsavedAction,
        t: VireventTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let locale = self.data.locale();
        let s = locale.strings();

        let is_close = matches!(action, PendingUnsavedAction::CloseWindow);
        let modal_title = if is_close {
            s.unsaved_close_title
        } else {
            s.unsaved_switch_title
        };
        let desc_suffix = if is_close {
            s.unsaved_close_desc_suffix
        } else {
            s.unsaved_switch_desc_suffix
        };
        let discard_label = if is_close {
            s.unsaved_close_discard_btn
        } else {
            s.unsaved_switch_discard_btn
        };

        let raw_name = self.name_input.read(cx).value().to_string();
        let preset_label = if !raw_name.trim().is_empty() {
            raw_name.trim().to_string()
        } else if !self.data.baseline_name.trim().is_empty() {
            self.data.baseline_name.trim().to_string()
        } else {
            s.preset_name_placeholder.to_string()
        };

        let config_file = "config.toml";
        let desc_full = format!(
            "{}{}{}",
            s.unsaved_close_desc_prefix, config_file, desc_suffix
        );
        let start = s.unsaved_close_desc_prefix.len();
        let end = start + config_file.len();
        let desc_styled = StyledText::new(desc_full).with_highlights([(
            start..end,
            HighlightStyle {
                color: Some(t.text.into()),
                font_weight: Some(FontWeight::MEDIUM),
                ..Default::default()
            },
        )]);

        let red_hover = Rgba { a: 0.15, ..t.red };
        let error_msg = self.data.unsaved_close_error.clone();

        let mut header_col = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .truncate()
                            .child(preset_label),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family("Consolas")
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(t.orange_bg)
                            .text_color(t.orange)
                            .child(s.unsaved_close_badge),
                    ),
            )
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(modal_title),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .line_height(px(17.0))
                    .text_color(t.muted)
                    .child(desc_styled),
            );

        if let Some(err) = error_msg {
            header_col = header_col.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(red_hover)
                    .text_size(px(11.5))
                    .text_color(t.red)
                    .child(err),
            );
        }

        div()
            .id("unsaved-close-backdrop")
            .absolute()
            .inset_0()
            .bg(t.backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cancel_unsaved_close_modal(cx);
                }),
            )
            .child(
                div()
                    .w(px(380.0))
                    .rounded(px(16.0))
                    .bg(t.card)
                    .border_1()
                    .border_color(t.border)
                    .shadow_2xl()
                    .p(px(20.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(header_col)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("unsaved-close-cancel-btn")
                                            .flex_1()
                                            .px(px(16.0))
                                            .py(px(8.0))
                                            .rounded(px(8.0))
                                            .bg(t.grouped)
                                            .border_1()
                                            .border_color(t.border)
                                            .cursor_pointer()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(move |st| st.bg(t.hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_unsaved_close_modal(cx);
                                            }))
                                            .child(s.cancel_btn),
                                    )
                                    .child(
                                        div()
                                            .id("unsaved-close-save-btn")
                                            .flex_1()
                                            .px(px(16.0))
                                            .py(px(8.0))
                                            .rounded(px(8.0))
                                            .bg(t.blue)
                                            .cursor_pointer()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.on_blue)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(move |st| st.bg(t.blue_bright))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.save_and_continue_pending(window, cx);
                                            }))
                                            .child(s.save_btn),
                                    ),
                            )
                            .child(
                                div()
                                    .id("unsaved-close-discard-btn")
                                    .w_full()
                                    .py(px(6.0))
                                    .rounded(px(8.0))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.red)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(move |st| st.bg(red_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.discard_and_continue_pending(window, cx);
                                    }))
                                    .child(discard_label),
                            ),
                    ),
            )
    }
}
