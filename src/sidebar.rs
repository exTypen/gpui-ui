//! The spaces sidebar: one page per space, paged by a two-finger swipe (pages follow the fingers and spring to rest)
//! or the dots in the footer; a tree of collapsible groups (nested to any depth) and rows on each page; a filter
//! field; "+" for a new space; drag and drop; the space menu with its Rename / Delete dialogs; and the 260 ms slide
//! that opens and shuts it.
//!
//! The app owns the data and draws the rows; the kit owns the structure, filtering, paging, keyboard and drag, and
//! reports what the user did as `SidebarEvent`s. A `SidebarDelegate` answers what to show:
//!
//! ```ignore
//! impl SidebarDelegate for MyTree {
//!     fn spaces(&self, cx: &App) -> Vec<SpaceInfo> { … }
//!     fn current_space(&self, cx: &App) -> usize { … }
//!     fn tree(&self, space: &str, cx: &App) -> Vec<Node> { … }
//!     fn selected(&self, cx: &App) -> Option<SharedString> { … }
//!     fn render_row(&self, row: Row, _: &mut Window, cx: &mut App) -> Stateful<Div> {
//!         ui::list_row(row.node.id.clone(), row.selected).pl(px(8. + 14. * row.depth as f32))
//!             .child(row.editor.unwrap_or_else(|| row.node.label.clone().into_any_element()))
//!     }
//! }
//! let sidebar = cx.new(|cx| Sidebar::new(MyTree { … }, overlays, SidebarOptions::default(), window, cx));
//! cx.subscribe(&sidebar, |_, _, e: &SidebarEvent, cx| match e { SidebarEvent::Select(id) => …, _ => {} });
//! ```
use std::rc::Rc;
use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, ScrollEvent, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, TouchPhase, Window, canvas, div,
    prelude::FluentBuilder as _, px,
    component::{
        Sizable as _,
        input::{Input, InputEvent, InputState},
        menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
};

use crate::overlay::{Button, Dialog, Overlays};
use crate::{theme, ui};

#[derive(Clone, Debug, PartialEq)]
pub struct SpaceInfo { pub id: SharedString, pub name: SharedString }

/// Where a dropped item goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Before this node, in its parent.
    Before(SharedString),
    /// At the end of this group.
    Into(SharedString),
    /// At the end of this space's top level (dropped on its dot).
    Space(SharedString),
}

/// What a node accepts when something is dropped on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropMode {
    Before,
    Into,
    /// A group that takes both: a drop on its header goes into it, a drop on the thin band along its top edge goes
    /// before it (so folders can be reordered, not only filled).
    BeforeOrInto,
}

/// One row of the tree: a group (`children: Some`) or a leaf. Group and leaf ids are separate namespaces; ids are
/// unique within their kind and space.
#[derive(Clone, Debug)]
pub struct Node {
    pub id: SharedString,
    /// The drag preview's text.
    pub label: SharedString,
    /// What the filter matches, together with the node's ancestors' `search`.
    pub search: String,
    pub children: Option<Vec<Node>>,
    pub collapsed: bool,
    pub draggable: bool,
    pub drop: Option<DropMode>,
}

impl Node {
    pub fn leaf(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self { id: id.into(), search: label.to_string(), label, children: None, collapsed: false, draggable: false, drop: None }
    }
    pub fn group(id: impl Into<SharedString>, label: impl Into<SharedString>, children: Vec<Node>) -> Self {
        Self { children: Some(children), ..Self::leaf(id, label) }
    }
    pub fn search(mut self, s: impl Into<String>) -> Self { self.search = s.into(); self }
    pub fn collapsed(mut self, c: bool) -> Self { self.collapsed = c; self }
    pub fn draggable(mut self, d: bool) -> Self { self.draggable = d; self }
    pub fn drop(mut self, m: DropMode) -> Self { self.drop = Some(m); self }
    pub fn is_group(&self) -> bool { self.children.is_some() }
}

/// What the delegate draws one row from.
pub struct Row<'a> {
    pub node: &'a Node,
    pub space: &'a SpaceInfo,
    /// 0 at the top level.
    pub depth: usize,
    /// A leaf the delegate reports as selected.
    pub selected: bool,
    /// A group shows its children (it isn't collapsed, or the filter is on).
    pub expanded: bool,
    /// A leaf's position among the page's shown leaves (for "⌥⌘1" hints).
    pub index: usize,
    /// The page is the current space's (not its neighbour sliding in).
    pub current: bool,
    /// The inline rename field: draw it in place of the title.
    pub editor: Option<AnyElement>,
}

