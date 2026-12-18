//! Calls on a workspace and their replies. What the GUI does, as requests.
//!
//! A call that changes something is refused with `Forbidden` when the
//! workspace allows viewing only (`Call::changes`). Paths in calls are
//! absolute, or relative to the tab's project root where the call says so.
//!
//! Positions in text (`FileMatch::hits`, `topics::Highlight`,
//! `topics::SearchHit::ranges`) count UTF-16 code units, as JavaScript and
//! Kotlin strings index: a character outside the Basic Multilingual Plane
//! (most emoji) counts two.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::state::{Divider, SplitDir, Tag};
use crate::topics::Highlight;

#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum Call {
    // ---- benches
    /// A new running bench. → `Bench`
    NewBench(NewBench),
    /// Loads a closed bench; `start` runs its startup too. → `Bench`
    LoadBench(LoadBench),
    /// Closes a running bench (it is saved; teardown runs). → `Done`
    CloseBench(BenchOnly),
    /// Deletes a closed bench's file. → `Done`
    DeleteBench(ClosedName),
    /// Saves a running bench now. → `Done`
    SaveBench(BenchOnly),
    RunStartup(BenchOnly),
    RunTeardown(BenchOnly),
    /// Running or closed. → `Done`
    RenameBench(RenameBench),
    SetBenchColor(SetBenchColor),
    SetBadge(SetBadge),
    /// Parks a bench (puts it aside), running or closed, or makes it
    /// active again. → `Done`
    SetParked(SetParked),
    /// The last lines of every tab's active pane, running and closed, for
    /// cards. → `Previews`
    Previews,

    // ---- tabs
    /// → `Tab`
    NewTab(NewTab),
    CloseTab(TabOnly),
    RenameTab(RenameTab),
    SetTags(SetTags),
    SetPrivate(SetPrivate),
    /// Into a bench (running), at an index.
    MoveTab(MoveTab),
    SetDivider(SetDivider),
    /// Makes it the bench's active tab (the GUI follows).
    FocusTab(TabOnly),
    /// Makes a remote tab drop its connection and join its shell again at
    /// once (the shell on the server keeps running); one whose connecting
    /// was stopped (Ctrl+C) starts it again. → `Done`
    ReconnectRemote(TabOnly),

    // ---- terminals
    /// → `Pane`
    Split(SplitPane),
    ClosePane(PaneOnly),
    FocusPane(PaneOnly),
    /// Keys, text or a paste, encoded for the program as the GUI would.
    Input(Input),
    /// Resizes the PTY to this connector's screen while it shows the pane;
    /// `ReleaseSize` (or going away) gives the size back.
    TakeSize(TakeSize),
    ReleaseSize(PaneOnly),
    /// Lines of scrollback, oldest first: `from` counts back from the
    /// screen's top (0: the line just above it). → `Lines`
    Scrollback(Scrollback),
    /// Runs a held startup now.
    StartNow(PaneOnly),
    /// Stops the AI prompt's request under way.
    CancelAsk(PaneOnly),

    // ---- logbook
    /// → `Log`
    LogSearch(LogSearch),

    // ---- AI tabs
    /// The folder's sessions, with draft sessions. → `Sessions`
    AiSessions(TabOnly),
    /// Shows and continues a session; `None`: a new one. → `Done`
    AiOpenSession(AiOpenSession),
    AiRenameSession(AiRenameSession),
    /// Deletes a Claude Code session and the sessions going on from it
    /// (their files go to Shed's trash, kept 30 days). Refused while another
    /// AI tab shows one of them; the tab, showing one, goes to a new
    /// session. → `Done`
    AiDeleteSession(AiDeleteSession),
    /// Sends a prompt (queued if a turn is under way). → `Done`
    AiSend(AiSend),
    AiStop(TabOnly),
    AiAnswer(AiAnswer),
    AiAnswerQuestions(AiAnswerQuestions),
    /// Edits an earlier prompt and sends it again (the conversation goes on
    /// from there).
    AiEdit(AiEdit),
    /// Goes back to before a prompt: the conversation, and the files too if
    /// `files`.
    AiRevert(AiRevert),
    /// Changes or sends a queued message.
    AiQueued(AiQueued),
    /// Model, mode, effort, follow, browser: only the fields given change.
    AiSettings(AiSettings),
    /// Sets the prompt's unsent text.
    AiSetUnsent(AiSetUnsent),
    AiAddDraft(AiAddDraft),
    AiRemoveDraft(AiRemoveDraft),
    /// A picture of the conversation (by the name in an entry). → `Picture`
    AiPicture(AiPictureName),
    /// The changes Claude made, for review. → `Review`
    AiReview(TabOnly),
    AiSetViewed(AiSetViewed),
    /// Asks, aside, for an explanation of changes. → `Explained`
    AiExplain(AiExplain),
    /// Starts Claude Code for the tab ahead of the first prompt.
    AiStart(TabOnly),
    /// Keeps a file on the workspace for a prompt to attach (by its path, in
    /// the text): at most `MAX_UPLOAD` bytes, in a folder of the tab's under
    /// Shed's state folder, deleted after a while. → `Text` (its path)
    AiUpload(AiUpload),
    /// The background agents the spending stop stopped (`AiTab::stopped_agents`):
    /// `send` tells Claude to start again those still needed (once Claude is
    /// free; refused with `OverLimit` while the stop holds), else they are
    /// forgotten. → `Done`
    AiResumeAgents(AiResumeAgents),
    /// Gives a fenced AI tab access to a folder beyond its fence for a
    /// while (`AiTab::grants`); refused for a tab not fenced, a folder not
    /// there, or past the most at a time. → `Done`
    AiGrantAccess(AiGrantAccess),
    /// Takes back access given beyond the fence. → `Done`
    AiRevokeAccess(AiRevokeAccess),

    // ---- projects (paths relative to the tab's root)
    /// A folder's entries. → `Folder`
    ListFolder(ProjectPath),
    /// Files whose names match, best first. → `Files`
    QuickOpen(QuickOpen),
    /// → `File`
    ReadFile(ProjectPath),
    /// Writes a file whole (light edits). → `Done`
    WriteFile(WriteFile),
    /// Makes a file, or a folder (a path ending in `/`).
    CreateEntry(ProjectPath),

    // ---- Git (in the tab's project or AI folder)
    /// → `GitStatus`
    GitStatus(TabOnly),
    /// A file's changes. → `Diff`
    GitDiff(GitDiff),
    GitStage(GitPaths),
    GitUnstage(GitPaths),
    /// Throws away changes (asks first, in the apps).
    GitDiscard(GitPaths),
    /// Stages, unstages or discards one hunk of `GitDiff`'s answer.
    GitHunk(GitHunk),
    /// → `Text` (the commit's hash)
    GitCommit(GitCommit),
    /// → `Commits`
    GitLog(GitLog),
    /// → `CommitFiles`
    GitCommitFiles(GitCommitRef),
    /// → `Branches`
    GitBranches(TabOnly),
    GitSwitch(GitBranch),
    GitCreateBranch(GitBranch),
    /// → `Text` (what git said)
    GitFetch(TabOnly),
    GitPull(TabOnly),
    GitPush(GitPush),

    // ---- the machine
    /// Folders under a path, to choose where a tab works. → `Folder`.
    /// Refused (`Forbidden`) by a view-only workspace, which makes no tabs.
    /// Kept for older apps: `Browse` says where it looked too.
    BrowseFolders(Browse),
    /// Folders under a path, and the path as an absolute one (`~` and `""`
    /// made into the home folder), to show and to go up from. → `Browsed`.
    /// Refused by a view-only workspace, as `BrowseFolders`.
    Browse(Browse),

    // ---- added later (kept at the end)
    /// Who last changed each line of a file (relative to the repository).
    /// → `Blame`
    GitBlame(GitFilePath),
    /// Renames or moves a file or folder of the project (`from` and `to`
    /// relative to its root; `to`'s folder must be there). Refused when
    /// something is at `to` already, or for a folder into itself. → `Done`
    RenameEntry(EntryMove),
    /// Copies a file, or a folder with everything in it (links copied as
    /// links), as `RenameEntry` moves it. → `Done`
    CopyEntry(EntryMove),
    /// Moves a file or folder of the project to the workspace's trash (the
    /// system's: restored from there). Not the project's folder itself. → `Done`
    DeleteEntry(ProjectPath),
    /// Makes a file from bytes (Base64, at most `MAX_UPLOAD` bytes) in the
    /// project, as for a file dropped in from elsewhere. Refused when
    /// something is there already; `path`'s folder must be there. → `Done`
    UploadFile(UploadFile),
    /// A Markdown file's diagram (Mermaid, Graphviz's dot) or math (TeX)
    /// drawn by the workspace, as Shed's desktop draws it, so the apps need
    /// no renderer of their own. Changes nothing (a view-only workspace
    /// draws too). A source that cannot be drawn is `Invalid`, with why in
    /// one line. → `MarkdownPicture`
    RenderMarkdownPicture(RenderMarkdownPicture),
    /// Code blocks of a Markdown file coloured as the workspace colours
    /// files, each by the language its fence names. → `CodeHighlights`
    HighlightCode(HighlightCode),
    /// A piece of a project file's bytes, whatever the file is, to download
    /// it: at most `MAX_FILE_CHUNK` bytes from `offset`. A connector asks
    /// from 0 on until `done`; every answer says the file's size, type and
    /// last change, so the first one (or a call with `len` 0) tells what to
    /// expect, and a file that changed meanwhile shows. Files over
    /// `MAX_DOWNLOAD` bytes and folders are refused. Changes nothing (a
    /// view-only workspace answers too). → `FileBytes`
    ReadFileBytes(ReadFileBytes),
    /// Asks a question aside about the review's changes: about one change's
    /// file (`about`, a change's key), or all of them (`None`). A copy of the
    /// session answers (not saved, read-only), given the changes' diffs and
    /// the thread's earlier questions; the session itself never sees it.
    /// The question and answer are kept in the thread (`ReviewChange::thread`,
    /// `Review::thread`). → `Text` (the answer)
    AiAsk(AiAsk),
    /// Clears a thread of questions asked aside (`about` as `AiAsk`'s). → `Done`
    AiForgetAsked(AiAskAbout),
    /// Switches to a suite (`WorkspaceState::suites`; `None`: all benches,
    /// closing nothing): running benches outside it close (saved, their
    /// programs stopped, teardowns run); its closed benches open (quietly,
    /// unless the workspace starts benches as they open), and get windows
    /// where the workspace's desktop runs Shed. Asking first is the app's:
    /// the benches it closes are the running ones not in the suite. → `Done`
    SwitchSuite(SwitchSuite),
    /// Searches the text of the conversations in the AI tab's folder: the
    /// user's prompts and Claude's answers (code blocks too; not tool calls,
    /// their output, thinking or Claude Code's notes), case aside. One
    /// result per conversation as the sessions list groups them, newest
    /// first, each with a few snippets. Sessions of private tabs are never
    /// searched. Stops at `MAX_AI_FOUND` conversations (or `limit`, if
    /// fewer), `AI_FOUND_PER_CONVERSATION` snippets each, and a few seconds;
    /// `AiFound::complete` says whether it read everything. A query is at
    /// most `MAX_AI_QUERY` characters. Changes nothing. → `AiFound`
    AiSearch(AiSearch),
}

