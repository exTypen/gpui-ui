//! The palette, radii and fonts: near-black canvas, a slightly lighter sidebar, bordered rounded cards,
//! muted grey text and small, sparing accents. `Theme::default()` is the dark default.
//!
//! The theme is a gpui global (`cx.global::<Theme>()`), and the free accessors (`theme::canvas()`, …) read the same
//! value without a context, so a view can style an element anywhere. `install` sets both and repaints
//! gpui-component's widgets to match.
use std::sync::{LazyLock, RwLock};

use gpui_kit::{App, Global, Hsla, Pixels, SharedString, px, rgb, rgba};

fn c(v: u32) -> Hsla { rgb(v).into() }
fn ca(v: u32) -> Hsla { rgba(v).into() }

#[derive(Clone, Debug)]
pub struct Theme {
    // Surfaces, darkest to lightest.
    pub canvas: Hsla,        // main content background
    pub sidebar: Hsla,       // sidebar and title bar
    pub card: Hsla,          // cards, code blocks, panes
    pub card_header: Hsla,   // card title strips, sticky headers
    pub raised: Hsla,        // inputs, pills, popovers, menus, dialogs
    pub hover: Hsla,         // row hover (white 5%)
    pub selected: Hsla,      // selected row
    pub border: Hsla,        // 1px card and divider lines
    pub border_strong: Hsla, // focused input, pill outline
    // Text.
    pub text: Hsla,       // primary
    pub text_muted: Hsla, // secondary: paths, counts, timestamps
    pub text_faint: Hsla, // tertiary: line numbers, shortcuts, placeholders
    // Accents. One per meaning; never decoration.
    pub accent: Hsla, // amber: the one primary highlight, warnings
    pub blue: Hsla,   // active dot, links, focus
    pub green: Hsla,  // success, added
    pub red: Hsla,    // failure, removed, destructive
    pub purple: Hsla, // merged
    pub teal: Hsla,
    pub orange: Hsla,
    // Muted tints: low saturation, so a strip of them doesn't shout over the accents.
    pub brown: Hsla,
    pub indigo: Hsla,
    pub gray: Hsla,
    // Diff tints over `card`.
    pub added_bg: Hsla,
    pub added_word: Hsla,
    pub removed_bg: Hsla,
    pub removed_word: Hsla,
    pub hunk_bg: Hsla,
    // Selection, find, overlays.
    pub selection: Hsla,
    pub selection_inactive: Hsla,
    pub find_match: Hsla,
    pub find_match_current: Hsla,
    pub backdrop: Hsla,
    pub focus_ring: Hsla,
    // Shape and type.
    pub radius_card: Pixels,
    pub radius_row: Pixels,
    pub radius_pill: Pixels,
    pub ui_font: SharedString,
    pub code_font: SharedString,
    pub ui_size: Pixels,
    pub code_size: Pixels,
    pub row_height: Pixels,
    pub code_line_height: Pixels,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            canvas: c(0x141414), sidebar: c(0x1a1a1a), card: c(0x181818), card_header: c(0x1d1d1d), raised: c(0x232323),
            hover: ca(0xffffff0d), selected: c(0x2a2a2a), border: c(0x2b2b2b), border_strong: c(0x3a3a3a),
            text: c(0xe6e6e6), text_muted: c(0x9a9a9a), text_faint: c(0x666666),
            accent: c(0xe5a50a), blue: c(0x3b82f6), green: c(0x3fb950), red: c(0xf85149), purple: c(0xa371f7),
            teal: c(0x2bb5a5), orange: c(0xf0883e), brown: c(0xa8825e), indigo: c(0x7c83f0), gray: c(0x8b949e),
            added_bg: ca(0x2ea04326), added_word: ca(0x2ea04366), removed_bg: ca(0xf8514926), removed_word: ca(0xf8514966),
            hunk_bg: ca(0x3b82f61a),
            selection: ca(0x3b82f64d), selection_inactive: ca(0xffffff1f), find_match: ca(0xe5a50a40),
            find_match_current: ca(0xe5a50a99), backdrop: ca(0x00000066), focus_ring: ca(0x3b82f699),
            radius_card: px(10.), radius_row: px(8.), radius_pill: px(999.),
            ui_font: ".SystemUIFont".into(), code_font: "Menlo".into(),
            ui_size: px(13.), code_size: px(12.), row_height: px(28.), code_line_height: px(18.),
        }
    }
}

