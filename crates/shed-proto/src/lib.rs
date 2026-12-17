//! Messages between windows (`shed`) and the keeper (`shedd`), and their framing.
//!
//! Every frame is `[len: u32 LE][kind: u8][payload]`, where `len` counts the
//! kind byte and the payload. Control messages are `postcard`-encoded.
//! Terminal bytes (`Input`, `Output`) travel raw after a 16-byte pane ID, so
//! output is never re-encoded on its way from the PTY to a window.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use shed_model::{AiTab, Aliases, Bench, BenchColor, BenchId, PaneId, PaneNode, PaneSetup, Project, Shed, SplitDir, TabId, Tag, WindowPlace};

/// Bumped on any incompatible change; a window refuses a keeper with another version.
pub const PROTOCOL_VERSION: u32 = 71;

/// Frames larger than this are a protocol error, not a reason to allocate.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// How `shed link` exits when the nexus refuses it (unpaired, revoked, or
/// another API version): the keeper does not start it again until the
/// settings or the pairing change.
pub const LINK_REFUSED: i32 = 78;

const KIND_CLIENT: u8 = 0;
const KIND_KEEPER: u8 = 1;
const KIND_INPUT: u8 = 2;
const KIND_OUTPUT: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientKind {
    /// A `shed` process drawing bench windows.
    Window,
    /// A one-shot CLI command such as `shed status`.
    Cli,
    /// `shed link`: hears the tree and AI tabs as a window does, but shows
    /// nothing, so it counts as no window (benches it attaches stay hidden).
    Link,
    /// `shed tui`: shows benches in a terminal. It hears what a window
    /// hears, and what it asks to show it shows itself, but it is not the
    /// window process: other clients' requests to show go to a window.
    Tui,
    /// Shed's desktop app on another computer, through the nexus (a
    /// tunnel). It hears and does what a window does, and what it asks to
    /// show it shows itself, but it is not this machine's window process:
    /// it counts as no window here, other clients' requests to show never go
    /// to it, and the benches it shows are not this machine's shown ones.
    Remote,
}

impl ClientKind {
    /// Whether it hears the tree and AI tabs' conversations.
    pub fn follows_tree(self) -> bool {
        matches!(self, ClientKind::Window | ClientKind::Link | ClientKind::Tui | ClientKind::Remote)
    }
}

/// Who is at the other end of a tunnel: the nexus's device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelDevice {
    /// The device's id at the nexus.
    pub id: String,
    pub name: String,
}

