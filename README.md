# gpui-ui

A GPUI UI kit for macOS apps, so several apps can look the same and a fix lands in all of them. It has a near-black canvas, a lighter sidebar, rounded rows, flush panes, pill buttons and small accents. It
is built on `gpui-kit` 0.10, which re-exports gpui and gpui-component.

## Modules

| Module | What it offers |
| --- | --- |
| `theme` | `Theme`: the palette, radii, fonts and sizes, with a dark default. It is a gpui global, and free accessors (`theme::canvas()`, `theme::text_muted()`, `theme::radius_row()`, `theme::ui_font()`, …) read it without a context. `install(cx)` sets it and repaints gpui-component's widgets (inputs, menus, popovers, scrollbars, resize handles) to match, with no caret blink. `set(theme, cx)` replaces it. |
| `ui` | Primitives that return styled `div`s you keep chaining: `icon`, `pane`, `card`, `card_header`, `card_footer`, `pill`, `pill_primary`, `badge`, `badge_tinted`, `code_chip`, `kbd`, `dot`, `list_row`, `list_row_parts`, `section_header`, `code_block`, `code_line`, `empty_state`, `icon_button`, `segmented`, `toast`, `link_button`, `divider`, `svg_image` (a cached multicoloured SVG), and gpui-component's resizable splits. |
| `overlay` | The `Overlays` entity holds a stack of `Dialog`s (alert, confirmation, a text field), one sheet (a full-window view) and a toast with an optional Undo. Return presses a dialog's default button and Esc its cancel button, like a macOS alert, from wherever focus is. Scrims block the mouse. A toast leaves after 6 s on a single timer. `OverlayEvent::Closed` tells the app to refocus its shown view. `scrim()` and `dialog_card()` are the building blocks for a view's own sheets. |
| `sidebar` | `Sidebar<D: SidebarDelegate>` is the spaces sidebar. Each space is a page, paged by a two-finger swipe (a spring with rubber-banding) or by the dots in the footer. Each page holds a tree of collapsible groups nested to any depth. It has a filter field, "+" for a new space, the Rename / Delete space dialogs, drag and drop (reorder, into a group, onto a space dot), optional keys (↑↓, Return or a double-click to rename inline, ⌫ to delete), and the 260 ms ease-out-quint open/close slide clipped at its width (`Sidebar::layout`). The app draws the rows; the kit reports `SidebarEvent`s. |
| `switcher` | `Switcher<D: SwitcherDelegate>` is the ⌘K palette: query field, matches, ↑↓ / Return / Esc, and a click outside to close. It emits `DismissEvent`. `palette()` is its frame, for other pickers. |
| `tabs` | `tab_bar(tabs, selected, on)`: tabs with an icon, a detail, a dot and a close button that shows on hover, plus the Close / Close Others / Close All / Copy Path menu. Clicks come back as `TabEvent`s. |

Icons are Lucide names served at `icons/<name>.svg`, so the app runs with `gpui_kit::assets::AllAssets` (or an asset
source that includes those files).

## Using it