impl Call {
    /// Whether the call changes something (refused when the workspace
    /// allows viewing only).
    pub fn changes(&self) -> bool {
        !matches!(
            self,
            Call::Previews
                | Call::Scrollback(_)
                | Call::LogSearch(_)
                | Call::AiSessions(_)
                | Call::AiPicture(_)
                | Call::AiReview(_)
                | Call::ListFolder(_)
                | Call::QuickOpen(_)
                | Call::ReadFile(_)
                | Call::GitStatus(_)
                | Call::GitDiff(_)
                | Call::GitLog(_)
                | Call::GitCommitFiles(_)
                | Call::GitBranches(_)
                | Call::BrowseFolders(_)
                | Call::Browse(_)
                | Call::GitBlame(_)
                | Call::RenderMarkdownPicture(_)
                | Call::HighlightCode(_)
                | Call::ReadFileBytes(_)
                | Call::AiSearch(_)
        )
    }
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum Reply {
    Done,
    /// A bench's id.
    Bench(String),
    /// A tab's id.
    Tab(String),
    /// A pane's id.
    Pane(String),
    Previews(Vec<Preview>),
    Lines(Vec<crate::topics::ScreenLine>),
    Log(Vec<LogEntry>),
    Sessions(Vec<AiSession>),
    Picture(Picture),
    Review(Review),
    Explained(Vec<Explanation>),
    Folder(Vec<FolderEntry>),
    Files(Vec<FileMatch>),
    File(FileContent),
    GitStatus(GitStatus),
    Diff(Diff),
    Commits(Vec<Commit>),
    CommitFiles(Vec<CommitFile>),
    Branches(Branches),
    Text(String),
    Browsed(Browsed),
    /// Per line of the file, from the first.
    Blame(Vec<BlameLine>),
    MarkdownPicture(MarkdownPicture),
    /// Per code block asked for, in order: per line, its coloured ranges
    /// (none for a language not known).
    CodeHighlights(Vec<Vec<Vec<Highlight>>>),
    FileBytes(FileBytes),
    AiFound(AiFound),
}

// ---------------------------------------------------------------- arguments

/// A running bench by id, or a closed one by name.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum BenchRef {
    Running(String),
    Closed(String),
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchOnly {
    pub bench: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedName {
    pub name: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabOnly {
    pub tab: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneOnly {
    pub pane: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewBench {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadBench {
    pub name: String,
    #[serde(default)]
    pub start: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameBench {
    pub bench: BenchRef,
    pub name: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetBenchColor {
    pub bench: BenchRef,
    /// A named colour (`blue`, `coral`…) or `#rrggbb`.
    pub color: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetBadge {
    pub bench: BenchRef,
    #[serde(default)]
    pub badge: Option<String>,
}

/// The longest query `Call::AiSearch` takes, in characters.
pub const MAX_AI_QUERY: u32 = 200;
/// The most conversations `Call::AiSearch` gives.
pub const MAX_AI_FOUND: u32 = 50;
/// Snippets per conversation `Call::AiSearch` gives.
pub const AI_FOUND_PER_CONVERSATION: u32 = 3;

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSearch {
    pub tab: String,
    pub query: String,
    /// Conversations at most (fewer than `MAX_AI_FOUND`); none: that.
    #[serde(default)]
    pub limit: Option<u32>,
}

/// What `Call::AiSearch` found.
#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiFound {
    /// Conversations with matches, newest first.
    pub conversations: Vec<AiFoundConversation>,
    /// Every conversation was read; else it stopped at a limit (there may
    /// be more).
    pub complete: bool,
    /// Conversations read, of how many.
    pub read: u32,
    pub total: u32,
}

/// A conversation with matches.
#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiFoundConversation {
    /// Its most recent session file (as the sessions list shows it):
    /// its title and when it was last used (Unix seconds).
    pub session: String,
    pub title: String,
    pub modified: u32,
    /// How many session files it has (the list's "N parts").
    pub parts: u32,
    pub hits: Vec<AiFoundHit>,
    /// It has more matches than `hits`.
    pub more: bool,
}

/// A match, in a snippet of the message it is in.
#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiFoundHit {
    /// The session file the message is in: the one to open
    /// (`Call::AiOpenSession`).
    pub session: String,
    /// `user` (a prompt) or `assistant` (Claude's answer).
    pub role: String,
    /// When, Unix seconds (0: not known).
    pub at: u32,
    /// The text around the match on one line, `…` where cut.
    pub text: String,
    /// The matches in `text`: start, end, start, end…, in UTF-16 code units.
    pub ranges: Vec<u32>,
    /// Which match of the message's text the first range is, from 0 (to
    /// go to it with find in the conversation).
    pub nth: u32,
    /// The message's beginning on one line (at most 80 characters, `…`
    /// where cut): the first entry of its role whose text holds it is the
    /// message.
    pub excerpt: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchSuite {
    /// The suite's name; none: all benches.
    #[serde(default)]
    pub suite: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetParked {
    pub bench: BenchRef,
    pub parked: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub pane: String,
    pub lines: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTab {
    pub bench: BenchRef,
    pub kind: NewTabKind,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum NewTabKind {
    /// A shell, in a folder (the bench's by default).
    Terminal(OptionalFolder),
    /// A shell that runs a command.
    Command(CommandTab),
    Project(Folder),
    Ai(Folder),
    /// A shell on a server; `join` an existing one by id.
    Remote(RemoteTabArgs),
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionalFolder {
    #[serde(default)]
    pub folder: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub folder: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTab {
    pub folder: String,
    pub command: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTabArgs {
    pub host: String,
    #[serde(default)]
    pub join: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameTab {
    pub bench: BenchRef,
    pub tab: String,
    /// `None`: back to the automatic title.
    #[serde(default)]
    pub name: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTags {
    pub bench: BenchRef,
    pub tab: String,
    pub tags: Vec<Tag>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetPrivate {
    pub bench: BenchRef,
    pub tab: String,
    pub private: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveTab {
    pub tab: String,
    pub from: BenchRef,
    pub to: BenchRef,
    pub index: u32,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetDivider {
    pub tab: String,
    pub divider: Divider,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitPane {
    pub pane: String,
    pub dir: SplitDir,
    #[serde(default)]
    pub folder: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub pane: String,
    pub input: Vec<InputItem>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum InputItem {
    /// Typed text (each character as a key press without modifiers).
    Text(String),
    /// A key with modifiers.
    Key(Key),
    /// Pasted text (bracketed when the program asks for it).
    Paste(String),
    /// The mouse, at a cell of the screen. Sent on to the program only
    /// while it asks for mouse events (`Screen::mouse`), encoded as it
    /// asked (X10, SGR); otherwise dropped.
    Mouse(Mouse),
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mouse {
    pub kind: MouseKind,
    /// The button pressed or released, or held while moving (`None`: no
    /// button held; a press or release without one is the left button).
    /// Not used for the wheel.
    #[serde(default)]
    pub button: Option<MouseButton>,
    /// 0-based, in cells of the screen (`Screen::cols` by `Screen::rows`).
    pub col: u32,
    pub row: u32,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseKind {
    Press,
    Release,
    Move,
    /// One notch of the wheel, up (away from the user) or down.
    WheelUp,
    WheelDown,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    /// A named key (`Enter`, `Tab`, `Backspace`, `Escape`, `Up`, `Down`,
    /// `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`, `Insert`,
    /// `Delete`, `F1`…`F12`) or one character (`a`, `/`).
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakeSize {
    pub pane: String,
    pub cols: u32,
    pub rows: u32,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scrollback {
    pub pane: String,
    pub from: u32,
    pub count: u32,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogSearch {
    pub scope: LogScope,
    /// The tab (and its bench) the tab and bench scopes are about.
    #[serde(default)]
    pub tab: Option<String>,
    /// Words to find; may hold `tag:label`.
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub limit: u32,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogScope {
    Tab,
    Bench,
    All,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub command: String,
    pub cwd: String,
    #[serde(default)]
    pub exit: Option<i32>,
    /// Unix seconds.
    pub started: u32,
    /// Seconds.
    pub duration: f64,
    #[serde(default)]
    pub bench: String,
    #[serde(default)]
    pub tab: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiOpenSession {
    pub tab: String,
    /// A Claude Code session id or a draft session's key; `None`: new.
    #[serde(default)]
    pub session: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRenameSession {
    pub tab: String,
    pub session: String,
    pub name: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiDeleteSession {
    pub tab: String,
    /// A Claude Code session id (not a draft session's key).
    pub session: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSession {
    /// Claude Code's session id, or a draft session's key.
    pub id: String,
    pub title: String,
    /// Unix seconds.
    pub modified: u32,
    #[serde(default)]
    pub branch: Option<String>,
    pub prompts: u32,
    /// The session it goes on from, and how deep it is listed under it.
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub depth: u32,
    /// A draft session (drafts only, nothing sent yet).
    #[serde(default)]
    pub draft: bool,
    /// How many drafts it has.
    #[serde(default)]
    pub drafts: u32,
    /// Forked on purpose from another session (a conversation of its own:
    /// no `parent`, what goes on from it listed under it).
    #[serde(default)]
    pub fork: Option<AiFork>,
}

/// The session an `AiSession` was forked from.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiFork {
    /// Its id (it may be gone, or a private tab's: then empty).
    pub of: String,
    /// Its title (empty when not known or private).
    pub title: String,
    /// How many of its prompts the fork goes on after, when known.
    #[serde(default)]
    pub after: Option<u32>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSend {
    pub tab: String,
    pub text: String,
    #[serde(default)]
    pub pictures: Vec<Picture>,
    /// Send it although the tab's spending stop holds (`AiTab::held`; else
    /// the call fails with `OverLimit`).
    #[serde(default)]
    pub force: bool,
}

/// A file for a prompt (`Call::AiUpload`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUpload {
    pub tab: String,
    /// Its name (made safe: a name, no folders).
    pub name: String,
    /// Base64.
    pub data: String,
}

/// The largest file `Call::AiUpload` takes, in bytes: as Base64 inside a
/// frame it stays under the nexus's frame limit.
#[typeshare]
pub const MAX_UPLOAD: u32 = 16_777_216;

/// A picture, whole.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    /// `image/png` and the like.
    pub media_type: String,
    /// Base64.
    pub data: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAnswer {
    pub tab: String,
    pub request: String,
    pub allow: bool,
    /// Allow it for the rest of the session.
    #[serde(default)]
    pub always: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAnswerQuestions {
    pub tab: String,
    pub request: String,
    /// One per question, in order; several choices joined by ", ".
    pub answers: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiEdit {
    pub tab: String,
    /// The prompt's entry index.
    pub entry: u32,
    pub text: String,
    #[serde(default)]
    pub pictures: Vec<Picture>,
    /// As `AiSend::force`.
    #[serde(default)]
    pub force: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRevert {
    pub tab: String,
    pub entry: u32,
    pub files: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiQueued {
    pub tab: String,
    pub index: u32,
    /// The new text; empty removes it.
    pub text: String,
    /// Send it now (stopping the turn under way).
    #[serde(default)]
    pub send: bool,
    /// As `AiSend::force`.
    #[serde(default)]
    pub force: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub tab: String,
    /// `Some("")`: back to the default model.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    /// `Some("")`: back to the default effort (the model's own).
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub follow: Option<bool>,
    #[serde(default)]
    pub browser: Option<bool>,
    #[serde(default)]
    pub add_dirs: Option<Vec<String>>,
    /// The tab's own spending stop, all of it.
    #[serde(default)]
    pub spend: Option<crate::state::AiSpend>,
    /// `Some(true)`: back to shed.toml's spending stop.
    #[serde(default)]
    pub spend_default: Option<bool>,
    /// Whether the agents the spending stop stopped start again by
    /// themselves when it lets go (the tab's own setting from then on).
    #[serde(default)]
    pub resume_agents: Option<bool>,
    /// The tab's own fence setting: fenced, or not.
    #[serde(default)]
    pub fence: Option<bool>,
    /// `Some(true)`: back to shed.toml's fence setting.
    #[serde(default)]
    pub fence_default: Option<bool>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiGrantAccess {
    pub tab: String,
    /// The folder (or file): absolute, or `~` and `~/…` for the home folder.
    pub path: String,
    /// Read and write; else read only.
    #[serde(default)]
    pub write: bool,
    /// For this many minutes (at most a day); none: for the conversation
    /// shown (`this_session`), else until taken back.
    #[serde(default)]
    pub minutes: Option<u32>,
    #[serde(default)]
    pub this_session: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRevokeAccess {
    pub tab: String,
    /// As the grant has it (`AiGrant::path`).
    pub path: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiResumeAgents {
    pub tab: String,
    /// Start them again; `false`: forget them (Dismiss).
    #[serde(default)]
    pub send: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSetUnsent {
    pub tab: String,
    pub text: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAddDraft {
    pub tab: String,
    pub text: String,
    /// The session it belongs to; `None`: the one shown (or a new draft
    /// session when none is).
    #[serde(default)]
    pub session: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRemoveDraft {
    pub tab: String,
    /// Its index in the tab's `drafts`, and its text (so a stale index
    /// removes nothing).
    pub index: u32,
    pub text: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPictureName {
    pub tab: String,
    pub name: String,
}

/// What Claude changed, by repository.
#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub repos: Vec<ReviewRepo>,
    /// Questions asked aside about all the changes, oldest first.
    #[serde(default)]
    pub thread: Vec<AskTurn>,
    /// The session ran shell commands: the changes made meanwhile
    /// (`ReviewChange::meanwhile`) may be theirs ("Changed meanwhile, maybe
    /// by a command"; else "Changed meanwhile, not by this session").
    #[serde(default)]
    pub commands: bool,
    /// Why only the files Claude edited itself are listed, when they are
    /// (no snapshot of the repositories from the session's start): `older`
    /// (a session from before snapshots), `missing` (not taken, or dropped
    /// by `git gc`), `pending` (still being taken); empty otherwise.
    #[serde(default)]
    pub fallback: String,
}

#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRepo {
    /// The repository's root; for files outside Git (`plain`), their folder.
    pub root: String,
    /// Commits made since the session started.
    #[serde(default)]
    pub commits: Vec<Commit>,
    pub changes: Vec<ReviewChange>,
    /// Not in the tab's folders: in the review because the session changed
    /// files there.
    #[serde(default)]
    pub outside: bool,
    /// Files outside any Git repository: each change's `layer` is `file`,
    /// its diff the file as it is now (unchanged lines; nothing to compare).
    #[serde(default)]
    pub plain: bool,
    /// No snapshot of it from the session's start: only the files the
    /// session edited are listed.
    #[serde(default)]
    pub only_edited: bool,
}

#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewChange {
    /// Stable while the change is the same: what `AiSetViewed` and
    /// `AiExplain` name.
    pub key: String,
    /// Relative to the repository.
    pub path: String,
    /// `uncommitted`, `staged`, the commit it is in, or `file` (outside
    /// Git: as it is now).
    pub layer: String,
    /// `M`, `A`, `D`, `R`, `?`.
    pub status: String,
    pub viewed: bool,
    #[serde(default)]
    pub explanation: Option<String>,
    pub diff: Diff,
    /// Questions asked aside about its file (whatever layer), oldest first.
    #[serde(default)]
    pub thread: Vec<AskTurn>,
    /// Changed since the session began, but not in a file the session
    /// edited: listed apart, in a group closed at first, not counted with
    /// the session's own changes.
    #[serde(default)]
    pub meanwhile: bool,
}

/// A question asked aside about changes, and its answer (Markdown).
#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskTurn {
    pub question: String,
    pub answer: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSetViewed {
    pub tab: String,
    pub key: String,
    pub viewed: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiExplain {
    pub tab: String,
    pub keys: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAsk {
    pub tab: String,
    /// A change's key: a question about its file; `None`: about all changes.
    #[serde(default)]
    pub about: Option<String>,
    pub question: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAskAbout {
    pub tab: String,
    #[serde(default)]
    pub about: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    pub key: String,
    pub text: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPath {
    /// A project or AI tab.
    pub tab: String,
    /// Relative to its root; `""` is the root.
    pub path: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub dir: bool,
    /// Left out by the tab's excludes or Git's ignore rules (shown dimmed).
    #[serde(default)]
    pub ignored: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickOpen {
    pub tab: String,
    pub query: String,
    #[serde(default)]
    pub limit: u32,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMatch {
    pub path: String,
    /// Positions in `path` that matched, to highlight, in UTF-16 code units.
    pub hits: Vec<u32>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileContent {
    pub path: String,
    pub kind: FileKind,
    /// For text: the whole of it.
    #[serde(default)]
    pub text: String,
    /// The language's name, if known.
    #[serde(default)]
    pub lang: Option<String>,
    /// Per line, its coloured ranges.
    #[serde(default)]
    pub highlights: Vec<Vec<Highlight>>,
    /// For a picture: the picture.
    #[serde(default)]
    pub picture: Option<Picture>,
    /// Bytes.
    pub size: f64,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Text,
    Picture,
    Binary,
    TooLarge,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteFile {
    pub tab: String,
    pub path: String,
    pub text: String,
}

/// A file or folder and where it goes (`Call::RenameEntry`, `CopyEntry`),
/// relative to the tab's root.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryMove {
    pub tab: String,
    pub from: String,
    pub to: String,
}

/// A new file's bytes (`Call::UploadFile`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadFile {
    pub tab: String,
    /// Relative to the tab's root.
    pub path: String,
    /// Base64.
    pub data: String,
}

#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    /// Not a repository: everything else is empty.
    pub repo: bool,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub upstream: Option<String>,
    #[serde(default)]
    pub ahead: u32,
    #[serde(default)]
    pub behind: u32,
    /// A merge, rebase or the like under way.
    #[serde(default)]
    pub operation: Option<String>,
    pub files: Vec<GitFile>,
    /// Commits not pushed yet.
    #[serde(default)]
    pub outgoing: Vec<Commit>,
    /// The repository's folder, absolute (on the workspace): files' paths
    /// are relative to it. Missing from older workspaces.
    #[serde(default)]
    pub root: Option<String>,
    /// The commit checked out (its hash, shortened), if any.
    #[serde(default)]
    pub head: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    pub path: String,
    /// Index and work-tree status letters, as `git status --porcelain`.
    pub staged: String,
    pub unstaged: String,
    #[serde(default)]
    pub conflict: bool,
    /// Renamed from.
    #[serde(default)]
    pub from: Option<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub tab: String,
    pub path: String,
    pub source: DiffSource,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum DiffSource {
    /// Index against HEAD.
    Staged,
    /// Work tree against the index.
    Unstaged,
    /// What a commit changed.
    Commit(String),
}

#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub hunks: Vec<Hunk>,
    /// A picture changed: both sides, when they are pictures.
    #[serde(default)]
    pub old_picture: Option<Picture>,
    #[serde(default)]
    pub new_picture: Option<Picture>,
    /// Binary, not shown.
    #[serde(default)]
    pub binary: bool,
}

#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    /// `@@ -12,7 +12,9 @@`.
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub text: String,
    /// Line numbers, old and new side.
    #[serde(default)]
    pub old: Option<u32>,
    #[serde(default)]
    pub new: Option<u32>,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPaths {
    pub tab: String,
    pub paths: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHunk {
    pub tab: String,
    pub path: String,
    pub source: DiffSource,
    /// The hunk's index in the diff, and its header (so a stale index does
    /// nothing).
    pub hunk: u32,
    pub header: String,
    pub action: HunkAction,
}

#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HunkAction {
    Stage,
    Unstage,
    Discard,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub tab: String,
    pub message: String,
    #[serde(default)]
    pub amend: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLog {
    pub tab: String,
    /// One file's history; `None`: the repository's.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub limit: u32,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    /// Unix seconds.
    pub time: u32,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitRef {
    pub tab: String,
    pub hash: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitFile {
    pub status: String,
    pub path: String,
}

#[typeshare]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Branches {
    #[serde(default)]
    pub current: Option<String>,
    pub local: Vec<String>,
    pub remote: Vec<String>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranch {
    pub tab: String,
    pub branch: String,
}

/// A file of the tab's repository, by its path relative to the repository.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFilePath {
    pub tab: String,
    pub path: String,
}

/// A line's last change (`Call::GitBlame`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlameLine {
    /// Short; all zeros for a change not committed yet.
    pub hash: String,
    pub author: String,
    /// Unix seconds.
    pub time: u32,
    pub summary: String,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPush {
    pub tab: String,
    #[serde(default)]
    pub force: bool,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Browse {
    /// Absolute, or `~/…`; `""`: home.
    pub path: String,
}

/// A folder's folders (`Call::Browse`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Browsed {
    /// Where it looked, absolute (`~` expanded, no `..`).
    pub path: String,
    /// The folder above, if any.
    #[serde(default)]
    pub parent: Option<String>,
    /// Its folders (hidden ones left out), by name.
    pub entries: Vec<FolderEntry>,
}

/// What `Call::RenderMarkdownPicture` draws.
#[typeshare]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarkdownPictureKind {
    /// A ```mermaid block.
    Mermaid,
    /// A ```dot or ```graphviz block.
    Dot,
    /// `$$…$$` or a ```math block.
    Math,
}

/// A diagram or math to draw (`Call::RenderMarkdownPicture`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderMarkdownPicture {
    /// The project or AI tab the file is in.
    pub tab: String,
    pub kind: MarkdownPictureKind,
    /// As written in the block, at most `MAX_MARKDOWN_SOURCE` bytes.
    pub source: String,
    /// The app's theme is dark (the colours when `colors` is not given).
    pub dark: bool,
    /// The colours to draw in, from the app's theme.
    #[serde(default)]
    pub colors: Option<MarkdownColors>,
    /// The widest it may be, in logical pixels (CSS pixels, dp); never
    /// enlarged. Rounded up to a step of 160, at most 2048.
    pub width: u32,
    /// Pixels per logical pixel (`devicePixelRatio`, the screen's density),
    /// 1 to 4, rounded to a half.
    pub scale: f32,
}

/// A theme's colours for drawing, as `#rrggbb`.
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownColors {
    pub text: String,
    /// What the picture sits on (its ground is drawn in it).
    pub background: String,
    pub accent: String,
}

/// The longest source `Call::RenderMarkdownPicture` draws, in bytes.
#[typeshare]
pub const MAX_MARKDOWN_SOURCE: u32 = 65_536;

/// A drawn diagram or math (`Reply::MarkdownPicture`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownPicture {
    /// A PNG (`image/png`), its longest side at most 4096 pixels.
    pub picture: Picture,
    /// The size to show it at, in logical pixels (its pixels are this
    /// times about `scale`).
    pub width: f32,
    pub height: f32,
}

/// Code blocks to colour (`Call::HighlightCode`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightCode {
    /// The project or AI tab the file is in.
    pub tab: String,
    /// At most 200 blocks and 1 MB of code in all.
    pub blocks: Vec<CodeBlock>,
}

#[typeshare]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeBlock {
    /// As the fence names it (`rust`, `py`, `sh`…).
    pub lang: String,
    pub code: String,
}

/// A piece of a file to download (`Call::ReadFileBytes`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadFileBytes {
    /// A project or AI tab.
    pub tab: String,
    /// Relative to its root.
    pub path: String,
    /// Where the piece starts, in bytes (a whole number).
    #[serde(default)]
    pub offset: f64,
    /// How many bytes, at most `MAX_FILE_CHUNK` (more is read as that); 0
    /// asks only for the size, type and last change.
    pub len: u32,
}

/// A piece of a file's bytes, and what the file is (`Reply::FileBytes`).
#[typeshare]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileBytes {
    /// The bytes from `offset`, Base64 (fewer than asked for at the end).
    pub data: String,
    pub offset: f64,
    /// The whole file's size, in bytes.
    pub size: f64,
    /// When the file last changed, in Unix milliseconds (0 if not known):
    /// pieces with another one are from another version of the file.
    pub modified: f64,
    /// Guessed from its name (`application/pdf`, `image/png`…),
    /// `application/octet-stream` when it says nothing.
    pub media_type: String,
    /// This piece reaches the end of the file.
    pub done: bool,
}

/// The most bytes `Call::ReadFileBytes` gives at once (1 MB: about 1.4 MB
/// of Base64 in a frame).
#[typeshare]
pub const MAX_FILE_CHUNK: u32 = 1_048_576;

/// The largest file `Call::ReadFileBytes` gives, in bytes (2 GB).
#[typeshare]
pub const MAX_DOWNLOAD: u32 = 2_147_483_648;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_and_colouring_markdown_change_nothing_and_read_as_json() {
        let call: Call = serde_json::from_str(
            r##"{"type":"RenderMarkdownPicture","content":{"tab":"t","kind":"mermaid","source":"graph TD; A-->B","dark":true,"width":600,"scale":2}}"##,
        )
        .unwrap();
        let Call::RenderMarkdownPicture(r) = &call else { panic!("{call:?}") };
        assert_eq!((r.kind, r.colors.as_ref(), r.width), (MarkdownPictureKind::Mermaid, None, 600));
        assert!(!call.changes());
        let code = Call::HighlightCode(HighlightCode { tab: "t".into(), blocks: vec![CodeBlock { lang: "rust".into(), code: "fn main() {}".into() }] });
        assert!(!code.changes());
        let json = serde_json::to_string(&code).unwrap();
        assert!(json.contains(r#""blocks":[{"lang":"rust","code":"fn main() {}"}]"#), "{json}");
        let reply = Reply::MarkdownPicture(MarkdownPicture { picture: Picture { media_type: "image/png".into(), data: "AA==".into() }, width: 10.0, height: 5.5 });
        let back: Reply = serde_json::from_str(&serde_json::to_string(&reply).unwrap()).unwrap();
        assert_eq!(back, reply);
    }

    #[test]
    fn file_bytes_change_nothing_and_read_as_json() {
        let call: Call = serde_json::from_str(r#"{"type":"ReadFileBytes","content":{"tab":"t","path":"docs/a.pdf","offset":1048576,"len":1048576}}"#).unwrap();
        assert_eq!(call, Call::ReadFileBytes(ReadFileBytes { tab: "t".into(), path: "docs/a.pdf".into(), offset: 1_048_576.0, len: MAX_FILE_CHUNK }));
        assert!(!call.changes());
        // `offset` may be left out (the start).
        let first: Call = serde_json::from_str(r#"{"type":"ReadFileBytes","content":{"tab":"t","path":"a","len":0}}"#).unwrap();
        assert!(matches!(first, Call::ReadFileBytes(ReadFileBytes { offset: 0.0, len: 0, .. })));
        let reply = Reply::FileBytes(FileBytes { data: "AAE=".into(), offset: 0.0, size: 2.0, modified: 1.7e12, media_type: "application/pdf".into(), done: true });
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(json, r#"{"type":"FileBytes","content":{"data":"AAE=","offset":0.0,"size":2.0,"modified":1700000000000.0,"mediaType":"application/pdf","done":true}}"#);
        assert_eq!(serde_json::from_str::<Reply>(&json).unwrap(), reply);
        // Whole pieces of Base64 stay well inside the nexus's 24 MB frames.
        assert!((MAX_FILE_CHUNK as usize).div_ceil(3) * 4 < 2 * 1024 * 1024);
    }

    #[test]
    fn ai_search_changes_nothing_and_reads_as_json() {
        let call: Call = serde_json::from_str(r#"{"type":"AiSearch","content":{"tab":"t","query":"login"}}"#).unwrap();
        assert_eq!(call, Call::AiSearch(AiSearch { tab: "t".into(), query: "login".into(), limit: None }));
        assert!(!call.changes());
        let reply = Reply::AiFound(AiFound {
            conversations: vec![AiFoundConversation {
                session: "s".into(),
                title: "Cookies".into(),
                modified: 5,
                parts: 1,
                hits: vec![AiFoundHit { session: "s".into(), role: "user".into(), at: 3, text: "the login".into(), ranges: vec![4, 9], nth: 0, excerpt: "the login".into() }],
                more: false,
            }],
            complete: true,
            read: 1,
            total: 1,
        });
        let json = serde_json::to_string(&reply).unwrap();
        assert!(json.starts_with(r#"{"type":"AiFound","content":{"conversations":[{"session":"s","title":"Cookies","modified":5,"parts":1,"hits":[{"session":"s","role":"user","at":3,"#), "{json}");
        assert_eq!(serde_json::from_str::<Reply>(&json).unwrap(), reply);
    }
}
