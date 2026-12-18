use crate::state::{
    EditorData, HotkeyRecordTarget, OpenDropdown, PendingUnsavedAction, PresetContextMenu,
};
use crate::theme::{VireventTheme, apple_switch, sync_gpui_component_theme};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseMoveEvent,
    ParentElement as _, Pixels, Point, Render, StatefulInteractiveElement as _, Styled as _,
    Window, WindowControlArea, div, px, transparent_black,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use std::str::FromStr;
use std::time::Duration;
use virevent_core::{HotkeySpec, Locale, find_hotkey_conflict, gpui_key_to_vk};

pub struct VireventGuiApp {
    pub data: EditorData,
    pub name_input: Entity<InputState>,
    pub focus_handle: FocusHandle,
}

impl VireventGuiApp {
    pub fn new(start_new_from_current: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data = EditorData::load_initial(start_new_from_current);
        sync_gpui_component_theme(data.cfg.settings.theme, Some(window), cx);

        let s = data.locale().strings();
        let init_name = data.baseline_name.clone();
        let name_placeholder = s.preset_name_placeholder;

        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(name_placeholder)
                .default_value(init_name)
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        let weak_self = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(entity) = weak_self.upgrade() else {
                return true;
            };
            entity.update(cx, |this, cx| this.handle_window_should_close(window, cx))
        });

        Self {
            data,
            name_input,
            focus_handle,
        }
    }

    pub fn handle_window_should_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.data.force_close_window {
            return true;
        }
        if self.data.confirm_modal.is_some() {
            self.data.revert_display_changes();
        }
        !self.prompt_unsaved_action(PendingUnsavedAction::CloseWindow, window, cx)
    }

    fn prompt_unsaved_action(
        &mut self,
        action: PendingUnsavedAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cur_name = self.name_input.read(cx).value().to_string();
        if self.data.is_dirty(&cur_name) {
            self.data.settings_open = false;
            self.data.open_dropdown = None;
            self.data.new_preset_popover_open = false;
            self.data.preset_context_menu = None;
            self.data.recording_hotkey = None;
            self.data.pending_unsaved_action = Some(action);
            self.data.unsaved_close_error = None;
            self.focus_handle.focus(window, cx);
            cx.notify();
            return true;
        }
        false
    }

    fn execute_pending_unsaved_action(
        &mut self,
        action: PendingUnsavedAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PendingUnsavedAction::CloseWindow => {
                self.data.force_close_window = true;
                window.remove_window();
                cx.quit();
            }
            PendingUnsavedAction::SelectPreset(key) => {
                self.select_preset_now(&key, window, cx);
            }
            PendingUnsavedAction::OpenPresetContextMenu { key, position } => {
                self.open_preset_context_menu_now(&key, position, window, cx);
            }
            PendingUnsavedAction::NewFromCurrent => {
                self.create_new_from_current_now(window, cx);
            }
            PendingUnsavedAction::NewBlank => {
                self.create_new_blank_now(window, cx);
            }
        }
    }

    pub fn cancel_unsaved_close_modal(&mut self, cx: &mut Context<Self>) {
        self.data.pending_unsaved_action = None;
        self.data.unsaved_close_error = None;
        cx.notify();
    }

    pub fn discard_and_continue_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.data.pending_unsaved_action.take() else {
            return;
        };
        self.data.unsaved_close_error = None;
        self.execute_pending_unsaved_action(action, window, cx);
    }

    pub fn save_and_continue_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_current_draft(window, cx) {
            let Some(action) = self.data.pending_unsaved_action.take() else {
                return;
            };
            self.data.unsaved_close_error = None;
            self.execute_pending_unsaved_action(action, window, cx);
        } else {
            self.data.unsaved_close_error = self
                .data
                .status_message
                .as_ref()
                .map(|(msg, _)| msg.clone());
            cx.notify();
        }
    }

    pub fn sync_inputs_from_draft(
        &mut self,
        preset_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name_owned = preset_name.to_string();
        self.name_input.update(cx, |state, cx| {
            state.set_value(name_owned, window, cx);
        });
    }

    pub fn select_preset(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.selected_preset_key.as_deref() == Some(key) {
            return;
        }
        if self.prompt_unsaved_action(
            PendingUnsavedAction::SelectPreset(key.to_string()),
            window,
            cx,
        ) {
            return;
        }
        self.select_preset_now(key, window, cx);
    }

    fn select_preset_now(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.data.select_saved_preset(key);
        self.data.status_message = None;
        self.sync_inputs_from_draft(key, window, cx);
        cx.notify();
    }

    pub fn create_new_from_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt_unsaved_action(PendingUnsavedAction::NewFromCurrent, window, cx) {
            return;
        }
        self.create_new_from_current_now(window, cx);
    }

    fn create_new_from_current_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.start_new_preset_from_current();
        self.data.status_message = None;
        let bname = self.data.baseline_name.clone();
        self.sync_inputs_from_draft(&bname, window, cx);
        cx.notify();
    }

    pub fn create_new_blank(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt_unsaved_action(PendingUnsavedAction::NewBlank, window, cx) {
            return;
        }
        self.create_new_blank_now(window, cx);
    }

    fn create_new_blank_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.start_new_blank_preset();
        self.data.status_message = None;
        let bname = self.data.baseline_name.clone();
        self.sync_inputs_from_draft(&bname, window, cx);
        cx.notify();
    }

    /// Opens the right-click preset menu (`menu_contextuel_preset_isol`), selecting the row first.
    pub fn open_preset_context_menu(
        &mut self,
        key: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.selected_preset_key.as_deref() != Some(key)
            && self.prompt_unsaved_action(
                PendingUnsavedAction::OpenPresetContextMenu {
                    key: key.to_string(),
                    position,
                },
                window,
                cx,
            )
        {
            return;
        }
        self.open_preset_context_menu_now(key, position, window, cx);
    }

    fn open_preset_context_menu_now(
        &mut self,
        key: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.selected_preset_key.as_deref() != Some(key) {
            self.select_preset_now(key, window, cx);
        }
        self.data.preset_context_menu = Some(PresetContextMenu {
            preset_key: key.to_string(),
            position,
        });
        self.data.open_dropdown = None;
        self.data.new_preset_popover_open = false;
        self.data.settings_open = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn duplicate_open_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.preset_context_menu = None;
        let cur_name = self.name_input.read(cx).value().to_string();
        if let Some(new_name) = self.data.duplicate_current_preset(&cur_name) {
            self.sync_inputs_from_draft(&new_name, window, cx);
        }
        cx.notify();
    }

    pub fn export_open_preset(&mut self, cx: &mut Context<Self>) {
        self.data.preset_context_menu = None;
        if self.data.draft_preset.is_some() {
            self.prompt_export_single_preset(cx);
        }
        cx.notify();
    }

    pub fn delete_open_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.preset_context_menu = None;
        if self.data.selected_preset_key.is_some()
            && let Some(next) = self.data.delete_selected_preset()
        {
            self.sync_inputs_from_draft(&next, window, cx);
        }
        cx.notify();
    }

    pub fn toggle_dropdown(&mut self, target: OpenDropdown, cx: &mut Context<Self>) {
        self.data.preset_context_menu = None;
        if self.data.open_dropdown == Some(target.clone()) {
            self.data.open_dropdown = None;
        } else {
            self.data.open_dropdown = Some(target);
        }
        self.data.new_preset_popover_open = false;
        cx.notify();
    }

    pub fn save_current_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let cur_name = self.name_input.read(cx).value().to_string();

        match self.data.save_draft(&cur_name) {
            Ok(()) => {
                let saved_key = self.data.baseline_name.clone();
                self.sync_inputs_from_draft(&saved_key, window, cx);
                self.data.status_message = None;
                cx.notify();
                true
            }
            Err(err) => {
                self.data.status_message = Some((err, true));
                cx.notify();
                false
            }
        }
    }

    pub fn trigger_test_on_screens(&mut self, cx: &mut Context<Self>) {
        self.data.normalize_draft_canvas_layout(None);
        let Some(draft) = self.data.draft_preset.clone() else {
            return;
        };

        let raw_name = self.name_input.read(cx).value().to_string();
        let tested_name = if raw_name.trim().is_empty() {
            self.data.baseline_name.clone()
        } else {
            raw_name.trim().to_string()
        };

        match self.data.apply_with_15s_confirmation(&tested_name, &draft) {
            Ok(generation) => {
                if self
                    .data
                    .confirm_modal
                    .as_ref()
                    .is_some_and(|m| m.warnings.is_empty())
                {
                    self.data.status_message = None;
                }
                cx.notify();

                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;

                        let mut keep_ticking = false;
                        let _ = this.update(cx, |view, cx| {
                            let should_revert = view
                                .data
                                .confirm_modal
                                .as_mut()
                                .filter(|m| m.generation == generation)
                                .map(|m| {
                                    if m.seconds_left > 1 {
                                        m.seconds_left -= 1;
                                        keep_ticking = true;
                                        false
                                    } else {
                                        true
                                    }
                                })
                                .unwrap_or(false);

                            if should_revert {
                                view.data.revert_display_changes();
                            }
                            cx.notify();
                        });

                        if !keep_ticking {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(err) => {
                self.data.status_message = Some((err, true));
                cx.notify();
            }
        }
    }

    pub fn prompt_import_toml(&mut self, cx: &mut Context<Self>) {
        let pick_task = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter("TOML Configuration", &["toml"])
                .pick_file()
        });

        cx.spawn(async move |this, cx| {
            let Some(path) = pick_task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if let Err(err) = view.data.prepare_import_file(&path) {
                    view.data.status_message = Some((err, true));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn prompt_export_all_toml(&mut self, cx: &mut Context<Self>) {
        let save_task = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter("TOML Configuration", &["toml"])
                .set_file_name("virevent.toml")
                .save_file()
        });

        cx.spawn(async move |this, cx| {
            let Some(dest) = save_task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                match view.data.export_all_to_path(&dest) {
                    Ok(()) => {
                        let msg = match view.data.locale() {
                            Locale::Fr => "Configuration exportée (.toml).".to_string(),
                            Locale::En => "Exported configuration (.toml).".to_string(),
                        };
                        view.data.status_message = Some((msg, false));
                        view.data.settings_open = false;
                    }
                    Err(err) => {
                        view.data.status_message = Some((err, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn prompt_export_single_preset(&mut self, cx: &mut Context<Self>) {
        let raw_name = self.name_input.read(cx).value().to_string();
        let preset_name = if raw_name.trim().is_empty() {
            self.data.baseline_name.clone()
        } else {
            raw_name.trim().to_string()
        };
        let safe_file: String = preset_name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let suggested = format!("{safe_file}.toml");

        let save_task = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter("TOML Preset", &["toml"])
                .set_file_name(&suggested)
                .save_file()
        });

        cx.spawn(async move |this, cx| {
            let Some(dest) = save_task.await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                match view
                    .data
                    .export_selected_preset_to_path(&preset_name, &dest)
                {
                    Ok(()) => {
                        let msg = match view.data.locale() {
                            Locale::Fr => format!("Preset « {preset_name} » exporté."),
                            Locale::En => format!("Exported preset \"{preset_name}\"."),
                        };
                        view.data.status_message = Some((msg, false));
                    }
                    Err(err) => {
                        view.data.status_message = Some((err, true));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key_lower = ev.keystroke.key.to_ascii_lowercase();

        // 1. 15-second confirmation modal keyboard shortcuts (`Esc` = Revert, `Enter` = Keep)
        if self.data.confirm_modal.is_some() {
            match key_lower.as_str() {
                "escape" => {
                    self.data.revert_display_changes();
                    cx.notify();
                }
                "enter" => {
                    self.data.confirm_keep_display_changes();
                    cx.notify();
                }
                _ => {}
            }
            return;
        }

        // 1b. Unsaved changes confirmation modal (`Esc` = Cancel, `Enter` = Save & Continue)
        if self.data.pending_unsaved_action.is_some() {
            match key_lower.as_str() {
                "escape" => {
                    self.cancel_unsaved_close_modal(cx);
                }
                "enter" => {
                    self.save_and_continue_pending(window, cx);
                }
                _ => {}
            }
            return;
        }

        // 2. Interactive global hotkey recorder
        if let Some(target) = self.data.recording_hotkey {
            if key_lower == "escape" {
                self.data.recording_hotkey = None;
                self.data.hotkey_warning = None;
                cx.notify();
                return;
            }
            if matches!(
                key_lower.as_str(),
                "control" | "alt" | "shift" | "platform" | "super" | "meta" | "win"
            ) {
                return;
            }

            if let Some(vk) = gpui_key_to_vk(&ev.keystroke.key) {
                let mods = &ev.keystroke.modifiers;
                let is_fn_key = (0x70..=0x87).contains(&vk);
                let has_mod = mods.control || mods.alt || mods.shift || mods.platform;

                if !has_mod && !is_fn_key {
                    let msg = match self.data.locale() {
                        Locale::Fr => "Ajoutez Ctrl, Alt, Shift ou Win".to_string(),
                        Locale::En => "Include Ctrl, Alt, Shift, or Win".to_string(),
                    };
                    self.data.hotkey_warning = Some(msg);
                    cx.notify();
                    return;
                }

                let spec = HotkeySpec {
                    ctrl: mods.control,
                    alt: mods.alt,
                    shift: mods.shift,
                    win: mods.platform,
                    vk,
                };

                let ignore_owner = match target {
                    HotkeyRecordTarget::Preset => self.data.selected_preset_key.as_deref(),
                    HotkeyRecordTarget::GlobalCycle => Some("__cycle__"),
                };

                if let Some(owner) = find_hotkey_conflict(&self.data.cfg, spec, ignore_owner) {
                    let msg = match self.data.locale() {
                        Locale::Fr => format!("Conflit avec « {owner} »"),
                        Locale::En => format!("Used by \"{owner}\""),
                    };
                    self.data.hotkey_warning = Some(msg);
                    cx.notify();
                    return;
                }

                let canonical = spec.canonical_string();
                match target {
                    HotkeyRecordTarget::Preset => {
                        if let Some(ref mut d) = self.data.draft_preset {
                            d.hotkey = Some(canonical);
                        }
                    }
                    HotkeyRecordTarget::GlobalCycle => {
                        self.data.cfg.settings.cycle_hotkey = Some(canonical);
                        let _ = self.data.cfg.save_to(&self.data.config_path);
                    }
                }

                self.data.recording_hotkey = None;
                self.data.hotkey_warning = None;
                cx.notify();
            }
            return;
        }

        // 3. Close open popovers on Escape
        if key_lower == "escape"
            && (self.data.open_dropdown.is_some()
                || self.data.settings_open
                || self.data.new_preset_popover_open
                || self.data.preset_context_menu.is_some()
                || self.data.import_modal.is_some())
        {
            self.data.open_dropdown = None;
            self.data.settings_open = false;
            self.data.new_preset_popover_open = false;
            self.data.preset_context_menu = None;
            self.data.import_modal = None;
            cx.notify();
            return;
        }

        // 4. Preset shortcuts (`Ctrl+D` duplicate, `Ctrl+E` export, `Suppr` delete) outside text input
        let name_focused = self.name_input.read(cx).focus_handle(cx).is_focused(window);
        if !name_focused && self.data.draft_preset.is_some() {
            let mods = &ev.keystroke.modifiers;
            let plain_ctrl = mods.control && !mods.alt && !mods.shift && !mods.platform;
            let no_mods = !mods.control && !mods.alt && !mods.shift && !mods.platform;
            match key_lower.as_str() {
                "d" if plain_ctrl => {
                    self.duplicate_open_preset(window, cx);
                    return;
                }
                "e" if plain_ctrl => {
                    self.export_open_preset(cx);
                    return;
                }
                "delete" if no_mods && self.data.selected_preset_key.is_some() => {
                    self.delete_open_preset(window, cx);
                    return;
                }
                _ => {}
            }
        }

        // 5. Arrow-key 2D monitor nudging when the preset name input does not hold focus
        if name_focused {
            return;
        }

        let step = if ev.keystroke.modifiers.shift { 4 } else { 32 };
        let delta = match key_lower.as_str() {
            "left" => Some((-step, 0)),
            "right" => Some((step, 0)),
            "up" => Some((0, -step)),
            "down" => Some((0, step)),
            _ => None,
        };
        if let Some((dx, dy)) = delta
            && self.data.nudge_selected_monitor(dx, dy)
        {
            cx.notify();
        }
    }
}

impl Render for VireventGuiApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = VireventTheme::resolve(self.data.cfg.settings.theme);
        let locale = self.data.locale();
        let s = locale.strings();

        let settings_open = self.data.settings_open;
        let is_maximized = window.is_maximized();
        let max_icon = if is_maximized {
            IconName::WindowRestore
        } else {
            IconName::WindowMaximize
        };

        // Custom Apple Sequoia frameless window controls (`—`, `□`, `×`) with native Win32 hit-testing & Snap Layouts
        let window_controls = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .pl(px(10.0))
            .ml(px(4.0))
            .border_l_1()
            .border_color(t.border)
            .child(
                div()
                    .id("win-btn-minimize")
                    .window_control_area(WindowControlArea::Min)
                    .w(px(30.0))
                    .h(px(30.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .hover(move |st| st.bg(t.hover).text_color(t.text))
                    .child(Icon::new(IconName::WindowMinimize).small()),
            )
            .child(
                div()
                    .id("win-btn-maximize")
                    .window_control_area(WindowControlArea::Max)
                    .w(px(30.0))
                    .h(px(30.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .hover(move |st| st.bg(t.hover).text_color(t.text))
                    .child(Icon::new(max_icon).small()),
            )
            .child(
                div()
                    .id("win-btn-close")
                    .window_control_area(WindowControlArea::Close)
                    .w(px(30.0))
                    .h(px(30.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .hover(move |st| st.bg(t.red).text_color(t.on_blue))
                    .child(Icon::new(IconName::WindowClose).small()),
            );

        // Top 54px Custom Apple Window Header Bar with Inline Preset Controls
        let mut top_header = div()
            .h(px(54.0))
            .pl(px(22.0))
            .pr(px(14.0))
            .border_b_1()
            .border_color(t.border)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0));

        if let Some(ref draft) = self.data.draft_preset {
            let name_focused = self.name_input.read(cx).focus_handle(cx).is_focused(window);
            let mut name_box = div()
                .id("header-preset-name-box")
                .w(px(184.0))
                .px(px(7.0))
                .py(px(1.0))
                .rounded(px(7.0))
                .border_1()
                .flex()
                .items_center()
                .child(
                    Input::new(&self.name_input)
                        .appearance(false)
                        .cleanable(false)
                        .font_weight(FontWeight::SEMIBOLD),
                );

            if name_focused {
                name_box = name_box.bg(t.grouped).border_color(t.blue_bright);
            } else {
                name_box = name_box
                    .border_color(transparent_black())
                    .hover(move |st| st.bg(t.grouped));
            }

            let is_rec_preset = self.data.recording_hotkey == Some(HotkeyRecordTarget::Preset);
            let hk_display = if is_rec_preset {
                s.recording_hotkey_prompt.to_string()
            } else if let Some(ref raw_hk) = draft.hotkey {
                HotkeySpec::from_str(raw_hk)
                    .map(|h| h.ui_label())
                    .unwrap_or_else(|_| raw_hk.clone())
            } else {
                s.record_hotkey_placeholder.to_string()
            };
            let has_hk = draft.hotkey.is_some();

            let mut hk_pill = div()
                .id("header-hotkey-recorder")
                .px(px(10.0))
                .py(px(4.5))
                .rounded(px(8.0))
                .bg(if is_rec_preset {
                    t.blue_tint
                } else {
                    t.grouped
                })
                .border_1()
                .border_color(if is_rec_preset {
                    t.blue_bright
                } else {
                    t.border
                })
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(7.0))
                .hover(move |st| st.border_color(t.blue_bright))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    if this.data.recording_hotkey == Some(HotkeyRecordTarget::Preset) {
                        this.data.recording_hotkey = None;
                    } else {
                        this.data.recording_hotkey = Some(HotkeyRecordTarget::Preset);
                    }
                    this.data.hotkey_warning = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .font_family("Consolas")
                        .text_size(px(11.0))
                        .text_color(if is_rec_preset {
                            t.blue_bright
                        } else if has_hk {
                            t.text
                        } else {
                            t.muted
                        })
                        .child(hk_display),
                );

            if has_hk && !is_rec_preset {
                hk_pill = hk_pill.child(
                    div()
                        .id("header-hotkey-clear")
                        .px(px(2.5))
                        .font_family("Consolas")
                        .text_size(px(11.5))
                        .text_color(t.muted)
                        .hover(move |st| st.text_color(t.red))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(ref mut d) = this.data.draft_preset {
                                d.hotkey = None;
                            }
                            this.data.recording_hotkey = None;
                            this.data.hotkey_warning = None;
                            cx.notify();
                        }))
                        .child("×"),
                );
            }

            let in_cycle = draft.in_cycle;
            let mut left_controls = div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(t.muted)
                                .child(s.preset_inline_label),
                        )
                        .child(name_box),
                )
                .child(div().h(px(16.0)).w(px(1.0)).bg(t.hairline))
                .child(hk_pill);

            if let Some(ref warn) = self.data.hotkey_warning {
                left_controls = left_controls.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(t.orange)
                        .child(warn.clone()),
                );
            }

            left_controls = left_controls.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(t.muted)
                            .child(s.quick_cycle_label),
                    )
                    .child(apple_switch(
                        "header-cycle-switch",
                        in_cycle,
                        false,
                        false,
                        t,
                        cx.listener(|this, _, _, cx| {
                            if let Some(ref mut d) = this.data.draft_preset {
                                d.in_cycle = !d.in_cycle;
                            }
                            cx.notify();
                        }),
                    )),
            );

            top_header = top_header.child(left_controls).child(
                div()
                    .id("header-window-drag-area")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .h_full()
                    .min_w(px(24.0)),
            );
        } else {
            top_header = top_header.child(
                div()
                    .id("header-window-drag-area")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .h_full()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .truncate()
                            .child(s.app_name),
                    ),
            );
        }

        top_header = top_header.child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("header-btn-refresh")
                        .px(px(12.0))
                        .py(px(5.5))
                        .rounded(px(8.0))
                        .bg(t.card)
                        .border_1()
                        .border_color(t.border)
                        .cursor_pointer()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .hover(move |st| st.bg(t.hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.data.refresh_hardware();
                            cx.notify();
                        }))
                        .child(s.refresh_btn),
                )
                .child(
                    div()
                        .id("header-btn-settings")
                        .px(px(12.0))
                        .py(px(5.5))
                        .rounded(px(8.0))
                        .bg(if settings_open { t.blue } else { t.card })
                        .border_1()
                        .border_color(if settings_open {
                            t.blue_bright
                        } else {
                            t.border
                        })
                        .cursor_pointer()
                        .text_size(px(12.0))
                        .font_weight(if settings_open {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if settings_open { t.on_blue } else { t.text })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.data.settings_open = !this.data.settings_open;
                            this.data.open_dropdown = None;
                            this.data.new_preset_popover_open = false;
                            cx.notify();
                        }))
                        .child(s.settings_btn),
                )
                .child(window_controls),
        );

        let right_main = if self.data.draft_preset.is_some() {
            div()
                .id("editor-main-layout")
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .h_full()
                .p(px(18.0))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .child(self.render_canvas_section(t, window, cx))
                .child(self.render_inspector_and_footer(t, window, cx))
                .into_any_element()
        } else {
            self.render_onboarding(t, window, cx).into_any_element()
        };

        let main_col = div()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .h_full()
            .bg(t.bg)
            .flex()
            .flex_col()
            .child(top_header)
            .child(right_main);

        let mut root = div()
            .id("virevent-gui-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .bg(t.bg)
            .text_color(t.text)
            .flex()
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if this.data.update_canvas_drag(ev.position) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.data.end_canvas_drag() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.data.end_canvas_drag() {
                        cx.notify();
                    }
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(self.render_sidebar(t, window, cx))
            .child(main_col);

        if let Some(ghost) = self.render_drag_ghost(t) {
            root = root.child(ghost);
        }
        if self.data.settings_open {
            root = root.child(self.render_settings_popover(t, window, cx));
        }
        if let Some(menu) = self.data.preset_context_menu.clone() {
            root = root.child(self.render_preset_context_menu(&menu, t, window, cx));
        }
        if let Some(import_modal) = self.data.import_modal.clone() {
            root = root.child(self.render_import_modal(&import_modal, t, cx));
        }
        if let Some(confirm_modal) = self.data.confirm_modal.clone() {
            root = root.child(self.render_confirm_15s_modal(&confirm_modal, t, cx));
        }
        if let Some(pending_action) = self.data.pending_unsaved_action.clone() {
            root = root.child(self.render_unsaved_close_modal(&pending_action, t, cx));
        }

        root
    }
}
