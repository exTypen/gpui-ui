//! The ⌘K palette: a dimmed backdrop, a card near the top with the query field, the matches and a key hint footer.
//! ↑↓ move, Return opens, Esc or a click outside closes. The delegate matches and draws; the switcher emits
//! `DismissEvent` when it should go (the owner drops it and refocuses).
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, DismissEvent, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Subscription, UniformListScrollHandle, Window, div, px, uniform_list,
    component::input::{Input, InputEvent, InputState},
};

use crate::{theme, ui};

/// The palette's frame; keys and matching stay with the caller. `on_dismiss` runs on a click outside the card.
pub fn palette(input: impl IntoElement, results: impl IntoElement, footer: Option<AnyElement>,
               on_dismiss: impl Fn(&mut Window, &mut App) + 'static) -> Div {
    div().absolute().inset_0().flex().flex_col().items_center().pt(px(90.)).bg(gpui_kit::hsla(0., 0., 0., 0.35))
        .on_mouse_down(MouseButton::Left, move |_, w, cx| on_dismiss(w, cx))
        .child(
            div().w(px(600.)).h(px(380.)).flex().flex_col().overflow_hidden()
                .bg(theme::sidebar()).border_1().border_color(theme::border_strong()).rounded(theme::radius_card()).shadow_lg()
                // Clicks inside don't dismiss.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().flex().items_center().gap_2().px_3().h(px(46.)).flex_none()
                    .child(ui::icon("search").size(px(16.)))
                    .child(div().flex_1().child(input)))
                .child(ui::divider())
                .child(div().flex_1().min_h_0().p_1p5().child(results))
                .children(footer.map(|f| div().flex().items_center().gap_3().px_3().h(px(28.)).flex_none()
                    .border_t_1().border_color(theme::border()).text_size(px(11.)).text_color(theme::text_faint()).child(f))),
        )
}

pub trait SwitcherDelegate: 'static {
    type Item: Clone + 'static;
    fn placeholder(&self) -> SharedString;
    /// The matches for `query`, best first.
    fn items(&self, query: &str, cx: &App) -> Vec<Self::Item>;
    /// Where the highlight starts on open (e.g. the second item, so ⌘K ↩ goes back to the previous one).
    fn initial_index(&self, _items: &[Self::Item], _cx: &App) -> usize { 0 }
    /// One match, full width. The switcher adds the click.
    fn render_item(&self, item: &Self::Item, index: usize, selected: bool, cx: &App) -> Stateful<Div>;
    /// Open `item`; the switcher then dismisses itself.
    fn confirm(&mut self, item: Self::Item, cx: &mut App);
}

pub struct Switcher<D: SwitcherDelegate> {
    pub delegate: D,
    input: Entity<InputState>,
    items: Vec<D::Item>,
    index: usize,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl<D: SwitcherDelegate> EventEmitter<DismissEvent> for Switcher<D> {}

impl<D: SwitcherDelegate> Switcher<D> {
    pub fn new(delegate: D, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(delegate.placeholder()));
        input.update(cx, |i, cx| i.focus(window, cx));
        let subs = vec![cx.subscribe(&input, |this, _, e: &InputEvent, cx| match e {
            InputEvent::Change => { this.index = 0; cx.notify() }
            InputEvent::PressEnter { .. } => this.open_selected(cx),
            _ => {}
        })];
        let items = delegate.items("", cx);
        let index = delegate.initial_index(&items, cx);
        Self { delegate, input, items, index, scroll: UniformListScrollHandle::new(), _subs: subs }
    }

    fn refresh(&mut self, cx: &App) { self.items = self.delegate.items(&self.input.read(cx).value(), cx) }

    fn step(&mut self, d: isize, cx: &mut Context<Self>) {
        self.refresh(cx);
        let n = self.items.len();
        if n == 0 { return }
        self.index = (self.index as isize + d).clamp(0, n as isize - 1) as usize;
        self.scroll.scroll_to_item(self.index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        if let Some(item) = self.items.get(self.index).cloned() { self.open(item, cx) }
    }

    fn open(&mut self, item: D::Item, cx: &mut Context<Self>) {
        self.delegate.confirm(item, cx);
        cx.emit(DismissEvent);
    }
}

impl<D: SwitcherDelegate> Render for Switcher<D> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Matches follow the app's state (a status that changed), not only the query.
        self.refresh(cx);
        let me = cx.entity();
        let list = uniform_list("switcher", self.items.len(), move |range, _, cx| {
            let s = me.read(cx);
            range.map(|i| {
                let item = s.items[i].clone();
                let me = me.clone();
                div().w_full().child(s.delegate.render_item(&item, i, i == s.index, cx).w_full()
                    .on_click(move |_, _, cx| me.update(cx, |s, cx| s.open(item.clone(), cx))))
                    .into_any_element()
            }).collect::<Vec<AnyElement>>()
        }).size_full().track_scroll(&self.scroll);
        let me = cx.entity();
        div().absolute().inset_0()
            .capture_key_down(cx.listener(|s, e: &gpui_kit::KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "up" => s.step(-1, cx),
                    "down" => s.step(1, cx),
                    "escape" => cx.emit(DismissEvent),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(palette(
                Input::new(&self.input).appearance(false),
                list,
                Some(div().flex().gap_3().child("↑↓ to move").child("↩ to open").child("esc to close").into_any_element()),
                move |_, cx| me.update(cx, |_, cx| cx.emit(DismissEvent)),
            ))
    }
}