/// Sent by a window or CLI client to the keeper.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// First message; may be sent again to change the client's kind.
    Hello { version: u32, kind: ClientKind },
    /// Start receiving a bench's output. `None` attaches to the first bench,
    /// creating one if the keeper holds none.
    Attach { bench: Option<BenchId> },
    /// Stop receiving a bench's output; its tools keep running.
    Detach { bench: BenchId },
    /// The pane's new grid size, plus the cell size in pixels for apps that ask.
    Resize { pane: PaneId, cols: u16, rows: u16, cell_width: u16, cell_height: u16 },
    /// Ask for a pane's current screen again (see [`KeeperMsg::Replay`]).
    Replay { pane: PaneId },
    /// Show benches in windows. The keeper passes this on to the window
    /// process as [`KeeperMsg::Show`], so a second `shed` reuses the first.
    Show(ShowTarget),
    NewTab { bench: BenchId, cwd: Option<PathBuf> },
    /// Splits `pane`; the new pane opens in `cwd`, or the bench's directory.
    Split { pane: PaneId, dir: SplitDir, cwd: Option<PathBuf> },
    /// Hangs up the pane's shell; the pane leaves the tree when it exits.
    ClosePane { pane: PaneId },
    CloseTab { tab: TabId },
    /// Saves the bench, then stops every tool on it. It stays saved, to load later.
    CloseBench { bench: BenchId },
    /// Stops the bench if it runs, and removes its saved file and launcher.
    DeleteBench { name: String },
    /// A pane's startup and teardown; used the next time its bench loads or closes.
    SetPaneSetup { pane: PaneId, setup: PaneSetup },
    /// Replaces the Shed aliases at one level.
    SetAliases { level: AliasTarget, aliases: Aliases },
    /// Saves a bench now; with `as_name`, also saves a copy under that name.
    SaveBench { bench: BenchId, as_name: Option<String> },
    FocusPane { pane: PaneId },
    FocusTab { tab: TabId },
    /// New split ratios for a tab. The panes must be the same.
    SetLayout { tab: TabId, layout: PaneNode },
    RenameBench { bench: BenchId, name: String },
    RenameTab { tab: TabId, name: Option<String> },
    SetBenchColor { bench: BenchId, color: BenchColor },
    SetBadge { bench: BenchId, badge: Option<String> },
    SetTags { tab: TabId, tags: Vec<Tag> },
    SetPrivate { tab: TabId, private: bool },
    /// Moves a tab within its bench or to another bench, at `index`.
    MoveTab { tab: TabId, bench: BenchId, index: usize },
    Status,
    /// Stop the keeper and every tool it holds.
    Shutdown,
    // New messages go last: variants travel by position, and `shed stop`
    // from a newer client has to reach an older keeper.
    /// Asks for [`KeeperMsg::Pegboard`].
    Pegboard,
    /// Closes Shed: records which benches run (and which have windows) for
    /// `auto_restore`, closes each bench as `CloseBench` does, then stops.
    QuitShed,
    /// The desktop prefers dark or light, for `theme = "auto"`: the keeper
    /// answers apps' colour queries from the theme in effect.
    SetAppearance { dark: bool },
    /// Changes a closed bench's saved file.
    EditSaved { name: String, edit: SavedEdit },
    /// Moves a tab where either bench is closed (both running: `MoveTab`).
    /// A running tab moved into a closed bench stops, as closing would stop it.
    MoveTabAcross { tab: TabId, from: BenchRef, to: BenchRef, index: usize },
    /// Stops a pane's AI request.
    CancelAsk { pane: PaneId },
    /// A tab's zoom: points over the configured font size.
    SetZoom { tab: TabId, zoom: f32 },
    /// The order benches are listed in, running and closed.
    SetBenchOrder(Vec<BenchId>),
    /// Starts a pane's held startup without waiting for the panes it waits for.
    StartNow { pane: PaneId },
    /// Where a bench's window is (or, without a bench, the Shed window's), to
    /// open it there again.
    SetWindow { bench: Option<BenchId>, place: WindowPlace },
    /// Closes a bench's window; it keeps running.
    Hide { bench: BenchId },
    /// Sets (or, with no value, removes) one of the shell's own aliases, in
    /// the file its startup files source.
    SetShellAlias { name: String, value: Option<String> },
    /// Adds a project tab for the folder `root` after the bench's active tab.
    NewProjectTab { bench: BenchId, root: PathBuf },
    /// A project tab's open files and excludes, as its view changes them.
    SetProject { tab: TabId, project: Project },
    /// Adds an AI tab for Claude Code working in `folder`.
    NewAiTab { bench: BenchId, folder: PathBuf },
    /// Asks for an AI tab's whole conversation (`AiUpdate` from 0) and what
    /// Claude Code can do (`AiInfo`).
    AiWatch { tab: TabId },
    /// Sends a prompt, starting Claude Code if it is not running.
    AiSend { tab: TabId, text: String, images: Vec<AiImage> },
    /// Interrupts the turn under way.
    AiStop { tab: TabId },
    /// Answers a permission request; `always` keeps the answer for the session.
    AiAnswer { tab: TabId, request: String, allow: bool, always: bool },
    /// Shows and continues another session, or (`None`) starts a new one.
    AiOpenSession { tab: TabId, session: Option<String> },
    /// Changes an AI tab's folders, model, mode, effort or following.
    AiSettings { tab: TabId, settings: Box<AiTab> },
    /// Opens a terminal tab in `cwd` after the active one and runs `command` at its first prompt.
    NewCommandTab { bench: BenchId, cwd: PathBuf, command: String },
    /// Starts an AI tab's Claude Code ahead of its first prompt (the user
    /// is typing), so its commands and models are known.
    AiStart { tab: TabId },
    /// Opens a remote tab: a shell on `host` that outlives the bench; a new
    /// one, or (`join`) the one the server keeps under that id.
    NewRemoteTab { bench: BenchId, host: String, join: Option<String> },
    /// Closes a remote tab and ends its shell on the server, for every PC.
    /// (`CloseTab` only lets go of it here.)
    EndRemoteTab { tab: TabId },
    /// A bench's links, all of them.
    SetBenchLinks { bench: BenchId, links: Vec<shed_model::ProjectLink> },
    /// Sends the AI tab's prompt at `entry` again, as `text`: the
    /// conversation goes back to before it, and the files Claude changed
    /// since are put back.
    AiEdit { tab: TabId, entry: u32, text: String, images: Vec<AiImage> },
    /// Answers Claude's questions (its AskUserQuestion tool): one answer per
    /// question, in order (several choices joined by ", ").
    AiAnswerQuestions { tab: TabId, request: String, answers: Vec<String> },
    /// Every tab back to the usual size, in running benches and saved ones.
    ResetZoom,
    /// The divider before a tab on the tab bar.
    SetTabDivider { tab: TabId, divider: shed_model::TabDivider },
    /// Runs a running bench's startup now (each pane's, at its prompt).
    RunStartup { bench: BenchId },
    /// Runs a running bench's teardown now (tools stopped, each pane's
    /// teardown commands), keeping the bench open.
    RunTeardown { bench: BenchId },
    /// Moves a tab next to another (before or after it), into its group,
    /// in whichever bench that one is.
    MoveTabNextTo { tab: TabId, to: TabId, after: bool },
    /// A queued message (the one at `index`, if it still has this text):
    /// sent now (`send`), or taken out of the queue.
    AiQueued { tab: TabId, index: u32, text: String, send: bool },
    /// Goes back to before a message of the user's, sending nothing: it and
    /// what came after it leave the conversation (the old session is kept),
    /// and with `files` the files Claude changed since are put back.
    AiRevert { tab: TabId, entry: u32, files: bool },
    /// Changes one thing of an AI tab's, leaving the rest as it is (so
    /// clients changing different things at once do not undo each other).
    AiChange { tab: TabId, change: AiChange },
    /// Deletes a Claude Code session of an AI tab's folder, and the sessions
    /// going on from it: their files move to Shed's trash. Refused while
    /// another AI tab shows one of them; the tab asking, showing one, goes
    /// to a new session. Answered with `Done` or `Error`.
    AiDeleteSession { tab: TabId, session: String },
    /// Makes a remote tab drop its connection and join its shell again at
    /// once (the shell on the server keeps running); one whose connecting
    /// was stopped starts it again.
    ReconnectRemote { tab: TabId },
    /// From the link, before anything else on a connection it opened for a
    /// tunnel: the connection is a desktop's through the nexus (`device`
    /// when the nexus said which). The keeper treats a window there as
    /// `ClientKind::Remote`.
    Tunnelled { device: Option<TunnelDevice> },
    /// Shows a fork of `session` in the tab: its conversation, as a new
    /// session whose first prompt starts Claude Code on a copy of it
    /// (`AiTab::fork_of`); the original is left as it is.
    AiForkSession { tab: TabId, session: String },
    /// Puts a running bench's tabs in this order, with these dividers, at
    /// once (`shed_model::groups`: a group moved, a tab made a group of its
    /// own); `focus` becomes the shown tab. Tabs left out stay after.
    ArrangeTabs { bench: BenchId, tabs: Vec<(TabId, shed_model::TabDivider)>, focus: Option<TabId> },
    /// A new terminal tab just before or after `tab`, in its group, in `cwd`
    /// or the bench's folder; it becomes the shown tab.
    NewTabNextTo { tab: TabId, after: bool, cwd: Option<PathBuf> },
    /// Adds a bookmark to a running bench (one to the same place is not
    /// added twice).
    AddBookmark { bench: BenchId, bookmark: shed_model::Bookmark },
    RemoveBookmark { bench: BenchId, id: shed_model::BookmarkId },
    RenameBookmark { bench: BenchId, id: shed_model::BookmarkId, label: String },
    /// A new tab of any kind just before or after `tab`, in its group; it
    /// becomes the shown tab.
    NewTabNextToOfKind { tab: TabId, after: bool, kind: NewTabKind },
    /// Someone used this client just now (a key or a click in a window, a
    /// key in `shed tui`): they are at the workspace. Sent at most every
    /// few seconds.
    UserActive,
    /// How long nobody has used this workspace; answered with
    /// `KeeperMsg::Presence`.
    AskPresence,
    /// A copy of a running bench's tab just before or after it, in its
    /// group; it becomes the shown tab. A terminal tab's panes are fresh
    /// shells laid out the same, each where the original's is, with its
    /// setup (nothing started); a project tab opens the same files; an AI
    /// tab has the same settings and forks the conversation shown; a
    /// remote tab is a new shell on the same host.
    DuplicateTab { tab: TabId, after: bool },
    /// A file or folder was renamed or moved (in a project tab): the
    /// running bench's bookmarks of it, or of what is in it, follow.
    MoveBookmarks { bench: BenchId, from: PathBuf, to: PathBuf },
    /// Parks a running bench (puts it aside) or makes it active again.
    SetParked { bench: BenchId, parked: bool },
    /// The user said to go on although the AI tab's spending stop holds
    /// (`AiTab::held`): what they send next goes, and its turn is not
    /// stopped for the limit (messages queued still wait). Sent just before
    /// the message.
    AiAllowOver { tab: TabId },
    /// The background agents the AI tab's spending stop stopped
    /// (`AiTab::stopped_agents`): `send` tells Claude to start again those
    /// still needed (Resume Agents: now, or once the turn under way ends);
    /// else they are forgotten (Dismiss).
    AiResumeAgents { tab: TabId, send: bool },
    /// Makes, renames, reorders or deletes a suite, or changes its benches
    /// (saved in `suites.toml`). Answered with `Done` or `Error`.
    EditSuite(shed_model::SuiteEdit),
    /// Switches to a suite: running benches outside it close (as
    /// `CloseBench`), its closed ones open (quietly unless `start_on_open`),
    /// hidden ones get windows; it becomes the current suite (kept in
    /// `session.toml`). `None`: all benches, closing nothing. Asking first
    /// is the client's. Answered with `Done` or `Error`.
    SwitchSuite { suite: Option<String> },
}

