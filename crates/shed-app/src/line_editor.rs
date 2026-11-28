//! A one-line text field, for renaming tabs and benches.

use gpui::{
    Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Subscription, Window, div, prelude::*, px,
};

use crate::theme::hsla;

pub enum EditorEvent {
    Submit(String),
    Cancel,
}

pub struct LineEditor {
    text: String,
    /// The selected characters (all of them, or a file's name without its
    /// extension): typing replaces them.
    sel: Option<(usize, usize)>,
    /// Cursor position in characters.
    cursor: usize,
    focus: FocusHandle,
    /// Shown dimmed beside the field: how to finish.
    hint: Option<&'static str>,
    /// Shown as dots (a password).
    secret: bool,
    _blur: Option<Subscription>,
}

impl EventEmitter<EditorEvent> for LineEditor {}

impl Focusable for LineEditor {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl LineEditor {
    pub fn new(text: String, cx: &mut Context<Self>) -> Self {
        let cursor = text.chars().count();
        Self { text, sel: None, cursor, focus: cx.focus_handle(), hint: None, secret: false, _blur: None }
    }

    /// Shows the text as dots, as for a password.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// For renaming and the like: clicking or typing elsewhere keeps what was
    /// typed, as Enter does, so the field never stays open behind the user.
    pub fn submit_on_blur(mut self, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self._blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| cx.emit(EditorEvent::Submit(this.text.trim().to_string()))));
        self.hint = Some("Enter saves · Esc cancels");
        self
    }

    /// Without the hint beside the field, where there is no room for it.
    pub fn without_hint(mut self) -> Self {
        self.hint = None;
        self
    }

    /// With the text selected, as for renaming: typing replaces it.
    pub fn selected(text: String, cx: &mut Context<Self>) -> Self {
        let len = text.chars().count();
        Self::selecting(text, 0..len, cx)
    }

    /// With some of the text selected (by character), the cursor after it:
    /// a file's name without its extension.
    pub fn selecting(text: String, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Self {
        let len = text.chars().count();
        let (a, b) = (range.start.min(len), range.end.min(len));
        Self { sel: (a < b).then_some((a, b)), cursor: b, ..Self::new(text, cx) }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.text.clear();
        self.cursor = 0;
        self.sel = None;
        cx.notify();
    }

    /// Typing or deleting over a selection takes it away first.
    fn replace_selection(&mut self) {
        if let Some((a, b)) = self.sel.take() {
            let (x, y) = (self.byte(a), self.byte(b));
            self.text.replace_range(x..y, "");
            self.cursor = a;
        }
    }

    fn byte(&self, chars: usize) -> usize {
        self.text.char_indices().nth(chars).map_or(self.text.len(), |(i, _)| i)
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let len = self.text.chars().count();
        match ks.key.as_str() {
            "enter" => cx.emit(EditorEvent::Submit(self.text.trim().to_string())),
            "escape" => cx.emit(EditorEvent::Cancel),
            "a" if ks.modifiers.control => {
                self.sel = (len > 0).then_some((0, len));
                self.cursor = len;
            }
            "backspace" | "delete" if self.sel.is_some() => self.replace_selection(),
            "backspace" if self.cursor > 0 => {
                let (a, b) = (self.byte(self.cursor - 1), self.byte(self.cursor));
                self.text.replace_range(a..b, "");
                self.cursor -= 1;
            }
            "delete" if self.cursor < len => {
                let (a, b) = (self.byte(self.cursor), self.byte(self.cursor + 1));
                self.text.replace_range(a..b, "");
            }
            "left" if self.sel.is_some() => self.cursor = self.sel.take().map_or(0, |(a, _)| a),
            "right" if self.sel.is_some() => self.cursor = self.sel.take().map_or(len, |(_, b)| b),
            "left" => self.cursor = self.cursor.saturating_sub(1),
            "right" => self.cursor = (self.cursor + 1).min(len),
            "home" => {
                self.sel = None;
                self.cursor = 0;
            }
            "end" => {
                self.sel = None;
                self.cursor = len;
            }
            "v" if ks.modifiers.control => {
                let Some(pasted) = cx.read_from_clipboard().and_then(|c| c.text()) else { return };
                let pasted = pasted.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
                self.replace_selection();
                let at = self.byte(self.cursor);
                self.text.insert_str(at, &pasted);
                self.cursor += pasted.chars().count();
            }
            _ => match ks.key_char.as_deref() {
                Some(text) if !ks.modifiers.control && !ks.modifiers.platform && !text.chars().any(char::is_control) => {
                    self.replace_selection();
                    let at = self.byte(self.cursor);
                    self.text.insert_str(at, text);
                    self.cursor += text.chars().count();
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for LineEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = crate::theme::current_ui(cx);
        let focused = self.focus.is_focused(window);
        let dots = |s: &str| if self.secret { "•".repeat(s.chars().count()) } else { s.to_string() };
        // Before the cursor, the selection (ending at the cursor), after it.
        let (a, b) = self.sel.unwrap_or((self.cursor, self.cursor));
        let (x, y) = (self.byte(a), self.byte(b));
        let (before, picked, after) = (dots(&self.text[..x]), &self.text[x..y], dots(&self.text[y..]));
        let selection = self.sel.map(|_| div().rounded_sm().bg(crate::theme::hsla_alpha(ui.accent, 0.3)).child(dots(picked)));
        let field = div()
            .flex()
            .flex_1()
            .items_center()
            .px_1()
            .min_w(px(80.0))
            .bg(hsla(ui.background))
            .border_1()
            .border_color(hsla(if focused { ui.accent } else { ui.divider }))
            .rounded_sm()
            .cursor_text()
            .text_color(hsla(ui.text))
            .child(before)
            .children(selection)
            .when(focused, |d| d.child(div().w(px(1.5)).h(px(14.0)).bg(hsla(ui.text))))
            .child(after);
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .items_center()
            .gap_2()
            .child(field)
            .children(self.hint.map(|hint| div().flex_none().text_size(crate::theme::us(11.0)).text_color(hsla(ui.text_dim)).child(hint)))
    }
}
