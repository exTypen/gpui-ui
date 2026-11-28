//! A tab bar: 32 high, scrolling sideways, the active tab on the canvas colour under an accent line, a close button
//! that shows on hover (always on the active tab), and a context menu (Close Tab / Close Other Tabs / Close All
//! Tabs, and Copy Path when the tab has one). Tabs are drawn from `Tab` values; clicks come back as `TabEvent`s.
use std::rc::Rc;

use gpui_kit::{
    TestSupportExt as _, AnyElement, App, ClipboardItem, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    component::menu::{ContextMenuExt as _, PopupMenuItem},
};

use crate::{theme, ui};

pub struct Tab {
    pub id: SharedString,
    pub title: SharedString,
    pub icon: Option<AnyElement>,
    /// Faint text after the title (the parent folder when two tabs share a name).
    pub detail: Option<SharedString>,
    /// A small dot after the title (unsaved, changed).
    pub dot: Option<Hsla>,
    /// Offered as "Copy Path" in the menu.
    pub path: Option<SharedString>,
}

impl Tab {
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self { id: id.into(), title: title.into(), icon: None, detail: None, dot: None, path: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TabEvent { Select(SharedString), Close(SharedString), CloseOthers(SharedString), CloseAll }

pub type OnTabEvent = Rc<dyn Fn(TabEvent, &mut Window, &mut App)>;

pub fn tab_bar(tabs: Vec<Tab>, selected: Option<&str>, on: OnTabEvent) -> AnyElement { tab_bar_with(tabs, selected, on, None) }

/// `tab_bar` with something right after the last tab (a "+" for a new tab), scrolling with the tabs.
pub fn tab_bar_with(tabs: Vec<Tab>, selected: Option<&str>, on: OnTabEvent, trailing: Option<AnyElement>) -> AnyElement {
    let several = tabs.len() > 1;
    div().id("file-tabs").flex().h(px(32.)).flex_none().w_full().overflow_x_scroll().bg(theme::sidebar())
        .border_b_1().border_color(theme::border())
        .children(tabs.into_iter().map(|t| {
            let active = selected == Some(t.id.as_ref());
            let group: SharedString = format!("tab-{}", t.id).into();
            let (i1, i2, i3) = (t.id.clone(), t.id.clone(), t.id.clone());
            let (o1, o2, o3) = (on.clone(), on.clone(), on.clone());
            let path = t.path.clone();
            div().id(ElementId::Name(group.clone())).test_support().group(group.clone()).flex().flex_none().items_center().gap_1p5()
                .h_full().px_3().text_size(px(12.5)).cursor_pointer()
                .border_r_1().border_color(theme::border())
                .map(|d| if active { d.bg(theme::canvas()).text_color(theme::text()).border_t_2().border_color(theme::accent()) }
                         else { d.text_color(theme::text_muted()).hover(|s| s.bg(theme::hover())) })
                .on_click(move |_, w, cx| o1(TabEvent::Select(i1.clone()), w, cx))
                .children(t.icon)
                .child(div().truncate().max_w(px(220.)).child(t.title))
                .when_some(t.detail, |d, p| d.child(div().text_size(px(11.)).text_color(theme::text_faint()).child(p)))
                .when_some(t.dot, |d, c| d.child(ui::dot(c).size(px(6.))))
                .child(div().id("close").flex().items_center().justify_center().size(px(16.)).rounded(px(4.))
                    .when(!active, |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                    .hover(|s| s.bg(theme::hover()))
                    .on_click(move |_, w, cx| { cx.stop_propagation(); o2(TabEvent::Close(i2.clone()), w, cx) })
                    .child(ui::icon("x").size(px(11.))))
                .context_menu(move |menu, _, _| {
                    let (a, b, c) = (o3.clone(), o3.clone(), o3.clone());
                    let (pa, pb) = (i3.clone(), i3.clone());
                    let menu = menu.item(PopupMenuItem::new("Close Tab").on_click(move |_, w, cx| a(TabEvent::Close(pa.clone()), w, cx)))
                        .item(PopupMenuItem::new("Close Other Tabs").disabled(!several).on_click(move |_, w, cx| b(TabEvent::CloseOthers(pb.clone()), w, cx)))
                        .item(PopupMenuItem::new("Close All Tabs").on_click(move |_, w, cx| c(TabEvent::CloseAll, w, cx)));
                    match path.clone() {
                        Some(p) => menu.separator().item(PopupMenuItem::new("Copy Path").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(p.to_string())))),
                        None => menu,
                    }
                })
        }))
        .children(trailing.map(|t| div().flex().flex_none().items_center().h_full().px_1().child(t)))
        .into_any_element()
}