/// A kind of tab to open, and where it works.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NewTabKind {
    /// A terminal in `cwd`, or the bench's folder.
    Terminal { cwd: Option<PathBuf> },
    /// The folder `root` as a project tab.
    Project { root: PathBuf },
    /// Claude Code working in `folder`.
    Ai { folder: PathBuf },
    /// A shell on `host` (a new one, or the one the server keeps as `join`).
    Remote { host: String, join: Option<String> },
}

/// One change to an AI tab's settings or kept state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AiChange {
    /// `None` leaves a setting as it is; `Some(None)` clears it.
    Settings {
        model: Option<Option<String>>,
        mode: Option<String>,
        effort: Option<Option<String>>,
        follow: Option<bool>,
        browser: Option<bool>,
        add_dirs: Option<Vec<std::path::PathBuf>>,
    },
    /// What is written in the prompt and not sent.
    Unsent(String),
    /// A draft kept for `session` (`None`: the session shown, or a new draft
    /// session when none is shown).
    AddDraft { session: Option<String>, text: String },
    /// Takes out the draft at `index` if it still has this session and text.
    RemoveDraft { index: u32, session: String, text: String },
    /// Marks a change of the review viewed as it is now (`hash`), or not.
    Viewed { key: String, hash: String, viewed: bool },
    /// Keeps explanations of changes: key, hash of what was explained, text.
    Explained(Vec<(String, String, String)>),
    /// Changes the text of the draft at `index` if it still has this session
    /// and text (`old`).
    EditDraft { index: u32, session: String, old: String, text: String },
    /// Keeps a question asked aside about the review's changes, and its
    /// answer, in the thread `about` (a file's key, or `""`: all changes).
    Asked { about: String, question: String, answer: String },
    /// Clears the thread `about`.
    ForgetAsked { about: String },
    /// The tab's own spending stop; `None`: shed.toml's (`[ai] stop_…`).
    Spend(Option<shed_model::SpendStop>),
    /// Whether the agents the spending stop stopped are started again by
    /// themselves when it lets go; `None`: shed.toml's
    /// (`[ai] stop_resume_agents`).
    ResumeAgents(Option<bool>),
    /// What is closed in the review's list (`AiTab::review_closed`), all of it.
    ReviewClosed(Vec<String>),
    /// The tab's own fence setting; `None`: shed.toml's (`[ai] fence`).
    Fence(Option<bool>),
    /// Gives access to `path` beyond the fence (read only, or read and
    /// write) for a while. The keeper resolves the path, checks it, and
    /// keeps the grant (`AiTab::grants`).
    Grant { path: PathBuf, write: bool, duration: shed_model::GrantFor },
    /// Takes back the access given to `path`.
    Revoke { path: PathBuf },
}