```rust
use gpui_kit::{App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
               Render, SharedString, Stateful, Styled as _, Window, div, px};
use gpui_ui::{overlay::{self, Overlays}, sidebar::*, theme, ui};

struct Requests { /* the app's model */ }

impl SidebarDelegate for Requests {
    fn spaces(&self, cx: &App) -> Vec<SpaceInfo> { vec![SpaceInfo { id: "main".into(), name: "Main".into() }] }
    fn current_space(&self, cx: &App) -> usize { 0 }
    fn tree(&self, space: &str, cx: &App) -> Vec<Node> {
        vec![Node::group("users", "Users", vec![
                 Node::leaf("get-user", "get-user").search("get-user https://api.example.com/users/1")
                     .draggable(true).drop(DropMode::Before),
             ]).draggable(true).drop(DropMode::Into)]
    }
    fn selected(&self, cx: &App) -> Option<SharedString> { None }
    fn render_row(&self, row: Row, _: &mut Window, _: &mut App) -> Stateful<Div> {
        ui::list_row(SharedString::from(format!("row-{}", row.node.id)), row.selected)
            .pl(px(8. + 14. * row.depth as f32))
            .child(row.editor.unwrap_or_else(|| row.node.label.clone().into_any_element()))
    }
}

struct Shell { sidebar: Entity<Sidebar<Requests>>, overlays: Entity<Overlays> }

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let overlays = cx.new(|_| Overlays::new());
        let sidebar = cx.new(|cx| Sidebar::new(Requests {}, overlays.clone(), SidebarOptions::default(), window, cx));
        cx.subscribe(&sidebar, |_, _, e: &SidebarEvent, cx| match e {
            SidebarEvent::Select(id) => { /* select it in the model */ }
            SidebarEvent::Move { id, to } => { /* reorder / move into a folder / to another space */ }
            SidebarEvent::Rename { id, name } => { /* rename */ }
            _ => {}
        }).detach();
        cx.observe(&sidebar, |_, _, cx| cx.notify()).detach();
        cx.observe(&overlays, |_, _, cx| cx.notify()).detach();
        Self { sidebar, overlays }
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = ui::pane().size_full().into_any_element();
        div().relative().size_full().bg(theme::sidebar()).capture_key_down(overlay::key_handler(&self.overlays))
            .child(Sidebar::layout(&self.sidebar, content, cx))
            .children(Overlays::toast_layer(&self.overlays, cx))
            .children(self.overlays.read(cx).sheet())
            .children(Overlays::dialog_layer(&self.overlays, cx))
    }
}

fn main() {
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(|cx| {
        gpui_kit::init(cx);
        theme::install(cx);
        gpui_kit::open_window(Default::default(), cx, |w, cx| cx.new(|cx| Shell::new(w, cx))).unwrap();
    });
}
```

The sidebar's row API:
- `Node::leaf` / `Node::group` set `search` (the filter matches a node's text together with its ancestors'),
  `collapsed`, `draggable` and `drop` (`DropMode::Before`: a drop puts the item before this node; `DropMode::Into`:
  at the end of this group; `DropMode::BeforeOrInto`: a group whose header takes drops into it, and a thin band along
  its top edge, there only while dragging, drops before it).
- `render_row(Row)` gets `node`, `space`, `depth`, `selected`, `expanded`, `index` (the leaf's position on the page,
  for "⌥⌘1" hints), `current` and `editor` (the inline rename field, drawn in place of the title). The kit adds the
  click, drag, drop and context menu to the returned element.
- `context_menu(node, space, menu, …)` fills the right-click menu. `footer_leading` puts a button left of the space
  dots. `title_trailing` puts one beside the space's name at the top of the page (and shows the name even with a single
  space). `Sidebar::width()` is the width it was last drawn at, to restore at the next launch.
- `SidebarEvent`: `Select`, `Toggle`, `Move { id, to: Before | Into | Space }`, `Rename`, `Delete`, `SwitchSpace`,
  `NewSpace`, `RenameSpace`, `DeleteSpace`. The app changes its model, and the sidebar reads it back through the
  delegate. Selection, collapsed groups and the space list live in the app.

## Pinning

Apps depend on a tag:

```toml
gpui-ui = { git = "https://github.com/exTypen/gpui-ui", tag = "v0.1.0" }
```

For local development an app can use a path dependency instead (`gpui-ui = { path = "../gpui-ui" }`).
Keep the `gpui-kit` version the same in the kit and its apps. The toolchain is pinned in `rust-toolchain.toml`.

## Tests

`cargo test` runs the filter and swipe unit tests. It also runs headless window tests (`tests/headless.rs`): a nested
tree selected, toggled, dragged into folders and onto space dots, renamed inline and deleted, and dialogs
answering Return and Esc.