impl Global for Theme {}

static CURRENT: LazyLock<RwLock<Theme>> = LazyLock::new(|| RwLock::new(Theme::default()));

fn get<T>(f: impl FnOnce(&Theme) -> T) -> T { f(&CURRENT.read().unwrap()) }

/// Replaces the theme (before the first window opens, or followed by a refresh) and installs it.
pub fn set(theme: Theme, cx: &mut App) {
    *CURRENT.write().unwrap() = theme;
    install(cx);
}

/// Installs the current theme (`Theme::default()` unless `set`) as the gpui global, and paints gpui-component's
/// widgets (inputs, menus, popovers, scrollbars, resize handles) with it, with no caret blink: a focused field must
/// not keep the window redrawing.
pub fn install(cx: &mut App) {
    cx.set_global(get(Theme::clone));
    use gpui_kit::component::{Theme as C, ThemeMode};
    C::change(ThemeMode::Dark, None, cx);
    C::update(cx, |t| {
        t.font_family = ui_font();
        t.font_size = ui_size();
        t.mono_font_family = code_font();
        t.mono_font_size = code_size();
        t.radius = px(6.);
        t.radius_lg = radius_card();
        t.shadow = false;
        t.focus_ring = false;
        t.cursor_blink = gpui_kit::component::input::CursorBlink::steady();
        let c = &mut t.colors;
        c.background = canvas();
        c.foreground = text();
        c.border = border();
        c.input = border_strong();
        c.ring = border_strong();
        c.caret = text();
        c.selection = hunk_bg();
        c.muted = raised();
        c.muted_foreground = text_muted();
        c.popover = raised();
        c.popover_foreground = text();
        c.accent = selected();
        c.accent_foreground = text();
        c.primary = blue();
        c.secondary = raised();
        c.secondary_hover = selected();
        c.secondary_active = selected();
        c.secondary_foreground = text();
        c.list = canvas();
        c.list_hover = hover();
        c.list_active = selected();
        c.list_active_border = selected();
        c.sidebar = sidebar();
        c.title_bar = sidebar();
        c.title_bar_border = sidebar();
        c.scrollbar = gpui_kit::transparent_black();
        c.drag_border = border_strong();
        c.overlay = gpui_kit::hsla(0., 0., 0., 0.45);
    });
}

macro_rules! accessors {
    ($($name:ident: $t:ty),* $(,)?) => { $(pub fn $name() -> $t { get(|t| t.$name.clone()) })* };
}

accessors! {
    canvas: Hsla, sidebar: Hsla, card: Hsla, card_header: Hsla, raised: Hsla, hover: Hsla, selected: Hsla,
    border: Hsla, border_strong: Hsla, text: Hsla, text_muted: Hsla, text_faint: Hsla,
    accent: Hsla, blue: Hsla, green: Hsla, red: Hsla, purple: Hsla, teal: Hsla, orange: Hsla, brown: Hsla,
    indigo: Hsla, gray: Hsla,
    added_bg: Hsla, added_word: Hsla, removed_bg: Hsla, removed_word: Hsla, hunk_bg: Hsla,
    selection: Hsla, selection_inactive: Hsla, find_match: Hsla, find_match_current: Hsla, backdrop: Hsla,
    focus_ring: Hsla,
    radius_card: Pixels, radius_row: Pixels, radius_pill: Pixels, ui_font: SharedString, code_font: SharedString,
    ui_size: Pixels, code_size: Pixels, row_height: Pixels, code_line_height: Pixels,
}