pub trait SidebarDelegate: 'static {
    fn spaces(&self, cx: &App) -> Vec<SpaceInfo>;
    fn current_space(&self, cx: &App) -> usize;
    fn tree(&self, space: &str, cx: &App) -> Vec<Node>;
    fn selected(&self, cx: &App) -> Option<SharedString>;
    /// The row's element. The kit adds click, drag, drop and the context menu to it: don't add an `on_click`.
    fn render_row(&self, row: Row, window: &mut Window, cx: &mut App) -> Stateful<Div>;
    fn context_menu(&self, _node: &Node, _space: &SpaceInfo, menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>) -> PopupMenu { menu }
    /// The footer's left end (e.g. an "Open…" button).
    fn footer_leading(&self, _window: &mut Window, _cx: &mut App) -> Option<AnyElement> { None }
    /// Beside the space's name at the top of its page (e.g. a "New…" menu). With one, the
    /// name shows even when there is only one space.
    fn title_trailing(&self, _space: &SpaceInfo, _window: &mut Window, _cx: &mut App) -> Option<AnyElement> { None }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SidebarEvent {
    /// A leaf was clicked (or reached with ↑↓). The app selects it and reports it through `selected`.
    Select(SharedString),
    /// A group's header was clicked (or ←→ on its row): flip its `collapsed`.
    Toggle(SharedString),
    Move { id: SharedString, to: Target },
    /// An inline rename was committed (Return, or focus leaving the field). Never empty.
    Rename { id: SharedString, name: String },
    /// ⌫ on the selected leaf: ask, then delete.
    Delete(SharedString),
    SwitchSpace(SharedString),
    NewSpace,
    RenameSpace { id: SharedString, name: String },
    DeleteSpace(SharedString),
}

pub struct SidebarOptions {
    pub filter_placeholder: SharedString,
    pub empty_text: SharedString,
    pub no_match_text: SharedString,
    /// The Delete Space dialog's message: what happens to the space's contents.
    pub delete_space_message: SharedString,
    /// ↑↓ ←→ ⌫ and Return-to-rename in the tree, which takes focus on a click.
    pub keyboard: bool,
    pub width: f32,
    pub min_width: f32,
    pub max_width: f32,
}

impl Default for SidebarOptions {
    fn default() -> Self {
        Self { filter_placeholder: "Filter".into(), empty_text: "Nothing here".into(), no_match_text: "No matches".into(),
               delete_space_message: "Its contents move to the neighbouring space.".into(), keyboard: true,
               width: 260., min_width: 200., max_width: 360. }
    }
}

/// A node being dragged: onto a node (reorder, or into a group) or a space dot (move there).
#[derive(Clone)]
pub struct Dragged { pub space: SharedString, pub id: SharedString, pub label: SharedString, pub group: bool }

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px_2().py_1().rounded(px(6.)).bg(theme::raised()).border_1().border_color(theme::border_strong())
            .text_color(theme::text()).text_size(theme::ui_size()).child(self.label.clone())
    }
}

/// A two-finger swipe in progress. The first 4 pt decide its axis; vertical ones are left to the list.
struct Swipe { moved: (f32, f32), horizontal: Option<bool>, offset: f32, last: (Instant, f32), velocity: f32 }

/// A slide between pages after a swipe or a dot click: the pages sit side by side and spring from `from` to 0.
struct Slide { id: u64, from: f32, old: usize, step: isize }

const RUBBER: f32 = 0.35;
const FLICK: f32 = 0.6; // pages per second
const SLIDE: Duration = Duration::from_millis(260);

pub struct Sidebar<D: SidebarDelegate> {
    pub delegate: Rc<D>,
    pub options: SidebarOptions,
    overlays: Entity<Overlays>,
    filter: Entity<InputState>,
    focus: FocusHandle,
    renaming: Option<(SharedString, Entity<InputState>)>,
    swipe: Option<Swipe>,
    slide: Option<Slide>,
    slide_timer: Option<Task<()>>,
    next_slide: u64,
    page_width: Rc<Cell<f32>>,
    /// The shown space, to slide when a dot click (or a jump) changes it; `settling`: a swipe did.
    last_space: usize,
    settling: bool,
    open: bool,
    /// Sliding open (true) or shut, keyed so a toggle mid-slide restarts it; cleared once it ends.
    open_slide: Option<(u64, bool)>,
    open_timer: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl<D: SidebarDelegate> EventEmitter<SidebarEvent> for Sidebar<D> {}

impl<D: SidebarDelegate> Sidebar<D> {
    pub fn new(delegate: D, overlays: Entity<Overlays>, options: SidebarOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(options.filter_placeholder.clone()));
        let subs = vec![cx.subscribe(&filter, |_, _, e: &InputEvent, cx| if matches!(e, InputEvent::Change) { cx.notify() })];
        let last_space = delegate.current_space(cx);
        Self { delegate: Rc::new(delegate), options, overlays, filter, focus: cx.focus_handle(), renaming: None, swipe: None, slide: None,
               slide_timer: None, next_slide: 0, page_width: Default::default(), last_space, settling: false, open: true,
               open_slide: None, open_timer: None, _subs: subs }
    }

