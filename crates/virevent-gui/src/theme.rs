use gpui::{
    ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Rgba, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, div, px, rgb, rgba,
};
use gpui_kit::component::theme::{Theme, ThemeMode};
use virevent_core::ThemePref;

/// Exact Apple macOS Sequoia Dark & Light color tokens from the Virevent Design System.
#[derive(Debug, Clone, Copy)]
pub struct VireventTheme {
    pub bg: Rgba,
    pub sidebar: Rgba,
    pub grouped: Rgba,
    pub card: Rgba,
    pub hover: Rgba,
    pub border: Rgba,
    pub hairline: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub blue: Rgba,
    pub blue_bright: Rgba,
    pub blue_tint: Rgba,
    pub on_blue: Rgba,
    pub green: Rgba,
    pub green_bg: Rgba,
    pub green_text: Rgba,
    pub orange: Rgba,
    pub orange_bg: Rgba,
    pub red: Rgba,
    pub backdrop: Rgba,
}

impl VireventTheme {
    pub fn resolve(pref: ThemePref) -> Self {
        if pref.is_dark() {
            Self::dark()
        } else {
            Self::light()
        }
    }

    pub fn dark() -> Self {
        Self {
            bg: rgb(0x161618),
            sidebar: rgb(0x1E1E20),
            grouped: rgb(0x242427),
            card: rgb(0x2C2C30),
            hover: rgb(0x36363B),
            border: rgb(0x3E3E44),
            hairline: rgb(0x2E2E33),
            text: rgb(0xF5F5F7),
            muted: rgb(0xAEAEB2),
            blue: rgb(0x0066CC),
            blue_bright: rgb(0x4DA3FF),
            blue_tint: rgb(0x132B47),
            on_blue: rgb(0xFFFFFF),
            green: rgb(0x4ADE80),
            green_bg: rgb(0x14532D),
            green_text: rgb(0xBBF7D0),
            orange: rgb(0xFBBF24),
            orange_bg: rgb(0x451A03),
            red: rgb(0xFB7185),
            backdrop: rgba(0x000000A8),
        }
    }

    pub fn light() -> Self {
        Self {
            bg: rgb(0xF5F5F7),
            sidebar: rgb(0xEFEFF4),
            grouped: rgb(0xFFFFFF),
            card: rgb(0xFFFFFF),
            hover: rgb(0xE6E6EC),
            border: rgb(0xD1D1D6),
            hairline: rgb(0xE5E5EA),
            text: rgb(0x1D1D1F),
            muted: rgb(0x6E6E73),
            blue: rgb(0x0066CC),
            blue_bright: rgb(0x0066CC),
            blue_tint: rgb(0xE5F1FF),
            on_blue: rgb(0xFFFFFF),
            green: rgb(0x15803D),
            green_bg: rgb(0xDCFCE7),
            green_text: rgb(0x14532D),
            orange: rgb(0xB45309),
            orange_bg: rgb(0xFEF3C7),
            red: rgb(0xD70015),
            backdrop: rgba(0x00000066),
        }
    }
}

/// Synchronizes `gpui-component`'s global `Theme` (used by `Input`) with our `VireventTheme`.
pub fn sync_gpui_component_theme(pref: ThemePref, window: Option<&mut Window>, cx: &mut gpui::App) {
    let mode = if pref.is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, window, cx);
}

/// Apple Sequoia pill switch (`w-9 h-5 rounded-full`, green or blue active state).
pub fn apple_switch(
    id: impl Into<ElementId>,
    checked: bool,
    use_green: bool,
    disabled: bool,
    t: VireventTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let (track_bg, track_border, thumb_bg) = if disabled {
        (t.grouped, t.hairline, t.border)
    } else if checked {
        if use_green {
            (t.green_bg, t.green, t.green)
        } else {
            (t.blue, t.blue_bright, t.on_blue)
        }
    } else {
        (t.bg, t.border, t.muted)
    };

    let mut el = div()
        .id(id)
        .w(px(36.0))
        .h(px(20.0))
        .p(px(2.0))
        .rounded_full()
        .bg(track_bg)
        .border_1()
        .border_color(track_border)
        .flex()
        .items_center();

    if checked {
        el = el.justify_end();
    } else {
        el = el.justify_start();
    }

    if !disabled {
        el = el.cursor_pointer().on_click(on_click);
    }

    el.child(div().w(px(14.0)).h(px(14.0)).rounded_full().bg(thumb_bg))
}

