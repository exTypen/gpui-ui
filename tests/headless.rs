//! The sidebar and overlays in a real test window, driven by clicks, drags and keys through gpui's dispatch: a
//! tree (nested folders, items, inline rename) and dialogs.
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Stateful,
    Styled as _, TestAppContext, Window, div, px,
};
use gpui_ui::overlay::{self, Button, Dialog, Overlays};
use gpui_ui::sidebar::{DropMode, Node, Row, Sidebar, SidebarDelegate, SidebarEvent, SidebarOptions, SpaceInfo, Target};
use gpui_ui::ui;

struct Tree { selected: Rc<RefCell<Option<SharedString>>> }

impl SidebarDelegate for Tree {
    fn spaces(&self, _: &App) -> Vec<SpaceInfo> {
        vec![SpaceInfo { id: "a".into(), name: "API".into() }, SpaceInfo { id: "b".into(), name: "Other".into() }]
    }
    fn current_space(&self, _: &App) -> usize { 0 }
    fn tree(&self, _: &str, _: &App) -> Vec<Node> {
        let req = |id: &str| Node::leaf(id.to_string(), id.to_string()).draggable(true).drop(DropMode::Before);
        vec![
            Node::group("users", "Users", vec![
                req("get-user"),
                Node::group("admin", "Admin", vec![req("ban-user")]).draggable(true).drop(DropMode::Into),
            ]).draggable(true).drop(DropMode::BeforeOrInto),
            req("ping"),
        ]
    }
    fn selected(&self, _: &App) -> Option<SharedString> { self.selected.borrow().clone() }
    fn render_row(&self, row: Row, _: &mut Window, _: &mut App) -> Stateful<Div> {
        ui::list_row(SharedString::from(format!("row-{}", row.node.id)), row.selected).pl(px(8. + 14. * row.depth as f32))
            .child(row.editor.unwrap_or_else(|| row.node.label.clone().into_any_element()))
    }
}

struct Root { sidebar: Entity<Sidebar<Tree>>, overlays: Entity<Overlays> }

impl Render for Root {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().relative().size_full().capture_key_down(overlay::key_handler(&self.overlays))
            .child(Sidebar::layout(&self.sidebar, div().into_any_element(), cx))
            .children(Overlays::dialog_layer(&self.overlays, cx))
    }
}

#[gpui_kit::test]
fn a_nested_tree_selects_toggles_moves_renames_and_deletes(cx: &mut TestAppContext) {
    cx.update(|cx| { gpui_kit::component::init(cx); gpui_ui::theme::install(cx) });
    let events: Rc<RefCell<Vec<SidebarEvent>>> = Default::default();
    let selected: Rc<RefCell<Option<SharedString>>> = Default::default();
    let (ev, sel) = (events.clone(), selected.clone());
    let root = cx.update(|cx| cx.open_window(Default::default(), |window, cx| {
        let overlays = cx.new(|_| Overlays::new());
        let sidebar = cx.new(|cx| Sidebar::new(Tree { selected: sel.clone() }, overlays.clone(), SidebarOptions::default(), window, cx));
        cx.subscribe(&sidebar, move |_, e: &SidebarEvent, _| {
            if let SidebarEvent::Select(id) = e { *sel.borrow_mut() = Some(id.clone()) }
            ev.borrow_mut().push(e.clone())
        }).detach();
        cx.new(|cx| { cx.observe(&overlays, |_, _, cx| cx.notify()).detach(); Root { sidebar, overlays } })
    }).unwrap());
    let take = || std::mem::take(&mut *events.borrow_mut());
    cx.update_window(root.into(), |_, window, cx| {
        window.render_frame(cx);
        // Nested rows are drawn, the collapsed-by-default state is open.
        window.find("row-ban-user");
        window.click("row-get-user", cx);
        window.click("row-admin", cx);
        window.drag_to("row-ping", "row-admin", cx);
        window.drag_to("row-users", "row-ban-user", cx); // a folder into its own subtree: refused
        window.drag_to("row-ping", "space-b", cx);
        // A BeforeOrInto group: its middle takes the drop into it, the band along its top edge before it.
        window.drag_to("row-ping", "row-users", cx);
        let users = window.find("row-users").bounds();
        let ping = window.find("row-ping").bounds();
        window.drag(ping.center(), gpui_kit::point(users.center().x, users.origin.y + px(1.)), cx);
    }).unwrap();
    assert_eq!(take(), [
        SidebarEvent::Select("get-user".into()),
        SidebarEvent::Toggle("admin".into()),
        SidebarEvent::Move { id: "ping".into(), to: Target::Into("admin".into()) },
        SidebarEvent::Move { id: "ping".into(), to: Target::Space("b".into()) },
        SidebarEvent::Move { id: "ping".into(), to: Target::Into("users".into()) },
        SidebarEvent::Move { id: "ping".into(), to: Target::Before("users".into()) },
    ]);
    // Keyboard: ↓ to the next leaf, Return renames inline, ⌫ asks to delete.
    cx.update_window(root.into(), |_, window, cx| {
        window.click("row-get-user", cx);
        window.press("down", cx);
    }).unwrap();
    assert_eq!(take().last(), Some(&SidebarEvent::Select("ban-user".into())));
    cx.update_window(root.into(), |_, window, cx| {
        window.press("enter", cx);
        // The name is selected: typing replaces it.
        window.input("kick-user", cx);
        window.press("enter", cx);
    }).unwrap();
    assert_eq!(take(), [SidebarEvent::Rename { id: "ban-user".into(), name: "kick-user".into() }]);
    cx.update_window(root.into(), |_, window, cx| { window.click("row-ban-user", cx); window.press("backspace", cx) }).unwrap();
    assert_eq!(take().last(), Some(&SidebarEvent::Delete("ban-user".into())));
}