    pub fn filter_text(&self, cx: &App) -> String { self.filter.read(cx).value().to_string() }

    pub fn focus_handle(&self) -> &FocusHandle { &self.focus }

    /// The width it was last drawn at, to remember across launches (and pass back as `SidebarOptions::width`).
    pub fn width(&self) -> f32 { self.page_width.get() }

    /// The current space's leaves the filter shows, in order (what "⌥⌘1…9" pick from).
    pub fn visible_leaves(&self, cx: &App) -> Vec<SharedString> {
        let spaces = self.delegate.spaces(cx);
        let Some(s) = spaces.get(self.delegate.current_space(cx)) else { return vec![] };
        let tokens = tokens(&self.filter_text(cx));
        let mut out = vec![];
        visible(&self.delegate.tree(&s.id, cx), &tokens, "", &mut |n, _, _| if !n.is_group() { out.push(n.id.clone()) });
        out
    }

    // MARK: Open and shut

    pub fn is_open(&self) -> bool { self.open }

    /// Whether it is sliding open or shut right now.
    pub fn is_sliding(&self) -> bool { self.open_slide.is_some() }

    /// Slides the sidebar shut or open (260 ms, ease-out-quint), clipped at its width so its rows don't reflow.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        self.next_slide += 1;
        let id = self.next_slide;
        self.open_slide = Some((id, self.open));
        // Drop the slide once it has played, so nothing stays animated (and the split is resizable again).
        self.open_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLIDE + Duration::from_millis(20)).await;
            this.update(cx, |s, cx| if s.open_slide.is_some_and(|(x, _)| x == id) { s.open_slide = None; cx.notify() }).ok();
        }));
        cx.notify();
    }

    /// The sidebar beside `content`: a resizable split while open, the slide while it opens or shuts, `content`
    /// alone while shut. The view drawing this should observe the sidebar.
    pub fn layout(this: &Entity<Self>, content: AnyElement, cx: &App) -> AnyElement {
        let s = this.read(cx);
        if let Some((id, opening)) = s.open_slide {
            let w = match s.page_width.get() { w if w > 1. => w, _ => s.options.width };
            use gpui_kit::AnimationExt as _;
            let clip = div().flex_none().h_full().overflow_hidden()
                .child(div().w(px(w)).h_full().child(this.clone()))
                .with_animation(("sidebar-slide", id), gpui_kit::Animation::new(SLIDE).with_easing(gpui_kit::ease_out_quint()),
                    move |d, t| d.w(px(w * if opening { t } else { 1. - t })));
            div().flex().size_full().child(clip).child(div().flex_1().min_w_0().h_full().child(content)).into_any_element()
        } else if s.open {
            ui::h_resizable("shell-split")
                .child(ui::resizable_panel().size(px(s.options.width)).size_range(px(s.options.min_width)..px(s.options.max_width)).child(this.clone()))
                .child(ui::resizable_panel().child(content))
                .into_any_element()
        } else {
            content
        }
    }

    // MARK: Rename

    /// Replaces `id`'s title with a field holding `name`, selected. Return or leaving the field commits, Esc cancels.
    pub fn start_rename(&mut self, id: SharedString, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.to_string()));
        // The whole name selected: typing replaces it.
        input.update(cx, |i, cx| { i.focus(window, cx); i.select_all(window, cx) });
        self._subs.push(cx.subscribe(&input, |s, i, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } | InputEvent::Blur => s.end_rename(Some(&i), cx),
            _ => {}
        }));
        self.renaming = Some((id, input));
        cx.notify();
    }

    fn end_rename(&mut self, commit: Option<&Entity<InputState>>, cx: &mut Context<Self>) {
        let Some((id, input)) = self.renaming.take() else { return };
        if commit.is_some_and(|c| c == &input) {
            let name = input.read(cx).value().trim().to_string();
            if !name.is_empty() { cx.emit(SidebarEvent::Rename { id, name }) }
        }
        cx.notify();
    }

    // MARK: Pages

    fn space_index(&self, cx: &App) -> (usize, usize) { (self.delegate.current_space(cx), self.delegate.spaces(cx).len()) }

    /// A dot click or a jump elsewhere changed the space: slide the pages from the old one (a swipe already did).
    fn follow_space(&mut self, cx: &mut Context<Self>) {
        let ix = self.delegate.current_space(cx);
        if ix == self.last_space { return }
        let old = std::mem::replace(&mut self.last_space, ix);
        if std::mem::take(&mut self.settling) { return }
        let step = ix as isize - old as isize;
        self.start_slide(old, step, step as f32 * self.page_width.get(), cx);
    }

    /// One space's page: its name (with more than one space) over its tree.
    fn page(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let spaces = self.delegate.spaces(cx);
        let Some(space) = spaces.get(ix).cloned() else { return div() };
        let filter = self.filter_text(cx);
        let tokens = tokens(&filter);
        let filtering = !tokens.is_empty();
        let current = ix == self.delegate.current_space(cx);
        let multi = spaces.len() > 1;
        let tree = self.delegate.tree(&space.id, cx);
        let selected = self.delegate.selected(cx);
        let mut n = 0;
        let items = self.nodes(&tree, &space, 0, &[], &tokens, "", &selected, current, &mut n, window, cx);
        let me = cx.entity();
        let (sid, sname) = (space.id.clone(), space.name.clone());
        let trailing = self.delegate.title_trailing(&space, window, cx);
        div().absolute().top_0().bottom_0().w_full().flex().flex_col()
            .when(multi || trailing.is_some(), |d| d.child(div().id(SharedString::from(format!("space-title-{}", space.id)))
                .flex().items_center().gap_1().pl_4().pr_2().pt_1().pb_1()
                // The weight goes on the text only: the context menu inherits the element's text style.
                .child(div().flex_1().min_w_0().text_size(px(15.)).font_weight(FontWeight::BOLD).truncate().child(space.name.clone()))
                .children(trailing)
                .context_menu(move |m, _, _| space_menu(m, &me, &sid, &sname, multi))))
            .child(div().id(SharedString::from(format!("sidebar-list-{}", space.id))).test_support().flex().flex_col().flex_1().min_h_0()
                .overflow_y_scroll().restrict_scroll_to_axis().px_2().pt_1()
                .when(self.options.keyboard, |d| d.track_focus(&self.focus).on_key_down(cx.listener(|s, e, w, cx| s.key_down(e, w, cx))))
                .children(items)
                .when(tree.is_empty(), |d| d.child(div().px_3().py_2().text_color(theme::text_faint()).child(self.options.empty_text.clone())))
                .when(filtering && n == 0 && !tree.is_empty(), |d| d.child(div().px_3().py_2().text_color(theme::text_faint()).child(self.options.no_match_text.clone()))))
    }

    /// `nodes` as elements: groups wrap their header and children; while filtering, groups without a matching leaf
    /// are left out and the rest are open.
    #[allow(clippy::too_many_arguments)]
    fn nodes(&mut self, nodes: &[Node], space: &SpaceInfo, depth: usize, ancestors: &[SharedString], tokens: &[String], hay: &str,
             selected: &Option<SharedString>, current: bool, n: &mut usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let filtering = !tokens.is_empty();
        let mut out = vec![];
        for node in nodes {
            let hay = format!("{hay} {}", node.search);
            match &node.children {
                Some(children) => {
                    if filtering && !has_match(children, tokens, &hay) { continue }
                    let expanded = filtering || !node.collapsed;
                    let header = self.row(node, space, depth, ancestors, false, expanded, *n, current, window, cx);
                    let mut g = div().flex().flex_col().gap_px().when(depth == 0, |d| d.pb_2()).child(header);
                    if expanded {
                        let mut anc = ancestors.to_vec();
                        anc.push(node.id.clone());
                        g = g.children(self.nodes(children, space, depth + 1, &anc, tokens, &hay, selected, current, n, window, cx));
                    }
                    out.push(g.into_any_element());
                }
                None => {
                    if !matches(tokens, &hay) { continue }
                    let sel = selected.as_ref() == Some(&node.id);
                    out.push(self.row(node, space, depth, ancestors, sel, false, *n, current, window, cx));
                    *n += 1;
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, node: &Node, space: &SpaceInfo, depth: usize, ancestors: &[SharedString], selected: bool, expanded: bool,
           index: usize, current: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let editor = self.renaming.as_ref().filter(|(id, _)| id == &node.id)
            .map(|(_, i)| Input::new(i).small().into_any_element());
        let row = Row { node, space, depth, selected, expanded, index, current, editor };
        // Observed (no-op outside gpui-kit's test-support) so UI tests can find, click and drag rows by id.
        let el = self.delegate.render_row(row, window, cx).test_support();
        let me = cx.entity();
        let (id, group, keyboard) = (node.id.clone(), node.is_group(), self.options.keyboard);
        let focus = self.focus.clone();
        let el = el.on_click(cx.listener(move |s, e: &gpui_kit::ClickEvent, w, cx| {
            if keyboard { w.focus(&focus, cx) }
            if group { cx.emit(SidebarEvent::Toggle(id.clone())) }
            else if keyboard && e.click_count() == 2 { s.rename_selected(w, cx) }
            else { cx.emit(SidebarEvent::Select(id.clone())) }
        }));
        let el = if node.draggable {
            let d = Dragged { space: space.id.clone(), id: node.id.clone(), label: node.label.clone(), group };
            el.on_drag(d, |d, _, _, cx| cx.new(|_| d.clone()))
        } else { el };
        // Same space, not onto itself, and a group never into its own subtree.
        let (sp, nid, mut chain) = (space.id.clone(), node.id.clone(), ancestors.to_vec());
        if group { chain.push(node.id.clone()) }
        let accepts = move |v: &dyn std::any::Any| v.downcast_ref::<Dragged>()
            .is_some_and(|d| d.space == sp && !(d.group && chain.contains(&d.id)) && !(d.group == group && d.id == nid));
        let el = match node.drop {
            Some(mode) => {
                let into = mode != DropMode::Before;
                let target = if into { Target::Into(node.id.clone()) } else { Target::Before(node.id.clone()) };
                let (me, accepts) = (me.clone(), accepts.clone());
                el.drag_over::<Dragged>(move |s, _, _, _| if into { s.bg(theme::selected()) } else { s.border_t_2().border_color(theme::blue()) })
                    .can_drop(move |v, _, _| accepts(v))
                    .on_drop(move |d: &Dragged, _, cx| me.update(cx, |_, cx| cx.emit(SidebarEvent::Move { id: d.id.clone(), to: target.clone() })))
            }
            None => el,
        };
        let (node2, space2, delegate) = (node.clone(), space.clone(), self.delegate.clone());
        let el = el.context_menu(move |menu, w, cx| delegate.context_menu(&node2, &space2, menu, w, cx));
        // The "before" band of a BeforeOrInto group: only there while something is dragged, so it never takes a click
        // meant for the header. It occludes the header under it, so a drop lands on one of the two, not both.
        if node.drop == Some(DropMode::BeforeOrInto) && cx.has_active_drag() {
            let target = Target::Before(node.id.clone());
            return div().relative().child(el)
                .child(div().id(SharedString::from(format!("before-{}", node.id))).test_support().absolute().top(px(-3.)).left_0().right_0().h(px(9.)).occlude()
                    .drag_over::<Dragged>(|s, _, _, _| s.border_t_2().border_color(theme::blue()))
                    .can_drop(move |v, _, _| accepts(v))
                    .on_drop(move |d: &Dragged, _, cx| me.update(cx, |_, cx| cx.emit(SidebarEvent::Move { id: d.id.clone(), to: target.clone() }))))
                .into_any_element();
        }
        el.into_any_element()
    }

    fn sidebar_footer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let spaces = self.delegate.spaces(cx);
        let current = spaces.get(self.delegate.current_space(cx)).map(|s| s.id.clone()).unwrap_or_default();
        let multi = spaces.len() > 1;
        let me = cx.entity();
        let leading = self.delegate.footer_leading(window, cx);
        div().flex().flex_col().gap_2().p_2().flex_none().border_t_1().border_color(theme::border())
            .child(div().flex().items_center().gap_2().h(px(30.)).px_2p5().rounded(theme::radius_row()).bg(theme::raised())
                .child(ui::icon("search").size(px(13.)).text_color(theme::text_faint()))
                .child(div().flex_1().child(Input::new(&self.filter).appearance(false).small().cleanable(true))))
            .child(div().flex().items_center().gap_1()
                .children(leading)
                .child(div().flex_1().flex().justify_center().gap_1().children(spaces.into_iter().map(|s| {
                    let on = s.id == current;
                    let (me1, me2, me3, cur) = (me.clone(), me.clone(), me.clone(), current.clone());
                    let (id, id2, id3, name, name2) = (s.id.clone(), s.id.clone(), s.id.clone(), s.name.clone(), s.name.clone());
                    div().id(SharedString::from(format!("space-{}", s.id))).test_support().p_1().rounded(px(4.)).cursor_pointer()
                        .tooltip(move |win, cx| Tooltip::new(name.clone()).build(win, cx))
                        .on_click(move |_, _, cx| me1.update(cx, |_, cx| cx.emit(SidebarEvent::SwitchSpace(id.clone()))))
                        // Drop a node here to move it to that space (onto its own dot: to the end).
                        .drag_over::<Dragged>(|s, _, _, _| s.bg(theme::selected()))
                        .can_drop(move |v, _, _| v.downcast_ref::<Dragged>().is_some_and(|d| d.space == cur))
                        .on_drop(move |d: &Dragged, _, cx| me2.update(cx, |_, cx| cx.emit(SidebarEvent::Move { id: d.id.clone(), to: Target::Space(id2.clone()) })))
                        .child(div().size(px(7.)).rounded_full().border_1()
                            .map(|d| if on { d.bg(theme::text()).border_color(theme::text()) } else { d.border_color(theme::text_faint()) }))
                        .context_menu(move |m, _, _| space_menu(m, &me3, &id3, &name2, multi))
                })))
                .child(ui::icon_button("new-space", "plus").tooltip(|w, cx| Tooltip::new("New Space").build(w, cx))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::NewSpace)))))
            .into_any_element()
    }

    // MARK: Keyboard

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            if e.keystroke.key == "escape" { self.end_rename(None, cx); cx.stop_propagation() }
            return
        }
        if e.keystroke.modifiers.modified() { return }
        let leaves = self.visible_leaves(cx);
        let sel = self.delegate.selected(cx);
        let at = sel.as_ref().and_then(|s| leaves.iter().position(|l| l == s));
        match e.keystroke.key.as_str() {
            "up" | "down" => {
                let next = match (at, e.keystroke.key.as_str()) {
                    (Some(i), "up") => i.saturating_sub(1),
                    (Some(i), _) => (i + 1).min(leaves.len().saturating_sub(1)),
                    (None, _) => 0,
                };
                if let Some(id) = leaves.get(next) { cx.emit(SidebarEvent::Select(id.clone())) }
            }
            "enter" => self.rename_selected(window, cx),
            "backspace" | "delete" => if let Some(s) = sel.filter(|_| at.is_some()) { cx.emit(SidebarEvent::Delete(s)) },
            _ => return,
        }
        cx.stop_propagation();
    }

    fn rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.delegate.selected(cx) else { return };
        let spaces = self.delegate.spaces(cx);
        let Some(space) = spaces.get(self.delegate.current_space(cx)) else { return };
        let mut label = None;
        visible(&self.delegate.tree(&space.id, cx), &[], "", &mut |n, _, _| if !n.is_group() && n.id == sel { label = Some(n.label.clone()) });
        if let Some(l) = label { self.start_rename(sel, &l, window, cx) }
    }

    // MARK: Swipe

    /// Trackpad only (mouse wheels have no precise deltas and always scroll the list). Pages follow the fingers,
    /// rubber-banded past the ends; on release they go to the nearest space, or the next one for a flick.
    fn on_swipe(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        if !e.delta.precise() { return }
        let d = e.delta.pixel_delta(px(16.));
        let (dx, dy) = (d.x.as_f32(), d.y.as_f32());
        match e.touch_phase {
            TouchPhase::Started => self.swipe = Some(Swipe { moved: (0., 0.), horizontal: None, offset: 0., last: (Instant::now(), 0.), velocity: 0. }),
            TouchPhase::Moved => {
                let (index, count) = self.space_index(cx);
                // Momentum after the fingers lift comes with no gesture: it belongs to the list.
                let Some(s) = self.swipe.as_mut() else { return };
                if s.horizontal.is_none() {
                    s.moved.0 += dx; s.moved.1 += dy;
                    if s.moved.0.abs().max(s.moved.1.abs()) < 4. { return }
                    s.horizontal = Some(s.moved.0.abs() > s.moved.1.abs() && count > 1);
                    if s.horizontal != Some(true) { return }
                    s.offset = s.moved.0;
                } else if s.horizontal == Some(true) {
                    let past_end = (s.offset > 0. && index == 0) || (s.offset < 0. && index + 1 >= count);
                    s.offset += if past_end { dx * RUBBER } else { dx };
                } else { return }
                let now = Instant::now();
                let dt = now.duration_since(s.last.0).as_secs_f32();
                if dt > 0.005 { s.velocity = (s.offset - s.last.1) / dt; s.last = (now, s.offset) }
                self.slide = None;
                cx.notify();
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                let Some(s) = self.swipe.take() else { return };
                if s.horizontal != Some(true) { return }
                let w = self.page_width.get().max(1.);
                let step = swipe_step(s.offset, s.velocity, w);
                let (index, count) = self.space_index(cx);
                let (index, count) = (index as isize, count as isize);
                let step = (index + step).clamp(0, count - 1) - index;
                // The new page springs from where it sits now.
                self.start_slide(index as usize, step, s.offset + step as f32 * w, cx);
                if step != 0 {
                    self.settling = true;
                    if let Some(sp) = self.delegate.spaces(cx).get((index + step) as usize) { cx.emit(SidebarEvent::SwitchSpace(sp.id.clone())) }
                }
                cx.notify();
            }
        }
    }

    /// The pages spring to rest; the old one is dropped once they settle (~0.3 s), so nothing stays laid out.
    fn start_slide(&mut self, old: usize, step: isize, from: f32, cx: &mut Context<Self>) {
        if from.abs() < 0.5 { self.slide = None; return }
        self.next_slide += 1;
        let id = self.next_slide;
        self.slide = Some(Slide { id, from, old, step });
        self.slide_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(450)).await;
            this.update(cx, |s, cx| if s.slide.as_ref().is_some_and(|x| x.id == id) { s.slide = None; cx.notify() }).ok();
        }));
    }

    // MARK: Space dialogs

    fn ask_rename_space(&mut self, id: SharedString, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Name").default_value(name.to_string()));
        input.update(cx, |i, cx| i.focus(window, cx));
        let (me, inp) = (cx.entity().downgrade(), input.clone());
        let d = Dialog::new("Rename Space").input(input).button(Button::cancel("Cancel")).cancel_button()
            .button(Button::tinted("modal-rename", "Rename", theme::blue(), move |_, cx| {
                // Empty or whitespace-only names are ignored.
                let name = inp.read(cx).value().trim().to_string();
                if !name.is_empty() { me.update(cx, |_, cx| cx.emit(SidebarEvent::RenameSpace { id: id.clone(), name })).ok(); }
            })).default_button();
        self.overlays.update(cx, |o, cx| o.open(d, cx));
    }

    fn ask_delete_space(&mut self, id: SharedString, name: SharedString, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let d = Dialog::new(format!("Delete space “{name}”?")).message(self.options.delete_space_message.clone())
            .button(Button::cancel("Cancel")).cancel_button()
            .button(Button::tinted("modal-delete", "Delete", theme::red(), move |_, cx| {
                me.update(cx, |_, cx| cx.emit(SidebarEvent::DeleteSpace(id.clone()))).ok();
            }));
        self.overlays.update(cx, |o, cx| o.open(d, cx));
    }
}

