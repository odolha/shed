//! Files a project tab hands to the rest of this computer. Another
//! workspace's file is downloaded piece by piece (`Call::ReadFileBytes`, one
//! piece asked for after the last is written) to where the user chose, or
//! to a temporary folder to open with the system's app; this machine's own
//! files open with the system's app as they are. Folders do not download.
//!
//! What another workspace says to open never opens here unasked (see
//! `links::may_open`); a file the user chose to download and open is their
//! own copy, so it opens, unless its kind would run as a program.

use std::io::Write;
use std::path::{Path, PathBuf};

use gpui::{AnyElement, AsyncApp, Context, Task, WeakEntity, div, prelude::*, px, relative, svg};
use shed_api::calls::{self as api, Call, Reply};
use shed_client::nexus_api::{RemoteWorkspace, unexpected};

use super::ProjectView;
use crate::assets::icon;
use crate::menu;
use crate::theme::{UiColors, hsla, hsla_alpha};
use crate::workspace_api::{self as wa, says};

/// A download under way.
pub(super) struct Download {
    /// The file's name.
    pub name: String,
    /// Bytes written so far, and the file's size once known.
    pub done: u64,
    pub size: Option<u64>,
    /// Where it goes; the bytes go to `part`, beside it, until the end.
    target: PathBuf,
    part: PathBuf,
    /// Opened with the system's app once there (a temporary copy).
    open: bool,
    _task: Task<()>,
}

impl Drop for Download {
    /// Cancelled, failed or the tab closed: no half file is left (a
    /// finished one was renamed into place already).
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Kinds of file that the system's "open" would run rather than show: a
/// downloaded one is saved, never opened from here.
const RUNS: &[&str] = &[
    "desktop", "command", "tool", "terminal", "sh", "bash", "zsh", "fish", "csh", "ksh", "py", "pl", "rb", "php", "app", "exe", "bat", "cmd", "com",
    "msi", "jar", "appimage", "run", "bin", "scpt", "workflow", "url", "webloc", "inetloc", "action", "pkg", "mpkg", "ps1", "vbs",
];

/// Whether opening `path` with the system's app could run it.
pub(super) fn may_run(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    RUNS.contains(&ext.as_str())
}

/// Where a file of another workspace is put to be opened: a folder of its
/// own per workspace and path (so two files of one name do not meet), under
/// `copies` (Shed's runtime folder: the user's own; emptied at logout on
/// Linux).
fn open_copy(copies: &Path, workspace: &str, rel: &str, name: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    rel.hash(&mut h);
    let ws: String = workspace.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    copies.join(ws).join(format!("{:016x}", h.finish())).join(name)
}

/// The half-written file beside `target`, hidden.
fn part_of(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.part"))
}

/// Whether a piece is the one asked for, of the same file as the first.
fn check(piece: &api::FileBytes, offset: u64, first: &mut Option<(f64, f64)>) -> Result<(), String> {
    if piece.offset != offset as f64 {
        return Err("the workspace sent the wrong piece".into());
    }
    match first {
        None => *first = Some((piece.size, piece.modified)),
        Some(seen) if *seen != (piece.size, piece.modified) => return Err("the file changed on the workspace while downloading: try again".into()),
        Some(_) => {}
    }
    Ok(())
}

/// Writes a piece (Base64) at the end of `file`; how many bytes it had.
fn write_piece(mut file: std::fs::File, data: &str) -> Result<(std::fs::File, usize), String> {
    let bytes = wa::decode(data).ok_or("the workspace sent something that is not Base64")?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    Ok((file, bytes.len()))
}

/// A size for people: `12.3 MB`.
fn size_text(n: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    match n {
        n if n < 1024 => format!("{n} bytes"),
        n if (n as f64) < MB => format!("{:.0} KB", n as f64 / 1024.0),
        n if (n as f64) < 1024.0 * MB => format!("{:.1} MB", n as f64 / MB),
        n => format!("{:.2} GB", n as f64 / (1024.0 * MB)),
    }
}

/// Fetches a file's pieces into `part`, in order, then puts it at `target`.
async fn fetch(this: &WeakEntity<ProjectView>, cx: &mut AsyncApp, ws: RemoteWorkspace, tab: String, rel: String, part: PathBuf, target: PathBuf) -> Result<(), String> {
    let made = part.clone();
    let mut file = cx
        .background_spawn(async move {
            if let Some(dir) = made.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::File::create(&made)
        })
        .await
        .map_err(|e| e.to_string())?;
    let mut first = None;
    let mut offset = 0u64;
    loop {
        let ask = api::ReadFileBytes { tab: tab.clone(), path: rel.clone(), offset: offset as f64, len: api::MAX_FILE_CHUNK };
        let piece = match ws.call(Call::ReadFileBytes(ask)).await {
            Ok(Reply::FileBytes(piece)) => piece,
            Ok(other) => return Err(says(&unexpected(&other))),
            Err(e) => return Err(says(&e)),
        };
        check(&piece, offset, &mut first)?;
        let (size, done, data) = (piece.size as u64, piece.done, piece.data);
        let (f, n) = cx.background_spawn(async move { write_piece(file, &data) }).await?;
        file = f;
        offset += n as u64;
        this.update(cx, |this, cx| {
            if let Some(d) = &mut this.download {
                (d.done, d.size) = (offset, Some(size));
            }
            cx.notify();
        })
        .map_err(|_| "the tab closed".to_string())?;
        if done {
            break;
        }
        if n == 0 {
            return Err("the workspace sent no bytes".into());
        }
    }
    cx.background_spawn(async move {
        file.sync_all()?;
        drop(file);
        std::fs::rename(&part, &target)
    })
    .await
    .map_err(|e| e.to_string())
}

impl ProjectView {
    /// Asks where to save another workspace's file, then downloads it there.
    pub(super) fn ask_download(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let answer = cx.prompt_for_new_path(&shed_model::paths::downloads_dir(), Some(&name));
        cx.spawn(async move |this, cx| {
            let target = match answer.await {
                Ok(Ok(Some(target))) => target,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.notice = Some(format!("Cannot ask where to save {name}: {e}"));
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| this.download_to(path, target, false, cx));
        })
        .detach();
    }

