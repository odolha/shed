//! Reviewing what Claude did, inside its AI tab: every file that changed
//! since this turn (or the session) began, in the repositories it works in
//! (from the snapshot taken then; in those elsewhere the session changed
//! files in, marked as outside the tab's folders; files outside Git as they
//! are now), sorted by how far it went (not staged, staged,
//! committed, pushed), each with its diff, a Viewed mark, and what fits it:
//! stage or discard; unstage; undo a commit (back to staged) or amend it;
//! revert a pushed one (its opposite staged, to commit anew). Files the
//! session did not edit are a group of their own, closed at first ("changed
//! meanwhile"); without a snapshot only the files Claude edited show, and
//! the header says so (`shed_review`).
//! Explain and Ask go to a copy of the session aside (`ai_ask.rs`: a side
//! conversation about a file's changes or all of them).

use std::path::Path;

use std::collections::HashSet;

use gpui::{AnyElement, Context, Entity, Focusable, MouseButton, MouseDownEvent, PromptLevel, ScrollStrategy, SharedString, Task, UniformListScrollHandle, Window, div, prelude::*, px, svg, uniform_list};
use shed_git::Repo;
use shed_model::Rgb;

use super::AiView;
use crate::assets::icon;
use crate::changes_ui::{DIFF_ROW, DiffRow, diff_layout, render_diff_row, status_color};
use crate::line_editor::{EditorEvent, LineEditor};
use crate::menu::{self, MenuHost};
use crate::theme::{UiColors, hsla, hsla_alpha};

pub(super) use shed_review::Scope;
use shed_api::calls::{self as api, Call, Reply};
use shed_review::list::{Row, Section, hidden_under};
use shed_review::{Change, Found, Layer, MOST};

/// A change's two pictures, ready to draw.
type Pictures = (Option<crate::picture::Picture>, Option<crate::picture::Picture>);

pub(super) struct Review {
    pub scope: Scope,
    /// What reading the repositories found (`shed_review::read`).
    pub(super) found: Found,
    /// Each change's pictures, as `found` has them, ready to draw.
    pictures: Vec<Option<Pictures>>,
    selected: Option<usize>,
    pub(super) loading: Option<Task<()>>,
    op: Option<Task<()>>,
    busy: Option<String>,
    error: Option<String>,
    /// Explaining these changes (their keys), aside.
    explaining: Vec<String>,
    /// The diff side by side, as in a project tab.
    side: bool,
    diff_scroll: UniformListScrollHandle,
    diff_bar: crate::scrollbar::State,
    /// The list's cursor on a repository's or folder's row (its key, as
    /// `AiTab::review_closed` keeps it), in place of a change (`selected`).
    heading: Option<String>,
    list_scroll: UniformListScrollHandle,
    list_bar: crate::scrollbar::State,
    explain_task: Option<Task<()>>,
    message: Entity<LineEditor>,
    _message_sub: gpui::Subscription,
    pub focus: gpui::FocusHandle,
    /// Another workspace's review: its Viewed marks and explanations, kept
    /// there (`None`: this PC's, read here).
    pub(super) marks: Option<super::remote::Marks>,
    /// A side conversation open beside the diff (Ask).
    pub(super) ask: Option<super::ask::AskPanel>,
}

/// A small outlined button, in the review's header, footer and commits.
fn outline_button(id: SharedString, label: &'static str, color: Rgb, ui: &UiColors, z: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .px_1p5()
        .rounded_sm()
        .border_1()
        .border_color(hsla_alpha(color, 0.5))
        .cursor_pointer()
        .text_size(px(11.0 * z))
        .text_color(hsla(ui.ink(color)))
        .hover(move |s| s.bg(hsla_alpha(color, 0.15)))
        .child(label)
}

/// How much further in the group of changes made meanwhile is drawn.
const MEANWHILE_INSET: f32 = 12.0;

/// What the review says in place of the Git actions another workspace's
/// review does not have.
const REMOTE_ACTIONS: &str = "Another workspace: stage, commit or undo in its project tab (Changes) or a terminal there.";

impl AiView {
    /// Opens the review (or reads it again, in another scope).
    pub(super) fn open_review(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.is_none() {
            let message = cx.new(|cx| LineEditor::new(String::new(), cx).without_hint());
            let sub = cx.subscribe(&message, |this, _, e: &EditorEvent, cx| {
                if let EditorEvent::Submit(text) = e {
                    let text = text.clone();
                    this.review_commit(text, cx);
                }
            });
            self.review = Some(Review {
                scope,
                found: Found::default(),
                pictures: Vec::new(),
                selected: None,
                loading: None,
                op: None,
                busy: None,
                error: None,
                explaining: Vec::new(),
                explain_task: None,
                side: false,
                diff_scroll: UniformListScrollHandle::new(),
                diff_bar: Default::default(),
                heading: None,
                list_scroll: UniformListScrollHandle::new(),
                list_bar: Default::default(),
                message,
                _message_sub: sub,
                focus: cx.focus_handle(),
                marks: None,
                ask: None,
            });
        }
        if let Some(r) = &mut self.review {
            // Another workspace reviews the whole session only.
            r.scope = if self.remote.is_some() { Scope::Session } else { scope };
            self.review_scope = r.scope;
            let focus = r.focus.clone();
            window.focus(&focus, cx);
        }
        self.reload_review(cx);
    }