impl<D: SidebarDelegate> Render for Sidebar<D> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_space(cx);
        let (index, count) = self.space_index(cx);
        let w = self.page_width.get().max(1.);
        let width = self.page_width.clone();
        // At rest only the shown space is laid out; its neighbour joins for a swipe or a slide.
        let pages: AnyElement = if let Some(off) = self.swipe.as_ref().filter(|s| s.horizontal == Some(true) && s.offset != 0.).map(|s| s.offset) {
            let n = if off < 0. { index as isize + 1 } else { index as isize - 1 };
            let mut d = div().relative().size_full().child(self.page(index, window, cx).left(px(off)));
            if n >= 0 && (n as usize) < count { d = d.child(self.page(n as usize, window, cx).left(px(off + (n - index as isize) as f32 * w))) }
            d.into_any_element()
        } else if let Some(sl) = &self.slide {
            let (id, from, old, step) = (sl.id, sl.from, sl.old, sl.step);
            let mut inner = div().relative().size_full().child(self.page(index, window, cx));
            if old < count && old != index { inner = inner.child(self.page(old, window, cx).left(px(-(step as f32) * w))) }
            use gpui_kit::AnimationExt as _;
            div().relative().size_full().child(inner.with_spring(("pager", id),
                gpui_kit::SpringAnimation::new(gpui_kit::SpringConfig::new(500., 44.7, 1.)).to(0f32).from(from),
                |d, x| d.left(px(x)))).into_any_element()
        } else {
            div().relative().size_full().child(self.page(index, window, cx)).into_any_element()
        };
        div().flex().flex_col().size_full().bg(theme::sidebar())
            .child(div().id("pager").relative().flex_1().min_h_0().overflow_hidden()
                .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| s.on_swipe(e, cx)))
                .child(canvas(move |b, _, _| width.set(b.size.width.as_f32()), |_, _, _, _| {}).absolute().size_full())
                .child(pages))
            .child(self.sidebar_footer(window, cx))
    }
}