/// A picture sent with a prompt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AiImage {
    /// `image/png` and the like.
    pub media_type: String,
    pub data: Vec<u8>,
}

/// What can change in a closed bench without opening it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SavedEdit {
    Rename(String),
    Color(BenchColor),
    Badge(Option<String>),
    RenameTab { tab: TabId, name: Option<String> },
    TabTags { tab: TabId, tags: Vec<Tag> },
    TabPrivate { tab: TabId, private: bool },
    /// Adds a tab with one pane in the bench's folder.
    NewTab,
    RemoveTab { tab: TabId },
    MoveTab { tab: TabId, index: usize },
    PaneSetup { pane: PaneId, setup: PaneSetup },
    /// The bench's aliases (`tab: None`) or a tab's.
    Aliases { tab: Option<TabId>, aliases: Aliases },
    /// Adds a project tab for the folder `root`.
    NewProjectTab { root: PathBuf },
    /// Adds an AI tab working in `folder`.
    NewAiTab { folder: PathBuf },
    /// The bench's links, all of them.
    Links(Vec<shed_model::ProjectLink>),
    /// Parked (put aside) or active.
    Parked(bool),
}

/// A bench, running or closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BenchRef {
    Running(BenchId),
    /// A closed bench, by name.
    Saved(String),
}

