//! What goes over the window: alerts and confirmation dialogs, one sheet (a full-window view such as a form), and a
//! toast with an optional Undo.
//!
//! An `Overlays` entity holds them; the app's root view draws them where it wants them in its stacking order
//! (`toast_layer`, `sheet`, `dialog_layer`), routes keys through `key_handler`, and refocuses its shown view on
//! `OverlayEvent::Closed`. What it gets for free:
//! - Return presses a dialog's default button and Esc its cancel button, like a macOS alert, from wherever focus is
//!   (nothing inside a dialog has focus, so the keys are caught at the root).
//! - A dialog or sheet scrim swallows the mouse: nothing under it reacts to clicks, hovers or scrolls.
//! - A toast leaves after six seconds on one timer, with no animation, so nothing redraws while it shows.
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{
    AnyElement, AnyView, App, Context, Div, Entity, EventEmitter, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    Window, div, prelude::FluentBuilder as _, px,
    component::input::{Input, InputState},
};

use crate::{theme, ui};

pub type Callback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Wraps `f` as a `Callback`.
pub fn callback(f: impl Fn(&mut Window, &mut App) + 'static) -> Callback { Rc::new(f) }

/// The dimmed full-window layer a dialog or sheet sits on, centring its child. It blocks the mouse.
pub fn scrim() -> Div {
    div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(theme::backdrop())
}

/// A dialog's card: 420 wide, raised, padded; children stack with a gap.
pub fn dialog_card() -> Div {
    ui::card().w(px(420.)).p_4().gap_3().bg(theme::raised())
}

/// A dialog button: an outlined pill, or one tinted with `color` (the primary or destructive action).
pub struct Button { pub id: SharedString, pub label: SharedString, pub color: Option<Hsla>, pub on_press: Option<Callback> }

impl Button {
    /// Closes the dialog and does nothing else.
    pub fn cancel(label: impl Into<SharedString>) -> Self { Self { id: "dialog-cancel".into(), label: label.into(), color: None, on_press: None } }
    pub fn plain(id: impl Into<SharedString>, label: impl Into<SharedString>, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { id: id.into(), label: label.into(), color: None, on_press: Some(Rc::new(f)) }
    }
    pub fn tinted(id: impl Into<SharedString>, label: impl Into<SharedString>, color: Hsla, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self { id: id.into(), label: label.into(), color: Some(color), on_press: Some(Rc::new(f)) }
    }
}

/// A title, an optional message and text field, and buttons on the right. A button closes the dialog, then runs.
pub struct Dialog {
    /// Lets the app find, replace or close a dialog it opened (`Overlays::close_key`).
    pub key: Option<SharedString>,
    pub title: SharedString,
    pub message: Option<SharedString>,
    /// Long messages (a git error) scroll inside the card instead of growing it.
    pub scroll_message: bool,
    pub input: Option<Entity<InputState>>,
    /// More under the text field (a picker), drawn afresh with the dialog.
    pub content: Option<Rc<dyn Fn(&App) -> AnyElement>>,
    pub buttons: Vec<Button>,
    /// The button Return presses; `None`: Return goes on to whatever has focus.
    pub default: Option<usize>,
    /// The button Esc presses; `None`: Esc just closes.
    pub cancel: Option<usize>,
}

impl Dialog {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { key: None, title: title.into(), message: None, scroll_message: false, input: None, content: None, buttons: vec![], default: None, cancel: None }
    }
    pub fn key(mut self, k: impl Into<SharedString>) -> Self { self.key = Some(k.into()); self }
    pub fn message(mut self, m: impl Into<SharedString>) -> Self { self.message = Some(m.into()); self }
    pub fn input(mut self, i: Entity<InputState>) -> Self { self.input = Some(i); self }
    pub fn content(mut self, f: impl Fn(&App) -> AnyElement + 'static) -> Self { self.content = Some(Rc::new(f)); self }
    /// Adds a button; `default` / `cancel` make it Return's / Esc's.
    pub fn button(mut self, b: Button) -> Self { self.buttons.push(b); self }
    pub fn default_button(mut self) -> Self { self.default = Some(self.buttons.len() - 1); self }
    pub fn cancel_button(mut self) -> Self { self.cancel = Some(self.buttons.len() - 1); self }

    /// An alert: a title, the (scrolling) message and one OK that Return and Esc both press.
    pub fn alert(title: impl Into<SharedString>, message: impl Into<SharedString>, on_ok: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        let mut d = Self::new(title).message(message).button(Button::tinted("alert-ok", "OK", theme::blue(), on_ok)).default_button().cancel_button();
        d.scroll_message = true;
        d
    }
}

struct Toast { id: u64, icon: SharedString, text: SharedString, undo: Option<Callback> }

/// A dialog or the sheet closed: focus the view that is shown now (the closed one took focus with it).
pub enum OverlayEvent { Closed }

#[derive(Default)]
pub struct Overlays {
    dialogs: Vec<Dialog>,
    sheet: Option<AnyView>,
    toast: Option<Toast>,
    toast_timer: Option<Task<()>>,
    next_toast: u64,
}

impl EventEmitter<OverlayEvent> for Overlays {}

impl Overlays {
    pub fn new() -> Self { Self::default() }

    /// Shows `d` over everything open (a dialog stack: the newest is on top and gets Return and Esc).
    pub fn open(&mut self, d: Dialog, cx: &mut Context<Self>) { self.dialogs.push(d); cx.notify() }

    pub fn alert(&mut self, title: impl Into<SharedString>, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.open(Dialog::alert(title, message, |_, _| {}), cx)
    }

    pub fn has_dialog(&self) -> bool { !self.dialogs.is_empty() }
    pub fn has_key(&self, key: &str) -> bool { self.dialogs.iter().any(|d| d.key.as_deref() == Some(key)) }

    /// The key of the frontmost dialog, if it was given one.
    pub fn top_key(&self) -> Option<&str> { self.dialogs.last().and_then(|d| d.key.as_deref()) }
    pub fn close_top(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.pop().is_some() { cx.emit(OverlayEvent::Closed); cx.notify() }
    }

    /// Closes the dialogs opened with `key`.
    pub fn close_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let n = self.dialogs.len();
        self.dialogs.retain(|d| d.key.as_deref() != Some(key));
        if self.dialogs.len() != n { cx.emit(OverlayEvent::Closed); cx.notify() }
    }

    /// Shows `view` over the window. It draws its own scrim (`scrim()`) and dismisses itself (`dismiss`).
    pub fn present(&mut self, view: AnyView, cx: &mut Context<Self>) { self.sheet = Some(view); cx.notify() }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.sheet.take().is_some() { cx.emit(OverlayEvent::Closed); cx.notify() }
    }

    pub fn sheet(&self) -> Option<AnyView> { self.sheet.clone() }

    /// A capsule at the bottom: `icon`, `text`, "Undo" when `undo` is given, and a close button. Six seconds.
    pub fn show_toast(&mut self, icon: impl Into<SharedString>, text: impl Into<SharedString>, undo: Option<Callback>, cx: &mut Context<Self>) {
        self.next_toast += 1;
        let id = self.next_toast;
        self.toast = Some(Toast { id, icon: icon.into(), text: text.into(), undo });
        self.toast_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            this.update(cx, |s, cx| if s.toast.as_ref().is_some_and(|t| t.id == id) { s.toast = None; cx.notify() }).ok();
        }));
        cx.notify();
    }

    pub fn hide_toast(&mut self, cx: &mut Context<Self>) { self.toast = None; self.toast_timer = None; cx.notify() }

    /// Return / Esc for the top dialog. True when the key was used.
    pub fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = e.keystroke.key.as_str();
        if !matches!(key, "enter" | "escape") || e.keystroke.modifiers.modified() { return false }
        let Some(d) = self.dialogs.last() else { return false };
        let ix = if key == "enter" { match d.default { Some(i) => Some(i), None => return false } } else { d.cancel };
        let f = ix.and_then(|i| d.buttons.get(i)).and_then(|b| b.on_press.clone());
        self.close_top(cx);
        // Deferred on the window, not on this entity: the button's action may show a toast or open a dialog, and
        // run inside an update of `Overlays` that would panic as a re-entrant update.
        if let Some(f) = f { window.defer(cx, move |w, cx| f(w, cx)) }
        true
    }

    /// The toast, bottom centre, or nothing.
    pub fn toast_layer(this: &Entity<Self>, cx: &App) -> Option<AnyElement> {
        let t = this.read(cx).toast.as_ref()?;
        let me = this.clone();
        Some(div().absolute().bottom(px(18.)).left_0().right_0().flex().justify_center().child(
            ui::toast(&t.icon, t.text.clone())
                .when_some(t.undo.clone(), |d, f| d.child(ui::link_button("toast-undo", "Undo").on_click(move |_, w, cx| f(w, cx))))
                .child(div().id("toast-close").cursor_pointer().on_click(move |_, _, cx| me.update(cx, |s, cx| s.hide_toast(cx)))
                    .child(ui::icon("x").size(px(12.)).text_color(theme::text_faint())))).into_any_element())
    }

    /// The open dialogs, oldest first.
    pub fn dialog_layer(this: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        this.read(cx).dialogs.iter().enumerate().map(|(level, d)| {
            let buttons = d.buttons.iter().map(|b| {
                let (me, f) = (this.clone(), b.on_press.clone());
                let press = move |_: &gpui_kit::ClickEvent, w: &mut Window, cx: &mut App| {
                    // The dialog goes first, so a button that opens another dialog keeps it.
                    me.update(cx, |s, cx| if s.dialogs.len() > level { s.dialogs.truncate(level); cx.emit(OverlayEvent::Closed); cx.notify() });
                    if let Some(f) = &f { f(w, cx) }
                };
                match b.color {
                    Some(c) => ui::pill_primary(b.id.clone(), b.label.clone(), c).on_click(press).into_any_element(),
                    None => ui::pill(b.id.clone(), b.label.clone()).on_click(press).into_any_element(),
                }
            }).collect::<Vec<_>>();
            scrim().child(dialog_card()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(d.title.clone()))
                .when_some(d.message.clone(), |c, m| c.child(if d.scroll_message {
                    div().id("alert-text").max_h(px(300.)).overflow_y_scroll().text_size(px(12.)).text_color(theme::text_muted()).child(m).into_any_element()
                } else {
                    div().text_size(px(12.)).text_color(theme::text_muted()).child(m).into_any_element()
                }))
                .when_some(d.input.clone(), |c, i| c.child(div().child(Input::new(&i))))
                .when_some(d.content.clone(), |c, f| c.child(f(cx)))
                .child(div().flex().flex_wrap().justify_end().gap_2().children(buttons)))
                .into_any_element()
        }).collect()
    }
}

/// For the root view's `capture_key_down`: Return and Esc go to the top dialog first.
pub fn key_handler(overlays: &Entity<Overlays>) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    let o = overlays.clone();
    move |e, w, cx| if o.update(cx, |o, cx| o.key_down(e, w, cx)) { cx.stop_propagation() }
}
