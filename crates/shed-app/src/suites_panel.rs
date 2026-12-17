//! The Suites panel, over the right side of the Shed window (Edit Suites…,
//! New Suite…): suites made, renamed, put in order and deleted; their
//! benches put in order, added and taken out. Every change goes to the
//! keeper (`ClientMsg::EditSuite`), which saves it; the panel draws what
//! the tree says.

use gpui::{AnyElement, Context, Entity, EventEmitter, Focusable, MouseButton, MouseDownEvent, PromptLevel, SharedString, Subscription, Window, div, prelude::*, px, svg};
use shed_client::pegboard::BenchStatus;
use shed_model::{Rgb, Suite, SuiteEdit};
use shed_proto::ClientMsg;

use crate::assets::icon;
use crate::line_editor::{EditorEvent, LineEditor};
use crate::menu::{self, Menu, MenuEntry, MenuHost};
use crate::pegboard::PegboardData;
use crate::state::AppState;
use crate::theme::{UiColors, hsla, hsla_alpha};

pub enum SuitesEvent {
    Close,
}

/// What the open text field names.
#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    /// A new suite, with this bench in it if given.
    New(Option<String>),
    /// The suite with this name.
    Rename(String),
}

pub struct SuitesPanel {
    state: Entity<AppState>,
    editing: Option<(Field, Entity<LineEditor>, Subscription)>,
    menu: Option<Menu<Self>>,
    /// What the panel shows, as of the last change: it draws again only
    /// when this changes.
    shown: Shown,
}

#[derive(Clone, PartialEq)]
struct Shown {
    suites: Vec<Suite>,
    current: Option<String>,
    /// Every bench, running or closed, in the Shed window's order: its
    /// name, colour and state.
    benches: Vec<(String, Rgb, BenchStatus)>,
    ui: UiColors,
}

impl Shown {
    fn of(state: &AppState, cx: &gpui::App) -> Self {
        let data = cx.try_global::<PegboardData>().map(|d| &d.0);
        let stored = data.map(|d| d.stored.as_slice()).unwrap_or_default();
        let order = data.map(|d| d.order.as_slice()).unwrap_or_default();
        let benches = shed_client::pegboard::list(&state.tree, |b| state.has_window(b), stored, order, "")
            .into_iter()
            .map(|e| (e.bench.name.clone(), e.bench.color.accent(), e.status))
            .collect();
        Self { suites: state.tree.suites.clone(), current: state.tree.suite.clone(), benches, ui: state.settings.ui.clone() }
    }
}

impl EventEmitter<SuitesEvent> for SuitesPanel {}