    /// Downloads another workspace's file to a temporary copy and opens it
    /// with the system's app (not for kinds that would run).
    pub(super) fn open_remote_copy(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if may_run(&path) {
            self.notice = Some(format!("{name} could run as a program: download it instead, and look at it first."));
            cx.notify();
            return;
        }
        let Some((ws, _)) = self.remote_call() else { return };
        let target = open_copy(&self.copies, &ws.id, &wa::rel(&self.root, &path).unwrap_or_default(), &name);
        self.download_to(path, target, true, cx);
    }

    /// Downloads another workspace's file to `target`, showing how far it
    /// got; opened when done if `open`. One at a time.
    pub(super) fn download_to(&mut self, path: PathBuf, target: PathBuf, open: bool, cx: &mut Context<Self>) {
        let Some((ws, tab)) = self.remote_call() else { return };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if self.download.is_some() {
            self.notice = Some(format!("Another download is under way: let it finish, or cancel it, to download {name}."));
            cx.notify();
            return;
        }
        let rel = wa::rel(&self.root, &path).unwrap_or_default();
        let part = part_of(&target);
        let task = cx.spawn({
            let (part, target) = (part.clone(), target.clone());
            async move |this, cx| {
                let got = fetch(&this, cx, ws, tab, rel, part, target).await;
                let _ = this.update(cx, |this, cx| {
                    // Cancelled meanwhile: nothing to say.
                    let Some(d) = this.download.take() else { return };
                    match got {
                        Ok(()) if d.open => this.open_with_system(&d.target, cx),
                        Ok(()) => this.downloaded = Some(d.target.clone()),
                        Err(e) => this.notice = Some(format!("Cannot download {}: {e}", d.name)),
                    }
                    cx.notify();
                });
            }
        });
        self.downloaded = None;
        self.download = Some(Download { name, done: 0, size: None, target, part, open, _task: task });
        cx.notify();
    }