#[gpui_kit::test]
fn dialogs_answer_return_and_escape(cx: &mut TestAppContext) {
    cx.update(|cx| { gpui_kit::component::init(cx); gpui_ui::theme::install(cx) });
    let pressed: Rc<RefCell<Vec<&str>>> = Default::default();
    let root = cx.update(|cx| cx.open_window(Default::default(), |window, cx| {
        let overlays = cx.new(|_| Overlays::new());
        let sidebar = cx.new(|cx| Sidebar::new(Tree { selected: Default::default() }, overlays.clone(), SidebarOptions::default(), window, cx));
        cx.new(|cx| { cx.observe(&overlays, |_, _, cx| cx.notify()).detach(); Root { sidebar, overlays } })
    }).unwrap());
    let overlays = cx.update(|cx| root.read(cx).unwrap().overlays.clone());
    // Focus somewhere in the window (the sidebar's tree) before the scrim blocks clicks.
    cx.update_window(root.into(), |_, window, cx| { window.render_frame(cx); window.click("row-ping", cx) }).unwrap();
    let (p1, p2) = (pressed.clone(), pressed.clone());
    cx.update(|cx| overlays.update(cx, |o, cx| {
        o.open(Dialog::new("Remove?").button(Button::cancel("Cancel")).cancel_button()
            .button(Button::tinted("remove", "Remove", gpui_ui::theme::red(), move |_, _| p1.borrow_mut().push("remove"))), cx);
        // Return on a default button whose action uses the overlays itself (a toast after a delete).
        let me = cx.entity();
        o.open(Dialog::new("Delete?").button(Button::tinted("delete", "Delete", gpui_ui::theme::red(), move |_, cx| {
            me.update(cx, |o, cx| o.show_toast("trash", "Deleted", None, cx))
        })).default_button(), cx);
        o.open(Dialog::alert("Git", "fatal: no", move |_, _| p2.borrow_mut().push("ok")), cx);
    }));
    cx.update_window(root.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("row-ping", cx); // under the scrim: nothing happens
        window.press("enter", cx); // the alert's OK
        window.press("enter", cx); // Delete, which shows a toast through the overlays it was pressed in
        window.press("enter", cx); // no default button: Return goes on, the dialog stays
        window.press("escape", cx); // Cancel
    }).unwrap();
    assert_eq!(*pressed.borrow(), ["ok"]);
    assert!(cx.update(|cx| !overlays.read(cx).has_dialog()));
}
