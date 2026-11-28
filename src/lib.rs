//! A GPUI UI kit for macOS apps, so several apps can look the same and a fix lands in all of them: the theme, small
//! primitives, overlays, the spaces sidebar, the ⌘K switcher and the tab bar. See README.md.
pub mod overlay;
pub mod sidebar;
pub mod switcher;
pub mod tabs;
pub mod theme;
pub mod ui;

pub use theme::Theme;