/// Which aliases to set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AliasTarget {
    Global,
    Bench(BenchId),
    Tab(TabId),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShowTarget {
    /// Every running bench without a window.
    Detached,
    Bench(BenchId),
    NewBench { name: Option<String>, cwd: Option<PathBuf> },
    /// A bench by name: shown if it runs, loaded from its saved file if not.
    Load { name: String },
    /// The Shed window. With `auto_restore`, a keeper running nothing first
    /// brings back the benches of the last session.
    Shed,
    /// A saved bench loaded quietly: shells in their folders with their
    /// scrollback, but no startup commands, no programs relaunched.
    LoadQuiet { name: String },
    /// A saved bench loaded with its startup run (and what ran in it
    /// started again).
    LoadAndStart { name: String },
    /// Another workspace's bench (`shed load --workspace`, its launcher):
    /// the window process switches to that workspace (its id or name) and
    /// shows the bench there (by name or launcher key).
    InWorkspace { workspace: String, bench: String },
}

/// Sent by the keeper to a client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum KeeperMsg {
    Welcome { version: u32, keeper_pid: u32 },
    /// The whole tree, sent on attach and after every change.
    TreeChanged(Shed),
    Attached { bench: BenchId },
    /// A pane's whole state (scrollback, screens, modes) as terminal bytes:
    /// fed to a fresh emulator of `cols` × `rows`, it shows the pane exactly
    /// as the keeper sees it. Sent for every pane of a bench on attach, before
    /// any of that pane's live output, and for each new pane.
    Replay { pane: PaneId, cols: u16, rows: u16, bytes: Vec<u8> },
    /// To the window process: open (or raise) this bench's window.
    Show { bench: BenchId },
    PaneExited { pane: PaneId, code: Option<i32> },
    Status(KeeperStatus),
    /// A request finished; the text says what happened (for the CLI).
    Done(String),
    Error(String),
    // New messages go last, so an older keeper's errors still read as errors.
    Pegboard(PegboardInfo),
    /// To the window process: open (or raise) the Shed window.
    ShowShed,
    /// To the window process: close this bench's window, keeping the bench.
    Hide { bench: BenchId },
    /// An AI tab's conversation from entry `from` on (replacing what the
    /// window has from there), with its state.
    AiUpdate { tab: TabId, from: u32, entries: Vec<shed_ai::Entry>, status: shed_ai::Status },
    /// What Claude Code offers in an AI tab: commands and models.
    AiInfo { tab: TabId, commands: Vec<shed_ai::Command>, models: Vec<shed_ai::Model> },
    /// The account's usage limits, as Claude Code last reported them.
    AiLimits(shed_ai::Limits),
    /// Entries of an AI tab's conversation changed in place, each alone (a
    /// sub-agent's progress while the conversation goes on): `(index, entry)`.
    AiEntries { tab: TabId, entries: Vec<(u32, shed_ai::Entry)>, status: shed_ai::Status },
    /// To the window process: show another workspace's bench
    /// (`ShowTarget::InWorkspace`).
    ShowInWorkspace { workspace: String, bench: String },
    /// Seconds since anyone used this workspace: a key or click in a window
    /// or `shed tui` (`ClientMsg::UserActive`), a key into a terminal from
    /// them, or (where the desktop says) anything done on the computer.
    Presence { idle_secs: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeeperStatus {
    pub pid: u32,
    pub version: String,
    pub uptime_secs: u64,
    pub clients: u32,
    /// Window processes connected.
    pub windows: u32,
    /// Benches some window shows; the rest are detached.
    pub open: Vec<BenchId>,
    /// Saved benches that are not running.
    pub stored: Vec<String>,
    pub tree: Shed,
    /// How many clients (windows, remote tabs' connections) show each bench.
    pub attached: Vec<(BenchId, u32)>,
}

/// What the pegboard shows beyond the tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PegboardInfo {
    /// Saved benches that are not running, as they would load.
    pub stored: Vec<StoredBench>,
    /// The last lines with text on screen, of the active pane of every tab,
    /// running or saved.
    pub previews: Vec<(PaneId, Vec<String>)>,
    /// The order benches are listed in, as the user arranged them; others
    /// follow by name.
    pub order: Vec<BenchId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredBench {
    pub bench: Bench,
    /// When it was saved, UTC.
    pub saved: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    Client(ClientMsg),
    Keeper(KeeperMsg),
    /// Keystrokes and pastes going to a pane's PTY.
    Input { pane: PaneId, bytes: Vec<u8> },
    /// Bytes a pane's PTY produced.
    Output { pane: PaneId, bytes: Vec<u8> },
}

#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("frame of {0} bytes exceeds the limit")]
    TooLarge(usize),
    #[error("unknown frame kind {0}")]
    UnknownKind(u8),
    #[error("truncated frame")]
    Truncated,
    #[error("bad control message: {0}")]
    Decode(#[from] postcard::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Frame {
    /// Appends the encoded frame to `out`.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        let start = out.len();
        out.extend_from_slice(&[0; 4]);
        match self {
            Frame::Client(msg) => {
                out.push(KIND_CLIENT);
                postcard::to_io(msg, &mut *out).expect("writing to a Vec cannot fail");
            }
            Frame::Keeper(msg) => {
                out.push(KIND_KEEPER);
                postcard::to_io(msg, &mut *out).expect("writing to a Vec cannot fail");
            }
            Frame::Input { pane, bytes } | Frame::Output { pane, bytes } => {
                out.push(if matches!(self, Frame::Input { .. }) { KIND_INPUT } else { KIND_OUTPUT });
                out.extend_from_slice(pane.as_bytes());
                out.extend_from_slice(bytes);
            }
        }
        let len = (out.len() - start - 4) as u32;
        out[start..start + 4].copy_from_slice(&len.to_le_bytes());
    }

    /// Encodes an `Output` frame straight from a borrowed buffer, without an
    /// intermediate copy. This is the keeper's hot path.
    pub fn encode_output(pane: PaneId, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + 1 + 16 + bytes.len());
        out.extend_from_slice(&((1 + 16 + bytes.len()) as u32).to_le_bytes());
        out.push(KIND_OUTPUT);
        out.extend_from_slice(pane.as_bytes());
        out.extend_from_slice(bytes);
        out
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_into(&mut out);
        out
    }

    /// Decodes one frame body (kind byte and payload, without the length prefix).
    pub fn decode_body(body: &[u8]) -> Result<Frame, ProtoError> {
        let (&kind, payload) = body.split_first().ok_or(ProtoError::Truncated)?;
        Ok(match kind {
            KIND_CLIENT => Frame::Client(postcard::from_bytes(payload)?),
            KIND_KEEPER => Frame::Keeper(postcard::from_bytes(payload)?),
            KIND_INPUT | KIND_OUTPUT => {
                if payload.len() < 16 {
                    return Err(ProtoError::Truncated);
                }
                let (id, bytes) = payload.split_at(16);
                let pane = PaneId::from_bytes(id.try_into().unwrap());
                let bytes = bytes.to_vec();
                if kind == KIND_INPUT {
                    Frame::Input { pane, bytes }
                } else {
                    Frame::Output { pane, bytes }
                }
            }
            other => return Err(ProtoError::UnknownKind(other)),
        })
    }
}

