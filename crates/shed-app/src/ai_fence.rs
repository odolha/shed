//! An AI tab's fence, in its view: the footer's chip ("Fenced", or a dim
//! "Not fenced") and its menu, Grant Access (a form above the prompt: the
//! folders, read only or read and write, for how long), and the strip of
//! grants in force with the time left and Take Back. The keeper keeps the
//! fence and the grants (`AiTab::fence`, `grants`); this only asks.

use std::path::PathBuf;

use gpui::{AnyElement, Context, div, prelude::*, px, svg};
use shed_model::{AccessGrant, GrantFor, Rgb};
use shed_proto::{AiChange, ClientMsg};

use super::{AiView, unix_now};
use crate::assets::icon;
use crate::menu::{self, MenuEntry};
use crate::theme::{UiColors, hsla, hsla_alpha};

/// How long a grant lasts, as the form offers it.
pub(super) const DURATIONS: [(GrantFor, &str); 5] = [
    (GrantFor::Minutes(15), "15 min"),
    (GrantFor::Minutes(60), "1 hour"),
    (GrantFor::Minutes(240), "4 hours"),
    (GrantFor::Session, "This conversation"),
    (GrantFor::UntilRevoked, "Until I take it back"),
];

/// The Grant Access form, while open.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct GrantForm {
    /// The folders chosen (`~` for the whole home folder).
    pub paths: Vec<PathBuf>,
    pub write: bool,
    pub duration: GrantFor,
}

/// A grant as the strip and the menu say it: what, where, for how long.
pub(super) fn grant_text(g: &AccessGrant, now: u64) -> String {
    let what = if g.write { "read and change" } else { "read" };
    let left = match g.until {
        Some(u) => match u.saturating_sub(now) {
            0..60 => "under a minute left".to_string(),
            s @ 60..3600 => format!("{} min left", s / 60),
            s => format!("{} h {} min left", s / 3600, s % 3600 / 60),
        },
        None if g.this_session => "for this conversation".into(),
        None => "until you take it back".into(),
    };
    format!("Claude may {what} {} · {left}", shed_save::home_relative(&g.path))
}