fn space_menu<D: SidebarDelegate>(menu: PopupMenu, me: &Entity<Sidebar<D>>, id: &SharedString, name: &SharedString, multi: bool) -> PopupMenu {
    let (m1, m2, i1, i2, n1, n2) = (me.clone(), me.clone(), id.clone(), id.clone(), name.clone(), name.clone());
    menu.item(PopupMenuItem::new("Rename…").on_click(move |_, w, cx| m1.update(cx, |s, cx| s.ask_rename_space(i1.clone(), n1.clone(), w, cx))))
        .item(PopupMenuItem::new("Delete…").disabled(!multi).on_click(move |_, _, cx| m2.update(cx, |s, cx| s.ask_delete_space(i2.clone(), n2.clone(), cx))))
}

fn tokens(filter: &str) -> Vec<String> { filter.to_lowercase().split(' ').filter(|t| !t.is_empty()).map(str::to_string).collect() }

/// Every token is in `hay` (the node's and its ancestors' search text).
fn matches(tokens: &[String], hay: &str) -> bool {
    let hay = hay.to_lowercase();
    tokens.iter().all(|t| hay.contains(t.as_str()))
}

fn has_match(nodes: &[Node], tokens: &[String], hay: &str) -> bool {
    nodes.iter().any(|n| {
        let hay = format!("{hay} {}", n.search);
        match &n.children { Some(c) => has_match(c, tokens, &hay), None => matches(tokens, &hay) }
    })
}