/// Incremental decoder for a byte stream of frames.
#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    pos: usize,
}

impl FrameDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        if self.pos > 0 && self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// The next complete frame, or `None` until more bytes arrive.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, ProtoError> {
        let avail = &self.buf[self.pos..];
        if avail.len() < 4 {
            self.compact();
            return Ok(None);
        }
        let len = u32::from_le_bytes(avail[..4].try_into().unwrap()) as usize;
        if len > MAX_FRAME {
            return Err(ProtoError::TooLarge(len));
        }
        if avail.len() < 4 + len {
            self.compact();
            return Ok(None);
        }
        let frame = Frame::decode_body(&avail[4..4 + len])?;
        self.pos += 4 + len;
        Ok(Some(frame))
    }

    fn compact(&mut self) {
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
    }
}

/// Blocking read of one frame.
pub fn read_frame(r: &mut impl Read) -> Result<Frame, ProtoError> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(ProtoError::TooLarge(len));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Frame::decode_body(&body)
}

/// Blocking write of one frame.
pub fn write_frame(w: &mut impl Write, frame: &Frame) -> io::Result<()> {
    w.write_all(&frame.encode())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages travel by variant position. These three must keep theirs, so
    /// any `shed stop` can stop any keeper and a version mismatch is reported
    /// as an error; new variants go at the end.
    #[test]
    fn versioning_messages_keep_their_positions() {
        let first = |bytes: Vec<u8>| bytes[0];
        assert_eq!(first(postcard::to_allocvec(&ClientMsg::Hello { version: 1, kind: ClientKind::Cli }).unwrap()), 0);
        assert_eq!(first(postcard::to_allocvec(&ClientMsg::Shutdown).unwrap()), 26);
        assert_eq!(first(postcard::to_allocvec(&KeeperMsg::Error(String::new())).unwrap()), 8);
    }

    #[test]
    fn round_trip_through_decoder_byte_by_byte() {
        let pane = PaneId::new();
        let frames = vec![
            Frame::Client(ClientMsg::Hello { version: PROTOCOL_VERSION, kind: ClientKind::Window }),
            Frame::Input { pane, bytes: b"ls -la\r".to_vec() },
            Frame::Output { pane, bytes: vec![0x1b, b'[', b'm', 0xff, 0] },
            Frame::Keeper(KeeperMsg::PaneExited { pane, code: Some(0) }),
            Frame::Output { pane, bytes: Vec::new() },
        ];
        let mut wire = Vec::new();
        for f in &frames {
            f.encode_into(&mut wire);
        }
        let mut dec = FrameDecoder::new();
        let mut got = Vec::new();
        for b in wire {
            dec.push(&[b]);
            while let Some(f) = dec.next_frame().unwrap() {
                got.push(f);
            }
        }
        assert_eq!(got, frames);
    }

    #[test]
    fn encode_output_matches_encode() {
        let pane = PaneId::new();
        let bytes = b"\x1b[1mhi".to_vec();
        assert_eq!(Frame::encode_output(pane, &bytes), Frame::Output { pane, bytes }.encode());
    }

    #[test]
    fn blocking_read_write() {
        let frame = Frame::Keeper(KeeperMsg::Error("nope".into()));
        let mut wire = Vec::new();
        write_frame(&mut wire, &frame).unwrap();
        assert_eq!(read_frame(&mut wire.as_slice()).unwrap(), frame);
    }

    #[test]
    fn rejects_huge_frames() {
        let mut dec = FrameDecoder::new();
        dec.push(&u32::MAX.to_le_bytes());
        assert!(matches!(dec.next_frame(), Err(ProtoError::TooLarge(_))));
    }
}