    pub(super) fn close_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.review = None;
        let target = self.focus_target(cx);
        window.focus(&target, cx);
        cx.notify();
    }

    /// When the scope began: the turn's prompt, or the session's first.
    fn review_since(&self, scope: Scope) -> Option<u64> {
        shed_review::review_since(&self.entries, scope)
    }

    pub(super) fn reload_review(&mut self, cx: &mut Context<Self>) {
        if let Some(workspace) = self.remote.clone() {
            return self.reload_remote_review(workspace, cx);
        }
        let Some(review) = &self.review else { return };
        // Where the scope starts, its snapshot, what the conversation
        // touched (worked out here: cheap); read away from the UI.
        let plan = shed_review::plan(&self.ai, &self.entries, review.scope);
        let task = cx.spawn(async move |this, cx| {
            let (found, pictures) = cx
                .background_executor()
                .spawn(async move {
                    let found = shed_review::read_plan(plan);
                    let pictures: Vec<Option<Pictures>> =
                        found.changes.iter().map(|c| c.pictures.clone().map(|(old, new)| (old.map(Into::into), new.map(Into::into)))).collect();
                    (found, pictures)
                })
                .await;
            this.update(cx, |this, cx| {
                this.review_count = Some(found.own().len());
                if let Some(r) = &mut this.review {
                    let keep = r.selected.and_then(|i| r.found.changes.get(i)).map(|c| (c.repo, c.layer.clone(), c.path.clone()));
                    r.found = found;
                    r.pictures = pictures;
                    r.loading = None;
                    r.selected = keep.and_then(|(repo, layer, path)| r.found.changes.iter().position(|c| c.repo == repo && c.layer == layer && c.path == path));
                }
                this.after_review_read();
                cx.notify();
            })
            .ok();
        });
        if let Some(r) = &mut self.review {
            r.loading = Some(task);
        }
        cx.notify();
    }

    /// Reads another workspace's review there (the whole session's).
    fn reload_remote_review(&mut self, workspace: shed_client::nexus_api::RemoteWorkspace, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        let answer = workspace.call(Call::AiReview(api::TabOnly { tab: crate::workspace_api::tab(self.tab) }));
        let task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let read = cx
                .background_spawn(async move {
                    match answer {
                        Ok(Reply::Review(review)) => {
                            let (found, marks) = super::remote::found_of(review);
                            let pictures: Vec<Option<Pictures>> =
                                found.changes.iter().map(|c| c.pictures.clone().map(|(old, new)| (old.map(Into::into), new.map(Into::into)))).collect();
                            Ok((found, pictures, marks))
                        }
                        Ok(other) => Err(shed_client::nexus_api::unexpected(&other)),
                        Err(e) => Err(e),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(r) = &mut this.review {
                    r.loading = None;
                    match read {
                        Ok((found, pictures, marks)) => {
                            this.review_count = Some(found.own().len());
                            let keep = r.selected.and_then(|i| r.found.changes.get(i)).map(|c| (c.repo, c.layer.clone(), c.path.clone()));
                            r.found = found;
                            r.pictures = pictures;
                            r.marks = Some(marks);
                            r.selected = keep.and_then(|(repo, layer, path)| r.found.changes.iter().position(|c| c.repo == repo && c.layer == layer && c.path == path));
                        }
                        Err(e) => r.error = Some(format!("Cannot read the changes: {}", crate::workspace_api::says(&e))),
                    }
                }
                this.after_review_read();
                cx.notify();
            })
            .ok();
        });
        if let Some(r) = &mut self.review {
            r.loading = Some(task);
        }
        cx.notify();
    }

    /// Counts the changes to review in the last scope shown, for the
    /// switch above the conversation (this PC's tabs; another workspace's
    /// counts when its review is read).
    pub(super) fn count_review(&mut self, cx: &mut Context<Self>) {
        if self.remote.is_some() || self.review.is_some() || self.ai.session.is_none() {
            return;
        }
        let plan = shed_review::plan(&self.ai, &self.entries, self.review_scope);
        self.count_task = Some(cx.spawn(async move |this, cx| {
            let n = cx.background_executor().spawn(async move { shed_review::read_plan(plan).own().len() }).await;
            this.update(cx, |this, cx| {
                this.review_count = Some(n);
                this.count_task = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// A change's place in the review, by reference.
    fn change_index(&self, c: &Change) -> Option<usize> {
        self.review.as_ref()?.found.changes.iter().position(|x| std::ptr::eq(x, c))
    }

    /// Runs a Git command for the review away from the UI, then reads again.
    fn review_op(&mut self, label: &str, repo: Repo, op: impl FnOnce(&Repo) -> shed_git::Result<String> + Send + 'static, cx: &mut Context<Self>) {
        let Some(r) = &mut self.review else { return };
        if r.busy.is_some() {
            return;
        }
        r.busy = Some(label.to_string());
        r.error = None;
        r.op = Some(cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { op(&repo) }).await;
            this.update(cx, |this, cx| {
                if let Some(r) = &mut this.review {
                    r.busy = None;
                    r.error = result.err().map(|e| e.0);
                }
                this.reload_review(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    fn is_viewed(&self, c: &Change) -> bool {
        let Some(r) = &self.review else { return false };
        match &r.marks {
            Some(marks) => self.change_index(c).is_some_and(|i| marks.viewed.get(i).copied().unwrap_or(false)),
            None => r.found.is_viewed(c, &self.ai.viewed),
        }
    }

    /// Marks a change viewed (as it is now), or not; kept with the tab.
    pub(super) fn toggle_viewed(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(workspace) = self.remote.clone() {
            return self.toggle_remote_viewed(workspace, i, cx);
        }
        let Some(r) = &self.review else { return };
        let Some(c) = r.found.changes.get(i) else { return };
        let key = r.found.key(c);
        let viewed = self.is_viewed(c);
        let hash = c.hash.clone();
        shed_review::set_viewed(&mut self.ai.viewed, &key, &hash, !viewed);
        // The keeper keeps the marks (and lets old ones go); this copy shows
        // the change until the tree comes back with it.
        self.conn.send_msg(shed_proto::ClientMsg::AiChange { tab: self.tab, change: shed_proto::AiChange::Viewed { key, hash, viewed: !viewed } });
        cx.notify();
    }

    /// Marks another workspace's change viewed, or not: here at once, there
    /// by a call (which marks it as it is there now).
    fn toggle_remote_viewed(&mut self, workspace: shed_client::nexus_api::RemoteWorkspace, i: usize, cx: &mut Context<Self>) {
        let Some(marks) = self.review.as_mut().and_then(|r| r.marks.as_mut()) else { return };
        let (Some(key), Some(viewed)) = (marks.keys.get(i).cloned(), marks.viewed.get_mut(i)) else { return };
        *viewed = !*viewed;
        let call = Call::AiSetViewed(api::AiSetViewed { tab: crate::workspace_api::tab(self.tab), key, viewed: *viewed });
        let answer = workspace.call(call);
        cx.spawn(async move |this, cx| {
            if let Err(e) = answer.await {
                this.update(cx, |this, cx| {
                    if let Some(r) = &mut this.review {
                        r.error = Some(format!("Cannot mark it: {}", crate::workspace_api::says(&e)));
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn review_select(&mut self, i: usize, cx: &mut Context<Self>) {
        let at = self.review_rows().iter().position(|row| matches!(row, Row::File { change, .. } if *change == i));
        if let Some(r) = &mut self.review
            && i < r.found.changes.len()
        {
            if r.selected != Some(i) {
                r.diff_scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            r.selected = Some(i);
            r.heading = None;
            if let Some(at) = at {
                r.list_scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            }
        }
        // A file a closed repository or folder hides: its row instead.
        self.fix_review_cursor();
        cx.notify();
    }

    /// The list's rows as they are drawn now: closed repositories and
    /// folders (`AiTab::review_closed`) without what is in them.
    fn review_rows(&self) -> Vec<Row> {
        let Some(r) = &self.review else { return Vec::new() };
        let closed: HashSet<&str> = self.ai.review_closed.iter().map(String::as_str).collect();
        r.found.rows(self.settings.config.git.tree, &|k| closed.contains(k), self.remote.is_none(), self.review_since(r.scope).is_some())
    }

    /// A repository's, group's or folder's row's key (what it is kept
    /// closed under; a group of changes made meanwhile: open).
    fn row_key(&self, row: &Row) -> Option<String> {
        match row {
            Row::Repo { repo, .. } => self.review.as_ref().map(|r| r.found.repo_key(*repo)),
            Row::Meanwhile { repo, .. } => self.review.as_ref().map(|r| r.found.meanwhile_key(*repo)),
            Row::Folder { key, .. } => Some(key.clone()),
            _ => None,
        }
    }

    /// Where the list's cursor is, in `rows`.
    fn review_cursor(&self, rows: &[Row]) -> Option<usize> {
        let r = self.review.as_ref()?;
        match &r.heading {
            Some(key) => rows.iter().position(|row| self.row_key(row).as_ref() == Some(key)),
            None => {
                let i = r.selected?;
                rows.iter().position(|row| matches!(row, Row::File { change, .. } if *change == i))
            }
        }
    }

    /// Puts the list's cursor on a row: a change's shows its diff; a
    /// repository's or folder's, what is in it.
    fn review_go(&mut self, rows: &[Row], n: usize, cx: &mut Context<Self>) {
        match rows.get(n) {
            Some(Row::File { change, .. }) => self.review_select(*change, cx),
            Some(row) => {
                let key = self.row_key(row);
                if let Some(r) = &mut self.review
                    && key.is_some()
                {
                    r.heading = key;
                    r.selected = None;
                    r.list_scroll.scroll_to_item(n, ScrollStrategy::Nearest);
                }
                cx.notify();
            }
            None => {}
        }
    }

    /// After reading the review: the cursor stays where it was when that is
    /// still there, else on the first change shown, else the first row.
    fn after_review_read(&mut self) {
        let rows = self.review_rows();
        let Some(r) = &self.review else { return };
        let there = match &r.heading {
            Some(key) => rows.iter().any(|row| self.row_key(row).as_ref() == Some(key)),
            None => r.selected.is_some(),
        };
        if !there {
            let first = rows.iter().find_map(|row| if let Row::File { change, .. } = row { Some(*change) } else { None });
            let heading = if first.is_none() { rows.first().and_then(|row| self.row_key(row)) } else { None };
            if let Some(r) = &mut self.review {
                (r.selected, r.heading) = (first, heading);
            }
        }
        self.fix_review_cursor();
    }

    /// Keeps the cursor on a row that is shown: a change (or folder) a
    /// closed repository or folder hides gives way to the row hiding it;
    /// no diff of a hidden file.
    pub(super) fn fix_review_cursor(&mut self) {
        let rows = self.review_rows();
        let Some(r) = &self.review else { return };
        let to = match (&r.heading, r.selected) {
            (Some(key), _) => {
                if rows.iter().any(|row| self.row_key(row).as_ref() == Some(key)) {
                    return;
                }
                // The deepest row shown whose key it is under: a folder's
                // (`…/`), or its repository's (`root|…`).
                let under = |k: &str| key.starts_with(k) && (k.ends_with('/') || key[k.len()..].starts_with('|'));
                rows.iter().rev().filter_map(|row| self.row_key(row)).find(|k| under(k))
            }
            (None, Some(i)) => match hidden_under(&r.found, &rows, i) {
                Some(n) => self.row_key(&rows[n]),
                None => return,
            },
            (None, None) => return,
        };
        let at = to.as_ref().and_then(|k| rows.iter().position(|row| self.row_key(row).as_ref() == Some(k)));
        if let Some(r) = &mut self.review {
            r.selected = None;
            r.heading = to;
            if let Some(at) = at {
                r.list_scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            }
        }
    }

    /// Closes or opens repositories and folders (by key); kept with the tab
    /// (another workspace's: in this window, while the tab is open).
    fn set_review_closed(&mut self, keys: Vec<(String, bool)>, cx: &mut Context<Self>) {
        for (key, close) in keys {
            shed_review::list::set_closed(&mut self.ai.review_closed, &key, close, shed_model::AiTab::REVIEW_CLOSED_KEPT);
        }
        if self.remote.is_none() {
            self.conn.send_msg(shed_proto::ClientMsg::AiChange { tab: self.tab, change: shed_proto::AiChange::ReviewClosed(self.ai.review_closed.clone()) });
        }
        self.fix_review_cursor();
        cx.notify();
    }

    /// Opens a closed repository or folder, or closes an open one.
    fn toggle_review_row(&mut self, key: String, cx: &mut Context<Self>) {
        let close = !self.ai.review_closed.contains(&key);
        self.set_review_closed(vec![(key, close)], cx);
    }

    /// Collapse All (every repository closed, and every group of changes
    /// made meanwhile) or Expand All (every repository and folder open;
    /// those groups stay closed).
    pub(super) fn review_collapse_all(&mut self, close: bool, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        if close {
            let keys = (0..r.found.repos.len()).flat_map(|ri| [(r.found.repo_key(ri), true), (r.found.meanwhile_key(ri), false)]).collect();
            self.set_review_closed(keys, cx);
        } else {
            self.ai.review_closed.clear();
            self.set_review_closed(Vec::new(), cx);
        }
    }

    /// Every repository closed but this one, which opens.
    fn review_collapse_others(&mut self, repo: usize, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        let keys = (0..r.found.repos.len()).map(|ri| (r.found.repo_key(ri), ri != repo)).collect();
        self.set_review_closed(keys, cx);
    }

    /// Marks every change of a repository viewed, or none (the session's
    /// own: not those made meanwhile).
    fn review_mark_repo(&mut self, repo: usize, viewed: bool, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        let which: Vec<usize> = r.found.changes.iter().enumerate().filter(|(_, c)| c.repo == repo && !c.meanwhile && self.is_viewed(c) != viewed).map(|(i, _)| i).collect();
        for i in which {
            self.toggle_viewed(i, cx);
        }
    }

    /// A repository's (or folder's) folder, in the bench's project tab
    /// that holds it (one opens when none does).
    fn review_open_folder(&mut self, root: std::path::PathBuf, cx: &mut Context<Self>) {
        let bench = self.bench;
        if let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade()) {
            state.update(cx, |state, cx| state.reveal_folder(bench, root, cx));
        }
    }

    /// A repository row's menu.
    fn review_repo_menu(&self, repo: usize) -> Vec<menu::MenuEntry<Self>> {
        let Some(r) = &self.review else { return Vec::new() };
        let key = r.found.repo_key(repo);
        let closed = self.ai.review_closed.contains(&key);
        let counts = r.found.counts(repo, |i| self.is_viewed(&r.found.changes[i]));
        let all_viewed = counts.changes > 0 && counts.viewed == counts.changes;
        let root = r.found.repos[repo].repo.root.clone();
        let path = root.display().to_string();
        let several = r.found.repos.len() > 1;
        let mut entries = vec![menu::item(if closed { "Expand" } else { "Collapse" }, move |this: &mut Self, _, cx| this.toggle_review_row(key.clone(), cx)).icon(if closed { "expand-all" } else { "collapse-all" })];
        if several {
            entries.push(menu::item("Collapse Others", move |this: &mut Self, _, cx| this.review_collapse_others(repo, cx)).icon("collapse-all").tip("Close every other repository, and open this one"));
        }
        entries.push(menu::MenuEntry::Separator);
        entries.push(menu::item(if all_viewed { "Mark All Not Viewed" } else { "Mark All Viewed" }, move |this: &mut Self, _, cx| this.review_mark_repo(repo, !all_viewed, cx)).icon("check"));
        entries.push(menu::MenuEntry::Separator);
        entries.push(menu::item("Copy Path", move |_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()))).icon("copy"));
        entries.push(menu::item("Open in Project Tab", move |this: &mut Self, _, cx| this.review_open_folder(root.clone(), cx)).icon("project").tip("Show this folder in the bench's project tab that holds it (one opens when none does)"));
        entries
    }

    /// Keys in the review: ↑/↓ (J/K) move over the list's repositories,
    /// folders and changes; ←/→ close and open a repository or folder (or go
    /// up to it), Enter opens or closes it, Space too (on a change: marks it
    /// viewed); N goes to the next one not viewed, E explains (Shift+E all),
    /// A asks (Shift+A about all), S side by side, Escape closes.
    pub(super) fn review_key(&mut self, e: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        if let Some(ask) = &r.ask
            && ask.field.read(cx).focus_handle(cx).is_focused(window)
        {
            if e.keystroke.key == "escape" {
                let focus = r.focus.clone();
                window.focus(&focus, cx);
                cx.stop_propagation();
            }
            return;
        }
        if r.message.read(cx).focus_handle(cx).is_focused(window) {
            if e.keystroke.key == "escape" {
                let focus = r.focus.clone();
                window.focus(&focus, cx);
                cx.stop_propagation();
            }
            return;
        }
        let n = r.found.changes.len();
        let selected = r.selected;
        let rows = self.review_rows();
        let at = self.review_cursor(&rows);
        let stops: Vec<usize> = rows.iter().enumerate().filter(|(_, row)| row.is_stop()).map(|(k, _)| k).collect();
        // The row at the cursor, when it is a repository's or folder's: its key and whether it is open.
        let heading = at.and_then(|k| match &rows[k] {
            Row::Repo { open, .. } | Row::Meanwhile { open, .. } | Row::Folder { open, .. } => Some((self.row_key(&rows[k])?, *open)),
            _ => None,
        });
        let sec = e.keystroke.modifiers.secondary();
        match e.keystroke.key.as_str() {
            "escape" => self.close_review(window, cx),
            // Ctrl+Shift+R again: back to the conversation.
            "r" if sec && e.keystroke.modifiers.shift => self.close_review(window, cx),
            "down" | "j" if !stops.is_empty() => {
                let next = match at {
                    Some(at) => stops.iter().copied().find(|&k| k > at).unwrap_or(at),
                    None => stops[0],
                };
                self.review_go(&rows, next, cx);
            }
            "up" | "k" if !stops.is_empty() => {
                let next = match at {
                    Some(at) => stops.iter().copied().rev().find(|&k| k < at).unwrap_or(at),
                    None => stops[0],
                };
                self.review_go(&rows, next, cx);
            }
            // ←: an open repository or folder closes; else up to what holds it.
            "left" => match (heading, at) {
                (Some((key, true)), _) => self.toggle_review_row(key, cx),
                (_, Some(at)) => {
                    // A folder holds what is deeper than it, after it.
                    let limit = match &rows[at] {
                        Row::File { depth, .. } => *depth,
                        Row::Folder { depth, .. } => Some(*depth),
                        _ => None,
                    };
                    // In the group of changes made meanwhile: up to its row.
                    let inside = match &rows[at] {
                        Row::File { change, .. } => self.review.as_ref().is_some_and(|r| r.found.changes[*change].meanwhile),
                        Row::Folder { key, .. } => key.contains("|meanwhile|"),
                        _ => false,
                    };
                    let up = rows[..at].iter().rposition(|row| match row {
                        Row::Repo { .. } => true,
                        Row::Meanwhile { .. } => inside,
                        Row::Folder { depth, .. } => limit.is_some_and(|l| *depth < l),
                        _ => false,
                    });
                    if let Some(up) = up {
                        self.review_go(&rows, up, cx);
                    }
                }
                _ => return,
            },
            // →: a closed repository or folder opens; an open one, into it.
            "right" => match (heading, at) {
                (Some((key, false)), _) => self.toggle_review_row(key, cx),
                (Some((_, true)), Some(at)) => {
                    if let Some(next) = stops.iter().copied().find(|&k| k > at) {
                        self.review_go(&rows, next, cx);
                    }
                }
                _ => return,
            },
            "enter" | "space" if heading.is_some() => {
                if let Some((key, _)) = heading {
                    self.toggle_review_row(key, cx);
                }
            }
            "space" if selected.is_some() => self.toggle_viewed(selected.unwrap_or(0), cx),
            // S: side by side, or unified.
            "s" => {
                if let Some(r) = &mut self.review {
                    r.side = !r.side;
                }
                cx.notify();
            }
            // A: ask about this change's file; Shift+A: about all of them.
            "a" if n > 0 && e.keystroke.modifiers.shift => self.open_ask_all(window, cx),
            "a" if selected.is_some() => self.open_ask_file(selected.unwrap_or(0), window, cx),
            // E: explain this change; Shift+E: every one.
            "e" if n > 0 && e.keystroke.modifiers.shift => {
                let own = self.review.as_ref().map(|r| r.found.own()).unwrap_or_default();
                self.explain(own, cx)
            }
            "e" if selected.is_some() => self.explain(vec![selected.unwrap_or(0)], cx),
            // N: the next change shown not viewed yet.
            "n" => {
                let shown: Vec<(usize, usize)> = rows.iter().enumerate().filter_map(|(k, row)| if let Row::File { change, .. } = row { Some((k, *change)) } else { None }).collect();
                let from = at.unwrap_or(0);
                let r = self.review.as_ref().unwrap();
                let next = shown.iter().filter(|(k, _)| *k > from).chain(shown.iter().filter(|(k, _)| *k <= from)).find(|(_, i)| !self.is_viewed(&r.found.changes[*i])).map(|(_, i)| *i);
                if let Some(i) = next {
                    self.review_select(i, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The explanation kept for a change: its text, and whether it is of the
    /// change as it is now (else it was of an earlier version).
    fn explanation(&self, c: &Change) -> Option<(String, bool)> {
        let r = self.review.as_ref()?;
        match &r.marks {
            Some(marks) => marks.explanations.get(self.change_index(c)?)?.clone().map(|text| (text, true)),
            None => r.found.explanation(c, &self.ai.explained),
        }
    }

    /// Asks a copy of the session (not saved, read-only, the session itself
    /// untouched) what changed in these files and why.
    fn explain(&mut self, which: Vec<usize>, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        let Some(session) = self.ai.session.clone() else { return };
        if r.explain_task.is_some() || which.is_empty() {
            return;
        }
        if let Some(workspace) = self.remote.clone() {
            return self.explain_remote(workspace, which, cx);
        }
        let request = r.found.explain_request(&which);
        let keys = request.keys();
        let (folder, model) = (self.ai.folder.clone(), self.ai.model.clone());
        let task = cx.spawn(async move |this, cx| {
            let (request, answer) = cx
                .background_executor()
                .spawn(async move {
                    let answer = request.ask(&folder, &session, model.as_deref());
                    (request, answer)
                })
                .await;
            this.update(cx, |this, cx| {
                if let Some(r) = &mut this.review {
                    r.explain_task = None;
                    r.explaining.clear();
                    if let Err(e) = &answer {
                        r.error = Some(format!("Could not explain: {e}"));
                    }
                }
                if let Ok(answer) = answer {
                    let kept = request.answered(answer);
                    shed_review::keep_explained(&mut this.ai.explained, &kept);
                    this.conn.send_msg(shed_proto::ClientMsg::AiChange { tab: this.tab, change: shed_proto::AiChange::Explained(kept) });
                }
                cx.notify();
            })
            .ok();
        });
        if let Some(r) = &mut self.review {
            r.explaining = keys;
            r.explain_task = Some(task);
            r.error = None;
        }
        cx.notify();
    }

    /// Asks another workspace to explain these changes (it asks a copy of
    /// the session there); the explanations show as they come back.
    fn explain_remote(&mut self, workspace: shed_client::nexus_api::RemoteWorkspace, which: Vec<usize>, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        let keys: Vec<String> = which.iter().filter_map(|&i| r.found.changes.get(i).map(|c| r.found.key(c))).collect();
        let answer = workspace.call(Call::AiExplain(api::AiExplain { tab: crate::workspace_api::tab(self.tab), keys: keys.clone() }));
        let task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                if let Some(r) = &mut this.review {
                    r.explain_task = None;
                    r.explaining.clear();
                    match answer {
                        Ok(Reply::Explained(list)) => {
                            for e in list {
                                if let Some(marks) = &mut r.marks
                                    && let Some(i) = marks.keys.iter().position(|k| *k == e.key)
                                {
                                    marks.explanations[i] = Some(e.text);
                                }
                            }
                        }
                        Ok(other) => r.error = Some(crate::workspace_api::says(&shed_client::nexus_api::unexpected(&other))),
                        Err(e) => r.error = Some(format!("Could not explain: {}", crate::workspace_api::says(&e))),
                    }
                }
                cx.notify();
            })
            .ok();
        });
        if let Some(r) = &mut self.review {
            r.explaining = keys;
            r.explain_task = Some(task);
            r.error = None;
        }
        cx.notify();
    }

    /// Files by folder or flat, here and in project tabs' Changes (`[git] tree`).
    fn set_review_tree(&mut self, tree: bool, cx: &mut Context<Self>) {
        self.settings.config.git.tree = tree;
        self.base.config.git.tree = tree;
        if let Some(state) = cx.try_global::<crate::state::AppHandle>().and_then(|h| h.0.upgrade()) {
            // After this update: applying the settings updates this view too.
            cx.defer(move |cx| state.update(cx, |state, cx| state.set_config_value(Some("git"), "tree", tree.into(), cx)));
        }
        cx.notify();
    }

    /// The selected change's diff rows, as the review draws them.
    fn render_review_rows(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = crate::theme::current_ui(cx);
        let (z, accent, mono) = (self.z(), self.accent, self.settings.font.family.clone());
        let Some(r) = &self.review else { return Vec::new() };
        let Some(i) = r.selected else { return Vec::new() };
        let Some(c) = r.found.changes.get(i) else { return Vec::new() };
        let repo = r.found.repos[c.repo].repo.clone();
        let rows = diff_layout(&c.hunks, r.side);
        let remote = r.marks.is_some();
        let (red, green) = (Rgb::hex(0xE5534B), Rgb::hex(0x57AB5A));
        range
            .filter_map(|n| {
                let row = rows.get(n)?;
                let base = div().id(("review-drow", n)).h(px(DIFF_ROW * z)).w_full().flex().items_center().font_family(mono.clone()).text_size(px(12.0 * z)).text_color(hsla(ui.text));
                // A hunk's own actions, as how far it went allows.
                let actions = match row {
                    DiffRow::Hunk(h) if !remote && c.patchable => {
                        let patch = shed_git::hunk_patch(&c.path, &c.hunks[*h]);
                        let act = |id: &'static str, label: &'static str, color: Rgb| {
                            div()
                                .id((id, n))
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(hsla(ui.ink(color)))
                                .hover(move |s| s.bg(hsla_alpha(color, 0.2)))
                                .child(label)
                        };
                        match &c.layer {
                            Layer::Unstaged { untracked: false } => {
                                let (p1, p2, repo1, repo2) = (patch.clone(), patch, repo.clone(), repo.clone());
                                Some(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(act("review-stage-hunk", "Stage", green).on_click(cx.listener(move |this, _, _, cx| {
                                            let p = p1.clone();
                                            this.review_op("Staging…", repo1.clone(), move |r| r.apply(&p, true, false).map(|_| String::new()), cx);
                                        })))
                                        .child(act("review-discard-hunk", "Discard…", red).on_click(cx.listener(move |this, _, window, cx| {
                                            let (p, repo) = (p2.clone(), repo2.clone());
                                            this.ask_then("Discard this change?", "It is lost: Git cannot bring it back.", "Discard", window, cx, move |this, cx| {
                                                this.review_op("Discarding…", repo, move |r| r.apply(&p, false, true).map(|_| String::new()), cx);
                                            });
                                        })))
                                        .into_any_element(),
                                )
                            }
                            Layer::Staged => {
                                let repo1 = repo.clone();
                                Some(
                                    act("review-unstage-hunk", "Unstage", accent)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let p = patch.clone();
                                            this.review_op("Unstaging…", repo1.clone(), move |r| r.apply(&p, true, true).map(|_| String::new()), cx);
                                        }))
                                        .into_any_element(),
                                )
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                Some(render_diff_row(base, row, &c.hunks, &ui, accent, actions))
            })
            .collect()
    }

    fn review_commit(&mut self, message: String, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        if message.trim().is_empty() {
            return;
        }
        // The first repository with something staged.
        let Some(repo) = r.found.staged_repo().cloned() else { return };
        let field = r.message.clone();
        field.update(cx, |f, cx| f.clear(cx));
        self.review_op("Committing…", repo, move |r| r.commit(&message, false), cx);
    }

    /// Pushes a repository's commits, after showing where and which.
    fn review_push(&mut self, repo_index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(r) = &self.review else { return };
        let repo = r.found.repos[repo_index].repo.clone();
        let Ok(status) = repo.status() else { return };
        let branch = status.branch;
        let target = repo.push_target(&branch);
        let outgoing = repo.outgoing(&branch, 200).unwrap_or_default();
        if outgoing.is_empty() {
            if let Some(r) = &mut self.review {
                r.error = Some(format!("Nothing to push: {}/{} has every commit.", target.remote, target.remote_branch));
            }
            cx.notify();
            return;
        }
        let mut detail = format!("{} to {}/{}{}\n{}\n\n", target.branch, target.remote, target.remote_branch, if target.new { " (a new branch there)" } else { "" }, target.url);
        for c in outgoing.iter().take(12) {
            detail.push_str(&format!("{}  {}\n", c.short, c.subject));
        }
        if outgoing.len() > 12 {
            detail.push_str(&format!("and {} more\n", outgoing.len() - 12));
        }
        let go = if outgoing.len() == 1 { "Push 1 Commit".to_string() } else { format!("Push {} Commits", outgoing.len()) };
        let answer = window.prompt(PromptLevel::Info, "Push these commits?", Some(&detail), &[go.as_str(), "Cancel"], cx);
        cx.spawn(async move |this, cx| {
            if matches!(answer.await, Ok(0)) {
                this.update(cx, |this, cx| this.review_op("Pushing…", repo, move |r| r.push(false, &branch), cx)).ok();
            }
        })
        .detach();
    }

    fn ask_then(&mut self, title: &str, detail: &str, yes: &str, window: &mut Window, cx: &mut Context<Self>, then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) {
        let answer = window.prompt(PromptLevel::Warning, title, Some(detail), &[yes, "Cancel"], cx);
        cx.spawn(async move |this, cx| {
            if matches!(answer.await, Ok(0)) {
                this.update(cx, |this, cx| then(this, cx)).ok();
            }
        })
        .detach();
    }

    /// The review, in place of the conversation.
    pub(super) fn render_review(&self, ui: &UiColors, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = &self.review else { return div().into_any_element() };
        let accent = self.accent;
        let z = self.z();
        let mono = self.settings.font.family.clone();
        // (The session's own: those made meanwhile are not counted.)
        let own = r.found.own();
        let viewed = own.iter().filter(|&&i| self.is_viewed(&r.found.changes[i])).count();
        let remote = self.remote.is_some();
        let scope_button = |id: &'static str, label: &'static str, scope: Scope| {
            let on = r.scope == scope;
            // Another workspace's review is the whole session's.
            let off = remote && scope == Scope::Turn;
            div()
                .id(id)
                .when(off, |d| d.tooltip(menu::tooltip("Not for another workspace: its review covers the whole session")))
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .when(on, |d| d.bg(hsla_alpha(accent, 0.22)).text_color(hsla(ui.text)))
                .when(!on && !off, |d| d.text_color(hsla(ui.text_dim)).hover(|s| s.bg(hsla(ui.tab_hover))))
                .when(off, |d| d.text_color(hsla_alpha(ui.text_dim, 0.5)))
                .when(!off, |d| d.on_click(cx.listener(move |this, _, window, cx| this.open_review(scope, window, cx))))
                .child(label)
        };
        let button = |id: SharedString, label: &'static str, color: Rgb| outline_button(id, label, color, ui, z);
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .child(div().flex().gap_0p5().p_0p5().rounded_md().bg(hsla(ui.tab_active)).text_size(px(12.0 * z)).child(scope_button("review-turn", "This turn", Scope::Turn)).child(scope_button("review-session", "This session", Scope::Session)))
            .child(div().flex_1())
            .when_some(r.busy.clone().or(r.loading.as_ref().map(|_| "Reading…".to_string())), |d, b| d.child(div().text_color(hsla(ui.ink(accent))).child(b)))
            .when(!r.explaining.is_empty(), |d| d.child(div().text_color(hsla(ui.ink(accent))).child(format!("Explaining {}…", if r.explaining.len() == 1 { "1 file".to_string() } else { format!("{} files", r.explaining.len()) }))))
            // Every change explained by a copy of the session, aside.
            .when(self.ai.session.is_some() && !own.is_empty() && r.explaining.is_empty(), |d| {
                d.child(
                    button("review-explain-all".into(), "Explain All", accent)
                        .tooltip(menu::tooltip("Ask a copy of this session what changed in each file and why; the session itself is left as it is"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let own = this.review.as_ref().map(|r| r.found.own()).unwrap_or_default();
                            this.explain(own, cx);
                        })),
                )
            })
            // A side conversation about all the changes, aside too.
            .when(self.ai.session.is_some() && !r.found.changes.is_empty(), |d| {
                let on = r.ask.as_ref().is_some_and(|a| a.about == shed_review::ALL);
                d.child(
                    button("review-ask-all".into(), "Ask About All…", accent)
                        .debug_selector(|| "review-ask-all".into())
                        .when(on, |b| b.bg(hsla_alpha(accent, 0.15)))
                        .tooltip(menu::tooltip("Ask a copy of this session about all these changes, in a conversation on the side (Shift+A); the session itself is left as it is"))
                        .on_click(cx.listener(|this, _, window, cx| this.open_ask_all(window, cx))),
                )
            })
            .when(!own.is_empty(), |d| d.child(div().text_color(hsla(if viewed == own.len() { ui.ink(accent) } else { ui.text_dim })).child(format!("{viewed} of {} viewed", own.len()))))
            // A mode: files listed flat, or by folder (the same setting as Changes).
            .child({
                let tree = self.settings.config.git.tree;
                div()
                    .id("review-tree")
                    .p_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(ui.tab_hover)))
                    .tooltip(menu::tooltip(if tree { "Show the files in a flat list" } else { "Show the files by folder" }))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_review_tree(!tree, cx)))
                    .child(svg().path(icon(if tree { "view-list" } else { "folder" })).size(px(13.0)).text_color(hsla(ui.text_dim)))
            });

        // Without a snapshot from the scope's start, the review shows less: said so.
        let note = r.found.note(r.scope).map(|note| {
            div()
                .id("review-note")
                .debug_selector(|| "review-note".into())
                .flex()
                .flex_none()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(hsla(ui.divider))
                .bg(hsla_alpha(Rgb::hex(0xC69026), 0.08))
                .text_size(px(12.0 * z))
                .text_color(hsla(ui.text_dim))
                .tooltip(menu::tooltip("Shed takes a snapshot of the repositories as each turn begins, to tell what changed since. Without one, only the files Claude's own edits touched are listed, not what its commands or anyone else changed."))
                .child(svg().path(icon("alert")).size(px(13.0)).flex_none().text_color(hsla(ui.text_dim)))
                .child(note)
        });

        // The list: per repository (a node of its own, closed or open),
        // what is not staged, staged, then each commit; drawn row by row.
        let count = self.review_rows().len();
        let tool = |id: &'static str, icon_name: &'static str, label: &'static str, tip: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .text_size(px(11.0 * z))
                .text_color(hsla(ui.text_dim))
                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                .tooltip(menu::tooltip(tip))
                .child(svg().path(icon(icon_name)).size(px(12.0)).flex_none().text_color(hsla(ui.text_dim)))
                .child(label)
        };
        let tools = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1()
            .py_0p5()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .child(tool("review-collapse-all", "collapse-all", "Collapse All", "Close every repository: only their rows and counts show").on_click(cx.listener(|this, _, _, cx| this.review_collapse_all(true, cx))))
            .child(tool("review-expand-all", "expand-all", "Expand All", "Open every repository and folder").on_click(cx.listener(|this, _, _, cx| this.review_collapse_all(false, cx))));
        let rows = uniform_list("review-list", count, cx.processor(|this, range, _, cx| this.render_review_list(range, cx))).track_scroll(&r.list_scroll).flex_1().min_h_0();
        let mut list = div()
            .flex_none()
            .w(px(300.0))
            .h_full()
            .border_r_1()
            .border_color(hsla(ui.divider))
            .flex()
            .flex_col()
            .when(count > 0, |d| d.child(tools))
            .child(crate::scrollbar::with_bar(rows, crate::scrollbar::Source::uniform(&r.list_scroll), &r.list_bar, ui).flex_1());
        if own.is_empty() && r.loading.is_none() {
            let changed_meanwhile = !r.found.changes.is_empty();
            list = list.child(div().flex_none().p_3().text_color(hsla(ui.text_dim)).child(match (r.scope, changed_meanwhile) {
                (Scope::Turn, false) => "Nothing changed in this turn.",
                (Scope::Session, false) => "Nothing changed in this session.",
                (Scope::Turn, true) => "Nothing changed by this session in this turn.",
                (Scope::Session, true) => "Nothing changed by this session.",
            }));
        }
        if r.found.cut {
            list = list.child(div().flex_none().p_2().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(format!("Only the first {MOST} changes are shown.")));
        }

        // The selected change: its file actions, then its diff.
        let diff = match (r.selected.and_then(|i| r.found.changes.get(i).map(|c| (i, c))), &r.heading) {
            (Some((i, c)), _) => self.render_review_diff(i, c, ui, &mono, cx),
            (None, Some(key)) => self.render_review_heading(key, ui, cx),
            (None, None) => div().flex_1().into_any_element(),
        };
        let staged_any = !remote && r.found.changes.iter().any(|c| c.layer == Layer::Staged);
        let unpushed: Vec<usize> = if remote { Vec::new() } else { r.found.repos.iter().enumerate().filter(|(_, repo)| repo.commits.iter().any(|c| !c.pushed)).map(|(i, _)| i).collect() };
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .border_t_1()
            .border_color(hsla(ui.divider))
            .when_some(r.error.clone(), |d, e| d.child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.danger)).child(e)))
            .when(remote && r.error.is_none(), |d| d.child(div().flex_1().min_w_0().truncate().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(REMOTE_ACTIONS)))
            .when(staged_any, |d| {
                d.child(div().text_color(hsla(ui.text_dim)).child("New commit:"))
                    .child(div().w(px(320.0)).px_1().rounded_sm().border_1().border_color(hsla(ui.divider)).child(r.message.clone()))
                    .child(button("review-commit".into(), "Commit Staged", accent).on_click(cx.listener(|this, _, _, cx| {
                        let Some(r) = &this.review else { return };
                        let text = r.message.read(cx).text().to_string();
                        this.review_commit(text, cx);
                    })))
            })
            .child(div().flex_1())
            .children(unpushed.into_iter().map(|ri| {
                let label = if r.found.repos.len() > 1 { format!("Push {}…", r.found.repos[ri].name) } else { "Push…".to_string() };
                div()
                    .id(("review-push", ri))
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(hsla(accent))
                    .cursor_pointer()
                    .text_color(hsla(ui.ink(accent)))
                    .hover(move |s| s.bg(hsla_alpha(accent, 0.2)))
                    .on_click(cx.listener(move |this, _, window, cx| this.review_push(ri, window, cx)))
                    .child(label)
            }));
        div()
            .id("review")
            .track_focus(&r.focus)
            .on_key_down(cx.listener(Self::review_key))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .children(note)
            .child(div().flex_1().min_h_0().flex().child(list).child(diff).children(self.render_ask(ui, cx)))
            .child(footer)
            .into_any_element()
    }

    /// The list's rows in `range`, as `review_rows` has them: one height,
    /// drawn only where they show.
    fn render_review_list(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = crate::theme::current_ui(cx);
        let rows = self.review_rows();
        let cursor = self.review_cursor(&rows);
        let (z, accent, mono) = (self.z(), self.accent, self.settings.font.family.clone());
        let Some(r) = &self.review else { return Vec::new() };
        let h = px(24.0 * z);
        let (grey, blue, amber, red, green) = (ui.text_dim, Rgb::hex(0x539BF5), Rgb::hex(0xC69026), ui.danger, Rgb::hex(0x57AB5A));
        // Changes outside the tab's folders, when fenced: through a grant,
        // or past the fence.
        let fenced = self.ai.fenced();
        // What is under a repository's row starts past its arrow.
        let inset = 16.0;
        let mut out = Vec::new();
        for n in range {
            let Some(row) = rows.get(n) else { break };
            let on = cursor == Some(n);
            let el = match row {
                Row::Repo { repo: ri, open } => {
                    let (ri, open) = (*ri, *open);
                    let repo = &r.found.repos[ri];
                    let key = r.found.repo_key(ri);
                    let counts = r.found.counts(ri, |i| self.is_viewed(&r.found.changes[i]));
                    let all = counts.changes > 0 && counts.viewed == counts.changes;
                    let path = shed_save::home_relative(&repo.repo.root);
                    let mut tip = path.clone();
                    if repo.outside && fenced {
                        tip.push_str("\nOutside the fence: the session changed files there, through access you granted, or something got past the fence");
                    } else if repo.outside {
                        tip.push_str("\nOutside this tab's folders: the session changed files there");
                    }
                    if !repo.git {
                        tip.push_str("\nNot in a Git repository: its files as they are now");
                    } else if repo.only_edited {
                        tip.push_str("\nNo snapshot of it from the start: only the files the session edited are listed");
                    }
                    tip.push_str(&format!("\n{} {}, {} viewed", counts.changes, if counts.changes == 1 { "change" } else { "changes" }, counts.viewed));
                    if counts.added + counts.removed > 0 {
                        tip.push_str(&format!("; +{} −{} lines", counts.added, counts.removed));
                    }
                    let tag = |text: &'static str, color: Rgb| div().flex_none().px_1().rounded_sm().bg(hsla_alpha(color, 0.15)).text_size(px(10.0 * z)).text_color(hsla(ui.ink(color))).child(text);
                    let small = |text: String, color: Rgb| div().flex_none().text_size(px(11.0 * z)).text_color(hsla(color)).child(text);
                    div()
                        .id(("review-repo", ri))
                        .debug_selector(move || format!("review-repo-{ri}"))
                        .h(h)
                        .w_full()
                        .px_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(on, |d| d.bg(hsla_alpha(accent, 0.2)))
                        .when(!on, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))))
                        .tooltip(menu::tooltip_text(tip))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_review_row(key.clone(), cx)))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            let entries = this.review_repo_menu(ri);
                            this.open_menu(e.position, entries, cx);
                        }))
                        .child(div().flex_none().w(px(10.0)).text_color(hsla(ui.text_dim)).child(if open { "▾" } else { "▸" }))
                        .child(svg().path(icon(if repo.git { "branch" } else { "folder" })).size(px(12.0)).flex_none().text_color(hsla(ui.text_dim)))
                        .child(div().flex_none().max_w(px(150.0)).truncate().font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(ui.text)).child(repo.name.clone()))
                        .when(repo.outside && fenced, |d| d.child(tag("outside the fence", red)))
                        .when(repo.outside && !fenced, |d| d.child(tag("outside", amber)))
                        .when(!repo.git, |d| d.child(tag("not in Git", grey)))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(path))
                        .when(counts.added > 0, |d| d.child(small(format!("+{}", counts.added), ui.ink(green))))
                        .when(counts.removed > 0, |d| d.child(small(format!("−{}", counts.removed), ui.ink(red))))
                        .child(small(format!("☑ {}/{}", counts.viewed, counts.changes), if all { ui.ink(accent) } else { ui.text_dim }))
                        .into_any_element()
                }
                Row::Section { section, count, meanwhile, .. } => {
                    let (title, color) = match section {
                        Section::Unstaged => ("NOT STAGED", grey),
                        Section::File => ("AS THEY ARE NOW", grey),
                        Section::Staged => ("STAGED", blue),
                        Section::Committed => ("COMMITTED", amber),
                    };
                    let pad = inset + 4.0 + if *meanwhile { MEANWHILE_INSET } else { 0.0 };
                    div().w_full().h(h).pl(px(pad)).pr_2().pb_0p5().flex().items_end().text_size(px(11.0 * z)).text_color(hsla(ui.ink(color))).child(format!("{title} ({count})")).into_any_element()
                }
                Row::Meanwhile { repo: ri, open, count } => {
                    let (ri, open, count) = (*ri, *open, *count);
                    let key = r.found.meanwhile_key(ri);
                    let tip = if r.found.commands {
                        "Files that changed since this began that none of this session's edits touched. Its commands may have changed them, or another session, you or a tool did. Not counted above."
                    } else {
                        "Files that changed since this began that this session did not edit: another session's, yours, or a tool's. Not counted above."
                    };
                    div()
                        .id(("review-meanwhile", ri))
                        .debug_selector(move || format!("review-meanwhile-{ri}"))
                        .h(h)
                        .w_full()
                        .pl(px(inset))
                        .pr_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(on, |d| d.bg(hsla_alpha(accent, 0.2)))
                        .when(!on, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))))
                        .tooltip(menu::tooltip(tip))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_review_row(key.clone(), cx)))
                        .child(div().flex_none().w(px(10.0)).text_color(hsla(ui.text_dim)).child(if open { "▾" } else { "▸" }))
                        .child(div().flex_1().min_w_0().truncate().italic().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(r.found.meanwhile_title()))
                        .child(div().flex_none().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(count.to_string()))
                        .into_any_element()
                }
                Row::Commit { repo: ri, commit: ci } => {
                    let commit = &r.found.repos[*ri].commits[*ci];
                    let color = if commit.pushed { red } else { amber };
                    div()
                        .w_full()
                        .h(h)
                        .pl(px(inset + 4.0))
                        .pr_2()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(11.0 * z))
                        .child(div().flex_none().px_1().rounded_sm().bg(hsla_alpha(color, 0.2)).text_color(hsla(ui.ink(color))).child(if commit.pushed { "PUSHED" } else { "COMMITTED" }))
                        .child(div().flex_none().font_family(mono.clone()).text_color(hsla(ui.text_dim)).child(commit.short.clone()))
                        .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(commit.subject.clone()))
                        .into_any_element()
                }
                Row::CommitActions { repo: ri, commit: ci } => {
                    let (ri, ci) = (*ri, *ci);
                    let repo = &r.found.repos[ri];
                    let commit = &repo.commits[ci];
                    let hash = commit.hash.clone();
                    let mut actions = div().w_full().h(h).pl(px(inset + 4.0)).pr_2().flex().items_center().gap_1().overflow_hidden();
                    // What fits it: back to staged or amended (not pushed, and
                    // nothing pushed after it), or reverted as a new change.
                    if repo.undoable(ci) {
                        let (repo_c, h) = (repo.repo.clone(), hash.clone());
                        actions = actions.child(
                            outline_button(format!("undo-{ri}-{ci}").into(), "Undo (back to staged)", amber, &ui, z)
                                .tooltip(menu::tooltip("Take this commit (and any after it) back out; its changes stay, staged, to change and commit again"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let (repo, to) = (repo_c.clone(), format!("{h}^"));
                                    this.review_op("Undoing the commit…", repo, move |r| r.undo_commits(&to), cx);
                                })),
                        );
                        if ci == 0 {
                            let repo_c = repo.repo.clone();
                            actions = actions.child(
                                outline_button(format!("amend-{ri}").into(), "Amend with Staged", amber, &ui, z)
                                    .tooltip(menu::tooltip("Put what is staged into this commit, same message"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let repo = repo_c.clone();
                                        this.review_op("Amending…", repo, |r| {
                                            let message = r.last_message();
                                            r.commit(&message, true)
                                        }, cx);
                                    })),
                            );
                        }
                    } else if commit.pushed {
                        let (repo_c, h, subject) = (repo.repo.clone(), hash.clone(), commit.subject.clone());
                        actions = actions.child(
                            outline_button(format!("revert-{ri}-{ci}").into(), "Revert…", red, &ui, z)
                                .tooltip(menu::tooltip("Stage the opposite of this commit, to review and commit as a new one (pushed history is not rewritten)"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let (repo, h) = (repo_c.clone(), h.clone());
                                    this.ask_then(
                                        "Revert this commit?",
                                        &format!("“{subject}” is pushed, so it stays. Its opposite is staged instead, for you to change if need be and commit as a new commit."),
                                        "Stage the Revert",
                                        window,
                                        cx,
                                        move |this, cx| this.review_op("Reverting…", repo, move |r| r.revert_staged(&[h]), cx),
                                    );
                                })),
                        );
                    }
                    actions.into_any_element()
                }
                Row::Folder { key, name, depth, changes, open, .. } => {
                    let extra = if key.contains("|meanwhile|") { MEANWHILE_INSET } else { 0.0 };
                    let key = key.clone();
                    let id = SharedString::from(format!("review-folder-{key}"));
                    div()
                        .id(id)
                        .h(h)
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .pl(px(inset + 4.0 + extra + *depth as f32 * 14.0))
                        .pr_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .when(on, |d| d.bg(hsla_alpha(accent, 0.2)))
                        .when(!on, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_review_row(key.clone(), cx)))
                        .child(div().flex_none().w(px(10.0)).text_color(hsla(ui.text_dim)).child(if *open { "▾" } else { "▸" }))
                        .child(svg().path(icon("folder")).size(px(12.0)).flex_none().text_color(hsla(ui.text_dim)))
                        .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(name.clone()))
                        .child(div().flex_none().text_color(hsla(ui.text_dim)).child(changes.len().to_string()))
                        .into_any_element()
                }
                Row::File { change: i, depth } => {
                    let (i, depth) = (*i, *depth);
                    let c = &r.found.changes[i];
                    let seen = self.is_viewed(c);
                    let extra = if c.meanwhile { MEANWHILE_INSET } else { 0.0 };
                    let name = Path::new(&c.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let dir = Path::new(&c.path).parent().map(|p| p.display().to_string()).unwrap_or_default();
                    div()
                        .id(("review-row", i))
                        .debug_selector(move || format!("review-row-{i}"))
                        .h(h)
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .pr_1()
                        .w_full()
                        // In the tree, under its folder (past the folder's arrow).
                        .pl(px(inset + extra + depth.map_or(0.0, |d| 4.0 + d as f32 * 14.0 + 12.0)))
                        .rounded_sm()
                        .cursor_pointer()
                        .when(on, |d| d.bg(hsla_alpha(accent, 0.2)))
                        .when(!on, |d| d.hover(|s| s.bg(hsla(ui.tab_hover))))
                        .on_click(cx.listener(move |this, _, _, cx| this.review_select(i, cx)))
                        .child(
                            div()
                                .id(("review-viewed", i))
                                .flex_none()
                                .cursor_pointer()
                                .text_color(hsla(if seen { ui.ink(accent) } else { ui.text_dim }))
                                .tooltip(menu::tooltip("Viewed (Space)"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_viewed(i, cx);
                                }))
                                .child(if seen { "☑" } else { "☐" }),
                        )
                        .child(div().flex_none().w(px(12.0)).text_color(hsla(status_color(c.code, &ui))).child(c.code.to_string()))
                        .child(div().flex_none().text_color(hsla(if seen { ui.text_dim } else { ui.text })).child(name))
                        .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text_dim)).when(depth.is_none(), |d| d.child(dir)))
                        .into_any_element()
                }
                Row::NoBase { .. } => {
                    const NOTE: &str = "Git's record does not go back to the start of this; commits are not shown.";
                    div().id(("review-nobase", n)).w_full().h(h).pl(px(inset + 4.0)).pr_2().flex().items_center().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).tooltip(menu::tooltip(NOTE)).child(div().flex_1().min_w_0().truncate().child(NOTE)).into_any_element()
                }
            };
            // Each row as wide as the list (a uniform list does not stretch them).
            out.push(div().w_full().h(h).px_1().child(el).into_any_element());
        }
        out
    }

    /// In the diff's place while the list's cursor is on a repository's or
    /// folder's row: what is in it, and what can be done with it.
    fn render_review_heading(&self, key: &str, ui: &UiColors, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = &self.review else { return div().flex_1().into_any_element() };
        let (z, accent) = (self.z(), self.accent);
        let closed = self.ai.review_closed.iter().any(|k| k == key);
        let small = |id: &'static str, icon_name: &'static str, label: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .border_1()
                .border_color(hsla(ui.divider))
                .cursor_pointer()
                .text_size(px(11.0 * z))
                .text_color(hsla(ui.text))
                .hover(|s| s.bg(hsla(ui.tab_hover)))
                .child(svg().path(icon(icon_name)).size(px(12.0)).flex_none().text_color(hsla(ui.text_dim)))
                .child(label)
        };
        let tag = |text: &'static str, color: Rgb| div().flex_none().px_1().rounded_sm().bg(hsla_alpha(color, 0.15)).text_size(px(11.0 * z)).text_color(hsla(ui.ink(color))).child(text);
        let words = |changes: usize, viewed: usize| format!("{changes} {}, {viewed} viewed", if changes == 1 { "change" } else { "changes" });
        let mut body = div().id("review-heading").debug_selector(|| "review-heading".into()).flex_1().min_w_0().h_full().flex().flex_col().gap_2().p_4();
        // (A group of changes made meanwhile is kept when open.)
        let closed = closed != Found::is_meanwhile_key(key);
        let k = key.to_string();
        let toggle = small("review-heading-toggle", if closed { "expand-all" } else { "collapse-all" }, if closed { "Expand" } else { "Collapse" })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_review_row(k.clone(), cx)));
        if let Some(ri) = (0..r.found.repos.len()).find(|&ri| r.found.meanwhile_key(ri) == key) {
            let count = r.found.meanwhile_count(ri);
            let about = if r.found.commands {
                "Files that changed since this began that none of this session's edits touched. Its shell commands may have changed them (what a command changes cannot be told), or another session, you or a tool did."
            } else {
                "Files that changed since this began that this session did not edit: another session's, yours, or a tool's."
            };
            body = body
                .child(div().text_size(px(15.0 * z)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(ui.text)).child(r.found.meanwhile_title()))
                .child(div().text_color(hsla(ui.text_dim)).child(format!("{} · {count} {}", r.found.repos[ri].name, if count == 1 { "file" } else { "files" })))
                .child(div().text_color(hsla(ui.text)).child(about))
                .child(div().text_color(hsla(ui.text_dim)).child("Not counted in the repository's numbers, nor in Explain All."))
                .child(div().flex().child(toggle));
        } else if let Some(ri) = (0..r.found.repos.len()).find(|&ri| r.found.repo_key(ri) == key) {
            let repo = &r.found.repos[ri];
            let counts = r.found.counts(ri, |i| self.is_viewed(&r.found.changes[i]));
            let all = counts.changes > 0 && counts.viewed == counts.changes;
            let mut line = words(counts.changes, counts.viewed);
            if counts.added + counts.removed > 0 {
                line.push_str(&format!(" · +{} −{} lines", counts.added, counts.removed));
            }
            let root = repo.repo.root.clone();
            body = body
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .child(svg().path(icon(if repo.git { "branch" } else { "folder" })).size(px(14.0)).flex_none().text_color(hsla(ui.text_dim)))
                        .child(div().text_size(px(15.0 * z)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(ui.text)).child(repo.name.clone()))
                        .when(repo.outside && self.ai.fenced(), |d| d.child(tag("outside the fence: through access you granted, or past the fence", ui.danger)))
                        .when(repo.outside && !self.ai.fenced(), |d| d.child(tag("outside this tab's folders", Rgb::hex(0xC69026))))
                        .when(!repo.git, |d| d.child(tag("not in a Git repository", ui.text_dim))),
                )
                .child(div().text_color(hsla(ui.text_dim)).child(shed_save::home_relative(&repo.repo.root)))
                .child(div().text_color(hsla(if all { ui.ink(accent) } else { ui.text })).child(line))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .child(toggle)
                        .child(small("review-heading-viewed", "check", if all { "Mark All Not Viewed" } else { "Mark All Viewed" }).on_click(cx.listener(move |this, _, _, cx| this.review_mark_repo(ri, !all, cx))))
                        .child(small("review-heading-project", "project", "Open in Project Tab").on_click(cx.listener(move |this, _, _, cx| this.review_open_folder(root.clone(), cx)))),
                );
        } else {
            let rows = self.review_rows();
            let Some(Row::Folder { name, changes, .. }) = rows.iter().find(|row| matches!(row, Row::Folder { key: k, .. } if k == key)) else { return div().flex_1().into_any_element() };
            let viewed = changes.iter().filter(|&&i| self.is_viewed(&r.found.changes[i])).count();
            body = body
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(svg().path(icon("folder")).size(px(14.0)).flex_none().text_color(hsla(ui.text_dim)))
                        .child(div().text_size(px(15.0 * z)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(ui.text)).child(name.clone())),
                )
                .child(div().text_color(hsla(ui.text)).child(words(changes.len(), viewed)))
                .child(div().flex().child(toggle));
        }
        body.child(div().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(if closed { "Closed: Enter, Space or → opens it." } else { "Enter, Space or ← closes it; ↓ goes into it." }))
            .into_any_element()
    }

    fn render_review_diff(&self, i: usize, c: &Change, ui: &UiColors, mono: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = &self.review else { return div().into_any_element() };
        let z = self.z();
        let repo = r.found.repos[c.repo].repo.clone();
        let full = repo.root.join(&c.path);
        let (red, green) = (Rgb::hex(0xE5534B), Rgb::hex(0x57AB5A));
        let small = |id: SharedString, label: &'static str, color: Rgb| {
            div()
                .id(id)
                .flex_none()
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_size(px(11.0 * z))
                .text_color(hsla(ui.ink(color)))
                .hover(move |s| s.bg(hsla_alpha(color, 0.15)))
                .child(label)
        };
        let (layer_label, layer_color) = match &c.layer {
            Layer::Unstaged { untracked: true } => ("new, not staged", ui.text_dim),
            Layer::Unstaged { .. } => ("not staged", ui.text_dim),
            Layer::Staged => ("staged", Rgb::hex(0x539BF5)),
            Layer::Committed { pushed: false, .. } => ("committed, not pushed", Rgb::hex(0xC69026)),
            Layer::Committed { pushed: true, .. } => ("pushed", ui.danger),
            Layer::File => ("not in Git: as it is now", ui.text_dim),
        };
        let path = c.path.clone();
        let remote = r.marks.is_some();
        let mut bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(hsla(ui.divider))
            .child(div().font_family(mono.to_string()).text_color(hsla(ui.text)).child(c.path.clone()))
            .child(div().px_1().rounded_sm().bg(hsla_alpha(layer_color, 0.2)).text_size(px(11.0 * z)).text_color(hsla(ui.ink(layer_color))).child(layer_label))
            .when(c.meanwhile, |d| {
                let title = if r.found.commands { "changed meanwhile, maybe by a command" } else { "changed meanwhile, not by this session" };
                d.child(div().px_1().rounded_sm().border_1().border_color(hsla(ui.divider)).text_size(px(11.0 * z)).italic().text_color(hsla(ui.text_dim)).child(title))
            })
            .child(div().flex_1());
        match &c.layer {
            _ if remote => {}
            Layer::Unstaged { untracked } => {
                let (p1, p2, repo1, repo2, untracked) = (path.clone(), path.clone(), repo.clone(), repo.clone(), *untracked);
                bar = bar
                    .child(small(format!("stage-file-{i}").into(), "Stage", green).on_click(cx.listener(move |this, _, _, cx| {
                        let p = vec![p1.clone()];
                        this.review_op("Staging…", repo1.clone(), move |r| r.stage(&p).map(|_| String::new()), cx);
                    })))
                    .child(small(format!("discard-file-{i}").into(), "Discard…", red).on_click(cx.listener(move |this, _, window, cx| {
                        let (p, repo) = (p2.clone(), repo2.clone());
                        this.ask_then(&format!("Discard the changes to {p}?"), "They are lost: Git cannot bring them back.", "Discard", window, cx, move |this, cx| {
                            let (tracked, untracked_files) = if untracked { (Vec::new(), vec![p]) } else { (vec![p], Vec::new()) };
                            this.review_op("Discarding…", repo, move |r| r.discard(&tracked, &untracked_files).map(|_| String::new()), cx);
                        });
                    })));
            }
            Layer::Staged => {
                let (p1, repo1) = (path.clone(), repo.clone());
                bar = bar.child(small(format!("unstage-file-{i}").into(), "Unstage", ui.text_dim).on_click(cx.listener(move |this, _, _, cx| {
                    let p = vec![p1.clone()];
                    this.review_op("Unstaging…", repo1.clone(), move |r| r.unstage(&p).map(|_| String::new()), cx);
                })));
            }
            Layer::Committed { .. } | Layer::File => {}
        }
        // What changed and why, asked aside.
        let explaining = r.explaining.contains(&r.found.key(c));
        if self.ai.session.is_some() && !explaining && r.explaining.is_empty() {
            bar = bar.child(
                small(format!("explain-{i}").into(), "Explain", self.accent)
                    .tooltip(menu::tooltip("Ask a copy of this session what changed here and why; the session itself is left as it is"))
                    .on_click(cx.listener(move |this, _, _, cx| this.explain(vec![i], cx))),
            );
        }
        // A side conversation about this file's changes.
        if self.ai.session.is_some() {
            let key = r.found.file_key(c);
            let on = r.ask.as_ref().is_some_and(|a| a.about == key);
            bar = bar.child(
                small(format!("ask-{i}").into(), "Ask…", self.accent)
                    .debug_selector(|| "review-ask".into())
                    .when(on, |b| b.bg(hsla_alpha(self.accent, 0.15)))
                    .tooltip(menu::tooltip("Ask a copy of this session about this file's changes, in a conversation on the side (A); the session itself is left as it is"))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_ask_file(i, window, cx))),
            );
        }
        // The file itself: open in its project tab, shown in its Files.
        // (Another workspace's file is not on this disk: shown unless deleted.)
        if if remote { c.code != 'D' } else { full.is_file() } {
            bar = bar.child(
                small(format!("edit-file-{i}").into(), "Go to File", self.accent)
                    .tooltip(crate::menu::tooltip("Open the file in its project tab, and show where it is in Files"))
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to_file(full.clone(), cx))),
            );
        }

        // The diff, as in a project tab: unified or side by side; a
        // picture's two versions side by side.
        let count = diff_layout(&c.hunks, r.side).len();
        let lines = if let Some(Some((old, new))) = r.pictures.get(i) {
            div().flex_1().min_h_0().bg(hsla(ui.background)).child(crate::picture::pair(&format!("review-picture-{i}"), old.as_ref(), new.as_ref(), ui, 11.0 * z)).into_any_element()
        } else if c.hunks.is_empty() {
            let why = match (&c.layer, c.code) {
                (Layer::File, 'D') => "Not there any more.",
                (Layer::File, _) => "Nothing to show: an empty or binary file.",
                _ => "No differences in the text (a binary file, or only its mode).",
            };
            div().flex_1().p_3().text_color(hsla(ui.text_dim)).child(why).into_any_element()
        } else {
            let list = uniform_list("review-diff", count, cx.processor(|this, range, _, cx| this.render_review_rows(range, cx))).track_scroll(&r.diff_scroll).flex_1().min_h_0();
            crate::scrollbar::with_bar(list, crate::scrollbar::Source::uniform(&r.diff_scroll), &r.diff_bar, ui).flex_1().into_any_element()
        };
        let side = r.side;
        let pictures = c.pictures.is_some();
        bar = bar.when(!pictures, |bar| bar.child(
            div()
                .id("review-side")
                .flex_none()
                .px_1p5()
                .rounded_sm()
                .border_1()
                .border_color(hsla(ui.divider))
                .cursor_pointer()
                .text_size(px(11.0 * z))
                .text_color(hsla(ui.text_dim))
                .hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text)))
                .tooltip(menu::tooltip(if side { "Show the change as one column (S)" } else { "Show the old and new text side by side (S)" }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(r) = &mut this.review {
                        r.side = !side;
                    }
                    cx.notify();
                }))
                .child(if side { "Unified" } else { "Side by Side" }),
        ));
        let why = self.explanation(c).map(|(text, current)| {
            div()
                .flex_none()
                .mx_3()
                .mt_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .border_l_2()
                .border_color(hsla(if current { self.accent } else { ui.divider }))
                .bg(hsla_alpha(self.accent, if current { 0.08 } else { 0.03 }))
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().text_size(px(11.0 * z)).text_color(hsla(ui.text_dim)).child(if current { "Why" } else { "Why (of an earlier version: the change differs since)" }))
                .child(div().text_color(hsla(if current { ui.text } else { ui.text_dim })).child(text))
        });
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(bar)
            .children(why)
            .when(explaining, |d| d.child(div().mx_3().mt_2().text_size(px(12.0 * z)).text_color(hsla(ui.ink(self.accent))).child("Asking what changed here and why…")))
            .child(lines)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shed_model::{BenchId, TabId};

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    fn repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        for (k, v) in [("user.email", "t@example.com"), ("user.name", "T"), ("commit.gpgsign", "false")] {
            git(dir, &["config", k, v]);
        }
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-qm", "first"]);
    }

    /// The repositories as the turn of `said()` began, as the keeper takes them.
    fn began(roots: &[&Path]) -> shed_model::TurnSnapshot {
        let repos = roots
            .iter()
            .map(|root| {
                let repo = Repo::find(root).unwrap();
                let s = repo.snapshot(&shed_git::snapshot::Limits::within(std::time::Duration::from_secs(20))).unwrap();
                shed_model::RepoSnapshot { root: repo.root, head: s.head, tree: s.tree }
            })
            .collect();
        shed_model::TurnSnapshot { at: 1000, uuid: "u1".into(), session: "s".into(), prompt: true, first: true, pending: false, repos }
    }

    /// The message whose turn `began` took (found by its id; no time, so
    /// no commits by the reflog where there is no snapshot).
    fn said() -> shed_ai::Entry {
        shed_ai::Entry::User { text: "go".into(), images: 0, at: 0, pictures: Vec::new(), uuid: "u1".into() }
    }

    /// The session writing a file.
    fn wrote(f: &Path) -> shed_ai::Entry {
        shed_ai::Entry::Tool(shed_ai::Tool { name: "Write".into(), file: Some(f.display().to_string()), result: Some("ok".into()), ..Default::default() })
    }

    /// A repository the session changed a file in, outside the tab's
    /// folder, is in the review under a heading of its own.
    #[gpui::test]
    fn changes_outside_the_tabs_folders_are_reviewed_under_their_repository(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let dir = tempfile::tempdir().unwrap();
        let (work, other) = (dir.path().join("work"), dir.path().join("other"));
        repo(&work);
        repo(&other);
        let snapshot = began(&[&work]);
        std::fs::write(work.join("a.txt"), "a, here\n").unwrap();
        std::fs::write(other.join("b.txt"), "b\n").unwrap();
        // (Someone else's, there: not in the review, nothing to tell it by.)
        std::fs::write(other.join("theirs.txt"), "theirs\n").unwrap();
        let folder = work.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let ai = shed_model::AiTab { folder, session: Some("s".into()), snapshots: vec![snapshot], ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), crate::keeper_conn::KeeperConn::detached(), crate::settings::Settings::default(), cx)
        });
        view.update(cx, |v, _| {
            v.entries = vec![said(), wrote(&work.join("a.txt")), wrote(&other.join("b.txt"))];
        });
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(Scope::Turn, window, cx)));
        // (The review is read off the UI thread.)
        for _ in 0..200 {
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.review.as_ref().is_some_and(|r| r.loading.is_none())) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        view.read_with(cx, |v, _| {
            let found = &v.review.as_ref().unwrap().found;
            let repos: Vec<(&str, bool)> = found.repos.iter().map(|r| (r.name.as_str(), r.outside)).collect();
            assert_eq!(repos, [("work", false), ("other", true)]);
            assert_eq!(found.changes.iter().map(|c| c.path.as_str()).collect::<Vec<_>>(), ["a.txt", "b.txt"]);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("review-repo-1").is_some(), "the other repository's heading is drawn");
        assert!(cx.debug_bounds("review-note").is_none(), "compared with the turn's snapshot: no note");
    }

    /// Files that changed since the turn began that the session did not
    /// edit: a group of their own, closed at first, not counted; opened by
    /// a click and kept open. Without a snapshot, a note says less is shown.
    #[gpui::test]
    fn changes_made_meanwhile_are_a_group_closed_at_first(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        repo(&work);
        let snapshot = began(&[&work]);
        std::fs::write(work.join("a.txt"), "a, by Claude\n").unwrap();
        std::fs::write(work.join("theirs.txt"), "another session's\n").unwrap();
        let folder = work.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let ai = shed_model::AiTab { folder, session: Some("s".into()), snapshots: vec![snapshot], ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), crate::keeper_conn::KeeperConn::detached(), crate::settings::Settings::default(), cx)
        });
        cx.update(|window, _| window.activate());
        view.update(cx, |v, _| {
            v.settings.config.git.tree = false;
            v.entries = vec![said(), wrote(&work.join("a.txt"))];
        });
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(Scope::Turn, window, cx)));
        settle(&view, cx);
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), ["v work", "  Unstaged", "    a.txt", "  > meanwhile (1)"]);
            assert_eq!(v.review_count, Some(1), "only the session's own are counted");
            let r = v.review.as_ref().unwrap();
            assert_eq!(r.found.counts(0, |_| false).changes, 1);
        });
        assert!(cx.debug_bounds("review-meanwhile-0").is_some(), "the group's row is drawn");
        assert!(cx.debug_bounds("review-note").is_none());
        click(cx, "review-meanwhile-0");
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), ["v work", "  Unstaged", "    a.txt", "  v meanwhile (1)", "  Unstaged", "    theirs.txt"]);
            assert_eq!(v.ai.review_closed, [format!("{}|meanwhile", work.display())], "kept open");
            assert_eq!(cursor(v), "work/a.txt");
        });
        // The keys: onto the group (in the diff's place), into its file, and
        // ← back up to it; Collapse All closes it again.
        cx.simulate_keystrokes("down");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[meanwhile]");
        assert!(cx.debug_bounds("review-heading").is_some(), "the group in the diff's place");
        cx.simulate_keystrokes("down");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "work/theirs.txt");
        cx.simulate_keystrokes("left");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[meanwhile]");
        view.update(cx, |v, cx| v.review_collapse_all(true, cx));
        view.update(cx, |v, cx| v.review_collapse_all(false, cx));
        assert_eq!(view.read_with(cx, |v, _| shown(v)), ["v work", "  Unstaged", "    a.txt", "  > meanwhile (1)"]);

        // Without the snapshot (a turn from before them): the session's own
        // file only, and a note.
        view.update(cx, |v, _| v.ai.snapshots.clear());
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(Scope::Turn, window, cx)));
        settle(&view, cx);
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), ["v work", "  Unstaged", "    a.txt"]);
            assert_eq!(v.review.as_ref().unwrap().found.note(Scope::Turn), Some("Older turn: only files Claude edited itself are shown"));
        });
        assert!(cx.debug_bounds("review-note").is_some(), "the note is drawn");
    }

    fn settle(view: &Entity<AiView>, cx: &mut gpui::VisualTestContext) {
        for _ in 0..200 {
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.count_task.is_none() && v.review.as_ref().is_none_or(|r| r.loading.is_none())) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        cx.run_until_parked();
    }

    fn click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center();
        let modifiers = gpui::Modifiers::none();
        let button = gpui::MouseButton::Left;
        cx.simulate_event(gpui::MouseDownEvent { position: at, modifiers, button, click_count: 1, first_mouse: false });
        cx.simulate_event(gpui::MouseUpEvent { position: at, modifiers, button, click_count: 1 });
        cx.run_until_parked();
    }

    /// Conversation | Review above the conversation: the review a click
    /// away, its count of changes beside it, and back again; Ctrl+Shift+R
    /// goes there and back too.
    #[gpui::test]
    fn the_switch_goes_between_the_conversation_and_the_review(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        repo(&work);
        let snapshot = began(&[&work]);
        std::fs::write(work.join("a.txt"), "a, here\n").unwrap();
        std::fs::write(work.join("b.txt"), "b\n").unwrap();
        let folder = work.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let ai = shed_model::AiTab { folder, session: Some("s".into()), snapshots: vec![snapshot], ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), crate::keeper_conn::KeeperConn::detached(), crate::settings::Settings::default(), cx)
        });
        cx.update(|window, _| window.activate());
        view.update(cx, |v, _| v.entries = vec![said(), wrote(&work.join("a.txt")), wrote(&work.join("b.txt"))]);
        // The conversation shown: the changes are counted for the switch.
        view.update(cx, |v, cx| v.count_review(cx));
        settle(&view, cx);
        assert_eq!(view.read_with(cx, |v, _| v.review_count), Some(2));
        assert!(cx.debug_bounds("ai-switch-count").is_some(), "the count is beside Review");

        click(cx, "ai-switch-review");
        settle(&view, cx);
        view.read_with(cx, |v, _| assert_eq!(v.review.as_ref().map(|r| r.found.changes.len()), Some(2)));
        assert!(cx.debug_bounds("ai-switch-conversation").is_some(), "the switch stays above the review");
        click(cx, "ai-switch-conversation");
        assert!(view.read_with(cx, |v, _| v.review.is_none()));

        // The keys: there, and back.
        let key = if cfg!(target_os = "macos") { "cmd-shift-r" } else { "ctrl-shift-r" };
        view.update_in(cx, |v, window, cx| window.focus(&v.focus_target(cx), cx));
        cx.simulate_keystrokes(key);
        settle(&view, cx);
        assert!(view.read_with(cx, |v, _| v.review.is_some()));
        cx.simulate_keystrokes(key);
        assert!(view.read_with(cx, |v, _| v.review.is_none()));
    }

    /// The list as text: each row, a repository's with its arrow.
    fn shown(v: &AiView) -> Vec<String> {
        let r = v.review.as_ref().unwrap();
        v.review_rows()
            .iter()
            .map(|row| match row {
                Row::Repo { repo, open } => format!("{} {}", if *open { "v" } else { ">" }, r.found.repos[*repo].name),
                Row::Section { section, .. } => format!("  {section:?}"),
                Row::File { change, .. } => format!("    {}", r.found.changes[*change].path),
                Row::Folder { name, open, .. } => format!("  {} {name}/", if *open { "v" } else { ">" }),
                Row::Meanwhile { open, count, .. } => format!("  {} meanwhile ({count})", if *open { "v" } else { ">" }),
                Row::Commit { .. } | Row::CommitActions { .. } | Row::NoBase { .. } => "  (commit)".into(),
            })
            .collect()
    }

    /// Where the cursor is: a change's path, or a heading's key's last part.
    fn cursor(v: &AiView) -> String {
        let r = v.review.as_ref().unwrap();
        match (r.selected, &r.heading) {
            (Some(i), _) => format!("{}/{}", r.found.repos[r.found.changes[i].repo].name, r.found.changes[i].path),
            (None, Some(key)) => match key.rsplit_once('|') {
                Some((_, folder)) => format!("[{}]", folder.trim_end_matches('/')),
                None => format!("[{}]", Path::new(key).file_name().unwrap().to_string_lossy()),
            },
            (None, None) => String::new(),
        }
    }

    /// Two repositories of the tab's, one outside its folders and a folder
    /// outside Git, each a node of the list: closed and opened by a click,
    /// the keys, Collapse All and Expand All, the cursor never on a hidden
    /// file, Mark All Viewed, and what is closed kept as the review opens again.
    #[gpui::test]
    fn repositories_are_nodes_of_the_list_that_close(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let dir = tempfile::tempdir().unwrap();
        let (work, lib, other, notes) = (dir.path().join("work"), dir.path().join("lib"), dir.path().join("other"), dir.path().join("notes"));
        for r in [&work, &lib, &other] {
            repo(r);
        }
        std::fs::create_dir_all(&notes).unwrap();
        let snapshot = began(&[&work, &lib]);
        std::fs::write(work.join("a.txt"), "a, here\nand more\n").unwrap();
        std::fs::write(work.join("c.txt"), "c\n").unwrap();
        std::fs::write(lib.join("a.txt"), "a, in lib\n").unwrap();
        std::fs::write(other.join("b.txt"), "b\n").unwrap();
        std::fs::write(notes.join("todo.txt"), "todo\n").unwrap();
        let (folder, add) = (work.clone(), lib.clone());
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let ai = shed_model::AiTab { folder, add_dirs: vec![add], session: Some("s".into()), snapshots: vec![snapshot], ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), crate::keeper_conn::KeeperConn::detached(), crate::settings::Settings::default(), cx)
        });
        cx.update(|window, _| window.activate());
        view.update(cx, |v, _| {
            v.settings.config.git.tree = false;
            let files = [work.join("a.txt"), work.join("c.txt"), lib.join("a.txt"), other.join("b.txt"), notes.join("todo.txt")];
            v.entries = std::iter::once(said()).chain(files.iter().map(|f| wrote(f))).collect();
        });
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(Scope::Turn, window, cx)));
        settle(&view, cx);
        let all = ["v work", "  Unstaged", "    a.txt", "    c.txt", "v lib", "  Unstaged", "    a.txt", "v other", "  Unstaged", "    b.txt", "v notes", "  File", "    todo.txt"];
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), all);
            assert_eq!(cursor(v), "work/a.txt");
            // Its numbers: two changes, lines added and removed, none viewed.
            let r = v.review.as_ref().unwrap();
            let n = r.found.counts(0, |_| false);
            assert_eq!((n.changes, n.added, n.removed, n.viewed), (2, 3, 1, 0));
        });
        for ri in 0..4 {
            assert!(cx.debug_bounds(Box::leak(format!("review-repo-{ri}").into_boxed_str())).is_some(), "repository {ri}'s row is drawn");
        }

        // A click closes the tab's repository: the file selected in it gives way to its row.
        click(cx, "review-repo-0");
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v)[..2], ["> work", "v lib"]);
            assert_eq!(cursor(v), "[work]");
            assert_eq!(v.ai.review_closed, [work.display().to_string()]);
        });
        assert!(cx.debug_bounds("review-row-0").is_none(), "its files are not drawn");
        assert!(cx.debug_bounds("review-heading").is_some(), "the repository in the diff's place");

        // The keys: ↓ to the next repository's row, then into it; ↑ back,
        // skipping what is hidden; Enter and Space open and close; ←/→ too.
        cx.simulate_keystrokes("down");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[lib]");
        cx.simulate_keystrokes("j");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "lib/a.txt");
        cx.simulate_keystrokes("left");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[lib]", "← goes up to the repository");
        cx.simulate_keystrokes("up");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[work]");
        cx.simulate_keystrokes("enter");
        assert_eq!(view.read_with(cx, |v, _| shown(v)), all);
        cx.simulate_keystrokes("down");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "work/a.txt");
        cx.simulate_keystrokes("up space");
        assert_eq!(view.read_with(cx, |v, _| shown(v)[..2].to_vec()), ["> work", "v lib"]);
        cx.simulate_keystrokes("right");
        assert_eq!(view.read_with(cx, |v, _| shown(v)), all);
        cx.simulate_keystrokes("right");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "work/a.txt", "→ on an open repository goes into it");
        // A folder outside Git's row closes with ←, from a file in it.
        view.update(cx, |v, cx| v.review_select(4, cx));
        cx.simulate_keystrokes("left left");
        assert_eq!(view.read_with(cx, |v, _| (cursor(v), shown(v).last().cloned().unwrap())), ("[notes]".to_string(), "> notes".to_string()));

        // Collapse All: only the repositories' rows; Expand All: everything.
        click(cx, "review-collapse-all");
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), ["> work", "> lib", "> other", "> notes"]);
            assert_eq!(v.ai.review_closed.len(), 4);
        });
        view.update(cx, |v, cx| v.review_select(2, cx));
        click(cx, "review-expand-all");
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), all);
            assert!(v.ai.review_closed.is_empty());
        });

        // Collapse Others; Mark All Viewed, for one repository.
        view.update(cx, |v, cx| v.review_collapse_others(1, cx));
        assert_eq!(view.read_with(cx, |v, _| shown(v)), ["> work", "v lib", "  Unstaged", "    a.txt", "> other", "> notes"]);
        let menu: Vec<String> = view.read_with(cx, |v, _| v.review_repo_menu(1).iter().filter_map(|e| if let menu::MenuEntry::Item { label, .. } = e { Some(label.to_string()) } else { None }).collect());
        assert_eq!(menu, ["Collapse", "Collapse Others", "Mark All Viewed", "Copy Path", "Open in Project Tab"]);
        view.update(cx, |v, cx| v.review_mark_repo(1, true, cx));
        view.read_with(cx, |v, _| {
            let r = v.review.as_ref().unwrap();
            assert_eq!(r.found.counts(1, |i| v.is_viewed(&r.found.changes[i])).viewed, 1);
            assert_eq!(r.found.counts(0, |i| v.is_viewed(&r.found.changes[i])).viewed, 0, "the others' are left as they were");
        });
        assert!(view.read_with(cx, |v, _| v.review_repo_menu(1).iter().any(|e| matches!(e, menu::MenuEntry::Item { label, .. } if label == "Mark All Not Viewed"))));

        // Closed again as the review opens again: the first file shown is selected.
        cx.update(|window, cx| view.update(cx, |v, cx| v.close_review(window, cx)));
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(Scope::Turn, window, cx)));
        settle(&view, cx);
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), ["> work", "v lib", "  Unstaged", "    a.txt", "> other", "> notes"]);
            assert_eq!(cursor(v), "lib/a.txt");
        });
        // N goes over what is shown only: lib's one change is viewed, so it stays.
        cx.simulate_keystrokes("n");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "lib/a.txt");
    }

    /// By folder (`[git] tree`), folders close too, and a folder closed
    /// over the selected file takes the cursor.
    #[gpui::test]
    fn folders_close_under_their_repository(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        repo(&work);
        let snapshot = began(&[&work]);
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::write(work.join("src/x.rs"), "x\n").unwrap();
        std::fs::write(work.join("a.txt"), "a, here\n").unwrap();
        let folder = work.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let ai = shed_model::AiTab { folder, session: Some("s".into()), snapshots: vec![snapshot], ..Default::default() };
            AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), crate::keeper_conn::KeeperConn::detached(), crate::settings::Settings::default(), cx)
        });
        cx.update(|window, _| window.activate());
        view.update(cx, |v, _| {
            v.settings.config.git.tree = true;
            v.entries = vec![said(), wrote(&work.join("src/x.rs")), wrote(&work.join("a.txt"))];
        });
        cx.update(|window, cx| view.update(cx, |v, cx| v.open_review(Scope::Session, window, cx)));
        settle(&view, cx);
        // A single repository still has its row: its numbers, Collapse All.
        assert_eq!(view.read_with(cx, |v, _| shown(v)), ["v work", "  Unstaged", "  v src/", "    src/x.rs", "    a.txt"]);
        let x = view.read_with(cx, |v, _| v.review.as_ref().unwrap().found.changes.iter().position(|c| c.path == "src/x.rs").unwrap());
        view.update(cx, |v, cx| v.review_select(x, cx));
        cx.simulate_keystrokes("left");
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[src]", "← goes up to the folder");
        cx.simulate_keystrokes("space");
        view.read_with(cx, |v, _| {
            assert_eq!(shown(v), ["v work", "  Unstaged", "  > src/", "    a.txt"]);
            assert_eq!(v.ai.review_closed, [format!("{}|worktree|src/", work.display())]);
        });
        // Closing the repository over it: the cursor to the repository's row.
        view.update(cx, |v, cx| v.review_select(x, cx));
        assert_eq!(view.read_with(cx, |v, _| cursor(v)), "[src]", "a hidden file is not selected");
        view.update(cx, |v, cx| v.review_collapse_all(true, cx));
        assert_eq!(view.read_with(cx, |v, _| (shown(v), cursor(v))), (vec!["> work".to_string()], "[work]".to_string()));
    }
}