/// Walks the nodes the sidebar shows, in order: `f(node, depth, expanded)`.
fn visible(nodes: &[Node], tokens: &[String], hay: &str, f: &mut dyn FnMut(&Node, usize, bool)) {
    fn go(nodes: &[Node], tokens: &[String], hay: &str, depth: usize, f: &mut dyn FnMut(&Node, usize, bool)) {
        let filtering = !tokens.is_empty();
        for n in nodes {
            let hay = format!("{hay} {}", n.search);
            match &n.children {
                Some(c) => {
                    if filtering && !has_match(c, tokens, &hay) { continue }
                    let open = filtering || !n.collapsed;
                    f(n, depth, open);
                    if open { go(c, tokens, &hay, depth + 1, f) }
                }
                None => if matches(tokens, &hay) { f(n, depth, false) },
            }
        }
    }
    go(nodes, tokens, hay, 0, f)
}

/// Where released pages go: the next space for a flick faster than 0.6 pages/s, else the nearest. Fingers moving
/// left (negative offset) go to the next space.
fn swipe_step(offset: f32, velocity: f32, width: f32) -> isize {
    let pages_per_s = -velocity / width;
    if pages_per_s.abs() > FLICK { pages_per_s.signum() as isize } else { (-offset / width).round() as isize }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn released_pages_go_to_the_nearest_space_or_follow_a_flick() {
        assert_eq!(swipe_step(-40., 0., 250.), 0);    // a short drag springs back
        assert_eq!(swipe_step(-140., 0., 250.), 1);   // past half a page: next space
        assert_eq!(swipe_step(140., 0., 250.), -1);
        assert_eq!(swipe_step(-30., -400., 250.), 1); // 1.6 pages/s flick left
        assert_eq!(swipe_step(30., 400., 250.), -1);
        assert_eq!(swipe_step(-30., -100., 250.), 0); // 0.4 pages/s is no flick
    }

    fn tree() -> Vec<Node> {
        vec![
            Node::group("users", "Users", vec![
                Node::leaf("get", "get-user").search("get-user /users/1"),
                Node::group("admin", "Admin", vec![Node::leaf("ban", "ban-user")]).collapsed(true),
            ]),
            Node::leaf("ping", "ping"),
        ]
    }

    fn shown(filter: &str) -> Vec<(String, usize)> {
        let mut v = vec![];
        visible(&tree(), &tokens(filter), "", &mut |n, d, _| v.push((n.id.to_string(), d)));
        v
    }

    #[test]
    fn nested_groups_collapse_and_the_filter_opens_them() {
        assert_eq!(shown(""), [("users".into(), 0), ("get".into(), 1), ("admin".into(), 1), ("ping".into(), 0)]);
        // A match inside a collapsed group shows it, with its ancestors; groups without one are left out.
        assert_eq!(shown("ban"), [("users".into(), 0), ("admin".into(), 1), ("ban".into(), 2)]);
        // A group's own text matches its leaves ("users" finds both), and every token must match.
        assert_eq!(shown("admin ban").len(), 3);
        assert_eq!(shown("/users/1"), [("users".into(), 0), ("get".into(), 1)]);
        assert!(shown("nothing").is_empty());
    }
}
