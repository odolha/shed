//! Searching the text of the folder's conversations, in the sessions list:
//! the Text switch by the filter (or Ctrl+Shift+F) makes the filter search
//! the prompts and answers of every conversation (`shed_ai::search`, off the
//! UI thread; another workspace's through `Call::AiSearch`) and lists what
//! it found: each conversation once, with snippets of its matches. A click
//! opens the session at the message, with find in the conversation on the
//! query.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{AnyElement, Context, Focusable, HighlightStyle, ScrollHandle, StyledText, Task, Window, div, prelude::*, px, svg};
use shed_ai::search::{Found, Hit, Limits, Searched};
use shed_api::calls::{self as api, Call, Reply};
use shed_model::MessageRole;

use super::{AiView, Jump, ago};
use crate::assets::icon;
use crate::menu;
use crate::theme::{current_ui, hsla, hsla_alpha};

/// The shortest query searched (shorter ones match nearly everything).
pub(super) const MIN_QUERY: usize = 2;

/// Searching the conversations' text, while the switch is on.
#[derive(Default)]
pub(super) struct TextSearch {
    /// What was last searched for (trimmed).
    pub query: String,
    /// What it found; `None` while searching (or before).
    pub results: Option<Searched>,
    pub error: Option<String>,
    task: Option<Task<()>>,
    stop: Arc<AtomicBool>,
    scroll: ScrollHandle,
    bar: crate::scrollbar::State,
}

/// A search's results from another workspace (positions in UTF-16 units)
/// as this one's (byte positions).
pub(super) fn searched_of(found: api::AiFound) -> Searched {
    let byte_at = |text: &str, unit: u32| {
        let mut units = 0;
        for (i, c) in text.char_indices() {
            if units >= unit as usize {
                return i;
            }
            units += c.len_utf16();
        }
        text.len()
    };
    Searched {
        found: found
            .conversations
            .into_iter()
            .map(|c| Found {
                root: c.session.clone(),
                tip: c.session,
                title: c.title,
                modified: c.modified as u64,
                parts: c.parts as usize,
                more: c.more,
                hits: c
                    .hits
                    .into_iter()
                    .map(|h| Hit {
                        ranges: h.ranges.chunks(2).filter(|r| r.len() == 2).map(|r| (byte_at(&h.text, r[0]), byte_at(&h.text, r[1]))).collect(),
                        session: h.session,
                        role: if h.role == "assistant" { MessageRole::Assistant } else { MessageRole::User },
                        uuid: String::new(),
                        at: h.at as u64,
                        text: h.text,
                        nth: h.nth as usize,
                        excerpt: h.excerpt,
                    })
                    .collect(),
            })
            .collect(),
        complete: found.complete,
        read: found.read as usize,
        total: found.total as usize,
    }
}

impl AiView {
    /// Turns searching the conversations' text on (the filter's text is
    /// searched) or off (the filter goes back to titles).
    pub(super) fn set_text_search(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.text_search.take() {
            old.stop.store(true, Ordering::Relaxed);
        }
        if on {
            self.show_prompts = false;
            self.text_search = Some(TextSearch::default());
            window.focus(&self.filter.read(cx).focus_handle(cx), cx);
            self.text_search_changed(cx);
        }
        cx.notify();
    }