/// Compact Apple Inset dropdown trigger button (`rounded-lg bg-mac-grouped border-mac-border`).
pub fn apple_select_trigger(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    mono: bool,
    is_open: bool,
    disabled: bool,
    t: VireventTheme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let mut base = div()
        .id(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(8.0))
        .bg(if is_open { t.hover } else { t.grouped })
        .border_1()
        .border_color(if is_open { t.blue_bright } else { t.border })
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .text_size(px(12.0))
        .text_color(if disabled { t.muted } else { t.text });

    if mono {
        base = base.font_family("Consolas");
    }

    if !disabled {
        base = base
            .cursor_pointer()
            .hover(move |s| s.bg(t.hover))
            .on_click(on_click);
    }

    base.child(div().truncate().child(label.into()))
        .child(div().text_size(px(10.0)).text_color(t.muted).child("▾"))
}

pub type DropdownClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App)>;

/// Renders an inline Apple Inset Grouped popover menu list directly beneath a select trigger (used inside modals).
pub type DropdownMenuEntry = (ElementId, SharedString, bool, DropdownClickHandler);

pub fn apple_dropdown_menu(t: VireventTheme, items: Vec<DropdownMenuEntry>) -> impl IntoElement {
    let mut menu = div()
        .mt(px(4.0))
        .rounded(px(10.0))
        .bg(t.card)
        .border_1()
        .border_color(t.border)
        .p(px(3.0))
        .flex()
        .flex_col()
        .gap(px(1.0));

    for (item_id, text, selected, handler) in items {
        menu = menu.child(render_dropdown_row(item_id, text, selected, t, handler));
    }

    menu
}

/// Renders an upward-opening floating Apple Inset Grouped popover menu above a select trigger
/// so fixed-height bottom toolbars/inspectors never shift or overflow the window.
pub fn apple_dropdown_popover(
    id: impl Into<ElementId>,
    min_width_px: f32,
    t: VireventTheme,
    items: Vec<DropdownMenuEntry>,
) -> impl IntoElement {
    let mut menu = div()
        .id(id)
        .absolute()
        .bottom(px(34.0))
        .left(px(0.0))
        .min_w(px(min_width_px))
        .w_full()
        .max_h(px(232.0))
        .overflow_y_scroll()
        .rounded(px(10.0))
        .bg(t.card)
        .border_1()
        .border_color(t.border)
        .p(px(3.0))
        .flex()
        .flex_col()
        .gap(px(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        });

    for (item_id, text, selected, handler) in items {
        menu = menu.child(render_dropdown_row(item_id, text, selected, t, handler));
    }

    menu
}

fn render_dropdown_row(
    item_id: ElementId,
    text: SharedString,
    selected: bool,
    t: VireventTheme,
    handler: DropdownClickHandler,
) -> Stateful<Div> {
    div()
        .id(item_id)
        .px(px(9.0))
        .py(px(5.0))
        .rounded(px(7.0))
        .cursor_pointer()
        .bg(if selected { t.blue } else { t.card })
        .text_color(if selected { t.on_blue } else { t.text })
        .text_size(px(12.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .when_some((!selected).then_some(t.hover), |d, hv| {
            d.hover(move |s| s.bg(hv))
        })
        .on_click(move |ev, win, cx| handler(ev, win, cx))
        .child(div().truncate().child(text))
        .child(
            div()
                .text_size(px(11.0))
                .child(if selected { "✓" } else { "" }),
        )
}

trait DivCondExt: Sized {
    fn when_some<T>(self, opt: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self;
}

impl DivCondExt for Stateful<Div> {
    fn when_some<T>(self, opt: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match opt {
            Some(v) => f(self, v),
            None => self,
        }
    }
}
