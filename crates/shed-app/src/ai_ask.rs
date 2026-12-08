//! Ask, in an AI tab's review: a side conversation about one file's changes
//! or all of them, answered by a copy of the session (`shed_ai::aside`: not
//! saved, read-only, given the diffs and the thread so far), so the session
//! itself never sees it. The answer streams in; each question and answer is
//! kept with the tab (`AiTab::asked`, by the keeper, saved with the bench),
//! a thread per file and one for all the changes, until cleared.

use gpui::{AnyElement, Context, Entity, Focusable, ScrollHandle, SharedString, Subscription, Task, Window, div, prelude::*, px, svg};
use shed_api::calls::{self as api, Call, Reply};
use shed_review::ALL;

use super::AiView;
use crate::assets::icon;
use crate::line_editor::{EditorEvent, LineEditor};
use crate::menu;
use crate::theme::{UiColors, hsla, hsla_alpha};

/// The side conversation open beside the review's diff.
pub(super) struct AskPanel {
    /// What it is about: a file (`Found::file_key`), or all the changes (`ALL`).
    pub about: String,
    /// What its title names: the file's path, or all the changes.
    pub label: String,
    pub field: Entity<LineEditor>,
    _sub: Subscription,
    /// The question being answered, and the answer so far.
    pub pending: Option<(String, String)>,
    task: Option<Task<()>>,
    pub error: Option<String>,
    scroll: ScrollHandle,
    /// How many pieces the last answer came in (tests).
    #[cfg(test)]
    pieces: usize,
}

impl AiView {
    /// Opens the side conversation about the file of change `i`.
    pub(super) fn open_ask_file(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        let Some(c) = r.found.changes.get(i) else { return };
        let several = r.found.repos.len() > 1;
        let label = if several { format!("{}/{}", r.found.repos[c.repo].name, c.path) } else { c.path.clone() };
        let about = r.found.file_key(c);
        self.open_ask(about, label, window, cx);
    }