impl AiView {
    /// The footer chip's word for the fence.
    pub(super) fn fence_label(&self) -> &'static str {
        match (self.ai.fenced(), self.ai.sandbox) {
            (false, _) => "Not fenced",
            (true, true) => "Fenced",
            (true, false) => "Fenced · files",
        }
    }

    pub(super) fn fence_tip(&self) -> String {
        let folders = std::iter::once(&self.ai.folder).chain(&self.ai.add_dirs).map(|p| shed_save::home_relative(p)).collect::<Vec<_>>().join(", ");
        match (self.ai.fenced(), self.ai.sandbox) {
            (false, _) => "Not fenced: Claude may read and change files anywhere you can (as auto mode or your answers let it). Click to fence it again".into(),
            (true, true) => format!(
                "Fenced: Claude reads and changes only {folders} (and caches, toolchains, temporary files); the rest of your home folder is hidden from its tools and commands. Click to grant access for a while, or to turn it off"
            ),
            (true, false) => format!(
                "Fenced, for Claude's file tools: it reads and changes only {folders}. Its shell commands are not sandboxed on this computer (install bubblewrap and socat): Shed refuses those that name other folders, but cannot see everything a command does. Click to grant access, or to turn it off"
            ),
        }
    }

    pub(super) fn set_fence(&mut self, on: Option<bool>) {
        self.conn.send_msg(ClientMsg::AiChange { tab: self.tab, change: AiChange::Fence(on) });
    }

    pub(super) fn take_back(&mut self, path: PathBuf) {
        self.conn.send_msg(ClientMsg::AiChange { tab: self.tab, change: AiChange::Revoke { path } });
    }

    /// The fence chip's menu: grant, the grants to take back, on or off.
    pub(super) fn fence_menu(&self) -> Vec<MenuEntry<Self>> {
        let mut entries = Vec::new();
        if self.ai.fenced() {
            entries.push(menu::item("Grant Access…", |this: &mut Self, _, cx| this.open_grant(cx)).icon("folder"));
            let now = unix_now();
            for g in self.ai.active_grants(now) {
                let path = g.path.clone();
                entries.push(menu::item(format!("Take Back: {}", grant_text(g, now)), move |this: &mut Self, _, _| this.take_back(path.clone())).icon("close"));
            }
            entries.push(MenuEntry::Separator);
            entries.push(menu::item("Fenced  ✓", |_: &mut Self, _, _| {}));
            entries.push(menu::danger("Turn the Fence Off…", |this: &mut Self, window, cx| {
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    "Let Claude read and change files anywhere you can?",
                    Some("Without the fence, Claude Code in this tab may read your other projects and files, and change them where auto mode or your answers let it. Grant Access opens one folder for a while instead."),
                    &["Turn It Off", "Cancel"],
                    cx,
                );
                let conn = this.conn.clone();
                let tab = this.tab;
                cx.spawn(async move |_, _| {
                    if let Ok(0) = answer.await {
                        conn.send_msg(ClientMsg::AiChange { tab, change: AiChange::Fence(Some(false)) });
                    }
                })
                .detach();
            }));
        } else {
            entries.push(menu::item("Fence It", |this: &mut Self, _, _| this.set_fence(Some(true))).icon("private"));
        }
        // Back to what shed.toml says, when the tab has its own setting.
        if self.ai.fence.is_some() {
            let default = if self.ai.fence_default { "fenced" } else { "not fenced" };
            entries.push(menu::item(format!("As shed.toml Says ({default})"), |this: &mut Self, _, _| this.set_fence(None)));
        }
        entries
    }

    pub(super) fn open_grant(&mut self, cx: &mut Context<Self>) {
        self.grant = Some(GrantForm { paths: Vec::new(), write: false, duration: GrantFor::Minutes(60) });
        cx.notify();
    }

    /// Asks for the folders to grant.
    fn pick_grant_folders(&mut self, cx: &mut Context<Self>) {
        let options = gpui::PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some("Grant Access".into()) };
        let answer = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = answer.await {
                this.update(cx, |this, cx| {
                    if let Some(form) = this.grant.as_mut() {
                        form.paths.retain(|p| p.as_os_str() != "~");
                        for p in paths {
                            if !form.paths.contains(&p) {
                                form.paths.push(p);
                            }
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    /// Sends the form's grants (one per folder) and closes it.
    pub(super) fn send_grant(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.grant.take() else { return };
        for path in form.paths {
            self.conn.send_msg(ClientMsg::AiChange { tab: self.tab, change: AiChange::Grant { path, write: form.write, duration: form.duration } });
        }
        cx.notify();
    }

    /// The Grant Access form, above the prompt.
    pub(super) fn render_grant_form(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.grant.as_ref()?;
        let accent = self.accent;
        let z = self.z();
        let choice = |id: &'static str, label: &'static str, on: bool| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex_none()
                .px_1p5()
                .rounded_sm()
                .border_1()
                .cursor_pointer()
                .border_color(hsla_alpha(if on { accent } else { ui.divider }, if on { 0.8 } else { 1.0 }))
                .when(on, |d| d.bg(hsla_alpha(accent, 0.18)).text_color(hsla(ui.ink(accent))))
                .when(!on, |d| d.text_color(hsla(ui.text)).hover(|s| s.bg(hsla(ui.tab_hover))))
                .child(label)
        };
        let button = |id: &'static str, glyph: &'static str, label: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .px_1p5()
                .rounded_sm()
                .cursor_pointer()
                .text_color(hsla(ui.text))
                .hover(|s| s.bg(hsla(ui.tab_hover)))
                .child(svg().path(icon(glyph)).size(px(12.0)).text_color(hsla(ui.text_dim)))
                .child(label)
        };
        let chosen = if form.paths.is_empty() {
            "No folder chosen yet".to_string()
        } else {
            form.paths.iter().map(|p| if p.as_os_str() == "~" { "your whole home folder".to_string() } else { shed_save::home_relative(p) }).collect::<Vec<_>>().join(", ")
        };
        let row = || div().flex().flex_wrap().items_center().gap_1p5();
        let ready = !form.paths.is_empty();
        Some(
            div()
                .id("ai-grant")
                .debug_selector(|| "ai-grant".into())
                .flex()
                .flex_col()
                .gap_1p5()
                .mx_3()
                .mt_1()
                .p_2()
                .rounded_md()
                .bg(hsla_alpha(accent, 0.08))
                .border_1()
                .border_color(hsla_alpha(accent, 0.5))
                .text_size(px(12.0 * z))
                .child(
                    row()
                        .child(svg().path(icon("folder")).size(px(13.0)).flex_none().text_color(hsla(ui.ink(accent))))
                        .child(div().flex_1().font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(ui.text)).child("Grant Access beyond the fence")),
                )
                .child(
                    row()
                        .child(div().flex_1().min_w_0().truncate().text_color(hsla(if ready { ui.text } else { ui.text_dim })).child(chosen))
                        .when(self.remote.is_none(), |d| d.child(button("grant-pick", "folder", "Choose Folders…").on_click(cx.listener(|this, _, _, cx| this.pick_grant_folders(cx)))))
                        .child(button("grant-home", "shed", "Whole Home Folder").on_click(cx.listener(|this, _, _, cx| {
                            if let Some(form) = this.grant.as_mut() {
                                form.paths = vec![PathBuf::from("~")];
                            }
                            cx.notify();
                        }))),
                )
                .child(
                    row()
                        .child(choice("grant-read", "Read only", !form.write).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.grant.as_mut() {
                                f.write = false;
                            }
                            cx.notify();
                        })))
                        .child(choice("grant-write", "Read & write", form.write).on_click(cx.listener(|this, _, _, cx| {
                            if let Some(f) = this.grant.as_mut() {
                                f.write = true;
                            }
                            cx.notify();
                        })))
                        .child(div().w(px(8.0)))
                        .children(DURATIONS.iter().enumerate().map(|(i, &(d, label))| {
                            const IDS: [&str; 5] = ["grant-for-0", "grant-for-1", "grant-for-2", "grant-for-3", "grant-for-4"];
                            choice(IDS[i], label, form.duration == d).on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(f) = this.grant.as_mut() {
                                    f.duration = d;
                                }
                                cx.notify();
                            }))
                        })),
                )
                .child(div().text_color(hsla(ui.text_dim)).child(
                    "Claude's file tools may use it at once; its shell commands once Claude Code starts again, between turns. Shed tells Claude, and takes it back when the time is up.",
                ))
                .child(
                    row()
                        .child(
                            div()
                                .id("grant-send")
                                .debug_selector(|| "grant-send".into())
                                .flex_none()
                                .px_2()
                                .rounded_sm()
                                .border_1()
                                .when(ready, |d| {
                                    d.cursor_pointer()
                                        .border_color(hsla_alpha(accent, 0.7))
                                        .bg(hsla_alpha(accent, 0.18))
                                        .text_color(hsla(ui.ink(accent)))
                                        .hover(|s| s.bg(hsla_alpha(accent, 0.3)))
                                        .on_click(cx.listener(|this, _, _, cx| this.send_grant(cx)))
                                })
                                .when(!ready, |d| d.border_color(hsla(ui.divider)).text_color(hsla(ui.text_dim)))
                                .child("Grant"),
                        )
                        .child(button("grant-cancel", "close", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                            this.grant = None;
                            cx.notify();
                        }))),
                )
                .into_any_element(),
        )
    }

    /// The grants in force, above the prompt: each with its time left and
    /// Take Back.
    pub(super) fn render_grants(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = unix_now();
        let grants: Vec<&AccessGrant> = self.ai.active_grants(now).collect();
        if grants.is_empty() || !self.ai.fenced() {
            return None;
        }
        let amber = Rgb::hex(0xC69026);
        let z = self.z();
        Some(
            div()
                .flex()
                .flex_col()
                .mx_3()
                .mt_1()
                .px_2()
                .py_0p5()
                .rounded_md()
                .bg(hsla_alpha(amber, 0.10))
                .border_1()
                .border_color(hsla_alpha(amber, 0.5))
                .text_size(px(12.0 * z))
                .children(grants.into_iter().enumerate().map(|(i, g)| {
                    const IDS: [&str; 8] = ["grant-0", "grant-1", "grant-2", "grant-3", "grant-4", "grant-5", "grant-6", "grant-7"];
                    const BACK: [&str; 8] = ["grant-back-0", "grant-back-1", "grant-back-2", "grant-back-3", "grant-back-4", "grant-back-5", "grant-back-6", "grant-back-7"];
                    let (id, back) = (IDS[i.min(7)], BACK[i.min(7)]);
                    let path = g.path.clone();
                    div()
                        .id(id)
                        .debug_selector(move || id.to_string())
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(svg().path(icon("folder")).size(px(13.0)).flex_none().text_color(hsla(ui.ink(amber))))
                        .child(div().flex_1().min_w_0().truncate().text_color(hsla(ui.text)).child(grant_text(g, now)))
                        .child(
                            div()
                                .id(back)
                                .debug_selector(move || back.to_string())
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_1p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(hsla(ui.text))
                                .hover(|s| s.bg(hsla(ui.tab_hover)))
                                .on_click(cx.listener(move |this, _, _, _| this.take_back(path.clone())))
                                .child(svg().path(icon("close")).size(px(12.0)).text_color(hsla(ui.text_dim)))
                                .child("Take Back"),
                        )
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Entity, MouseDownEvent, MouseUpEvent};
    use shed_model::{AiTab, BenchId, TabId};
    use shed_proto::Frame;
    use std::sync::mpsc;

    fn view(cx: &mut gpui::TestAppContext, ai: AiTab) -> (Entity<AiView>, &mut gpui::VisualTestContext, mpsc::Receiver<Frame>) {
        cx.update(|cx| {
            crate::theme::set_ui_scale(1.0);
            cx.set_global(crate::prompt::CurrentUi(UiColors::default()));
        });
        let (tx, rx) = mpsc::channel();
        let conn = shed_client::keeper_conn::KeeperConn::with_closer(tx, None, std::sync::Arc::new(|| {}));
        let (view, cx) = cx.add_window_view(move |_, cx| AiView::new(BenchId::new(), TabId::new(), ai, Rgb::hex(0xFF8A57), conn, crate::settings::Settings::default(), cx));
        (view, cx, rx)
    }

    fn click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
        cx.run_until_parked();
        let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center();
        let modifiers = gpui::Modifiers::none();
        cx.simulate_event(MouseDownEvent { position: at, modifiers, button: gpui::MouseButton::Left, click_count: 1, first_mouse: false });
        cx.simulate_event(MouseUpEvent { position: at, modifiers, button: gpui::MouseButton::Left, click_count: 1 });
        cx.run_until_parked();
    }

    fn changes(rx: &mpsc::Receiver<Frame>) -> Vec<AiChange> {
        rx.try_iter().filter_map(|f| if let Frame::Client(ClientMsg::AiChange { change, .. }) = f { Some(change) } else { None }).collect()
    }

    /// Grant Access: folders, read and write, an hour; Grant sends one
    /// grant per folder and closes the form. Nothing is sent without a folder.
    #[gpui::test]
    fn the_grant_form_asks_the_keeper(cx: &mut gpui::TestAppContext) {
        let ai = AiTab { fence_default: true, sandbox: true, ..Default::default() };
        let (view, cx, rx) = view(cx, ai);
        view.update(cx, |v, cx| v.open_grant(cx));
        click(cx, "grant-send");
        assert!(changes(&rx).is_empty(), "no folder chosen: nothing to grant");
        assert!(view.read_with(cx, |v, _| v.grant.is_some()), "still open");
        // (The folder picker is the system's: the folders as it would give them.)
        view.update(cx, |v, cx| {
            v.grant.as_mut().unwrap().paths = vec![PathBuf::from("/w/other"), PathBuf::from("/w/more")];
            cx.notify();
        });
        click(cx, "grant-write");
        click(cx, "grant-for-2");
        click(cx, "grant-send");
        let sent = changes(&rx);
        assert_eq!(
            sent,
            [
                AiChange::Grant { path: "/w/other".into(), write: true, duration: GrantFor::Minutes(240) },
                AiChange::Grant { path: "/w/more".into(), write: true, duration: GrantFor::Minutes(240) },
            ]
        );
        assert!(view.read_with(cx, |v, _| v.grant.is_none()), "closed once sent");
        // The whole home folder, for this conversation: `~`, which the keeper resolves.
        view.update(cx, |v, cx| v.open_grant(cx));
        click(cx, "grant-home");
        click(cx, "grant-for-3");
        click(cx, "grant-send");
        assert_eq!(changes(&rx), [AiChange::Grant { path: "~".into(), write: false, duration: GrantFor::Session }]);
    }

    /// The strip: each grant in force with its time left, and Take Back.
    #[gpui::test]
    fn the_strip_shows_grants_and_takes_them_back(cx: &mut gpui::TestAppContext) {
        let now = unix_now();
        let grant = |p: &str, write, until| AccessGrant { path: p.into(), write, until, this_session: false, at: now };
        let ai = AiTab { fence_default: true, sandbox: true, grants: vec![grant("/w/a", false, Some(now + 30 * 60 + 5)), grant("/w/b", true, None), grant("/w/old", true, Some(now - 1))], ..Default::default() };
        let (view, cx, rx) = view(cx, ai);
        cx.run_until_parked();
        assert!(cx.debug_bounds("grant-0").is_some() && cx.debug_bounds("grant-1").is_some());
        assert!(cx.debug_bounds("grant-2").is_none(), "one whose time is up is not shown");
        assert_eq!(grant_text(&grant("/w/a", false, Some(now + 30 * 60 + 5)), now), "Claude may read /w/a · 30 min left");
        assert_eq!(grant_text(&grant("/w/b", true, None), now), "Claude may read and change /w/b · until you take it back");
        click(cx, "grant-back-1");
        assert_eq!(changes(&rx), [AiChange::Revoke { path: "/w/b".into() }]);
        // The chip's word: fenced, files only without a sandbox, or not.
        view.update(cx, |v, cx| {
            assert_eq!(v.fence_label(), "Fenced");
            v.ai.sandbox = false;
            assert_eq!(v.fence_label(), "Fenced · files");
            v.ai.fence = Some(false);
            assert_eq!(v.fence_label(), "Not fenced");
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("grant-0").is_none(), "unfenced: no grants to show");
    }
}