impl SuitesPanel {
    /// The panel; `start` opens a field at once (New Suite…).
    pub fn new(state: Entity<AppState>, start: Option<Field>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |this, _, cx| this.follow(cx)).detach();
        cx.observe_global::<PegboardData>(|this, cx| this.follow(cx)).detach();
        let shown = Shown::of(state.read(cx), cx);
        let mut panel = Self { state, editing: None, menu: None, shown };
        if let Some(field) = start {
            let initial = match &field {
                Field::Rename(name) => name.clone(),
                Field::New(_) => String::new(),
            };
            panel.edit(field, initial, window, cx);
        }
        panel
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let shown = Shown::of(self.state.read(cx), cx);
        if shown != self.shown {
            self.shown = shown;
            cx.notify();
        }
    }

    fn send(&self, edit: SuiteEdit, cx: &Context<Self>) {
        self.state.read(cx).conn.send_msg(ClientMsg::EditSuite(edit));
    }

    /// Opens a text field for `field`; Enter or clicking elsewhere keeps it.
    pub fn edit(&mut self, field: Field, initial: String, window: &mut Window, cx: &mut Context<Self>) {
        let editor = cx.new(|cx| LineEditor::selected(initial, cx).submit_on_blur(window, cx));
        window.focus(&editor.read(cx).focus_handle(cx), cx);
        let sub = cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| {
            let Some((field, _, _)) = this.editing.take() else { return };
            if let EditorEvent::Submit(text) = event {
                this.commit(field, text.trim().to_string(), cx);
            }
            cx.notify();
        });
        self.editing = Some((field, editor, sub));
        cx.notify();
    }

    fn commit(&mut self, field: Field, text: String, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        match field {
            Field::New(with) => self.send(SuiteEdit::New { name: text, benches: with.into_iter().collect() }, cx),
            Field::Rename(name) if name != text => self.send(SuiteEdit::Rename { name, to: text }, cx),
            Field::Rename(_) => {}
        }
    }

    fn editor_for(&self, field: &Field) -> Option<Entity<LineEditor>> {
        self.editing.as_ref().filter(|(f, _, _)| f == field).map(|(_, e, _)| e.clone())
    }

    fn move_suite(&mut self, name: &str, by: isize, cx: &mut Context<Self>) {
        let Some(at) = self.shown.suites.iter().position(|s| s.name == name) else { return };
        let Some(index) = at.checked_add_signed(by).filter(|i| *i < self.shown.suites.len()) else { return };
        self.send(SuiteEdit::Move { name: name.to_string(), index }, cx);
    }

    fn move_bench(&mut self, suite: &str, bench: &str, by: isize, cx: &mut Context<Self>) {
        let Some(s) = self.shown.suites.iter().find(|s| s.name == suite) else { return };
        let mut benches = s.benches.clone();
        let Some(at) = benches.iter().position(|b| b == bench) else { return };
        let Some(to) = at.checked_add_signed(by).filter(|i| *i < benches.len()) else { return };
        benches.swap(at, to);
        self.send(SuiteEdit::SetBenches { name: suite.to_string(), benches }, cx);
    }

    /// The benches not in `suite`, to add one.
    fn add_menu(&self, suite: &str) -> Vec<MenuEntry<Self>> {
        let Some(s) = self.shown.suites.iter().find(|s| s.name == suite) else { return Vec::new() };
        let mut entries: Vec<MenuEntry<Self>> = self
            .shown
            .benches
            .iter()
            .filter(|(name, ..)| !s.has(name))
            .map(|(name, color, status)| {
                let (suite, bench) = (suite.to_string(), name.clone());
                let label = if *status == BenchStatus::Closed { format!("{name}  (closed)") } else { name.clone() };
                menu::item(label, move |this: &mut Self, _, cx| this.send(SuiteEdit::Add { name: suite.clone(), benches: vec![bench.clone()] }, cx)).dot(*color)
            })
            .collect();
        if entries.is_empty() {
            entries.push(menu::disabled("Every bench is in it", ""));
        }
        entries
    }

    fn delete(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Delete the suite “{name}”?"),
            Some("Its benches stay as they are; only the list goes."),
            &["Delete Suite", "Cancel"],
            cx,
        );
        let conn = self.state.read(cx).conn.clone();
        cx.spawn(async move |_, _| {
            if let Ok(0) = answer.await {
                conn.send_msg(ClientMsg::EditSuite(SuiteEdit::Delete { name }));
            }
        })
        .detach();
    }

    fn icon_button(
        &self,
        id: SharedString,
        glyph: &'static str,
        tip: &'static str,
        danger: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let ui = &self.shown.ui;
        let tint = if danger { ui.danger } else { ui.text_dim };
        div()
            .id(id)
            .flex_none()
            .p_0p5()
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(hsla(ui.tab_hover)))
            .tooltip(menu::tooltip(tip))
            .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx)))
            .child(svg().path(icon(glyph)).size(crate::theme::us(12.0)).text_color(hsla(tint)))
            .into_any_element()
    }

    fn link(&self, id: SharedString, label: &str, cx: &mut Context<Self>, on: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static) -> AnyElement {
        let ui = &self.shown.ui;
        div()
            .id(id)
            .text_size(crate::theme::us(12.0))
            .text_color(hsla(ui.ink(ui.accent)))
            .cursor_pointer()
            .hover(|s| s.underline())
            .child(label.to_string())
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, window, cx| on(this, e, window, cx)))
            .into_any_element()
    }

    fn render_suite(&self, index: usize, suite: &Suite, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.shown.ui.clone();
        let current = self.shown.current.as_deref() == Some(suite.name.as_str());
        let name = suite.name.clone();
        let title = match self.editor_for(&Field::Rename(name.clone())) {
            Some(editor) => div().flex_1().child(editor).into_any_element(),
            None => {
                let n = name.clone();
                div()
                    .id(SharedString::from(format!("suite-name-{index}")))
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .rounded_sm()
                    .truncate()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip("Click to rename the suite"))
                    .text_color(hsla(ui.text))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| this.edit(Field::Rename(n.clone()), n.clone(), window, cx)))
                    .into_any_element()
            }
        };
        let last = index + 1 == self.shown.suites.len();
        let mut head = div()
            .flex()
            .items_center()
            .gap_1()
            .child(svg().path(icon("suite")).size(crate::theme::us(14.0)).text_color(hsla(if current { ui.accent } else { ui.text_dim })))
            .child(title);
        if current {
            head = head.child(
                div().flex_none().px_1p5().rounded_sm().text_size(crate::theme::us(11.0)).bg(hsla_alpha(ui.accent, 0.2)).text_color(hsla(ui.ink(ui.accent))).child("current"),
            );
        }
        let n = name.clone();
        if index > 0 {
            head = head.child(self.icon_button(format!("suite-up-{index}").into(), "arrow-up", "Move the suite up", false, cx, move |this, _, cx| this.move_suite(&n, -1, cx)));
        }
        let n = name.clone();
        if !last {
            head = head.child(self.icon_button(format!("suite-down-{index}").into(), "arrow-down", "Move the suite down", false, cx, move |this, _, cx| this.move_suite(&n, 1, cx)));
        }
        let n = name.clone();
        head = head.child(self.icon_button(format!("suite-delete-{index}").into(), "trash", "Delete Suite… (its benches stay)", true, cx, move |this, window, cx| this.delete(n.clone(), window, cx)));

        let mut list = div().flex().flex_col().gap_0p5().pl(px(20.0));
        if suite.benches.is_empty() {
            list = list.child(div().text_size(crate::theme::us(12.0)).text_color(hsla(ui.text_dim)).child("No benches yet."));
        }
        let count = suite.benches.len();
        for (i, bench) in suite.benches.iter().enumerate() {
            let known = self.shown.benches.iter().find(|(n, ..)| n == bench);
            let (color, state) = match known {
                Some((_, color, BenchStatus::Open)) => (*color, "open"),
                Some((_, color, BenchStatus::Hidden)) => (*color, "hidden"),
                Some((_, color, BenchStatus::Closed)) => (*color, "closed"),
                None => (ui.text_dim, "not found"),
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(div().flex_none().size(crate::theme::us(8.0)).rounded_full().bg(hsla(color)))
                .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(bench.clone()))
                .child(div().flex_none().text_size(crate::theme::us(11.0)).text_color(hsla(ui.text_dim)).child(state));
            let (s, b) = (name.clone(), bench.clone());
            if i > 0 {
                row = row.child(self.icon_button(format!("bench-up-{index}-{i}").into(), "arrow-up", "Earlier in the suite (and its pins)", false, cx, move |this, _, cx| this.move_bench(&s, &b, -1, cx)));
            }
            let (s, b) = (name.clone(), bench.clone());
            if i + 1 < count {
                row = row.child(self.icon_button(format!("bench-down-{index}-{i}").into(), "arrow-down", "Later in the suite (and its pins)", false, cx, move |this, _, cx| this.move_bench(&s, &b, 1, cx)));
            }
            let (s, b) = (name.clone(), bench.clone());
            row = row.child(self.icon_button(format!("bench-out-{index}-{i}").into(), "close", "Take it out of the suite (the bench stays)", false, cx, move |this, _, cx| {
                this.send(SuiteEdit::Remove { name: s.clone(), benches: vec![b.clone()] }, cx)
            }));
            list = list.child(row);
        }
        let s = name.clone();
        list = list.child(self.link(format!("suite-add-{index}").into(), "+ add bench", cx, move |this, e, _, cx| {
            let entries = this.add_menu(&s);
            this.open_menu(e.position, entries, cx);
        }));
        div().flex().flex_col().gap_1().py_2().border_t_1().border_color(hsla(ui.divider)).child(head).child(list).into_any_element()
    }
}