    /// Opens the side conversation about all the changes.
    pub(super) fn open_ask_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_ask(ALL.to_string(), "all the changes".to_string(), window, cx);
    }

    fn open_ask(&mut self, about: String, label: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.session.is_none() {
            return;
        }
        let Some(r) = &mut self.review else { return };
        // The same one again: its field gets the keyboard (a question under
        // way goes on).
        if r.ask.as_ref().is_none_or(|a| a.about != about) {
            let field = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
            let sub = cx.subscribe(&field, |this, _, e: &EditorEvent, cx| match e {
                EditorEvent::Submit(text) => {
                    let text = text.clone();
                    this.ask_question(text, cx);
                }
                EditorEvent::Cancel => {}
            });
            let scroll = ScrollHandle::new();
            scroll.scroll_to_bottom();
            r.ask = Some(AskPanel {
                about,
                label,
                field,
                _sub: sub,
                pending: None,
                task: None,
                error: None,
                scroll,
                #[cfg(test)]
                pieces: 0,
            });
        }
        if let Some(a) = &r.ask {
            let focus = a.field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn close_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = &mut self.review {
            r.ask = None;
            let focus = r.focus.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// The thread's questions and answers so far, oldest first.
    pub(super) fn thread(&self, about: &str) -> Vec<(String, String)> {
        let Some(r) = &self.review else { return Vec::new() };
        match &r.marks {
            Some(marks) if about == ALL => marks.all_thread.clone(),
            Some(marks) => r.found.changes.iter().position(|c| r.found.file_key(c) == about).and_then(|i| marks.threads.get(i).cloned()).unwrap_or_default(),
            None => shed_review::thread(&self.ai.asked, about),
        }
    }

    /// Asks the open thread's question of a copy of the session; the answer
    /// streams into the panel, then is kept with the tab.
    pub(super) fn ask_question(&mut self, question: String, cx: &mut Context<Self>) {
        let question = question.trim().to_string();
        let Some(r) = &self.review else { return };
        let Some(a) = &r.ask else { return };
        let Some(session) = self.ai.session.clone() else { return };
        if question.is_empty() || a.pending.is_some() {
            return;
        }
        let about = a.about.clone();
        let which = r.found.about(&about);
        if which.is_empty() {
            if let Some(a) = self.review.as_mut().and_then(|r| r.ask.as_mut()) {
                a.error = Some("Nothing changed there any more to ask about.".into());
            }
            cx.notify();
            return;
        }
        if let Some(workspace) = self.remote.clone() {
            // Named there by a change's key (any of the file's).
            let key = (about != ALL).then(|| r.marks.as_ref().and_then(|m| m.keys.get(which[0]).cloned())).flatten();
            return self.ask_remote(workspace, about, key, question, cx);
        }
        let request = r.found.explain_request(&which);
        let thread = self.thread(&about);
        let (folder, model) = (self.ai.folder.clone(), self.ai.model.clone());
        let (tx, rx) = async_channel::unbounded::<String>();
        let (asked, shown) = (question.clone(), question.clone());
        let task = cx.spawn(async move |this, cx| {
            let job = cx.background_executor().spawn(async move {
                request.ask_question(&folder, &session, model.as_deref(), &thread, &asked, &mut |text| {
                    tx.send_blocking(text.to_string()).ok();
                })
            });
            // Piece by piece as it comes; the channel closes as it ends.
            while let Ok(text) = rx.recv().await {
                let more = this.update(cx, |this, cx| {
                    if let Some(a) = this.review.as_mut().and_then(|r| r.ask.as_mut())
                        && let Some((_, answer)) = &mut a.pending
                    {
                        answer.push_str(&text);
                        a.scroll.scroll_to_bottom();
                        #[cfg(test)]
                        {
                            a.pieces += 1;
                        }
                    }
                    cx.notify();
                });
                if more.is_err() {
                    break;
                }
            }
            let answer = job.await;
            this.update(cx, |this, cx| this.asked(about, question, answer, cx)).ok();
        });
        if let Some(a) = self.review.as_mut().and_then(|r| r.ask.as_mut()) {
            let field = a.field.clone();
            field.update(cx, |f, cx| f.clear(cx));
            a.pending = Some((shown, String::new()));
            a.error = None;
            #[cfg(test)]
            {
                a.pieces = 0;
            }
            a.task = Some(task);
            a.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// The answer came (or did not): kept with the tab, and the keeper told.
    fn asked(&mut self, about: String, question: String, answer: Result<String, String>, cx: &mut Context<Self>) {
        let open = self.review.as_mut().and_then(|r| r.ask.as_mut()).filter(|a| a.about == about);
        match answer {
            Ok(answer) => {
                if let Some(a) = open {
                    a.pending = None;
                    a.task = None;
                    a.scroll.scroll_to_bottom();
                }
                // Here at once; the keeper keeps it (and sends it back).
                self.ai.asked.push((about.clone(), question.clone(), answer.clone()));
                self.conn.send_msg(shed_proto::ClientMsg::AiChange { tab: self.tab, change: shed_proto::AiChange::Asked { about, question, answer } });
            }
            Err(e) => {
                if let Some(a) = open {
                    a.pending = None;
                    a.task = None;
                    a.error = Some(format!("Could not answer: {e}"));
                    // The question back in the field, to ask again.
                    a.field.update(cx, |f, cx| *f = LineEditor::new(question, cx).without_hint());
                }
            }
        }
        cx.notify();
    }

    /// Asks another workspace (a copy of the session there answers; it
    /// keeps the thread).
    fn ask_remote(&mut self, workspace: shed_client::nexus_api::RemoteWorkspace, about: String, key: Option<String>, question: String, cx: &mut Context<Self>) {
        let call = Call::AiAsk(api::AiAsk { tab: crate::workspace_api::tab(self.tab), about: key, question: question.clone() });
        let answer = workspace.call(call);
        let asked = question.clone();
        let task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                let answer = match answer {
                    Ok(Reply::Text(text)) => Ok(text),
                    Ok(other) => Err(crate::workspace_api::says(&shed_client::nexus_api::unexpected(&other))),
                    Err(e) => Err(crate::workspace_api::says(&e)),
                };
                if let (Ok(text), Some(r)) = (&answer, this.review.as_mut()) {
                    let found = &r.found;
                    if let Some(marks) = &mut r.marks {
                        if about == ALL {
                            marks.all_thread.push((asked.clone(), text.clone()));
                        } else {
                            for (i, c) in found.changes.iter().enumerate() {
                                if found.file_key(c) == about
                                    && let Some(t) = marks.threads.get_mut(i)
                                {
                                    t.push((asked.clone(), text.clone()));
                                }
                            }
                        }
                    }
                    if let Some(a) = r.ask.as_mut().filter(|a| a.about == about) {
                        a.pending = None;
                        a.task = None;
                        a.scroll.scroll_to_bottom();
                    }
                    cx.notify();
                } else if let Err(e) = answer {
                    this.asked(about, asked, Err(e), cx);
                }
            })
            .ok();
        });
        if let Some(a) = self.review.as_mut().and_then(|r| r.ask.as_mut()) {
            let field = a.field.clone();
            field.update(cx, |f, cx| f.clear(cx));
            a.pending = Some((question, String::new()));
            a.error = None;
            a.task = Some(task);
        }
        cx.notify();
    }

    /// Clears the open thread, after asking.
    fn forget_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.review.as_ref().and_then(|r| r.ask.as_ref()) else { return };
        let about = a.about.clone();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Clear this conversation?",
            Some("Its questions and answers are gone; the session itself is not touched."),
            &["Clear", "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if !matches!(answer.await, Ok(0)) {
                return;
            }
            this.update(cx, |this, cx| {
                if let Some(workspace) = this.remote.clone() {
                    let Some(r) = this.review.as_mut() else { return };
                    let key = (about != ALL).then(|| r.found.changes.iter().position(|c| r.found.file_key(c) == about).and_then(|i| r.marks.as_ref()?.keys.get(i).cloned())).flatten();
                    if let Some(marks) = &mut r.marks {
                        if about == ALL {
                            marks.all_thread.clear();
                        } else {
                            for (i, c) in r.found.changes.iter().enumerate() {
                                if r.found.file_key(c) == about
                                    && let Some(t) = marks.threads.get_mut(i)
                                {
                                    t.clear();
                                }
                            }
                        }
                    }
                    let call = workspace.call(Call::AiForgetAsked(api::AiAskAbout { tab: crate::workspace_api::tab(this.tab), about: key }));
                    cx.spawn(async move |_, _| {
                        call.await.ok();
                    })
                    .detach();
                } else {
                    this.ai.asked.retain(|(a, _, _)| *a != about);
                    this.conn.send_msg(shed_proto::ClientMsg::AiChange { tab: this.tab, change: shed_proto::AiChange::ForgetAsked { about } });
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The side conversation, beside the diff.
    pub(super) fn render_ask(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let r = self.review.as_ref()?;
        let a = r.ask.as_ref()?;
        let (accent, z) = (self.accent, self.z());
        let thread = self.thread(&a.about);
        let icon_button = |id: &'static str, glyph: &'static str, tip: &'static str, color| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .p_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(hsla(ui.tab_hover)))
                .tooltip(menu::tooltip(tip))
                .child(svg().path(icon(glyph)).size(px(13.0)).text_color(hsla(color)))
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .child(svg().path(icon("ai")).size(px(13.0)).flex_none().text_color(hsla(ui.ink(accent))))
            .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(format!("Ask about {}", a.label)))
            .when(!thread.is_empty() && a.pending.is_none(), |d| {
                d.child(icon_button("ask-clear", "trash", "Clear this conversation…", ui.danger).on_click(cx.listener(|this, _, window, cx| this.forget_thread(window, cx))))
            })
            .child(icon_button("ask-close", "close", "Close (the conversation is kept)", ui.text_dim).on_click(cx.listener(|this, _, window, cx| this.close_ask(window, cx))));
        let question = |n: usize, text: String| {
            div()
                .id(SharedString::from(format!("ask-q-{n}")))
                .mt_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(hsla_alpha(accent, 0.12))
                .text_color(hsla(ui.text))
                .child(text)
        };
        let answer = |text: String, dim: bool| div().mt_1().px_2().text_color(hsla(if dim { ui.text_dim } else { ui.text })).child(text);
        let mut talk = div().id("ask-thread").flex_1().min_h_0().overflow_y_scroll().track_scroll(&a.scroll).px_2().pb_2().flex().flex_col();
        if thread.is_empty() && a.pending.is_none() {
            talk = talk.child(div().mt_2().text_size(px(12.0 * z)).text_color(hsla(ui.text_dim)).child(
                "Ask Claude about these changes: a copy of this session answers, given their diffs, and can read files but change nothing. The session itself never sees it; this conversation is kept with the tab.",
            ));
        }
        for (n, (q, ans)) in thread.into_iter().enumerate() {
            talk = talk.child(question(n, q)).child(answer(ans, false));
        }
        if let Some((q, so_far)) = &a.pending {
            talk = talk.child(question(usize::MAX, q.clone()));
            talk = talk.child(if so_far.is_empty() {
                div().mt_1().px_2().text_color(hsla(ui.ink(accent))).child("Thinking…").into_any_element()
            } else {
                answer(so_far.clone(), false).into_any_element()
            });
        }
        if let Some(e) = &a.error {
            talk = talk.child(div().mt_2().px_2().text_color(hsla(ui.danger)).child(e.clone()));
        }
        let busy = a.pending.is_some();
        let input = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .p_2()
            .border_t_1()
            .border_color(hsla(ui.divider))
            .child(div().flex_1().min_w_0().px_1().py_0p5().rounded_sm().border_1().border_color(hsla(ui.divider)).bg(hsla(ui.tab_active)).child(a.field.clone()))
            .child(
                div()
                    .id("ask-send")
                    .debug_selector(|| "ask-send".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .px_1p5()
                    .rounded_sm()
                    .border_1()
                    .border_color(hsla_alpha(accent, 0.5))
                    .text_size(px(11.0 * z))
                    .when(busy, |d| d.text_color(hsla_alpha(ui.text_dim, 0.6)))
                    .when(!busy, |d| {
                        d.cursor_pointer().text_color(hsla(ui.ink(accent))).hover(|s| s.bg(hsla_alpha(accent, 0.15))).on_click(cx.listener(|this, _, _, cx| {
                            let Some(a) = this.review.as_ref().and_then(|r| r.ask.as_ref()) else { return };
                            let text = a.field.read(cx).text().to_string();
                            this.ask_question(text, cx);
                        }))
                    })
                    .tooltip(menu::tooltip("Ask (Enter)"))
                    .child(svg().path(icon("send")).size(px(11.0)).text_color(hsla(if busy { ui.text_dim } else { ui.ink(accent) })))
                    .child("Ask"),
            );
        Some(
            div()
                .id("review-ask-panel")
                .flex_none()
                .w(px(360.0 * z.max(1.0)))
                .h_full()
                .border_l_1()
                .border_color(hsla(ui.divider))
                .bg(hsla(ui.background))
                .flex()
                .flex_col()
                .text_size(px(12.5 * z))
                .child(head)
                .child(talk)
                .child(input)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use shed_model::{BenchId, Rgb, TabId};

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    /// Ask beside the review: the question goes to a copy of the session
    /// (read-only flags, not saved), the answer streams into the thread and
    /// is kept with the tab, and a follow-up carries the thread along.
    #[gpui::test]
    fn ask_streams_an_answer_into_a_thread_of_its_own(cx: &mut gpui::TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        // A Claude Code that keeps what it was asked and how, then answers
        // in two pieces.
        let log = dir.path().join("asked");
        let fake = dir.path().join("claude");
        let delta = |t: &str| format!(r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{t}"}}}}}}"#);
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\nn=$(ls {log}.* 2>/dev/null | wc -l)\nprintf '%s\\n' \"$@\" > {log}.args.$n\ncat > {log}.stdin.$n\nprintf '%s\\n' '{}' '{}' '{}'\n",
                delta("It adds "),
                delta("a."),
                r#"{"type":"result","is_error":false,"result":"It adds a."}"#,
                log = log.display(),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: only Ask reads it in this test binary.
        unsafe { std::env::set_var("SHED_CLAUDE", &fake) };

        let folder = work.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let ai = shed_model::AiTab { folder, session: Some("s1".into()), model: Some("sonnet".into()), ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), crate::keeper_conn::KeeperConn::detached(), crate::settings::Settings::default(), cx)
        });
        let wait = |cx: &mut gpui::VisualTestContext, what: &str, ok: &dyn Fn(&AiView) -> bool| {
            for _ in 0..500 {
                cx.run_until_parked();
                if view.read_with(cx, |v, _| ok(v)) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("never {what}");
        };
        // The session wrote it (with no snapshot, the files it edited are reviewed).
        let wrote = shed_ai::Tool { name: "Write".into(), file: Some(work.join("a.txt").display().to_string()), result: Some("ok".into()), ..Default::default() };
        view.update(cx, |v, _| v.entries = vec![shed_ai::Entry::Tool(wrote)]);
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(super::super::review::Scope::Session, window, cx)));
        wait(cx, "read", &|v| v.review.as_ref().is_some_and(|r| r.found.changes.len() == 1));
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_ask_file(0, window, cx)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("ask-send").is_some(), "the panel is drawn beside the diff");

        view.update(cx, |v, cx| v.ask_question("What does it do?".into(), cx));
        view.read_with(cx, |v, _| assert_eq!(v.review.as_ref().and_then(|r| r.ask.as_ref()).and_then(|a| a.pending.clone()), Some(("What does it do?".into(), String::new()))));
        wait(cx, "answered", &|v| v.review.as_ref().and_then(|r| r.ask.as_ref()).is_some_and(|a| a.pending.is_none()));
        // It came in as it streamed: piece by piece.
        assert_eq!(view.read_with(cx, |v, _| v.review.as_ref().and_then(|r| r.ask.as_ref()).map(|a| a.pieces)), Some(2));
        let about = view.read_with(cx, |v, _| {
            let r = v.review.as_ref().unwrap();
            let about = r.found.file_key(&r.found.changes[0]);
            assert_eq!(v.ai.asked, [(about.clone(), "What does it do?".to_string(), "It adds a.".to_string())]);
            assert_eq!(v.thread(&about).len(), 1);
            about
        });
        let args = std::fs::read_to_string(format!("{}.args.0", log.display())).unwrap();
        for wanted in ["-p\n", "--resume\ns1\n", "--fork-session\n", "--no-session-persistence\n", "--permission-mode\nplan\n", "--disallowed-tools\nEdit\nWrite\nNotebookEdit\nBash\n", "--model\nsonnet\n"] {
            assert!(args.contains(wanted), "{wanted:?} in {args}");
        }
        let asked = std::fs::read_to_string(format!("{}.stdin.0", log.display())).unwrap();
        assert!(asked.contains("a.txt") && asked.contains("+a") && asked.contains("**Question:** What does it do?"), "{asked}");

        // A follow-up: the thread so far goes along.
        view.update(cx, |v, cx| v.ask_question("Why?".into(), cx));
        wait(cx, "answered again", &|v| v.ai.asked.len() == 2);
        let asked = std::fs::read_to_string(format!("{}.stdin.2", log.display())).unwrap();
        assert!(asked.contains("**Question:** What does it do?\n\n**Answer:** It adds a.") && asked.ends_with("**Question:** Why?\n"), "{asked}");
        // About all the changes: a thread of its own.
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_ask_all(window, cx)));
        view.read_with(cx, |v, _| {
            assert!(v.thread(ALL).is_empty());
            assert_eq!(v.thread(&about).len(), 2);
        });
    }
}