    /// Stops the download under way; its half file goes.
    pub(super) fn cancel_download(&mut self, cx: &mut Context<Self>) {
        self.download = None;
        cx.notify();
    }

    /// Opens a file of this machine with the system's app for its kind.
    pub(super) fn open_with_system(&mut self, path: &Path, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            let _ = cx;
            self.opened.push(path.to_path_buf());
        }
        #[cfg(not(test))]
        cx.open_with_system(path);
    }

    /// What a file that cannot be shown here can still be: opened with the
    /// system's app (this machine's), or downloaded and opened (another
    /// workspace's).
    pub(super) fn cannot_show_actions(&self, path: &Path, ui: &UiColors, cx: &mut Context<Self>) -> AnyElement {
        let z = self.z();
        let button = |id: &'static str, glyph: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .flex()
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(hsla(if primary { ui.accent } else { ui.divider }))
                .when(primary, |d| d.bg(hsla_alpha(ui.accent, 0.15)))
                .cursor_pointer()
                .text_size(px(13.0 * z))
                .text_color(hsla(ui.text))
                .hover(|s| s.bg(hsla(ui.tab_hover)))
                .child(svg().path(icon(glyph)).size(px(14.0)).text_color(hsla(ui.text_dim)))
                .child(label)
        };
        let row = div().flex().items_center().gap_2().mt_1();
        let (a, b) = (path.to_path_buf(), path.to_path_buf());
        if self.remote.is_some() {
            row.child(
                button("cannot-show-download", "download", "Download…", true)
                    .tooltip(menu::tooltip("Save a copy on this computer"))
                    .on_click(cx.listener(move |this, _, _, cx| this.ask_download(a.clone(), cx))),
            )
            .when(!may_run(path), |d| {
                d.child(
                    button("cannot-show-open", "external", "Open", false)
                        .tooltip(menu::tooltip("Download a copy and open it with this computer's app for it"))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_remote_copy(b.clone(), cx))),
                )
            })
            .into_any_element()
        } else {
            row.child(
                button("cannot-show-open", "external", "Open with Default App", true)
                    .tooltip(menu::tooltip("Open it with the app your system opens this kind of file with"))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_with_system(&a, cx))),
            )
            .child(
                button("cannot-show-reveal", "folder", "Show in File Manager", false)
                    .tooltip(menu::tooltip("Show it in your file manager"))
                    .on_click(move |_, _, cx| cx.reveal_path(&b)),
            )
            .into_any_element()
        }
    }

    /// The line over the editor saying how a download goes (with Cancel),
    /// or where the last one went (with Open and Show in Folder).
    pub(super) fn render_download(&self, ui: &UiColors, cx: &mut Context<Self>) -> Option<AnyElement> {
        let z = self.z();
        let line = || div().id("download-bar").relative().flex().flex_none().items_center().gap_2().px_3().py_1().text_size(px(12.0 * z)).text_color(hsla(ui.text)).border_b_1().border_color(hsla(ui.divider));
        let link = |id: &'static str, label: &'static str| {
            div().id(id).debug_selector(move || id.to_string()).flex_none().px_2().rounded_md().cursor_pointer().text_color(hsla(ui.text_dim)).hover(|s| s.bg(hsla(ui.tab_hover)).text_color(hsla(ui.text))).child(label)
        };
        if let Some(d) = &self.download {
            let fraction = d.size.filter(|s| *s > 0).map_or(0.0, |s| d.done as f32 / s as f32).clamp(0.0, 1.0);
            let how_far = match d.size {
                Some(size) => format!("{} % ({} of {})", (fraction * 100.0).floor(), size_text(d.done), size_text(size)),
                None => "starting".into(),
            };
            let what = if d.open { "Opening" } else { "Downloading" };
            return Some(
                line()
                    // How far, as the line's own background filling up.
                    .child(div().absolute().top_0().left_0().h_full().w(relative(fraction)).bg(hsla_alpha(ui.accent, 0.12)))
                    .child(svg().path(icon("download")).size(px(14.0)).flex_none().text_color(hsla(ui.text_dim)))
                    .child(div().flex_1().min_w_0().truncate().child(format!("{what} {}… {how_far}", d.name)))
                    .child(link("download-cancel", "Cancel").tooltip(menu::tooltip("Stop the download")).on_click(cx.listener(|this, _, _, cx| this.cancel_download(cx))))
                    .into_any_element(),
            );
        }
        let saved = self.downloaded.as_ref()?;
        let name = saved.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = saved.parent().map(shed_save::home_relative).unwrap_or_default();
        let (open, reveal) = (saved.clone(), saved.clone());
        Some(
            line()
                .child(svg().path(icon("check")).size(px(14.0)).flex_none().text_color(hsla(ui.text_dim)))
                .child(div().flex_1().min_w_0().truncate().child(format!("Downloaded {name} to {folder}")))
                .when(!may_run(saved), |d| {
                    d.child(link("download-open", "Open").tooltip(menu::tooltip("Open it with this computer's app for it")).on_click(cx.listener(move |this, _, _, cx| this.open_with_system(&open, cx))))
                })
                .child(link("download-reveal", "Show in Folder").on_click(move |_, _, cx| cx.reveal_path(&reveal)))
                .child(
                    div()
                        .id("download-dismiss")
                        .flex_none()
                        .p_0p5()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(hsla(ui.tab_hover)))
                        .tooltip(menu::tooltip("Dismiss"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.downloaded = None;
                            cx.notify();
                        }))
                        .child(svg().path(icon("close")).size(px(12.0)).text_color(hsla(ui.text_dim))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(offset: f64, size: f64, modified: f64) -> api::FileBytes {
        api::FileBytes { data: String::new(), offset, size, modified, media_type: "application/pdf".into(), done: false }
    }

    #[test]
    fn pieces_must_follow_on_from_one_version() {
        let mut first = None;
        assert!(check(&piece(0.0, 10.0, 5.0), 0, &mut first).is_ok());
        assert!(check(&piece(4.0, 10.0, 5.0), 4, &mut first).is_ok());
        assert!(check(&piece(8.0, 10.0, 5.0), 4, &mut first).unwrap_err().contains("wrong piece"));
        assert!(check(&piece(8.0, 10.0, 6.0), 8, &mut first).unwrap_err().contains("changed"));
        assert!(check(&piece(8.0, 11.0, 5.0), 8, &mut first).unwrap_err().contains("changed"));
    }

    #[test]
    fn programs_are_not_opened_and_halves_are_hidden() {
        assert!(may_run(Path::new("/x/install.sh")) && may_run(Path::new("Run.DESKTOP")) && may_run(Path::new("a.command")));
        assert!(!may_run(Path::new("manual.pdf")) && !may_run(Path::new("photo.jpg")) && !may_run(Path::new("README")));
        assert_eq!(part_of(Path::new("/d/manual.pdf")), PathBuf::from("/d/.manual.pdf.part"));
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(3 * 1024 * 1024 + 300 * 1024), "3.3 MB");
        let a = open_copy(Path::new("/run/shed/opened"), "w-1/x", "docs/a.pdf", "a.pdf");
        assert!(a.ends_with("a.pdf") && a.starts_with("/run/shed/opened/w-1x/"), "{a:?}");
        assert_ne!(a, open_copy(Path::new("/run/shed/opened"), "w-1/x", "old/a.pdf", "a.pdf"), "a folder of its own per path");
    }

    #[test]
    fn a_download_let_go_of_leaves_no_half_file() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.pdf");
        let part = part_of(&target);
        std::fs::write(&part, b"half").unwrap();
        let d = Download { name: "a.pdf".into(), done: 4, size: Some(8), target, part: part.clone(), open: false, _task: Task::ready(()) };
        drop(d);
        assert!(!part.exists());
    }
}