    /// The filter changed: searched again shortly, if the switch is on.
    pub(super) fn text_search_changed(&mut self, cx: &mut Context<Self>) {
        let query = self.filter.read(cx).text().trim().to_string();
        let Some(ts) = &mut self.text_search else { return };
        if ts.query == query && (ts.results.is_some() || ts.task.is_some()) {
            return;
        }
        ts.stop.store(true, Ordering::Relaxed);
        ts.query = query.clone();
        ts.results = None;
        ts.error = None;
        ts.task = None;
        if query.chars().count() < MIN_QUERY {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        ts.stop = stop.clone();
        let done = |this: &mut AiView, query: &str, result: Result<Searched, String>, cx: &mut Context<AiView>| {
            if let Some(ts) = this.text_search.as_mut().filter(|ts| ts.query == query) {
                ts.task = None;
                match result {
                    Ok(found) => ts.results = Some(found),
                    Err(e) => ts.error = Some(e),
                }
                ts.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                cx.notify();
            }
        };
        let task = match self.remote.clone() {
            Some(workspace) => {
                let call = Call::AiSearch(api::AiSearch { tab: crate::workspace_api::tab(self.tab), query: query.clone(), limit: None });
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    let answer = workspace.call(call).await;
                    let result = match answer {
                        Ok(Reply::AiFound(found)) => Ok(searched_of(found)),
                        Ok(other) => Err(crate::workspace_api::says(&shed_client::nexus_api::unexpected(&other))),
                        Err(e) => Err(format!("Cannot search: {}", crate::workspace_api::says(&e))),
                    };
                    this.update(cx, |this, cx| done(this, &query, result, cx)).ok();
                })
            }
            None => {
                let folder = self.ai.folder.clone();
                let sessions = self.sessions.clone();
                cx.spawn(async move |this, cx| {
                    // Typing on: searched once it pauses.
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    let q = query.clone();
                    let found = cx
                        .background_executor()
                        .spawn(async move {
                            let listed;
                            let sessions = if sessions.is_empty() {
                                listed = shed_ai::list_sessions(&folder);
                                &listed
                            } else {
                                &*sessions
                            };
                            shed_ai::search::search(&folder, sessions, &Default::default(), &q, Limits::default(), &stop)
                        })
                        .await;
                    this.update(cx, |this, cx| done(this, &query, Ok(found), cx)).ok();
                })
            }
        };
        ts.task = Some(task);
    }

    /// Opens a hit's session at its message, with find on the query.
    pub(super) fn open_found(&mut self, hit: &Hit, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.text_search.as_ref().map(|t| t.query.clone()).unwrap_or_default();
        self.open_find_with(query, window, cx);
        let uuid = Some(hit.uuid.clone()).filter(|u| !u.is_empty());
        self.jump_to(Jump { session: Some(hit.session.clone()), uuid, role: hit.role, excerpt: hit.excerpt.clone(), found: true, until: std::time::Instant::now() + Duration::from_secs(15) }, cx);
    }

    /// The switch by the filter.
    pub(super) fn render_text_search_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = current_ui(cx);
        let on = self.text_search.is_some();
        div()
            .id("search-text")
            .flex_none()
            .p_1()
            .rounded_sm()
            .cursor_pointer()
            .when(on, |d| d.bg(hsla_alpha(self.accent, 0.22)))
            .when(!on, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))))
            .tooltip(menu::tooltip(if on { "Searching the conversations' text: click to filter by titles again" } else { "Search the conversations' text: your prompts and Claude's answers (Ctrl+Shift+F)" }))
            .on_click(cx.listener(move |this, _, window, cx| this.set_text_search(!on, window, cx)))
            .child(svg().path(icon("search")).size(px(13.0 * self.z())).text_color(hsla(if on { ui.ink(self.accent) } else { ui.text_dim })))
            .into_any_element()
    }

    /// What the search found, in the sessions list's place.
    pub(super) fn render_found(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = current_ui(cx);
        let z = self.z();
        let Some(ts) = &self.text_search else { return div().into_any_element() };
        let note = |text: String| div().px_2().py_1().text_size(px(12.0 * z)).text_color(hsla(ui.text_dim)).child(text);
        let mut list = div().id("ai-found").flex_1().min_h_0().overflow_y_scroll().track_scroll(&ts.scroll).flex().flex_col().gap_1();
        if let Some(e) = &ts.error {
            list = list.child(note(e.clone()).text_color(hsla(ui.danger)));
        } else if ts.query.chars().count() < MIN_QUERY {
            list = list.child(note("Type to search the prompts and answers of every conversation in this folder".into()));
        } else {
            match &ts.results {
                None => list = list.child(note("Searching…".into())),
                Some(r) if r.found.is_empty() && r.complete => list = list.child(note(format!("No conversation has “{}”", ts.query))),
                Some(r) => {
                    for (c, found) in r.found.iter().enumerate() {
                        list = list.child(self.render_found_conversation(c, found, cx));
                    }
                    if !r.complete {
                        list = list.child(note(format!("Stopped after {} of {} conversations: there may be more", r.read, r.total)));
                    }
                }
            }
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(list)
            .child(crate::scrollbar::vertical(crate::scrollbar::Source::Handle(ts.scroll.clone()), &ts.bar, &ui, false).absolute().top_0().right_0().bottom_0())
            .into_any_element()
    }

    fn render_found_conversation(&self, c: usize, found: &Found, cx: &mut Context<Self>) -> AnyElement {
        let ui = current_ui(cx);
        let z = self.z();
        let accent = self.accent;
        let mut meta = vec![ago(found.modified)];
        if found.parts > 1 {
            meta.push(format!("{} parts", found.parts));
        }
        let first = found.hits.first().cloned();
        let mut out = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(("found", c))
                    .debug_selector(move || format!("found-{c}"))
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip_text(found.title.clone()))
                    .when_some(first, |d, hit| d.on_click(cx.listener(move |this, _, window, cx| this.open_found(&hit, window, cx))))
                    .child(div().truncate().text_color(hsla(ui.text)).child(found.title.clone()))
                    .child(div().truncate().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(meta.join(" · "))),
            );
        for (h, hit) in found.hits.iter().enumerate() {
            let highlights: Vec<_> = hit
                .ranges
                .iter()
                .filter(|(a, b)| a < b && *b <= hit.text.len() && hit.text.is_char_boundary(*a) && hit.text.is_char_boundary(*b))
                .map(|&(a, b)| (a..b, HighlightStyle { background_color: Some(hsla_alpha(accent, 0.35)), color: Some(hsla(ui.text)), ..Default::default() }))
                .collect();
            let who = match hit.role {
                MessageRole::User => "You",
                MessageRole::Assistant => "Claude",
            };
            let open = hit.clone();
            out = out.child(
                div()
                    .id(("found-hit", c * 100 + h))
                    .debug_selector(move || format!("found-{c}-{h}"))
                    .ml(px(10.0))
                    .px_2()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .border_l_2()
                    .border_color(hsla_alpha(accent, if hit.role == MessageRole::User { 0.7 } else { 0.25 }))
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .text_size(px(12.0 * z))
                    .text_color(hsla(ui.text_dim))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_found(&open, window, cx)))
                    .child(div().text_size(px(10.5 * z)).text_color(hsla(ui.text_dim)).child(who))
                    .child(div().line_clamp(3).child(StyledText::new(hit.text.clone()).with_highlights(highlights))),
            );
        }
        if found.more {
            out = out.child(div().ml(px(12.0)).px_2().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child("more matches in it"));
        }
        out.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_workspaces_results_in_bytes() {
        let found = api::AiFound {
            conversations: vec![api::AiFoundConversation {
                session: "s".into(),
                title: "T".into(),
                modified: 1,
                parts: 2,
                more: true,
                hits: vec![api::AiFoundHit { session: "p".into(), role: "assistant".into(), at: 0, text: "🦀 the Shelf".into(), ranges: vec![7, 12], nth: 1, excerpt: "x".into() }],
            }],
            complete: false,
            read: 3,
            total: 9,
        };
        let s = searched_of(found);
        let hit = &s.found[0].hits[0];
        assert_eq!(&hit.text[hit.ranges[0].0..hit.ranges[0].1], "Shelf");
        assert_eq!((hit.role, hit.session.as_str(), hit.nth), (MessageRole::Assistant, "p", 1));
        assert_eq!((s.read, s.total, s.complete, s.found[0].parts), (3, 9, false, 2));
    }

    /// A result of a text search opens its session (another one here) and,
    /// once its conversation comes, the message, with find on the query.
    #[gpui::test]
    fn a_result_opens_its_session_at_the_match(cx: &mut gpui::TestAppContext) {
        use crate::theme::UiColors;
        use gpui::{Entity, MouseButton, MouseDownEvent, px};
        use shed_ai::{Entry, Status};
        use shed_model::{BenchId, Rgb, TabId};
        use shed_proto::ClientMsg;
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let conn = shed_client::keeper_conn::KeeperConn::with_closer(tx, None, Arc::new(|| {}));
        let (view, cx) = cx.add_window_view(|_, cx| {
            let ai = shed_model::AiTab { session: Some("s1".into()), ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), conn, crate::settings::Settings::default(), cx)
        });
        cx.simulate_resize(gpui::size(px(1000.0), px(700.0)));
        cx.update(|window, _| window.activate());
        let user = |t: &str, id: &str| Entry::User { text: t.into(), images: 0, at: 0, pictures: Vec::new(), uuid: id.into() };
        let said = |t: &str, id: &str| Entry::Assistant { text: t.into(), at: 0, uuid: id.into() };
        let status = |s: &str| Status { session: Some(s.into()), ..Default::default() };
        view.update(cx, |v, cx| v.update(0, vec![user("Hello", "h1"), said("Hi.", "h2")], status("s1"), cx));

        // Ctrl+Shift+F at the prompt: the switch on, the filter has the keyboard.
        view.update_in(cx, |v, window, cx| window.focus(&v.focus_target(cx), cx));
        cx.simulate_keystrokes("ctrl-shift-f");
        assert!(view.update_in(cx, |v, window, cx| v.text_search.is_some() && v.filter.read(cx).focus_handle(cx).is_focused(window)));

        // What a search found (as `shed_ai::search` gives it).
        let hit = Hit {
            session: "s2".into(),
            role: MessageRole::Assistant,
            uuid: String::new(),
            at: 0,
            text: "…the cookie is renewed in auth.rs…".into(),
            ranges: vec![(7, 13)],
            nth: 0,
            excerpt: "Looked: the cookie is renewed in auth.rs".into(),
        };
        let found = Searched {
            found: vec![Found { root: "s2".into(), tip: "s2".into(), title: "Cookies".into(), modified: 0, parts: 1, hits: vec![hit], more: false }],
            complete: true,
            read: 1,
            total: 1,
        };
        view.update(cx, |v, cx| {
            let ts = v.text_search.as_mut().unwrap();
            ts.query = "cookie".into();
            ts.results = Some(found);
            cx.notify();
        });
        cx.run_until_parked();
        let at = cx.debug_bounds("found-0-0").expect("the hit is drawn").center();
        let modifiers = gpui::Modifiers::none();
        cx.simulate_event(MouseDownEvent { position: at, modifiers, button: MouseButton::Left, click_count: 1, first_mouse: false });
        cx.simulate_event(gpui::MouseUpEvent { position: at, modifiers, button: MouseButton::Left, click_count: 1 });
        cx.run_until_parked();
        let sent: Vec<ClientMsg> = rx.try_iter().filter_map(|f| if let shed_proto::Frame::Client(m) = f { Some(m) } else { None }).collect();
        assert!(sent.iter().any(|m| matches!(m, ClientMsg::AiOpenSession { session: Some(s), .. } if s == "s2")), "{sent:?}");
        let find = |view: &Entity<AiView>, cx: &mut gpui::VisualTestContext| view.update(cx, |v, cx| v.find.as_ref().map(|f| (f.editor.read(cx).text().to_string(), f.at)));
        assert_eq!(find(&view, cx), Some(("cookie".into(), None)), "find opens on the query; the message is not here yet");

        // Its conversation comes: the message found by its words, find on it.
        let mut entries: Vec<Entry> = (0..40).map(|n| said(&format!("Step {n}: the cookie jar."), "")).collect();
        entries[25] = user("Why does the login expire?", "u1");
        entries[26] = said("Looked: the cookie is renewed in auth.rs, every hour.", "");
        view.update(cx, |v, cx| v.update(0, entries, status("s2"), cx));
        cx.run_until_parked();
        assert_eq!(find(&view, cx), Some(("cookie".into(), Some(26))));
        assert!(view.update(cx, |v, _| v.jump.is_none() && v.flash.as_ref().is_some_and(|f| f.0 == 26)));
        // Enter goes on to the next match from there, Shift+Enter back.
        cx.simulate_keystrokes("enter");
        assert_eq!(find(&view, cx).unwrap().1, Some(27));
        cx.simulate_keystrokes("shift-enter shift-enter");
        assert_eq!(find(&view, cx).unwrap().1, Some(24));
        let status = view.update(cx, |v, _| v.find.as_ref().map(|f| (f.hits.iter().position(|h| Some(*h) == f.at), f.hits.len())));
        assert_eq!(status, Some((Some(24), 39)), "25 of 39 (entry 25 has no cookie)");
    }
}