impl MenuHost for SuitesPanel {
    fn menu_slot(&mut self) -> &mut Option<Menu<Self>> {
        &mut self.menu
    }

    fn menu_closed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
    }
}

impl Render for SuitesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.shown.ui.clone();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .child(svg().path(icon("suite")).size(crate::theme::us(16.0)).text_color(hsla(ui.accent)))
            .child(div().flex_1().text_color(hsla(ui.text)).child("Suites"))
            .child(
                div()
                    .id("close-suites")
                    .p_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip("Close"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SuitesEvent::Close)))
                    .child(svg().path(icon("close")).size(crate::theme::us(12.0)).text_color(hsla(ui.text_dim))),
            );
        let intro = div().text_size(crate::theme::us(11.0)).text_color(hsla(ui.text_dim)).child(
            "Benches that work together; a bench can be in several. Switching to a suite closes the benches running outside it \
             and opens its own. Its order is the pins' order when Shed syncs pinned benches.",
        );
        let new = self.editing.as_ref().and_then(|(f, e, _)| matches!(f, Field::New(_)).then(|| (f.clone(), e.clone())));
        let new = match new {
            Some((Field::New(with), editor)) => div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_size(crate::theme::us(12.0)).text_color(hsla(ui.text_dim)).child(match with {
                    Some(bench) => format!("The new suite's name (with {bench} in it):"),
                    None => "The new suite's name:".to_string(),
                }))
                .child(editor)
                .into_any_element(),
            _ => self.link("suite-new".into(), "+ new suite", cx, |this, _, window, cx| this.edit(Field::New(None), String::new(), window, cx)),
        };
        let mut body = div().flex().flex_col();
        let suites = self.shown.suites.clone();
        if suites.is_empty() {
            body = body.child(div().py_2().text_color(hsla(ui.text_dim)).child("No suites yet."));
        }
        for (i, suite) in suites.iter().enumerate() {
            body = body.child(self.render_suite(i, suite, cx));
        }
        div()
            .id("suites-panel")
            .occlude()
            .w(px(380.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(hsla(ui.tab_active))
            .border_l_1()
            .border_color(hsla(ui.divider))
            .text_size(crate::theme::us(13.0))
            .overflow_y_scroll()
            .child(header)
            .child(intro)
            .child(new)
            .child(body)
            .children(self.menu.as_ref().map(|m| menu::render(m, &ui, cx)))
    }
}
