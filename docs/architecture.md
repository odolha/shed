# How Shed works

This document describes Shed's moving parts: its two processes and how they talk,
how a pane's screen survives windows coming and going, the four kinds of tab
(terminals, project folders, Claude Code conversations, remote shells), how benches
are saved and brought back, and how the shell, the logbook, the browser and the
desktop fit in. The [User Guide](user-guide.md) describes the product;
[Development](development.md) covers building and testing; the
[Roadmap](roadmap.md) what is still open.

## Two processes

```mermaid
flowchart LR
    subgraph app["shed: the window process"]
        shedwin["Shed window<br/>(pegboard)"]
        b1["bench window:<br/>terminal, project, AI, remote tabs"]
        files["project tabs: files, editor,<br/>search, git (shed-project, shed-git)"]
    end
    cli["shed load / project / ai …<br/>(short-lived)"]
    subgraph keeper["shedd: the keeper"]
        tree["bench → tab → pane tree"]
        panes["one PTY + emulator per pane"]
        ai["one Claude Code per AI tab"]
        store["saved benches, session, backups"]
        logbook["logbook writer"]
    end
    shells["bash, vim, dev servers …"]
    claude["claude (stream-json)"]
    remote["server: shedd holding<br/>remote shells"]
    app <-- "Unix socket" --> keeper
    cli <-- "Unix socket" --> keeper
    panes <-- "PTY" --> shells
    ai <-- "stdin / stdout" --> claude
    panes <-- "ssh, in a pane" --> remote
```

Everything that must outlive a window lives in the keeper: shells and the programs
in them, Claude Code sessions, the tree of benches and tabs, what is saved. The
window process draws, and does the work of a project tab itself (reading files,
watching the folder, running `git`), since none of it needs to run while the tab
is not shown. A remote tab is a pane like any other whose program is
`shed remote connect`, which reaches a keeper on the server over ssh.

**`shedd`, the keeper**, holds everything that must outlive a window: every PTY and
the program in it, the tree of benches, tabs and panes, and a terminal emulator per
pane. It is a daemon, one per user, found through a socket in
`$XDG_RUNTIME_DIR/shed/` and kept unique with a lock file there. The first `shed`
starts it if it is not running; it stops when Shed is closed, on `shed stop`, at
logout, or once no bench runs in it and no client is connected, unless told to
stay (`shedd --persist`, or `[keeper] stay = true` in `shed.toml`, for a server
reached over ssh). A bench running with no panes (an AI tab at work on its own)
counts as running.

**`shed`, the window process**, draws the Shed window and one window per open bench,
with GPUI (the UI framework from the Zed editor, community edition). It is single
instance: running `shed` again, or a bench's launcher, only asks the keeper to have
the existing window process show something. Every other `shed` subcommand is a
short-lived client of the keeper.

**`shed tui`, the terminal interface** (`crates/shed-tui`), is another client
of the same keeper, drawing in a terminal with ratatui and crossterm: see
[The terminal interface](#the-terminal-interface).

Windows hold no state of their own beyond what they draw. Hiding a bench closes its
window and detaches from it; the keeper keeps it running. Closing a bench's window
asks first whether to close the bench or hide it.

## The protocol

Frames on the socket are `[u32 length][u8 kind][payload]`. Terminal input and output
travel as raw bytes, tagged with their pane, so a busy pane costs a copy and no
encoding. Everything else is a control message, `ClientMsg` to the keeper and
`KeeperMsg` back, encoded with postcard (in `shed-proto`).

A client opens with `Hello { version, kind }`, and the keeper answers `Welcome`.
The kind is a window, a CLI command, the link (`shed link`, which hears what
windows hear but counts as no window: what it attaches stays hidden), or a
terminal interface (`shed tui`, `ClientKind::Tui`): it hears what windows hear,
and what it asks to show (`Show`) the keeper hands back to it, but it is not
the window process, so `shed load` and launchers still go to a window, and
`KeeperStatus::windows` does not count it. Its benches are not "shown" for the
session either, and its `Detach` does not hide a bench a window shows. Shed's
desktop app on another computer, through the nexus, is `ClientKind::Remote`,
treated the same way: it does what a window does and its own `Show`s come
back to it, but it is no window here (a `shed` or launcher on this machine
opens its own window while one is attached), and the benches it shows are
not this machine's shown ones. The link starts each tunnel's connection with
`Tunnelled` (the nexus's device, logged), and the keeper takes a window on
such a connection for `Remote` whatever it says. The tree
is broadcast whole (`TreeChanged`) after every change to windows and the link; windows render from it, and every action a window or the CLI takes
(new tab, split, rename, move a tab, set colours, setup, aliases) is a message the
keeper applies to it.

Postcard encodes enum variants by position, so the rules are: new messages go at the
end of their enum, and `Hello`, `Shutdown` and `Error` keep their positions forever
(a test pins them). `PROTOCOL_VERSION` changes with every change to the messages; a
window refuses a keeper of another version and says so, and `shed stop` stops any
keeper, reading its process from the socket (`SO_PEERCRED`) and sending SIGTERM if it
does not understand the request.

## A pane's screen

Each pane has a terminal emulator in the keeper (`alacritty_terminal`, vendored with
a few read-only accessors, behind Shed's `Emulator` trait). The keeper feeds it all
output, which lets it:

- **answer the terminal's queries** (cursor position, device attributes, colours)
  itself, exactly once, whether or not a window is attached. Replies that binary
  output happens to provoke (`cat image.png`) are dropped, so they never land on the
  prompt;
- **replay** the pane: when a window attaches, the keeper serializes the emulator's
  whole state (scrollback, both screens, cursor, pen, modes, charsets, tab stops,
  colours, title, keyboard flags) as bytes that bring a fresh emulator to the same
  state, and sends them before any further output. A full-screen editor reappears
  mid-edit. If the output so far stops inside an escape sequence or a UTF-8
  character, the replay ends with that unfinished part, so the rest of it,
  arriving next, completes it in the window too.

The window process runs its own emulator per pane, fed by the replay and then the
live output, and draws from it. It keeps one only for the panes of each open
bench's three most recently shown tabs (the scrollback would otherwise sit in both
processes for every tab); a tab shown again after that asks the keeper for a
replay of its panes (`ClientMsg::Replay`). Whether such a pane is at its prompt
then comes from the tree (no foreground tool), as the prompt marks were before
the replay. Keys are encoded there, the xterm way or with the
kitty keyboard protocol when a program asks for it (presses, repeats, releases,
and modifier keys on their own), and sent to the keeper as input.

## Shell integration

Shed starts bash with its own startup file, which reads your `~/.bashrc` and then
Shed's hook (`shell/shed.bash`). zsh starts with `ZDOTDIR` pointing at a folder of
Shed's whose `.zshenv` puts your own `ZDOTDIR` back, runs your `.zshenv` and loads
the zsh hook (`shell/shed.zsh`); zsh then reads your `.zprofile` and `.zshrc` as
usual, and the hook finishes setting up at the first prompt, after them. Either
hook reports, as escape sequences in the output:

- `OSC 133` marks around the prompt and each command (prompt start, input start,
  command start, command end with its exit status);
- `OSC 7`, the current folder;
- a private `OSC 7777` with the text of each command, the history-walk state, and
  the shell's own aliases.

The keeper reads these marks from the output of every pane. They tell it where each
pane's prompt is (startup and teardown commands are typed one per new prompt, and a
prompt redrawn by the line editor does not count), what is running, and what to write to
the logbook. The folder and the program in the foreground are also read from
`/proc` every second, for tag rules and for saving.

Tag colours set in `[tag_colors]` belong to the keeper: `Config::recolor_tags`
gives tags those colours when a window sets a tab's tags, when tag rules make
them, when a saved bench loads or is listed for the Shed window, and across the
tree whenever `shed.toml` changes. Windows list the tags they can offer with
`bench_window::known_tags` (running and closed benches, and the configured ones).

The hook also gives each tab its own history file, binds Ctrl+Up and Ctrl+Shift+Up to
walk the logbook (through `shed hook walk`), and applies Shed's aliases from a file
the keeper writes per tab, at every prompt. The shell's own aliases edited in Shed
(`SetShellAlias`) are lines in `shell-aliases.sh` in the config folder, which the
keeper edits and makes `~/.bashrc` and `~/.zshrc` source; the hook (told the path by
`SHED_SHELL_ALIASES`) reads it at the first prompt and again whenever it changes,
then sends the shell's aliases again. Bash runs signal traps only once a line is
entered, so changes wait for the next prompt rather than interrupting the one shown.

## The AI prompt

When Shed's AI prompt is on, the keeper starts shells with `SHED_AI=1`, and the hook
takes over Enter (and Ctrl+J, which is what an Enter typed ahead arrives as): a
line starting with `>` is not run but sent to the keeper as an `OSC 7777` request,
and the line is emptied. The keeper runs the configured command (`sh -c`, in the
pane's folder, `claude -p` by default) with a prompt on its stdin: the request,
the shell, the system, the folder, the tab's last commands from the logbook and
the pane's last lines of text (neither for private tabs). Its output, cleaned of
code fences, is typed at the prompt as a bracketed paste, so it does not run. The
pane's `ai` state in the tree (asking, or failed and why) drives the chip in the
window; Escape there sends `CancelAsk`, which stops the command.

## The logbook

The logbook is a SQLite database (WAL mode, with an FTS5 trigram index for search).
The keeper writes it from a thread of its own; windows and the CLI open it read-only.
Each entry records the command, folder, exit status, start and duration, and the
pane, tab and bench it ran in, so the three scopes (tab, bench, everything) are only
filters on one table. Commands from private tabs are kept with the tab only.
A search as typed (`tag:prod deploy`) is split into text and tag by
`shed_logbook::parse_query`, so every client reads it the same way.

## Tab kinds

A tab has a kind (`TabKind`). A **terminal** tab holds panes, each a PTY in the
keeper. A **project** tab holds a folder (`Project { root, open, active, exclude }`:
its open files and excluded globs too, sent by the view with `SetProject`) and no panes: its
layout and active pane name a pane that does not exist, and `locate_pane` skips
it. The keeper keeps it in the tree and saves it; closing it (`CloseTab`) takes it
out at once, since nothing in it has to stop. A bench leaves the tree when its
last tab does, so a bench whose shells have all exited stays while it has a
project tab.

What a project tab shows lives in the window process: `ProjectView`
(`project_view.rs`), made when its bench first opens and kept while the tab is in
the tree, so unsaved edits survive hiding the bench. In a bench window, keyboard
focus goes to the active tab's active pane, or to the project view (`state::Focus`).

The parts without UI are crates of their own:

- `shed-project`: the file list (the `ignore` crate's parallel walk, honouring
  Git's ignore rules and the tab's excludes); a watch per folder (`notify`,
  inotify on Linux, non-recursive so ignored trees cost nothing), whose changes
  arrive in batches about 40 ms apart, new folders being watched as they appear;
  ranking files by a typed name (`nucleo-matcher`); searching the file list
  with ripgrep's engine (`grep-searcher`, `grep-regex`) on a thread per core,
  each file's hits handed on as it is done, stopping at a limit or when
  cancelled (no index: nothing can be out of date); and colouring
  (`tree-sitter-highlight` with compiled-in grammars, spans per line by byte
  range; Kotlin's query is Shed's own, in `queries/`).
- `shed-text`: the text being edited: a rope (`ropey`), one selection, undo
  grouped by typing runs, the editor's edits (indent, comment, move and
  duplicate lines, find and replace), and `reload`, which applies only the lines
  that differ (`similar`) so the cursor stays with its text.

`text_view.rs` draws a `shed-text` buffer: only the rows in view, each shaped and
painted on one canvas (no element per line), positions on the monospace cell
grid. It is editable or read-only, numbered or not, wrapped or not, and can grow
with its text, for the prompts to come. Colouring runs off the UI thread a moment
after typing pauses; the colours of the previous version show meanwhile.

A Markdown file also gets a `MarkdownView` (`md_view.rs`), shown instead of
its editor while the file is in View (`OpenFile::md`, per open file, View
first; Ctrl+Shift+V or the status bar's switch). It reads the editor's buffer,
not the disk, again whenever the buffer's version changes, so unsaved edits
and reloads show; `shed_markdown::parse_doc` makes blocks, `ai_text::pieces`
pieces, and `md_draw` (shared with the AI tab) draws them. The document is a
column of rows (a paragraph, a list, a table, a diagram), each a view of its
own (`RowView`) in a scrolling `Page`: a row is drawn again only when what it
shows changes (the link under the mouse and the selection notify only the rows
they touch, through `PieceHost::text_sel_changed`), and the page holds only the
rows in view, with spaces as tall as the rest; it learns the heights by laying
every row out once when the rows, the width or a picture change. (GPUI's
`list` notes its own state as changed whenever it lays out, so the view
holding one is drawn again at every frame of the window, and the rows in view
laid out with it; for a page of text that cost several milliseconds a frame.)
The View has no ground of its own: the window's is the theme's background.
Diagrams (`mermaid`, `dot`/`graphviz`) and math (`$$`, `math` blocks) are
drawn by `shed_markdown::render` on the background executor, as SVG
(`mermaid-rs-renderer`, `layout-rs`, `latex-rust`) in the theme's colours,
rasterised with `resvg` at the screen's scale and at most the document's width,
and kept by source, colours, size and scale (a `RenderImage`, dropped from
the atlas when replaced or when the view goes); one that cannot be drawn shows
as its source with the error. Pictures are read with `picture::read` off the
UI thread and kept by path until the folder watch reports them changed. Links
to `#anchors` scroll to the heading (GitHub's slugs, `shed_markdown::anchors`),
to files open them in the tab (`MdEvent::OpenFile`). `mermaid-rs-renderer`
measures words with the system's fonts and keeps a copy of the face it uses
in `$XDG_CACHE_HOME/mmdr/font-cache` (`~/.cache` by default).

Searching (`project_search.rs`, a child module of `project_view.rs`): one
popup (`Popup`, drawn over the tab, kept hidden once closed so its query,
scope and toggles come back) does text, file names or both. Names are ranked
on the UI thread per keystroke (`shed_project::fuzzy::rank` over the listed
files, as cheap as the old Ctrl+P); text is a `TextRun`, searched by
`shed_project::search` on its threads 120 ms after typing pauses, each file's
hits handed to the UI thread as it is done and inserted in path order. A run
belongs to its target, the popup or the results panel (`Target`); its
`cancel` flag is set when it is replaced or dropped, and hits for a run no
longer there are ignored. The popup's list is `Item`s (headings in Both,
names, files, hits) in one `uniform_list`; the selection follows its line by
path while results stream in. The preview under it reads the chosen line's
neighbours from the open editor's buffer (unsaved edits included), the file
last read, the disk or the workspace, and colours only those lines with
tree-sitter, off the UI thread. Open in Panel moves the popup's `TextRun` into
`ResultsPanel` (searched again if it was still running, since its task wrote
to the popup), drawn under the tab's main row with an edge that drags its
height. Neither follows edits; the panel's Refresh searches again. The popup
draws no backdrop (a transparent, occluding layer takes the clicks around
it), so a frame with it open adds one quad of its own size, no window-sized
layer. Shift tapped twice is seen by `ShiftTaps` from the view's
modifiers-changed events (each tap under 300 ms, the second starting within
300 ms of the first ending, no key or click between, no other modifier), not
by a GPUI binding: `[keys]` `"shift shift"` only turns it off, or another key
is bound to the `search_everywhere` action in the `Project` context. Ctrl+F
reaches the view only when the editor has not taken it for its own find.

The tree's first row is the project's folder (`rebuild`; it is in
`expanded` like any folder, so it can close). File commands are
`project_files.rs`, a child module of `project_view.rs`: rename (a
`LineEditor` in the row, `LineEditor::selecting` the name before its
extension), delete (asked with a prompt, then `shed_project::ops::trash`: the
`trash` crate, the freedesktop trash on Linux, `NSFileManager`'s on macOS;
`ProjectView::trash` is a folder of their own for tests), duplicate,
cut/copy/paste (`Clip`, the view's own, not the system clipboard), and drag and
drop: each row is a drop target for a `DraggedEntry` (moved, or copied with
Ctrl, Option on macOS, read from `window.modifiers()` at the drop) and for
`ExternalPaths` (copied in), into the row's folder or a file's folder; the
tree below the rows drops into the project's folder. A row's `drag_over` style
shows only where the drop would do something (`takes`: never into itself,
nor a move into the folder it is in); `on_drag_move` sees which collapsed
folder the drag rests on and opens it after 600 ms. Every row keeps its
handlers and no layer is added, so a drag frame costs what a hover does.
`shed_project::ops` moves (`rename`, copy then remove across file systems),
copies (links as links) and never writes over: a name taken where something is
pasted or dropped is given to a copy (`free_name`: `a copy.txt`,
`a copy 2.txt`). Afterwards `moved` maps `expanded`, the selection and the
clip, retargets open files (`OpenFile::path`; their recovery file moves with
`recovery::moved`, the language is detected again, a Markdown View's base
follows), sends `MoveBookmarks`, and `entries_changed` updates the file list,
tree and Git at once (a folder that came walks the project again, which also
watches it). `deleted` closes open files of what went, keeping those with
unsaved edits as `Disk::Deleted`. `OpenFile::disk_hash` is a hash of the text
last read from or written to the disk: a change reported where the text is
still that one (a rename or move seen by the watch) is no conflict.

Following the disk: watch batches reach `ProjectView::on_disk_change`, which
updates the file list and tree and, for an open file, reloads it if it has no
unsaved edits or flags the conflict if it has. Saving writes the file; the watch
event that follows finds the text unchanged and does nothing. Unsaved edits are
written to `$XDG_STATE_HOME/shed/recovery/` (`shed_project::recovery`) 1.5 s
after typing pauses and read back when the file next opens. A terminal's Ctrl+click on a path asks `AppState`
(through the `AppHandle` global) to open it in the bench's project tab.

## Git

Git runs through the `git` program (`shed-git`), so the user's config, credential
helpers, SSH agent, hooks and signing apply. It never waits on a terminal
prompt (`GIT_TERMINAL_PROMPT=0`): a command that needs one fails and says why.
Reads use machine formats: `status --porcelain=v2 --branch -z` for the branch,
upstream, ahead/behind and every changed file, `log` with NUL-separated fields,
`blame --line-porcelain`. A diff is made from the two versions of the file
(`git show HEAD:path`, `:path` for the index, the file on disk) with `similar`,
as hunks; staging, unstaging or discarding one hunk applies that hunk as a patch
(`git apply --cached`, `-R`).

What a Git panel knows and does is `shed_git::session`, without a UI: a
`GitSession` (the repository, its status and outgoing commits, the history,
commits' files, amend, a `PushReview` waiting) and operations that run Git and
block (`refresh`, `load_diff` from a `DiffSource`, `hunk_action`, `commit`,
`PushReview::read`/`confirm`, `history`, `BranchOp::run`, `conflicts_in`). In a
project tab (`project_git.rs`, a child module of `project_view.rs`), every
Git command runs on the background executor. The status is read again 150 ms
after any change the folder watch reports (`.git` included, so commits and
switches made outside Shed show) and after every action; a fetch runs every
`fetch_minutes`. Diffs open as tabs among the files (not saved with the bench),
drawn as a `uniform_list` of rows: hunk headers with their actions, lines with
both numbers, or old and new side by side. The outgoing commits
(`Repo::outgoing`: `@{upstream}..HEAD`, or `HEAD --not --remotes` without an
upstream) are read with each status; a push first reads them again with
`Repo::push_target` (the branch's `remote` and `merge` config, else `origin`)
into a `PushReview` the Changes panel shows until confirmed.

## Remote tabs

A remote tab (`TabKind::Remote { host, id }`) is a terminal tab whose pane runs
`shed remote connect HOST ID`, again whenever the bench loads (the pane's startup).
That command names `shed` by its full path; loading the tab and reconnecting it
write it again with the keeper's own (`refresh_remote_command`), so a tab saved
by a build since moved or deleted still connects.
Each connect notes the host first in `~/.local/state/shed/remote-hosts`; the
hosts offered for a new remote tab (`shed_client::remote::known_hosts`) are those,
then the running benches' remote tabs', then the saved benches' (latest saved
first), then `~/.ssh/config`'s `Host` names (`config_hosts`: patterns and `Match`
blocks left out, `Include`s followed a few levels deep), without Git-only hosts
(`User git`, a Git service's name or `HostName`) unless a remote tab used one.
That makes sure the server has this build of `shedd` (`uname -m` and an id file
checked over ssh; the binary sent through ssh's stdin when they differ), then runs
`ssh -t HOST ~/.local/bin/shedd attach ID` in a loop (ssh's `ControlMaster`
shares one login between the steps).

On the server, `shedd attach` (`shed-keeper/src/attach.rs`) connects to the keeper
there (starting one, detached, if none runs: without the PC's `LANG`/`LC_*`
that ssh forwarded when the server lacks those locales, so its shells don't warn),
finds the bench `remote-ID`
(running, saved, or new), sizes its pane to the terminal, attaches, and relays:
the replay (after a full reset) and output to stdout, stdin to the pane, window
size changes to `Resize`. The terminal is put in raw mode. Only terminal bytes
cross ssh, so local and server Shed need not be the same version. A newer
`shedd` that finds an older keeper still holding the shells re-runs itself as
that keeper's program (`/proc/PID/exe attach ID`).

Exit codes tell the loop what happened: 0, the shell ended (or was ended); 2,
this end let go; 3, the shell was lost with its keeper (a reboot), so the loop
joins again, and the server's keeper brings the saved bench back.

ssh runs with `ServerAliveInterval=5`, `ServerAliveCountMax=3` and
`ConnectTimeout=10`, so a dead connection ends within about 15 s. The attach is a
client of the shared connection (the `ControlMaster`), which may itself be the dead
part: each join learns that master's pid (`ssh -O check`, opening one with `ssh
HOST true` when there is none), and after any other end (or Reconnect) closes it
(`ssh -O exit`, else SIGTERM to that pid) before joining again, so the next join
opens a fresh connection. Only that master is closed, not a newer one another tab
opened meanwhile, so tabs to one server cannot keep closing each other's. Steps
that type nothing (`-O`) are killed after 3 s; a master that does not answer has
its socket (the path from `ssh -G`) removed. A join ending badly within 10 s
counts as failed: the loop waits 3 s, 6 s, … up to 30 s before the next.

**Reconnect** (`ClientMsg::ReconnectRemote`): the keeper sends SIGUSR1 to the
pane's foreground job when it is `shed remote connect` (the job leads its process
group); the loop, which polls ssh with `try_wait` rather than blocking, stops ssh
(SIGTERM, then kill), puts the terminal settings back, closes the master and joins
at once. When the pane's shell is at a prompt instead (Ctrl+C stopped the loop),
the keeper types the tab's connect command again. Connectors call
`Call::ReconnectRemote`, which the link passes on for a running remote tab. Closing the
bench or the tab (`CloseTab`) locally sends no Ctrl+C to a remote pane (it would
reach the server's program): the hangup ends ssh and the shell stays.
`EndRemoteTab` first writes a close request (an OSC 7777 sequence) into the pane,
which the attach turns into deleting the server's bench; dropping a bench tells
every `Cli` client attached to it that its panes exited, so the other PCs'
attaches end too.

The ID is the server's name for the shell (the tab id of the tab that made it),
so any PC can join it: `NewRemoteTab { join: Some(ID) }` makes a local tab
running `shed remote connect HOST ID` for that ID. Several attaches to one bench
are just several clients; each sends its terminal size with input (at most every
half second) and on SIGWINCH, so the last PC to type sets the size.
`shedd list` prints the server's shells, one tab-separated line each (id,
running/saved, attached clients from `KeeperStatus.attached`, server bench and
tab ids, folder, foreground program); it reads saved `remote-*` benches from the
store when no keeper runs, and starts nothing. The window asks for it over ssh
with `BatchMode` (`remote::list_shells`), so it never prompts.

A remote pane's commands are not written to the local logbook (the keeper skips
remote tabs); the server's keeper logs them, as its shell has Shed's hooks. Ctrl+R
in a remote tab runs `shedd logbook` (an SQLite `VACUUM INTO` copy to stdout)
into `logbook-HOST.sqlite` in the runtime folder, and searches it with the
server's bench and tab ids from `shedd list` as "here".

## Startup and teardown

A bench loads quietly by default (`load_bench(quiet)`: shells and scrollback, no
`after_prompt` queue, nothing held; a remote tab's connect command still runs);
`ShowTarget::LoadAndStart` or `start_on_open` run the startup as before.
`Bench.started` records that the startup ran since it opened: `RunStartup` queues
each pane's startup (with its waits, as a load would), `RunTeardown` stops tools
and runs teardowns keeping the bench, and closing a bench or a tab runs teardown
commands only when `started`.

## Sizes

The configured font size is also the interface's scale (`theme::ui_scale`, size
÷ 14, set when settings apply): chrome sizes go through `theme::us(n)`, AI and
project tabs multiply it with the tab's own zoom (`z()`), the tab bar with
`tab_bar_scale`. `ResetZoom` sets every running tab's zoom to 0 and rewrites
closed benches' files that had any.

## Scrollbars

GPUI draws none: `shed-app/src/scrollbar.rs` paints a thumb (one quad) over the
right edge of what scrolls and listens to the mouse at the window, so a drag goes
on outside it. A `scrollbar::Source` is a `ScrollHandle` (scrollable boxes and
uniform lists), a `ListState` (the AI conversation, which measures every entry so
the length is known), or custom metrics and a setter (the editor's own scroll; a
terminal's scrollback in lines, from `Emulator::history_size` and
`display_offset`).

Jumping between commands: the emulator marks the first cell of the line where a
command is typed (`Flags::SHED_PROMPT`, a vendored-alacritty patch) when the
shell's OSC 133;B arrives, splitting its input there; the mark moves with the
line into history. A replay writes `OSC 7777;shed;prompt-line` after each marked
line, so a reattached window's emulator marks the same lines.
`Emulator::jump_to_prompt` scrolls to the previous or next marked line. The AI
tab jumps between the starts of prompts and of the responses to them.

## Links and the browser

A bench's links (`Bench.links`, set with `SetBenchLinks` or `SavedEdit::Links`;
older saved files kept them on project tabs, and `SavedBench::to_bench` gathers
those into the bench) open through Shed's browser extension when it is there (`browser.rs`, `browser/chrome/`). The extension (Manifest V3,
its ID fixed by the public key in its manifest) connects at browser start to the
native messaging host `dev.shed.browser`, which `shed browser setup` registers in
each Chromium-based browser's `NativeMessagingHosts` folder; the host is
`shed browser-host` (through a small script that keeps `SHED_RUNTIME_DIR`). The
host listens on `browser.sock` in Shed's runtime folder. To open a link the
window writes a JSON line there; the host passes it to the extension as a native
message (length, then JSON), which focuses the most recently used tab whose
address starts with the link's (origin and path), or opens one, and answers the
same way. No socket, or no answer within three seconds, means no extension: the
link opens with the desktop's opener.

Pictures are read as data (bytes, kind, size: `shed_project::picture`) and
drawn (`shed-app/src/picture.rs`) from their bytes (`gpui::Image`, keyed by a
hash of them), not from their path, which GPUI caches: a picture changed on disk reloads with the open file. Their diffs
(project tab's Changes, the AI review) read both versions' bytes
(`Repo::show_bytes`, or the file) and show them side by side in place of hunks.

## AI tabs

An AI tab (`TabKind::Ai`: folder, extra folders, session id, model, mode, effort,
following) is a Claude Code conversation. The keeper runs `claude -p
--input-format stream-json --output-format stream-json --include-partial-messages
--permission-prompt-tool stdio` in the folder (`--resume` with the tab's session),
one process per tab, started by the first prompt (or as the user starts typing,
`AiStart`) and kept between turns (`server/ai.rs`). It sends `initialize` first;
the reply lists the commands and models (`AiInfo`). Prompts go in as JSON lines;
every line coming out goes through `shed_ai::Transcript`, which turns stream
events, tool calls, tool results and permission requests (`control_request`
`can_use_tool`) into entries. Changes are sent to every window as `AiUpdate`
(entries from the first changed one on, at most every 40 ms), and the tab's
activity (idle, working, waiting, or `Background(n)`: the turn over, with `n`
pieces of background work going on while the process runs) and session id go
into the tree. The user's
answer to a permission request goes back as a `control_response` (with
Claude Code's suggested rules for "for this session"); Stop is a `control_request`
`interrupt`. Model and mode changes go to the running process; other folders or
effort start a new one at the next prompt. `rate_limit_event`s carry the usage
limits (`AiLimits`).

Opening another session in the tab (`AiOpenSession`) stops the process unless
Claude has something going on (`AiRt::has_work`: a turn, a sub-agent or
background command running, a wake-up waiting). Then the conversation, process
and all, moves to `State.ai_away` and goes on in the background; the tree lists
those as `AiTab.away` (session id and activity, not saved). The sessions list
marks every session Claude is at (`AiTab::running`: the shown one unless idle,
and those away), and the tab's icon, the TUI and the link's notifications go by
`AiTab::overall_activity`. Its events find it by the process's generation
(`State::ai_of_process`); only the shown one sends queued messages or reaches
windows. The flush loop stops one once it has nothing left to do (its session
file has it all). Opening its session again moves it back as it is, without
reading the file.

**Forks.** `AiForkSession` shows a fork of a session: `AiTab.session` is
`None` and `fork_of` names the session it copies (saved with the bench until
it starts). The keeper reads that session's conversation for it, with no
session id of its own; its first prompt starts Claude Code with `--resume
<fork_of> --fork-session`, which writes a new session, and the flush loop puts
its id in `session` and clears `fork_of`, as for any new session.
`DuplicateTab` of an AI tab makes such a fork too.

Claude Code marks no fork in its files: with `--fork-session` (a fork, or
an edit's `--resume-session-at`) it writes a new file holding a copy of the
session's messages (the same ids and times; its first message has no
parent) and goes on there, so a fork looks like any other copy. So Shed notes
the copies it makes: `ai_spawn` keeps on the runtime what the process was
resumed from (`AiRt::copy_of`, with `fork` set for a fork on purpose, or an
edit in a fork not started yet, `fork_kept`), and when the flush loop sees the
new session id it writes, off the lock,
`shed_ai::sessions::note_origin(folder, new, of, fork)` into
`<Claude Code's sessions folder>/shed-lineage.json` (`ORIGINS_FILE`:
`{"sessions": {id: {of, fork, title, after, at}}}`, written whole and
renamed into place). It sits beside the `.jsonl` files, never in them
(Claude Code reads only those, and an unknown record in one could trip its
resume), so every process listing sessions on that machine (the window, the
TUI, the link for connectors, the keeper deleting) reads the same notes from
the folder it already lists, with no path of Shed's own to agree on. A fork's
note keeps the original's title, and deleting the original stores where the
fork went on (`keep_fork_marks`), to name it once it is gone.

The browser (Claude in Chrome) belongs to at most one AI tab (`AiTab.browser`;
`ai_settings` clears it on every other tab). It is only ever connected by
hand: never saved (`SavedAi.browser` is read from older files and ignored),
so a restart of the keeper or a bench closed and opened lets go; and
connecting sets `AiTab.browser_until` (`[ai] browser_minutes`, 60; only the
keeper sets it, so no client can lengthen it), after which `browser_loop`
lets go. Claude Code runs with `--no-chrome`, and the
keeper adds Claude Code's own server for the extension (`claude
--claude-in-chrome-mcp`, named `claude-in-chrome`) with a `control_request`
`mcp_set_servers` when the tab is connected, and sets the servers back to none
when it lets go: at once, mid-turn too. Not `--chrome` with `mcp_toggle`:
Claude Code remembers a toggle per folder in `~/.claude.json`, which would
switch the extension off for the person's own `claude` in that folder too. Each
server process is its own connection to the extension, so the session gets a
tab group of its own. The window looks for the extension's folder in the
browsers' profiles (`browser::claude_browsers`) to say where Claude will work,
or that it is missing.

Each prompt goes out with a message id of Shed's own (`uuid`), which Claude
Code keeps in its session file; the transcript also notes the id of the last
message before each prompt (`PromptMark`). `AiEdit` (edit and send again) asks
Claude Code to `rewind_files` to that prompt's id (it runs with
`CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING`), then stops it, cuts the
transcript, and starts it with `--resume SESSION --resume-session-at BEFORE
--fork-session` (a new session that starts as a copy up to there; before the
first prompt, a fresh one), and sends the new text.

**Sub-agents and background tasks.** A tool that goes on after its call (an
`Agent`/`Task` call, `Bash` with `run_in_background`, `Monitor`) carries a
`Run` in its `Tool.run` (state, background, Claude Code's task id, times, tool
calls, tokens, what it is doing, its report, and for agents its last
`Run::MAX_STEPS` steps, each step's output cut). Live, a sub-agent's own
messages come as `assistant`/`user` events with `parent_tool_use_id` set to its
Agent call (complete messages, never `stream_event`s); the transcript turns
them into steps of that tool (`transcript/tasks.rs`, `owners` maps the tools an
agent calls back to it), never into entries. `system` events tell the rest:
`task_started` (task id, tool id, `is_backgrounded`), `task_progress` (tool
calls, tokens), `task_updated`, `task_notification` (status, summary; an
agent's summary is its last words). A sub-agent's own tasks (its commands)
come as such events too, with its tool ids (`owned_by_subagent`,
`parent_task_id`): they go to its run (`sub_tasks`), the step marked as it
ended, never a note in the conversation. A background agent's tool result is "Async
agent launched" with its `agentId` (`tool_use_result` live, `toolUseResult` in
the file); a background command's has `backgroundTaskId`. Saved sessions keep
sub-agents apart: `<session>/subagents/agent-ID.jsonl` (`isSidechain` records)
with `agent-ID.meta.json` naming the tool call (`toolUseId`, `finished`);
`load_session` reads them as the agents' steps (`read_subagents`), and
`finish_loading` marks what was still running as ended with its session. With
its sub-agents a session can take a while to read, so the keeper reads it off
its lock (`ai_load`, on a blocking thread) when a window first watches the tab
or opens another session, and sends it once read.

A run changing on an entry before the end (an agent working on while the
conversation goes on) is changed in place: `Transcript::take_update` gives
those entries apart from "everything from entry N", and the keeper sends them
as `AiEntries` (each entry alone; a running agent with its latest
`LIVE_STEPS` steps only, the rest counted as skipped, all of them once it
ends), so the window lays out one entry, not all after it, and keeps what it
parsed (keyed by what it read). Idle, the window is drawn again once a second
only while a run is in its first minute or a timer in its last, every 30 s while
a run goes on longer or a timer is further off (their times show whole minutes
then), and not at all otherwise; marks of runs turn only while Claude works.

User messages are read as notes only when they start with one of Claude Code's
tags, block after block; `<system-reminder>` and hook context are taken off the
end only, as whole blocks; a tag in the user's own words, or one never closed,
stays theirs.

**Claude Code's notes.** Some user messages are Claude Code's, not the user's:
`<task-notification>` (a background task finished, a watch's `<event>`; as a
user message starting a turn, or a `queued_command` attachment when it came
mid-turn), `<command-name>`/`<command-args>` (a slash command, shown as the
user's `/name args`), `<local-command-stdout>`, `<bash-input>`/`<bash-stdout>`
(a `!` command), `<system-reminder>` and `<local-command-caveat>` (hidden),
`<user-prompt-submit-hook>`, compaction summaries (`isCompactSummary`),
"[Request interrupted…", and `isMeta` messages: a wake-up's prompt
(`turnOrigin: "scheduled"`) or a background agent handing back (`origin.kind:
"peer"`, `<agent-message from=…>`), the rest hidden. `shed_ai::notes` reads
them; the transcript updates the run they name and adds an `Entry::Note` (kind,
line, folded detail) instead of a prompt. A note's line is always one line
(`notes::one_line_note`): more (a command without a description, which Claude
Code names by the command) goes into its detail, as code. Live, notifications are `system`
events, not messages.

An agent's hand-back (its report, sent with its `SubagentHandback` tool) comes
in several shapes: an `isMeta` message "Another Claude session sent a message:"
with `<agent-message from="ID">` and a note for Claude after it; a
`queued_command` attachment with `origin.kind: "peer"` when it came mid-turn
(sent to the model as a `<system-reminder id=…>` beside a tool result); and in
the stream only as the agent's last step, the `SubagentHandback` call. Any of
them, wherever it is (a message of its own, a reminder before or after the
user's words, a peer message without its meta flag), becomes one
`NoteKind::Message` note ("Agent report from “name”: first line", the report
folded below) and the agent's `Run::report`; the same report seen twice (live
step, then the message) is noted once. The task notification that only points
at the message ("This agent's report was delivered…") leaves the report as it
is. The window pins running agents, and those ended in the last minute, above
the prompt (`AiView::agents`, kept with the status).

**Turns Claude starts.** While its process runs, Claude Code starts turns by
itself: when a background task ends, a watch sees something, or a wake-up or job
fires. Each begins with `system` `init` (and for a wake-up a
`command_lifecycle` event, `wakeup_source` `loop_wakeup` or `schedule_wakeup`);
an `init` while idle makes the tab Working again, so a message sent then waits
in the queue. A watch's events show only as such turns live (their text is in
the session file).

**Timers.** `Status.timers` lists what Claude set for later: wake-ups
(`ScheduleWakeup`: reason, prompt, when, from `scheduledFor`), jobs
(`CronCreate`: id, schedule, next run; `CronList` results put the list right)
and watches (`Monitor`: task id, until when). They go when they fire, are
cancelled (`CronDelete`, `ScheduleWakeup` with `stop`, `TaskStop`) or end; a
new wake-up replaces the waiting one. They are Claude Code's own and live only
as long as its process (`--input-format stream-json` keeps it, and it does
fire them); `Transcript::stopped` (the process ends: the tab or bench closes,
folders or effort change, the keeper stops) clears them with a note saying so.

**Background work.** `shed_ai::background_work` lists, from the entries and the
status, everything Claude started beside the conversation in the order it
started: agents, background commands and watches (their runs, ended ones too; a
watch's run and timer are one item), then wake-ups and jobs. The AI view draws
it as the strip above the prompt (going, or ended in the last minute; a click
opens the tool call that started it); `background_count` (what is still going)
is the keeper's `AiActivity::Background(n)` between turns and the view's "Idle ·
waiting on n background tasks". Away sessions kept for their work are
`Background` too; `overall_activity` adds the counts up, below working and
waiting, and the tab bar and Shed's tab cards show it as an hourglass with the
number. The link maps it to idle (the API has no word for it), and it is no
notification: "Claude is done" comes as the turn ends, and again after a turn
the work wakes Claude for. A background command's output goes to a file
(`Run::output`); while one runs in a shown conversation, the keeper's
`ai_tail_loop` reads each file's last line every 2 s
(`background::last_output_line`: escape sequences out, the part after the last
carriage return) into the run's `last`, sent as a changed entry.

**The working mark.** While Claude works (`AiActivity::Working`, here or
away), the tab's icon is a ring of dots that turns (`pulse::working_mark`, in
the tab bar, on Shed's tab cards, on the session's row). `shed-app/src/pulse.rs`
is one beat for the whole app: a timer of 4 steps a second, running only while
some view asks for it (`pulse::animate`); each step notifies just those views
(a tab bar, a bench's view in Shed, an AI view for its dots, times and sessions
list), so a window draws once per step, and nothing draws when nothing works.
The step is told by the clock (`pulse::frame`), not read from a global: a view
that reads a global is drawn again whenever the global changes.

Claude's questions come as a `can_use_tool` request for its AskUserQuestion
tool: the transcript keeps them in the `Permission` entry (`questions`), the
window draws them as a form, and `AiAnswerQuestions` answers with the tool's
input plus `answers` (question → chosen labels joined by ", ", or the user's
own words), which is where Claude Code reads them.

The window draws an answer from `shed_markdown` (pulldown-cmark turned
into blocks of text with styled ranges; `parse` for answers, `parse_doc`, with
pictures, diagrams, math and footnotes, for files), as pieces of selectable
text (`shed-app/src/ai_text.rs`) drawn by `md_draw.rs`, which a Markdown
file's View shares; code blocks are coloured by `shed-project`'s highlighter. A selection runs from (entry, piece, byte) to another; each piece's
`StyledText` layout maps the mouse to a byte. A copy puts plain text on the
clipboard and the same as HTML (`markdown::to_html`) in the string's metadata
behind `shed-html:`, which the patched Linux clipboard offers as `text/html`.

Sessions are read from Claude Code's own files
(`~/.claude/projects/<folder>/<id>.jsonl`), by the window to list them (titles from
its `ai-title` records) and by the keeper to show a session again. Pictures in a
prompt (sent, or base64 image blocks in a saved session) are written once to
`$XDG_STATE_HOME/shed/ai-pictures/<hash>.<ext>` (`Transcript::keep_picture`), and
`Entry::User.pictures` carries their paths for the window to show; pictures in a
tool's result (Claude reading a screenshot) go to `Tool.pictures` the same way,
and Claude Code's `[Image: original …]` notes that follow them, sent as user
messages, are not shown as prompts. The keeper deletes pictures there unseen for
60 days (`prune_pictures`, by modification time, which `keep_picture` renews).
Other files and folders go with a prompt as their paths (an "Attached files:"
list after its text, for Claude to read with its own tools): dropped, picked
(**Attach**, `prompt_for_paths`) or pasted. A paste of files copied in a file
manager is a `ClipboardEntry::ExternalPaths`: macOS's clipboard gives one, and
the patched Linux one (`gpui_ce_linux`, X11 and Wayland) adds one when the
clipboard offers `text/uri-list`.

Each entry the conversation list draws is an `EntryView` of its own (it asks
the `AiView` to draw it, and follows the `AiView`'s notifications), so its layout
is kept apart and a hover change inside one entry notifies that entry's view.
GPUI still marks the `AiView` dirty as its ancestor, and the entry views read
it, so they are all drawn again; moving the conversation's state into a model
of its own would let the others be reused.

Entries carry their times (Unix seconds, 0 when not known): `User`, `Assistant`
(each part of a response), `Note`, `Notice` and `Tool` (`at`, from the record's
`timestamp` when read back, else the keeper's clock as the event comes; the
API's `AiUser`, `AiAssistant`, `AiNote`, `AiNotice`, `AiTool` too). The window
shows the first part's time over a response and every part's, step's and
notice's time in its hover row (`when_short`): `group_hover` on an element
already laid out, so a hover change costs what any hover there did, and the
once-a-minute redraw keeps "3 min ago" current. The web app shows it in the
hover actions (always shown on touch screens) and as a step's `title`; the
Android app on a tap (`AssistantEntry`, `NoticeEntry`).

The window's conversation list starts at `AiView::first` (the last
`SHOWN_AT_FIRST` entries), with one row above the entries while earlier ones are
out of it; that row, once painted, splices the next ones in (`show_from`),
keeping the view where it was. Rows and entries map through `row` / `entry_at`;
search, the prompt list and block jumps `reveal` an entry before scrolling to it.
Drafts are `AiTab.drafts`, saved with the bench. A window changes an AI tab's
settings and kept state one thing at a time (`AiChange`: settings, unsent text,
a draft added, changed or removed, a change viewed, explanations), so two clients
changing different things at once do not undo each other; a draft is changed or
removed only if it is still what the client saw. Each draft
names its session (`Draft.session`): Claude Code's session id, or a draft
session's key (`draft-…`, `AiTab.draft_session` while one is shown, opened with
`AiOpenSession` like a session). When Claude Code reports a session id the tab
did not have (the first one, or a fork's after an edit or a revert), the keeper
moves the drafts of the tab's previous key to it (`AiTab::move_drafts`); a
revert to before the first message makes them a draft session again. Older
files' plain `drafts` go to the tab's session when read.

`changes_ui.rs` is what a project tab's Changes and the review share: diff
rows (laid out by `shed_git::layout`: unified, or side by side with removed
lines facing the added ones) and their drawing, status letter colours, and
changed files by folder (`folder_rows`, also in `shed_git::layout`). The review is
`shed-review` (no UI: what changed, keys, Viewed marks, explaining) drawn by
`ai_review.rs`, a child module of the AI view.

**Turn snapshots.** As a turn begins the keeper records the repositories as
they are (`server/snapshots.rs`): every message it sends goes through
`ai_send_as` (the user's, a queued one, Send Anyway, an edit or branch, Shed's
own note), which calls `ai_snapshot` just before writing it to Claude Code;
a turn Claude Code starts by itself (`ai_event` sees it go from idle to busy:
a wake-up, background work finishing) does too. `ai_snapshot` pushes a
`TurnSnapshot` (`at`, the message's `uuid` or none, the session, `prompt`:
began with an `Entry::User`, `first`: the session's first message) marked
`pending` onto `AiTab.snapshots` and broadcasts the tree, then on a blocking
task finds the repositories of the tab's folders and of every file the
session edited or folder it went into so far (`shed_ai::touched`), and for
each `shed_git::Repo::snapshot`: a temporary index file (`GIT_INDEX_FILE` in
a temp folder, a copy of `git rev-parse --git-path index`, else `read-tree
HEAD`), `git add -u`, the untracked files not ignored (`ls-files --others
--exclude-standard`) added by `--pathspec-from-file` (literal pathspecs),
skipping files over 50 MB and giving up past 10 000 untracked files or
500 MB of them, then `git write-tree`; every `git` is killed at the deadline
(`SNAPSHOT_TIME`, 5 s for all repositories), and one not taken is left out
of the record. The user's index, refs and config are never touched; the
blobs and trees written are unreferenced objects, which `git gc` prunes
after its grace period (two weeks by default). The record gets each
repository's root, HEAD (empty before a commit) and tree, `pending` off, and
the bench is saved (`SavedAi.snapshots`, pending ones never). The message
does not wait for it (Claude takes seconds before it changes anything; a
review read meanwhile says the snapshot is still being taken). A tab keeps
the last `AiTab::SNAPSHOTS_KEPT` (50) and, besides, the
`FIRST_SNAPSHOTS_KEPT` (20) latest sessions' first ones (`keep_snapshot`);
a duplicated tab copies them.

**Reading the review.** `shed_review::plan` (cheap, on the UI thread) finds
where the scope starts: This session at its first `Entry::User`, This turn
at the last one, or at a later turn Claude began by itself (a non-prompt
snapshot of the shown session, its entries from the first one with a time
since). The snapshot of a message is found by its uuid, else by its time
(within 5 s: a copy of a session may give its messages new ids). The plan
also holds the scope's tool calls' `touched` (from `shed_ai::touched`: the
files of Edit, MultiEdit, Write and NotebookEdit, a sub-agent's too, failed
ones left out; the folders Bash commands went into, `cd`, `pushd`, `git -C`;
whether any command ran). `read_plan` (blocking, off the UI thread; `read_tab`
is both, which the link and the TUI use) reads each repository of the tab's
folders, then each repository the scope's tool calls edited files in (`git
rev-parse --show-toplevel` once a folder; `RepoReview::outside` when not in
the tab's folders); a repository only gone into is not read. One with a
snapshot from the scope's start (its tree object still there) is read by
`read_since`: a snapshot of now the same way, `git diff-tree -r -M
--name-status` between the two trees, both versions of each file at once
(`Repo::blobs`, `cat-file --batch`), and its layer from `git status` now
(worktree differs: not staged; index: staged; else committed in the newest
commit since that changed it, `commit_paths`, or pushed). One `Change` per
file, from then to now; `patchable` when the diff starts where its layer
applies (the index, or HEAD), so hunk actions stay right. Commits since are
`commits_since(base head)`; their files show once. A file none of the
scope's edits touched is `Change::meanwhile` and goes in its repository's
group of changes made meanwhile (`Found::commands` names it "maybe by a
command"). A repository without a snapshot (older turns, `Fallback::Older`;
a snapshot missing or pruned, `Missing`; still being taken, `Pending`;
one first edited mid-turn) lists only the files the session edited
(`RepoReview::only_edited`), with commits since the scope's time by the
reflog (`Repo::head_at`): every commit for the tab's own repositories,
those with edited files elsewhere. `Found::note` is what the review says
then. Files outside any repository are grouped by folder
(`RepoReview::git` false) as `Layer::File`: their lines as they are now, all
unchanged, since nothing tells what they were. Every change goes into one of
four layers (not staged, staged, committed, pushed), each with its diff.
Its actions are Git commands
(`apply` for hunks, `undo_commits` = `reset --soft`, `revert_staged` =
`revert --no-commit`). Viewed marks are `AiTab.viewed`: a key per change and an
FNV hash of its texts, so a change that differs since is not viewed. The
list is `shed_review::list`: `Found::rows` lays it out as rows (each
repository's node, then its layers' headings, commits and files, flat or by
folder, then its group of changes made meanwhile, `Row::Meanwhile`, with its
own layers' headings; a commit whose files are all in that group is listed
there), leaving out what is closed; `ai_review.rs` draws them in a
`uniform_list` (every row one height, only those on screen built), the
cursor on a change (`selected`) or a repository's or folder's row
(`heading`, its key), and `fix_review_cursor` moves it off a change a
closed row hides (`list::hidden_under`). What is closed is
`AiTab.review_closed`: repositories by root (`Found::repo_key`), folders by
root, layer and folder (`folder_key`), so it holds as the review is read
again, and, the other way round, the groups of changes made meanwhile that
are open (`meanwhile_key`; closed until then); the window sends all of it (`AiChange::ReviewClosed`, at most
`AiTab::REVIEW_CLOSED_KEPT`) and the bench saves it. Another workspace's
review keeps it in the window only (`AiView::set_ai` leaves it be); the
web and Android apps keep theirs for the browser tab's session or while
the app runs. The
header's Conversation | Review switch (`AiView::render_switch`) shows how many
of the session's own changes there are (`Found::own`; those made meanwhile
are not counted, nor in Explain All or the viewed count): `count_review` reads the review in the background in the
last scope shown when a conversation is shown and when a turn ends, and
every read of the review sets it too.

**Explain** asks aside (`shed_ai::aside`): the window runs `claude -p --resume
<session> --fork-session --no-session-persistence` in plan mode, with Edit,
Write and Bash disallowed and a JSON schema for the answer, giving it each
change numbered, how far it went and its diff (cut short:
`Found::explain_request`, 150 lines a file and 4000 in all;
`ExplainRequest::ask` runs it, `answered` turns the answers into what is kept). The fork knows the
conversation, so it can say why; it is not saved, so the session's file and
context stay as they were. Answers are `AiTab.explained` (key, hash, text).

**Ask** (`ai_ask.rs`, beside the review's diff) is a side conversation
about one file's changes or all of them, asked the same way:
`shed_ai::aside::ask_about` runs the same read-only, unsaved copy (`--resume
<session> --fork-session --no-session-persistence`, plan mode, Edit, Write,
NotebookEdit and Bash disallowed, the tab's model) with `--output-format
stream-json --include-partial-messages`, its text deltas streaming to the
window over a channel; the prompt holds the changes' diffs (the Explain
budget), the thread's earlier questions and answers (a copy keeps nothing,
so the context goes along each time) and the question. A thread is kept
under a file key (`Found::file_key`: repository and path, whatever the
layer) or `shed_review::ALL`; the window sends `AiChange::Asked` once
answered, and the keeper keeps `AiTab.asked` (about, question, answer;
the last 200), saved with the bench (`SavedAi.asked`); `AiChange::ForgetAsked`
clears a thread. Connectors ask with `Call::AiAsk` (the link runs the same
copy and answers with the whole text) and clear with `AiForgetAsked`; the
review's threads come as `ReviewChange::thread` and `Review::thread`.

The usage limits come from Claude Code's `rate_limit_event`s; the keeper keeps
the last ones (`state_dir/ai-limits.json`, with when they were reported), sends
them to each window as it says hello, and drops a window once it has reset.
Bench windows with an AI tab draw them (`ai_view::limit_bars`).

**Spending stop.** An AI tab's `AiTab::spend` (`SpendStop`: a percentage of
the 5-hour window, of the week's, and `PaceStop` for a steady pace; saved as
`SavedAi::spend`) or, when `None`, shed.toml's `[ai] stop_5h`, `stop_week`,
`stop_pace` (`AiConfig::spend`, which the keeper copies into every AI tab's
`spend_default` for clients to show; `AiTab::spend_stop` is the one in force).
`shed_ai::spend::over(limits, stop, now)` says why it holds, if it does:
windows that reset since they were reported count for nothing, and the pace
is `spend::elapsed` (the fraction of the window gone, the bars' marker),
not judged in a window's first 2 % (`too_early`). `Keeper::ai_check_spend`
runs on every `rate_limit_event` (Claude Code sends one with each request to
the model), when a turn starts by itself, when a tab's stop changes
(`AiChange::Spend`), when a window watches a tab, and every 20 s
(`spend_loop`). It sets `AiTab::held` (the reason, keeper-only, never saved)
and, for the tab's runtimes at a turn (shown or away), does what Stop does
(`control_request` `interrupt`) once per turn (`AiRt::spend_stopping`) with a
notice ("Stopped: …", or "Held: …" for a turn that started by itself,
`AiRt::self_started`: Idle to busy on an event the user's message did not
start). While held, a turn's end sends no queued message, `AiSend` queues
(with an error to the client), `AiEdit` and `AiQueued` send are refused,
unless the client sent `AiAllowOver` first (`AiRt::allow_over`, for that one
turn: cleared when it ends). When it lets go, an idle tab sends its next
queued message. Windows ask before sending while held (an inline Send Anyway
in the strip above the prompt); the link answers `ErrorCode::OverLimit`
unless the call has `force`, which it turns into `AiAllowOver`. Notifications
of a turn ending while held say why (`notify.rs`, `AppState::tell_about_ai`).

Background agents spend too: as a tab's stop starts to hold, and whenever it
stops a turn (`stop_for_limit`, for the shown runtime and those away), the
keeper first asks Claude Code to stop each agent the conversation left
working in the background (`shed_ai::resume::agents_to_stop`: Agent/Task
tools with a running, backgrounded run whose task id is known; background
Bash and Monitor runs are left), with the control request
`{"subtype": "stop_task", "task_id": …}` (`AiRt::agent_stops`), then
interrupts. The notice names them (`resume::notice_part`; `AiRt::agent_notices`
keeps its entry). `settle_agent_stops` (on each event of that process, and
every 5 s from `spend_loop`) decides what became of each: its run no longer
running is stopped (`Done`: it had finished by itself), a `control_response`
`error` or still running 15 s later (`AGENT_STOP_WAIT`) did not stop (logged,
and the notice rewritten in place, `Transcript::set_notice`). The agents
stopped are kept on the tab (`AiTab::stopped_agents`: `StoppedAgent` task,
description, kind, prompt, session; saved as `SavedAi::stopped_agents`);
those that finished or would not stop come off. When nothing holds and
Claude is free (the hold letting go, a turn ending not held, every check for
a tab with stopped agents, once no stop is pending), `send_next_waiting`
sends, before the queue, `resume::message` (in Shed's own tag `<shed-note>`,
which `notes::read_user_text` reads back as `NoteKind::Shed`, "Sent by
Shed: …", live through `Transcript::sent_by_shed`), when the tab's
`AiTab::resume_agents` (`AiChange::ResumeAgents`; `None`: shed.toml's `[ai]
stop_resume_agents`, copied into `resume_agents_default`) says so or the user
asked (`ClientMsg::AiResumeAgents { send: true }`, Resume Agents; `false`
dismisses them), and clears the list. A turn allowed over the stop
(`AiAllowOver`) ends still held, so it sends nothing. Plain Stop sends only
the interrupt, as before. API: `AiTab.stoppedAgents`/`resumeAgents`,
`AiSettings.resumeAgents`, `Call::AiResumeAgents`, `AiNoteKind::Shed`.

**The fence.** A fenced AI tab (`AiTab::fenced`: its `fence`, else
shed.toml's `[ai] fence`, copied by the keeper into `fence_default`, true by
default) keeps Claude Code to its folders. `shed_ai::fence` is the whole
policy, with no processes: `Fence::of` makes a list of roots, each a path
(resolved, links followed: `fence::lenient`) with a `Level` (hidden, read,
write) and a `RootKind`: the home folder hidden; temporary folders, the
tab's folder and `add_dirs`, caches and toolchains (`WRITE_ALSO` plus `[ai]
fence_write_also`) writable; `READ_ALSO` (plus `fence_read_also`) readable;
Claude Code's folder hidden but for this folder's sessions folder, plans and
to-dos (write) and `CLAUDE.md`, settings, skills, plugins, agents, commands
(read); the fence's own folder and Shed's runtime folder hidden; grants in
force (`AiTab::grants`) read or write. A path's level is the deepest root's
holding it (at equal depth the most open), so a carve-out works either way;
a path no root holds is outside the home folder: readable, not writable.

Two mechanisms of Claude Code's hold it, both from the same roots, both
checked against Claude Code 2.1.339 (`fence::CHECKED_WITH`; its bundled
settings schema and docs for the keys, and `tools/fence-check.sh`, which
runs the real binary offline against a stand-in API, for what they do).
`ai_spawn` writes `state_dir/ai-fence/<tab>-settings.json`
(`fence::settings`) and passes it with `--settings` (a `--settings` file is
read once per process):
- `sandbox`, only where it can run (`fence::sandbox_available`: `bwrap` and
  `socat` on the keeper's PATH on Linux, `/usr/bin/sandbox-exec` on macOS):
  `enabled`, `failIfUnavailable` (a sandbox that breaks later refuses
  rather than running commands unconfined), `autoAllowBashIfSandboxed`
  (sandboxed commands need no prompt, so `auto` mode keeps going),
  `allowUnsandboxedCommands: false` (the `dangerouslyDisableSandbox` retry
  stays sandboxed), `filesystem.denyRead` the hidden roots (the home folder:
  bubblewrap mounts an empty folder there), `allowRead` the readable ones
  (it wins inside `denyRead`), `allowWrite` the writable ones, `denyWrite`
  the hidden ones and, in the tab's and granted writable folders,
  `.claude/settings.json`, `.claude/settings.local.json` and `.mcp.json`
  (which could widen the fence at the next start); `network.allowedDomains`
  `fence::DOMAINS` plus `[ai] fence_domains` (a bare `*` is not taken
  there; other hosts come as `can_use_tool` requests for
  `SandboxNetworkAccess`, input `{host}`, which the window shows like any).
  Claude Code's own roots are left out of the sandbox: they are for its
  file tools.
- a `PreToolUse` hook for `fence::HOOK_TOOLS` (file tools, Bash, Workflow,
  MCP tools), `type: command`, `timeout: 10`, `onFailure: "block"` (a hook
  that cannot run refuses the call): `shed hook fence --state
  state_dir/ai-fence/<tab>.json --inside <folder> …` (`fence::hook_command`;
  the `shed` next to `shedd`, else on the PATH). It reads the call
  (`tool_name`, `tool_input`, `cwd`) on stdin, the fence from the state
  file (`Fence` as JSON, its roots resolved again), and `fence::judge`
  takes each path the tool names (`file_path`, `notebook_path`, a search's
  `path` or a glob's root; MCP tools' path-like keys), relative to `cwd`,
  `~` expanded, links and `..` followed, against it: outside, it prints
  `{"hookSpecificOutput": {"hookEventName": "PreToolUse",
  "permissionDecision": "deny", "permissionDecisionReason": …}}` (Claude
  sees the reason; it holds in every mode, Full Auto too); a write to
  Claude Code's settings or `.mcp.json` is `ask`; otherwise it prints
  nothing, so Claude Code's own permissions decide as before. A search
  rooted above the hidden home folder is refused. Without a sandbox it
  also looks for paths in shell commands (`fence/command.rs`), reading them
  roughly as a shell does: words and quotes, `cd` / `pushd` (each command
  judged in the folder it runs in), subshells, `$(…)`, here-documents,
  `bash -c`. Data is left alone (commit messages, `grep` and `sed`
  patterns, text `cat` writes to a file); in code given to an interpreter
  only paths that are there count. Paths put together at run time are not
  seen: it is no sandbox. `fence/inside.txt` and `fence/outside.txt` are
  the commands tests hold it to; a false alarm or a way out goes there
  first. An unreadable state file leaves
  the `--inside` folders open and hides the rest of the home folder;
  unreadable input is refused.
- `permissions.allow` `Read(//<path>/**)` for each folder granted for
  reading, so reading it does not ask; a folder granted for writing is
  also an `--add-dir`.
Claude is told with `--append-system-prompt` (`fence::note`: its folders,
what is hidden, the grants and until when, and to ask the user for Grant
Access). The fence's files live in the state folder, not the runtime
folder (on macOS that is under `$TMPDIR`, which sandboxed commands may
write), are hidden by the fence itself, and are deleted as the keeper
starts. Built in, Claude Code also has
`permissions.blockReadsOutsideWorkingDirectories` (and
`blockFileToolReadsOutsideWorkingDirectories`,
`blockWritesOutsideWorkingDirectories`); Shed does not use them: they would
hide system folders and caches too, and could not be narrowed in the middle
of a session as the hook's file is.

**Grants.** `AiChange::Grant { path, write, duration: GrantFor }`
(`Minutes`, `Session`, `UntilRevoked`) goes to `Keeper::ai_grant`, which
resolves the path (`~` too), refuses a missing one, an unfenced tab, or a
ninth (`AiTab::GRANTS_MAX`), and keeps an `AccessGrant` (path, write,
`until`, `this_session`, `at`; set by the keeper only, never saved, so a
restart of the keeper drops them all). `AiChange::Revoke { path }` and
`AiChange::Fence` change the rest. Every change goes through
`ai_edit_tab`, which writes the hook's state file at once (file tools
follow from the next call), adds notices to the conversation
(`fence_changes`: "Access granted: Claude may read … until 15:30", "Access
taken back: …", "Access over: …", "Fence on/off"), and starts Claude Code
again when what it runs with changed: `AiRt::started_with` (`StartKey`: the
extra folders, the effort, and `fence_key`, the settings and grants) is
compared by `ai_restart_if_due` after every change, when a turn ends and
before a message is sent; it stops the process only between turns
(`rt.stop()`; the next message starts it with `--resume`), and while
background work goes on only when the fence got narrower
(`AiRt::narrowed`: access taken back or over, the fence turned on) or the
folders or effort changed. Write access taken back mid-turn interrupts the
turn (a `control_request` `interrupt`, with a notice), since sandboxed
commands could write there until the restart; read access waits for the
turn's end (the hook already refuses its file tools). `browser_loop`
drops grants whose time is up every 5 s (the hook holds `until` to the
second by itself); `ai_open_session` drops `this_session` ones. The keeper
keeps `fence_default` and `sandbox` (whether the sandbox can run) in every
AI tab every 5 s for clients to show. API: `AiTab.fence`/`fenceOwn`/
`sandbox`/`grants` (`AiGrant`), `AiSettings.fence`/`fenceDefault`,
`Call::AiGrantAccess` (`minutes`, `thisSession`), `Call::AiRevokeAccess`;
the link checks what it can before passing a grant on (the keeper's
refusals would not come back). The window draws it in `ai_fence.rs` (a
child module of the AI view: the chip and its menu, the Grant Access form,
the strip of grants); the review marks a repository outside the tab's
folders **outside the fence** while fenced.

`list_sessions` links each session to the one it came from: the one Shed
noted it was started from (`shed-lineage.json`), else the session holding
the message its first message follows (the earliest such), else an older one
holding its first prompt with the most messages both have (Claude Code copies
messages into a new file when it continues or forks one). A session noted as a
fork whose file holds its beginning (its first message has no parent: Claude
Code's forks always do) has no parent: it is a family of its own, with
`SessionInfo::fork` (`ForkOf`: the original, its title, how many of its
prompts came before) and its own prompts as `whole`, and `load_session` reads
it from its own file only (its prompts are its own to edit). A noted fork that
goes on from another file's message stays under it, as any continuation. Where in the parent it goes on (past every message both have) tells
continued (at the parent's end) from branched (earlier); the list is a tree,
each family by its most recent session, and the window shows a family as one
row (`shed_ai::session_rows`: families opened or not, draft sessions first,
filtered by words). `load_session` reads a session with the files it goes on from, oldest
first, each up to where it does, a message id once; `PromptMark.session` keeps
which file the message before a prompt came from, and editing that prompt
resumes that file.
Deleting a session (`AiDeleteSession`) is the keeper's, so it can refuse
safely: it lists the folder's sessions off the lock and takes the session with
those going on from it (`going_on_from`: they read their beginning from its
file; forks made from it are not among them, being whole copies); if another AI tab shows one of them it answers `Error`; if the asking
tab does, that tab goes to a new session (its Claude Code stopped) first. The
drafts of those sessions leave the tab, and `trash_sessions` moves their
`<id>.jsonl` and `<id>/` to `state_dir/ai-trash/<unix seconds>-<id>/` with a
`restore.txt` (`mv` lines back); the keeper's hourly upkeep deletes those
older than 30 days (`prune_trash`, by the time in the name). The window asks
first (a `Critical` prompt: Enter cancels) and refuses at once what it can see
is open elsewhere. Connectors call `Call::AiDeleteSession`; the link refuses
draft sessions, odd ids and private tabs' sessions, and passes the rest on,
waiting for the keeper's `Done` or `Error`.

**Searching the conversations** (`shed_ai::search`) reads the session files
themselves, line by line, with no index: the user's prompts (as the
conversation shows them, `notes::read_user_text`: a slash command and the
words after it, not Claude Code's notes, context or a command's output) and
the text of Claude's answers, code blocks included; never tool calls, their
results, thinking, sub-agents' messages (`isSidechain`) or Shed's `>`
prompt's sessions. Case aside (`Matcher`: Unicode lower case, byte ranges
mapped back to the text). A line is parsed only if it may hold the query: for
a query JSON writes as it is (no quotes, backslashes or control characters),
an ASCII case-blind byte scan of the raw line (beyond ASCII, the line folded),
so most lines are skipped unparsed. It goes through the conversations as
`list_sessions` groups them (a family: the files that go on from one
another), newest first; a message copied into a later file (same id) counts
once, from the first file read (the family's oldest), which is the file a hit
opens. Each hit is a snippet (about 50 characters before, 110 after, on one
line, matches close by sharing it) with the message's role, id, time, an
excerpt (to find the message in a conversation as shown, as bookmarks do:
`find_message`) and `nth`, which of the message's matches it starts at. It
stops at `Limits` (snippets per conversation, conversations, time) or when
its `AtomicBool` is set, and says whether it read everything. Measured on
400 generated sessions (837 MB, mostly tool output, in the page cache, a
release build): listing 0.43 s, a search reading all of it 0.42–0.48 s, one
stopping at 50 conversations 1 ms (`timing_on_a_large_folder`, ignored by
default), so no index. Connectors call `Call::AiSearch` (`AiFound`): the link
lists the folder and searches on a blocking task, leaving out every private
tab's sessions (as `AiSessions` does) and refusing a private tab, a query
empty or over `MAX_AI_QUERY` (200) characters; at most `MAX_AI_FOUND` (50)
conversations, 3 snippets each, 8 s; ranges in UTF-16 units. In the window,
`ai_search.rs` (a child module of the AI view) runs it on the background
executor 250 ms after the filter stops changing, a new query setting the
last one's `AtomicBool` (another workspace's tab: `Call::AiSearch`, its
UTF-16 ranges made bytes again); a result goes to its message as a bookmark
does (`Jump`, by id, else role and excerpt, once that session's conversation
has come) and opens find on the query there. Find in the conversation is
per entry (`Find`: the entries with a match, the one shown). `shed tui`
searches on Enter (`t` in the sessions list) on a thread and goes to the
message through its pending bookmark. The web app (`web/src/app/ai/find.ts`)
and the Android app (`ui/ai/Find.kt`) find in the conversation themselves,
over the whole transcript they hold (the API sends all of it), counting
matches in the entries' source text and marking them in what is drawn (the
web through the CSS Custom Highlight API, Android in `AnnotatedString`s); a
search result is found in the conversation as above, by role and excerpt,
then its `nth` match.
`shed-ai` has
no UI and no processes; its tests replay recorded streams
(`crates/shed-ai/tests/streams/`) and read saved sessions
(`tests/sessions/`), and `crates/shed-app/tests/ai_tabs.rs` (and `ai_agents.rs`,
`ai_questions.rs`, `ai_delete.rs`) run the keeper against a stand-in `claude`
(`SHED_CLAUDE`; `ai_delete.rs` points `CLAUDE_CONFIG_DIR` at a temporary folder).

`ai_view.rs` draws the conversation with GPUI's `list` (variable-height rows,
only those in view, following the end as it grows), a light Markdown renderer,
and the prompt as a `TextView`.

## Saving and loading benches

A bench is saved as `~/.local/share/shed/benches/<name>.toml`, plain TOML meant to be
readable and editable: name, colour, badge, folder, aliases, and per tab its name,
tags, layout and panes, or for a project tab its folder (`[tabs.project]`,
`root = "~/code/web"`). A layout is written as text, like
`right 0.6 (0) (down 0.5 (1) (2))`. Per pane: its folder, what was running, and its
startup and teardown. Each pane's scrollback goes beside it, as zstd-compressed text.

`shed_save::backup` copies the setup (config folder's `*.toml`/`*.sh` and
`themes/`, the data folder's `*.toml` and `benches/*.toml`) into
`backups/<stamp>/{config,data}/`, built in a `.part` folder and renamed into
place. The keeper's `main.rs` runs `backup::daily` at start and hourly (one a
day, newest 14 kept); `shed backup` makes, lists and restores them (restore only
with no keeper running). Settings writers use `paths::write_whole` (temporary
file, then rename; links followed).

The keeper saves every running bench each minute, within a second of a change to
setup, aliases or bookmarks, on rename, when closing a bench, and when it stops.

**Bookmarks** are the bench's (`Bench::bookmarks`, `shed_model::bookmarks`): a
`Bookmark` has an id, a label, when it was made and a `BookmarkKind`: a file
(absolute path, a line from 1), a folder, or an AI tab's message (`AiMessage`:
the tab, Claude Code's session, the message's uuid when known, its role, and
its first 120 characters as an excerpt). Windows add them with `AddBookmark`
(the keeper skips one to the same place, `Bookmark::same_place`), and change
them with `RenameBookmark` and `RemoveBookmark`; a project tab that renames
or moves a file or folder sends `MoveBookmarks { from, to }`, and the
bookmarks of it or of what is in it follow (`Bookmark::follow_move`, the label
too while it is the one it was given). The keeper saves soon after.
Saved, they are `[[bookmarks]]` tables with a `kind` (`file`, `folder`,
`message`) and paths `~/`-relative (`SavedBookmark`). Prompts and answers
carry Claude Code's uuid (`Entry::User`/`Entry::Assistant`, `uuid`; a prompt's
is the one Shed sends it with, an answer's that of the record it came in, so
the same after a session is read back from its file); `shed_ai::find_message`
finds a bookmarked message by it, else by its excerpt. Going to a bookmark is
the window's (`AppState::open_bookmark`): a file goes the way a terminal's
Ctrl+click does (`reveal_file`: the project tab holding it, else one opened for
its project), a folder to `ProjectView::reveal_folder`, a message to
`AiView::go_to_message`, which opens its session if another is shown and goes
to the message once that conversation's `AiUpdate` comes (`Jump`, given up
after 15 s). The list is drawn by the bench window (`bookmarks.rs`), under the
tab bar's button (`BarLayout::bookmarks_button`). `shed tui` has the same
(`crates/shed-tui/src/bookmarks.rs`: a pending bookmark settled as tabs and
conversations arrive). The nexus API does not carry them yet.

A closed bench is changed in its file: Shed sends the keeper an edit (`EditSaved`:
rename, colour, badge, parked, a tab's name, tags or place, a new or removed tab, a pane's
setup, aliases), which loads the file, applies it and saves it back, leaving the
scrollback as it was. A running bench is changed in the tree instead, and the keeper
refuses file edits to it. Clients say what changes (`shed_client::BenchEdit`) and
`BenchEdit::to_msg` picks the message for a running or a closed bench.

A bench's **parked** flag (`Bench::parked`, `parked = true` in its saved file,
left out while false so older files read as active) goes the same way:
`SetParked` for a running bench (answered with `Done`, for `shed park`, and
saved within a second) or `SavedEdit::Parked`. Nothing in the keeper reads it:
it only changes what lists show. `shed_client::pegboard::keep` is the list's
switches (`[pegboard] open_only`, `hide_parked`): a parked bench is left out
only while closed, so one opened stays listed. The Shed window, `shed tui`
(`H`, starting from the config) and `shed list` use it; the nexus API carries it
as `parked` on `Bench` and `ClosedBench` and `SetParked` as a call.

**Suites** (`shed_model::suites`: a `Suite` is a name and bench names, in
order) are the keeper's, in the tree (`Shed::suites`, and `Shed::suite`,
the one switched to last), so every client hears them with the tree; they
are saved in `suites.toml` beside `benches/` (`Store::suites`), the current
one in `session.toml` (`suite = …`, read as the keeper starts, so it stays
current with or without `auto_restore`). By name, so closed benches count:
`RenameBench` and `SavedEdit::Rename` rename them in their suites
(`suites::rename_bench`), `DeleteBench` takes them out (`drop_bench`).
`EditSuite(SuiteEdit)` makes, renames, moves and deletes suites and adds,
removes or orders their benches (`suites::apply`; benches added must exist),
answered with `Done`. `SwitchSuite { suite }` (`server/suites.rs`) closes
each running bench outside the suite as `CloseBench` does
(`Shed::closed_by_switch`: not in it, not closing), loads its closed benches
as `Show(Load)` does (quiet unless `start_on_open`; parked ones too), and
sends the window process (`show_client`) a `Show` for each loaded or hidden
one, then `ShowShed` when a window asked; a terminal client is sent only
`ShowShed`. `None` just clears the current suite. Asking first is the
client's: the Shed window (`Pegboard::switch_suite`), `shed suite switch`,
`shed tui` and the apps name `closed_by_switch` and ask, unless `[pegboard]
confirm_suite_switch` is off. The list's "This suite only" is
`shed_client::pegboard::keep`'s `suite`: benches outside it are left out
unless they run. The Shed window's switcher, the bench menu's Suites and the
Suites panel (`suites_panel.rs`) are in `pegboard.rs`; `switch_suite`
(Ctrl+Alt+S) and `suite_1`…`suite_9` are global actions that go through the
Shed window. The nexus API carries them as `WorkspaceState::suites`/`suite`
and `Call::SwitchSuite`.

The Shed window asks the keeper for the closed benches and every card's preview
(`Pegboard`) four times a second while it is the active window, once a second
while it is only on screen, and not while nobody can see it: it asks again as it
comes into view.

Moving a tab where either bench is closed (`MoveTabAcross`) combines the two: from
a closed bench into a running one, the keeper starts the tab's panes as loading
would and takes the tab out of the file; from a running bench into a closed one,
it writes the tab into that file under new ids (so loading that bench cannot
mistake its panes for the ones still stopping), then stops the panes as closing
would; between closed benches it moves the tab and its scrollback between files.

Tab groups on a bench's tab bar are only dividers: a tab's `divider` (`TabDivider`:
none, a space, a new row) starts a group there, and a group is the tabs from one
divider to the next (`shed_model::groups`). Moving one tab (`MoveTab`,
`MoveTabNextTo`) puts it into the group it lands in, a group's first tab handing
its divider on as it leaves; changing a divider (`SetTabDivider`) starts, joins or
moves a group to a row of its own. What moves several tabs or dividers at once (a
group moved left or right, a tab dropped to make a group or a row of its own) is
worked out by the window from the bench as it knows it (`groups::move_group`,
`groups::alone_before`) and sent as the bench's whole new order, `ArrangeTabs`,
which the keeper applies in one change (`Shed::arrange_tabs`; tabs opened
meanwhile stay after). A new tab beside one (`NewTabNextTo` for a terminal,
`NewTabNextToOfKind` for any kind: terminal, project, AI or remote, as
`NewTabKind` says) opens in that tab's group, as a moved tab would land there;
the window's New Tab menu and a tab's New Tab to the Left and Right are one
list (`BenchWindow::new_tab_menu`, given where the tab goes). A copy of a
running tab (`DuplicateTab`) lands the same way: `Tab::duplicate` makes it
under new ids (a terminal tab's layout and per pane its folder and setup, a
`Starts after` on a pane of the tab pointing at its copy; a project tab's
files; an AI tab's settings, forking the session shown through `fork_of`; a
remote tab's host, under the new tab's shell id), and the keeper starts its
panes as a quiet load does, nothing typed but a remote pane's connect. The tab bar notes where each tab
was laid out (`BarLayout`, from the groups' `on_children_prepainted`), and goes
by that for where a dragged tab would drop (`DropAt`), which group a
right-click is for, the lines it paints between groups sharing a row, and how
wide the tabs are when it arranges its controls in one, two or three rows (a
tab not laid out yet goes by its characters; when the widths turn out
otherwise, the bar draws once more, and only once).

**Loading** rebuilds the bench in the keeper: panes start in their folder, with
their old scrollback fed to the emulator dimmed above a "restored" line, then either
run their startup commands or bring back what was running, by the rack rules
(restart, type and wait for Enter, or leave out).

Panes with **Starts after** wait: the keeper holds their startup at their first
prompt until every pane they wait for is ready, which is when its queued startup
has finished with exit status 0 (from the shell marks), or when its output, with
escape sequences taken out and the commands Shed typed left out, shows its
**Ready when** text. A failure, or the pane closing, keeps its waiters held; the
pane's `held` state in the tree says why, and `StartNow` releases one.

**Closing** saves the bench, then runs each pane's stop sequence concurrently:
Ctrl+C, wait for the prompt; SIGTERM to the foreground group if needed; teardown
commands one per prompt; then a hangup.

**Closing Shed** records which benches run and which have windows
(`session.toml`, for `auto_restore`), closes every bench that way, and stops the
keeper; the window process quits when its connection ends.

Benches keep their ids when saved, so a loaded bench has the same tab and pane ids
as before; a pane's read loop only acts on the PTY it started, so a bench closed and
loaded again at once does not confuse old panes with new.

## Windows and the desktop

The Shed window has the app id `dev.shed`; each bench window
`dev.shed.bench.<key>`, where the key is the slug of the bench's first name and
never changes. A bench window's icon is set as it opens and, on X11, replaced
when its look changes: the bench's colour, badge or marks (below). For each bench Shed writes a hidden desktop entry and an icon (the
bench template: a terminal window on a workbench, rendered in the bench's colour
with resvg) to
`~/.local/share`, so docks show one icon per bench and a pinned one runs
`shed load <key>`. Installed packages provide Shed's own entry and icons in the
hicolor theme. Another workspace's benches get entries of their own,
`dev.shed.bench.<workspace slug>.<key>` (a dot apart, which this PC's keys
never have), running `shed load --workspace <id> <key>`
(`ShowTarget::InWorkspace`: the keeper hands it to the window process as
`KeeperMsg::ShowInWorkspace`, which switches workspace if needed and asks
that keeper to `Load` the bench); their windows' app IDs are the same, so
pins group with windows. They are written by `AppState::sync_identities` as
this PC's are, and removed when a `Pegboard` from that workspace has the
bench neither running nor saved (`prune_launchers`).

**Icon marks** (`[desktop] icon_marks`). `shed_desktop::marks::MarkTracker`
follows the tree the window process already gets (no keeper message of its
own): a bench is at work while an AI tab's conversation, shown or away, is
`AiActivity::Working` or `Background` (not `Waiting`), a pane's AI prompt is
`Asking`, or a pane's `tool` that is not an interactive program
(`marks::counts_as_work`: shells, editors, pagers, ssh, tmux, top, …) has
been there for `COMMAND_AFTER` (3 s, counted from the prompt, so `a && b` is
one stretch); a bench's working mark goes `IDLE_AFTER` (1.5 s) after its work
stops; parked is `Bench.parked`. `AppState::sync_marks` runs with every tree
and settings change and, when the tracker waits on time, on a timer
(`marks_due`, the executor's clock, so tests move it). An open window whose
look (`IconLook`: colour, badge, marks) differs from the one it was given
gets the icon again: rendered on the background executor the first time
(`marked_icon_svg`: the dot and the pause sign added to the template, a
parked bench's gradient pulled 45 % towards grey) and kept in `icon_cache`,
then `_NET_WM_ICON` set from a background task with an X connection of its
own. Nothing redraws for it. On Wayland GPUI names the icon by the app ID
(`xdg-toplevel-icon`), which compositors resolve to the launcher's icon
before the window's pixels, so the window's own icon is not changed there.
With `icon_marks_launchers` (an experiment, Linux), `Identity` carries the
launcher's marks too: `Desktop::install` writes the marked icon as
`<app id>@<marks>-<hash>.svg` (`@` is never in an app ID; a new name per
look, since panels cache icons by path), points `Icon=` at it, and removes
the launcher's other marked icons; marks are written per bench at most every
`LAUNCHER_EVERY` (10 s), as Cinnamon and GNOME reload their apps on each
desktop entry change. Launchers go back to plain when their bench leaves the
tree, the workspace is left or Shed quits (`reset_launchers`). The same
setting sends Unity's `com.canonical.Unity.LauncherEntry` `Update` signal
(`shed_desktop::launcher_entry`, zbus's blocking API, feature
`launcher-entry` of `shed-desktop`, on by the `gui` feature; zbus was already
in the tree through GPUI's portals) with `count` = what is at work in the
bench, on a thread, for docks that read it; they clear it when Shed's bus
connection ends.

With `[desktop] taskbar_follows_workspace` (`shed_desktop::taskbar`), entering
a workspace also swaps the panel's pinned bench launchers, on a thread of
its own: Shed's state folder keeps `taskbar.json` (whose pins the panel has,
and each workspace's pins per panel place with where they were) and, before
the first change, a copy of the panel's settings in `panel-backup/`. Pins not
starting with `dev.shed.bench.` are never moved. Cinnamon: every spices
settings file with a `pinned-apps` list (the grouped window list and its
forks) is rewritten, then `org.Cinnamon.ReloadXlet(uuid, "APPLET")` over
D-Bus (`gdbus`), since the applet reads pins only as it loads (Cinnamon's
`updateSetting` would change the value without the applet redrawing).
GNOME: `gsettings` `org.gnome.shell favorite-apps`, which the shell follows
live. The panel is found from `XDG_CURRENT_DESKTOP`; elsewhere nothing is
changed.

With `[desktop] sync_pinned_benches`, the window process keeps the panel's
bench pins itself (`AppState::sync_pins`). From the tree and the keeper's
pegboard (`shed_client::pegboard::list`, both heard since the workspace was
entered) it makes the wanted pins: each active bench and each parked one
running, in the pegboard's order (`taskbar::wanted_pins`); with a suite
current, the suite's benches in its order, then the others running
(`taskbar::wanted_suite_pins`). A bench opening or
closing asks the keeper for the pegboard again, so one closing is not taken
for deleted. When the wanted pins change (or at Sync Pins Now), it waits
0.7 s for more changes, then, on a thread, writes the wanted benches'
launchers (closed ones and another workspace's may have none) and calls
`Taskbar::sync`: Shed's bench pins are replaced by the wanted ones where the
first was, else after Shed's own launcher, else at the end (`taskbar::synced`),
and the panel is written (and Cinnamon's applet reloaded) only where that
changes the list; on Cinnamon only the window lists with a pin of Shed's
(every one when none has). It records the result in `taskbar.json` as the
workspace's pins, so `switch` carries on from there if syncing is turned off.
While syncing, `follow_taskbar` does not switch: the shown workspace is synced
when `taskbar_follows_workspace` is on, and otherwise only this PC's is (while
another is shown, the panel keeps this PC's). One thread writes the panel at a
time (`PANEL`).

Each window's place (size and position while not maximized, and whether it is
maximized or full screen) is sent to the keeper half a second after it stops
changing (`SetWindow`), and when the window hides or Shed closes. The keeper keeps a
bench's in the tree and its saved file, and the Shed window's in `window.toml`;
windows open from it, centered instead if no display shows that spot any more. On
X11 the vendored `gpui_ce_linux` makes that work: it asks the window manager for
the position (with static gravity, so it means the window's content, not its
frame), reads where the window really is on screen, and sets a starting maximized
or full-screen state as a property before mapping, which is when window managers
read it; a minimized window still reports itself maximized. A normal place that
fills a display (as older X11 builds saved minimized maximized windows) opens
maximized, so the window manager draws its maximized frame: square corners, the
close button in the screen's corner.

Settings (`shed.toml`) and themes are watched and applied live by both processes.
With `theme = "auto"`, the window process follows the desktop's colour scheme
(through the XDG desktop portal) and tells the keeper, which answers programs'
colour queries from the theme in effect.

## macOS

The same code runs on macOS, with these differences:

- what a pane runs and where is read with `proc_pidinfo` and `KERN_PROCARGS2`
  instead of `/proc`, and the keeper's process is found with `LOCAL_PEERPID`
  instead of `SO_PEERCRED`;
- the runtime folder (socket and lock) is `$TMPDIR/shed`;
- zsh starts as a login shell, as Mac terminals start it, and the AI command runs
  in the login shell too (apps opened from the Dock get a bare PATH);
- there are no desktop entries or per-bench Dock icons: a Mac app has one Dock
  icon. `Shed.app` (`packaging/macos/bundle.sh`) holds both binaries, and has a
  menu bar with Quit (Cmd+Q, which asks as closing the Shed window does);
- the default keys use Cmd, the default font is Menlo, and Option types
  characters unless `[macos] option_as_alt` is set.

## Drawing

A terminal view turns its emulator's visible cells into a frame: runs of text with
the same style shaped together, and backgrounds only where they differ from the
default. On integrated GPUs every window-sized quad costs milliseconds per frame, so
a frame is kept to one window-sized layer: the vendored `gpui_ce_wgpu` turns the
first opaque full-window background into the clear colour, which is close to free,
and draws border-only boxes (cards, a focused pane's frame) as four edge strips,
which with the vendored `gpui_ce_render` (quads rasterized only inside their clip)
cost their border rather than their area. Shed never uses GPUI's `opacity`, which
draws through a window-sized layer. GPUI redraws a whole window whenever something
under the pointer changes its hover style, and renders again the view that holds
it and every view above it (other views are kept). It also redraws a window
whenever an entity read while drawing it changes. So the Shed window draws from
what it keeps rather than from `AppState` (which changes with every title a
program sets, every tool and folder change): the window keeps what its header
shows, and the pegboard has a view per bench (`BenchCard`) holding what that
bench shows (`CardModel`: the bench without what is not drawn, such as the
titles under a tab's own name, its previews, the selection). `Pegboard::sync`
makes these again whenever the tree, the keeper's answer, the filter or the
selection change, and only a bench that shows differently is drawn again; a
change nothing shows draws no frame at all, and a hover draws one bench. Menus
read the bench as it is when they open. A view with menus is a `MenuHost`
(`menu.rs`: a slot for its `Menu`, and `menu_closed`). A `Menu` drills down: it
keeps its top level and the path of levels gone into (a `More` makes its
level when chosen), the lit row and what was typed, and draws one panel,
deferred, where it first settled. Once drawn the panel takes the keyboard,
remembering what had it, and gives it back as it closes (`close_then`),
before the chosen item runs. The card previews are painted line by
line rather than as an element per line. Bench windows work the same way: a
`BenchWindow` keeps what it draws of `AppState` (`Shown`: the colours, the
errors, and its shown tab's layout and views), its tab bar is a view of its own
(`TabBar`) holding what the bar shows (`BarModel`: each tab's title, icon and
tags, the controls, the usage limits, the text field being edited), and both
are made again at each change to `AppState` and drawn only when they differ. A
change to one bench draws only that bench's window; a terminal's output, an AI
tab's ticks or a project's redraws draw their own view, and the window's root
(a few elements) above them, but not the tab bar. Views inside a bench window
do not read `AppState` while drawing either (an AI tab follows its bench's
project views for their file lists; the Setup panel keeps its bench). The vendored `gpui_ce_linux` fixes key releases lost on X11, and window placement
there (see above); it also stops an idle window's frame timer, which upstream ran
at the display's refresh rate for as long as the window was visible.
The patches are described in `SHED_PATCHES.md` in their folders.

## The terminal interface

`shed tui` (`crates/shed-tui`) is a client of the keeper like the window
process, drawing with ratatui over crossterm. `App` (`app.rs`) holds the
state: the tree, the pegboard's data, the screen (benches or a bench), and for
the bench shown an emulator per pane of its three most recent tabs (as the
windows keep them), AI views and project views. Everything reaches it as an
`Event`: frames from the keeper, the terminal's keys, mouse and pastes, a
clock tick, and `Apply` closures carrying the results of work done on other
threads (Git, search, file reading, session lists, the review), so the state
has one owner and tests drive it without a terminal. `run.rs` connects it to
the real terminal: raw mode, the alternate screen, mouse capture, bracketed
paste, the kitty keyboard flags where the terminal has them; a thread each for
the keeper, the terminal and the clock; a frame drawn at most every 16 ms
while something changed. The terminal's thread waits in crossterm's
`event::read`, holding crossterm's reader, so nothing afterwards may ask the
terminal and wait for its answer (a cursor-position query times out): the
alternate screen is cleared with `Clear(All)`, not ratatui's `clear`, which
asks where the cursor is.

Opening a bench attaches to it (and detaches the one shown before); its panes'
screens arrive as `Replay`, then live output, into `shed-emu` emulators.
Drawing a pane copies the emulator's snapshot cell by cell into ratatui's
buffer; a pane takes the size it is drawn at (`Resize`, with no cell size in
pixels). Splits are laid out as tmux lays them (`layout.rs`): each split
gives a line of cells to the divider and the rest by its ratio. Keys are
named as GPUI names them and encoded by `shed_emu::keys` per the pane's modes
(`keys.rs`), so the kitty protocol, application cursor keys and bracketed
paste behave as in a window; the mouse goes through `shed_emu::mouse` when
the program asked for it. The prefix key (Ctrl+B) makes the next key Shed's.

AI tabs render the transcript from `AiUpdate` (`ai.rs`), Markdown through
`shed_markdown` into styled, wrapped lines (`md.rs`), and change the tab
with the same messages as the windows (`AiSend`, `AiAnswer`,
`AiAnswerQuestions`, `AiChange`). Project tabs use `shed-project` (walk,
watch, fuzzy ranking, search, colouring) and `shed_git::session`; the review
uses `shed-review`. Nothing is edited in the interface: `$EDITOR` runs in a
new terminal tab (`NewCommandTab`).

**Builds.** `shed-app` has two cargo features, both on by default: `gui`
(GPUI, its platform crates, `image`, `x11rb`; the window modules, gated in
`main.rs`, and `gui.rs`, which starts the window process) and `tui`
(`shed-tui`). `cargo build -p shed-app --no-default-features --features tui`
builds a `shed` with the CLI and `shed tui` and no display libraries (the
build script links libxkbcommon only with `gui`); without `gui`, plain `shed`,
`shed new` and `shed load` run the terminal interface.

## The nexus

The nexus (`shed-nexus`, [the plan](nexus-plan.md)) is a server of its own,
apart from Shed's two processes: an axum server with a SQLite database
(`nexus.db`, WAL, in its data folder), configured by `nexus.toml`. Workspaces'
links dial out to it; the web and Android apps (connectors) speak only to it. It
keeps the account, the paired devices and each workspace's last state, relays
between connectors and links, and sends notifications (live to the apps in
view, else pushed). The API's types are
in `shed-api`; the nexus reads only their envelope.

```mermaid
flowchart LR
    web["web app / Android app"] -- "HTTPS: sign-in, devices, pairing, push" --> http["routes (/api/v1/…)"]
    web -- "WSS /api: ClientFrame ⇄ ServerFrame" --> hub["hub"]
    link["shed link (a workspace)"] -- "WSS /link: LinkFrame ⇄ NexusFrame" --> hub
    http --> db[("nexus.db")]
    hub -- "last states" --> db
    hub -- "Notify, an app in view" --> web
    hub -- "Notify, none in view" --> push["Web Push / ntfy topic"] --> service["push service / ntfy"]
```

- **The account** is one user: an argon2 password hash, a TOTP secret and ten
  recovery codes (hashed, single use). Until it exists, the nexus writes a
  setup link with a one-time code (`/setup#code=…`: in the fragment, which no
  proxy sees) to `setup-link.txt` in its data folder (0600) at every start, and
  logs only where it is; setting up takes the code, a user
  name and password, then a code from the authenticator. TOTP codes are taken
  within a step either side, and each step only once (the last used one is
  stored).
- **Signing in** takes password and TOTP (or a recovery code). A browser gets a
  session (`shed_session` cookie: `HttpOnly`, `Secure` unless turned off,
  `SameSite=Strict`) and a CSRF token it sends in `X-Shed-Csrf` with every
  change (after a reload, `GET /api/v1/session` gives it again); a phone gets
  a device token for `Authorization: Bearer`, and so does Shed's desktop
  app. How long each lasts:

  | Signed in | Ends | Setting |
  | --- | --- | --- |
  | A browser | 7 days after signing in | `session_days` |
  | Shed's desktop app | 30 days after signing in | `desktop_days` |
  | A phone | 7 days unused, and 60 days after signing in however used | `phone_idle_days` (0: no idle limit), `phone_days` |
  | A workspace (paired) | when revoked | |

  A token's end is `devices.expires` (`SignedIn::expires`, `Device::expires`
  in the Devices); a phone's idle limit counts from `devices.used`, the last
  call or connection with its token (`Store::touch_device`, written at most
  once a minute unless the address changes, so requests do not each write
  the database; a connection in view counts as use, at the minute's
  cleanup). Past either, the token is refused, connections close
  (`Goodbye`, `Unauthorized`) and the minute's cleanup revokes the device.
  Phones signed in with an older nexus get their end from the first start
  that knows them (`Store::give_phones_ends`), not at once. A device whose
  sign-in ended keeps its token's hash with why (`devices.ended`: unused,
  too old, revoked, the password changed, signed out), so a refused token is
  told why in the error's message (`signed out: not used for 7 days`),
  which the Android app shows at its sign-in. Changing the password revokes
  every browser, phone and desktop but the current one. Tokens are
  256 random bits; the database keeps their SHA-256 only. The guard
  (`auth::Guard`) counts by address, an IPv4 address or an IPv6 /64. A sign-in
  or setup attempt counts as a failure from when it starts until it succeeds
  (so attempts at once count before argon2 has checked any), and an address
  with a few is locked out for a while. After many failures from everywhere
  the nexus slows down instead of locking everyone out: addresses that never
  signed in share a few attempts a minute, each waiting its turn (or refused
  if that is over 10 s off), while addresses that signed in or that devices
  were seen from (remembered, and read from the devices at start) are not held
  back. Argon2 runs two at a time (`App::argon`). Revoking a device, changing
  the password and approving a pairing ask for a fresh TOTP code; wrong ones
  are counted per device, apart from sign-ins, so failed sign-ins from
  elsewhere never block them. Pairing requests have a rate of their own. The
  guard's maps are bounded (the oldest entries go). Every sign-in, failure,
  pairing, revocation and password change goes into the audit log.
- **Security alerts** (`alert.rs`, `NotificationKind::Security`) are the
  nexus's own notifications: a sign-in (which kind, the device's name, its
  address and country), a workspace's pairing approved, the password
  changed, a device revoked, and an address locked out after failed sign-ins
  (at most once per address an hour, and five an hour in all, so an attack
  cannot flood the phone). They go to every device but the one that caused
  it, live to every connection (in view or not) and pushed too, whatever the
  device's chosen kinds and whatever the `present` rule; their recipients
  are found before the change, so the devices a password change signs out
  still hear of it. A ntfy topic is shared by all phones, so the phone that
  caused one sees it there too. Most urgent (ntfy priority 5) for a sign-in
  from an address not seen before (`Guard::knows`), the password changed and
  a lockout; else 4; Web Push `Urgency: high`. They carry no workspace (an
  empty `workspace`) and open the Devices (`/devices`, `shed://devices`). A
  link's `Notify` of that kind is dropped: only the nexus raises them.
- **Pairing**: a workspace asks (`pair/start`) and gets a code to show
  (`K7QF-2M9D`) and a secret to poll with; it is gone after ten minutes. The
  signed-in user types the code (the list of waiting requests leaves codes
  out, giving an id to reject by) and approves it, naming the workspace. The
  next poll makes the workspace (a device of kind workspace, with a token) and
  gives the token out, once; the nexus never keeps it. At most three requests
  wait per address and fifty in all, the oldest making way.
- **Who may come in**: optionally only some address ranges, and only some
  countries (from a GeoIP CSV of ranges, which also gives the country shown with
  devices and audit entries). Behind a reverse proxy, `X-Forwarded-For` is
  believed only from `trusted_proxies` (loopback with `trusted_proxy`), and the
  client is the right-most address in it that is not a trusted proxy. The
  server loop (`lib.rs`, hyper with axum's router) caps connections at once
  and closes those that do not send a request's headers in time. A browser's
  `/api` socket must come from an allowed origin (the public URL's by default).
  Answers carry a strict Content-Security-Policy and the usual hardening headers.

**Relaying.** `raw.rs` mirrors `shed_api::wire`'s frames with the payloads
(`call`, `topic`, `event`, `state`, `ok`) kept as raw JSON, read field by field
so the key order does not matter; a call the nexus does not know passes through
byte for byte (a test checks every frame round-trips unchanged). The hub
(`relay.rs`) knows every live socket. A connector's `Request` or `Subscribe`
goes to the workspace's link under an id the nexus picks; the `Response` or
`Event`s come back under it and go out under the connector's id. Each
subscription is forwarded as is, even when two connectors watch the same thing
(sharing streams can come later). A request unanswered for 60 s is answered
`Timeout`; one to a workspace not connected, `Offline` (or `NotFound`). A
connector may have at most 256 requests unanswered at once (`MAX_PENDING`,
over all workspaces); one more is answered `RateLimited` at once, so no app
piles answers up in the nexus (the apps keep a few going; a download asks
for its pieces one after another). When a
link goes, its subscriptions end (`Ended`, `Offline`) and its requests are
answered `Offline`; when a connector goes, its subscriptions are unsubscribed at
the link. The nexus does not read calls, so a workspace's policy (view only) is
enforced by its link. Revoking a device, or its session running out, closes its
sockets at once (with `Goodbye`). Sockets are pinged every 30 s and dropped
after 90 s of silence; one that cannot keep up (4096 frames queued) is dropped.
Frames may be up to 24 MB (pictures for AI prompts travel inside them).

**Tunnels.** Shed's desktop app showing another workspace (see "Other
workspaces" below) speaks that keeper's own protocol through the nexus. Only a
device of kind `desktop` (signed in with `device.kind = desktop`, which gets a
bearer token like a phone) may open one; browsers and phones get `Forbidden`.
`ClientFrame::TunnelOpen { id, workspace }` goes to the link as
`NexusFrame::TunnelOpen` under an id the nexus picks (from the same space as
requests and subscriptions); the link answers `LinkFrame::TunnelOpened` or
`TunnelClosed` (with why), passed on as `ServerFrame::TunnelOpened`/`TunnelClosed`
under the connector's id. Data goes both ways as binary WebSocket messages, a
big-endian `u32` tunnel id and the bytes (`wire::tunnel_data`), with the id
swapped on the way. The link is told which device opened a tunnel
(`LinkTunnelOpen::device`, its id and name). Opening is written to the audit
log (`tunnel-open`, the device and the workspace's name), and so is every
end (`tunnel-close`: by the desktop, by the workspace, the desktop's
connection or the workspace gone, too slow) and refusal (`tunnel-refused`:
not a desktop, offline, too many, or the link said `Forbidden`); the hub
queues those (`TunnelAudit`) for a task of `relay::background` to write, out
of its lock. A connector has at most 8 tunnels. A tunnel
closes when either end asks (`TunnelClose`), when its connector goes (the link
hears `TunnelClose`), when the device is revoked (its socket closes), and when
the workspace goes offline (`TunnelClosed`, `Offline`). Each connection may
have at most 8 MB of tunnel data queued (`Outbox::backlog`, counted as it is
written to the socket): data that would go past it closes that tunnel at both
ends instead of buffering, and the rest of the connection carries on.

**State.** A link sends its workspace's whole state when it changes; the nexus
passes it to every connector and keeps it (written to the database every few
seconds), so an offline workspace still shows as it was. `Welcome` carries the
workspaces and their last states; `Workspaces` goes out when one comes, goes or
is renamed.

**Notifications.** A link's `Notify` (at most 30 a minute per workspace,
title and body cut short), and a workspace offline for two minutes
(`push.offline_after_secs`), go live when an app is in view, and are pushed
only when none is (security alerts, above, are always both). Each `/api` connection says whether it is in view with
`ClientFrame::Visible` (the web app: the page shown and focused; the Android
app: in the foreground), not in view until it says so. While any one is, the
notification goes to every connector as `ServerFrame::Notification` (workspace
and notification), the apps show it themselves, and nothing is pushed: you are
looking at Shed already. Nor is one the link marks `present` (someone is at
the workspace): it goes live only.

With none in view it is pushed. **Phones**: with a ntfy topic
(`push.ntfy_url`, or `SHED_NEXUS_NTFY_URL`, which wins; the token from
`SHED_NEXUS_NTFY_TOKEN` as `Authorization: Bearer`) a plain POST to it
(`ntfy.rs`): the text as the body (the workspace's name, the bench and tab),
`Title`, `Priority` (4 for Claude waiting, 3 for a turn or command done, 2 for
a workspace offline), `Tags`, and `Click: shed://w/{workspace}/b/{bench}/t/{tab}` as far as
known, which the Android app opens. The topic is shared, so it carries the
kinds any signed-in phone wants (every kind with no phone); `PushInfo::ntfy_topic`
tells the apps its URL (never the token). Without a topic, phones get Web Push
through UnifiedPush, as below. **Browsers** (and phones without a topic) get Web
Push messages, to every subscription that wants that kind. The payload
(`shed_api::http::PushPayload`: kind, title, body, workspace and its name,
bench, tab, so a click opens `/w/{workspace}/b/{bench}/t/{tab}`) is encrypted
for the device (RFC 8291, `aes128gcm`) and signed with the nexus's VAPID key
(RFC 8292), made on first start (`vapid.key`, 0600), with `Urgency`
(`push::urgency`: high for Claude waiting, low for a workspace offline, normal
otherwise); the service worker shows a workspace offline `silent`, and the
Android app's channel for it is of low importance (Claude waiting: high). Browsers' push services
and UnifiedPush distributors (ntfy) take the same requests, so one path covers
both. Subscriptions a push service no longer knows (404, 410) are dropped, and
a device can drop its own (`push/unsubscribe`, keeping its choice of kinds;
`PushInfo::subscribed` says whether it has one). Endpoints must be on public
addresses (not loopback, private, link-local, shared or reserved, IPv4 within
IPv6 included): checked on subscribing, and again as the push client connects,
by a resolver that keeps only public addresses (so a name that later resolves
inside does not lead there); `allow_private_endpoints` lifts this for a ntfy on
one's network. The ntfy topic is the admin's own setting, so it may be on this
host or the private network. `push.enabled = false` stops all pushing; apps in
view still get notifications live.

The modules: `config.rs` (`nexus.toml`), `store.rs` (the database and its
numbered migrations), `auth.rs` (tokens, passwords, TOTP, recovery codes,
lockouts), `http.rs` (routes, errors as `ApiError` with a matching status, who
is calling, headers), `web.rs` (the web app's files), `pair.rs`, `relay.rs`,
`raw.rs`, `push.rs`, `ntfy.rs`, `alert.rs`, `geo.rs`. Deploying it is described in
[Deploying a nexus](nexus-deploy.md).

The web app is built into the binary: `build.rs` builds `web/` (in `OUT_DIR`,
for release builds, or with `SHED_NEXUS_WEB=1`; `SHED_NEXUS_NO_WEB=1` leaves it
out) and `web.rs` embeds the files with an ETag each. `web_dir` in
`nexus.toml` serves a folder from disk instead. Every path the API does not
take is the web app's: a file if one has that name (only plain names: letters,
digits, `.`, `_`, `-`; nothing hidden), else `index.html`, for the app's
routes (`/w/…`, `/setup`). Hashed bundles (`main-….js`, `chunk-….js`,
`styles-….css`) are `immutable` for a year; `index.html`, `sw.js`, the manifest
and icons are `no-cache`, revalidated by ETag. Without either, those paths
answer `404` and the log says the nexus serves only the API.

## The link

`shed link` (crate `shed-link`) puts a workspace on a nexus. The keeper starts
it as a child while `[nexus]` in `shed.toml` has a `url`, is not turned off,
and a pairing exists (`nexus.json` in Shed's data folder, 0600, written by
`shed nexus join`, with the nexus's address). The link dials the address the
pairing was made with; if `shed.toml`'s `url` names another, it does not
connect (its token is that nexus's) and says so (`refused`). Plain `http`/`ws`
is refused but to this machine, for pairing too. Its output goes to `link.log`
in the state folder; frames that do not read are logged by type and length
only. If it
stops, the keeper starts it again after 2 s, doubling up to a minute; if the
nexus refused it (exit code `LINK_REFUSED`), not until the settings or the
pairing change. The link stops when the keeper's connection closes, and when
`[nexus]` changes (to be started again with the new settings). A link does not
keep an idle keeper running.

The link is a keeper client of its own kind (`ClientKind::Link`): it hears the
tree and AI tabs' updates as a window does, but counts as no window. Its
connection to the nexus is a WebSocket (`wss://…/link`, `Authorization: Bearer`
with the workspace's token, rustls with the web's roots plus `[nexus] ca_file`),
dialled again after a drop (1 s, doubling up to a minute). After `Hello` and
`Welcome` it sends:

- **State**: the tree, the closed benches (the keeper's pegboard, asked for when
  benches change and every 10 s), which benches windows show (`Status`) and the
  usage limits, mapped to `shed_api::state` (`state.rs`), sent whole when it
  differs from the last sent, at most four times a second. Colours are the
  accents as `#rrggbb`; titles are `Tab::display_title`.
- **Responses** to calls (`calls/`). Positions in text (highlights, quick
  open's hits, search ranges) are counted in UTF-16 code units, as JavaScript
  and Kotlin strings index, from the byte or character positions the crates
  give. Changes go to the keeper as the GUI's
  messages (`BenchEdit` for running or closed benches). Where the keeper's
  answer matters (`Done`, `Error`), the message goes over a short CLI
  connection of its own so the answer is its own; what a call made (a bench,
  tab or pane) is found in the tree as it changes (`keeper.rs`). Files, Git
  (`shed_git::session`), the logbook (read only), AI sessions and the review
  (`shed-review`) run on blocking tasks. Paths are relative to the tab's
  folder and must stay in it, through links too (`paths.rs`). The calls that
  change entries (`RenameEntry`, `CopyEntry`, `DeleteEntry`, `UploadFile`)
  name plain parts only (no `.`, `..`, absolute or `~` paths, never the
  folder itself); the entry's folder is kept inside as any path is, and the
  entry itself may be a link, moved, copied or deleted as a link, never
  followed (`entry_inside`). They never write over something, deleting goes
  to the workspace's trash (`Options::trash`: the system's, or a folder for
  tests), and a view-only workspace refuses them as every change. Git's paths are
  relative to the repository, whose root may be above the tab's folder: each
  must still lead into the folder (`GitScope`, links followed, never into
  `.git`), and the status lists only the folder's files.
- **Events** for subscriptions: an AI tab's transcript (after `AiWatch`, from
  its first whole update), a project's changes (`shed_project::Watch`;
  `GitChanged` 300 ms after changes settle), a search's hits as files are done.
  The keeper's `AiEntries` (entries changed in place: a sub-agent's progress)
  go on as `Event::AiEntries`, each entry by its index, rather than the
  transcript again from the first of them. Claude Code's notes are
  `AiEntry::Note`; a tool's sub-agent or background run is `AiTool::run`
  (state, times, last action, tool count, its latest `Run::MAX_STEPS` steps,
  without runs of their own); wake-ups, scheduled jobs and watches are
  `AiStatus::timers`.
- **Files for prompts** (`Call::AiUpload`): a connector sends a file (at most
  `MAX_UPLOAD`, 16 MB, so its Base64 stays within the nexus's 24 MB frames; the
  link reads frames up to 32 MB) and gets back the path it was kept at,
  `$XDG_STATE_HOME/shed/ai-files/<tab>/<hash of its bytes>/<name>`; the name is
  made safe (its last part, no control characters, not hidden, at most 120
  bytes). The connector puts the path in the prompt's text, as the GUI does
  for files it attaches. The keeper deletes uploads unused for 30 days, and
  the folders they leave empty (`shed_ai::prune_files`, hourly with the
  pictures).

- **Downloads** (`Call::ReadFileBytes`): any file of a project or AI tab,
  whatever it is (PDFs, archives, videos), comes in pieces rather than in one
  frame: a connector asks for `len` bytes (at most `MAX_FILE_CHUNK`, 1 MB,
  about 1.4 MB of Base64) from `offset`, from 0 on, until an answer says
  `done`, writing each piece out as it comes. Every answer carries the file's
  size, its last change (Unix ms) and a media type guessed from its name
  (`media_type`; `application/octet-stream` otherwise), so the first one (or
  one with `len` 0) tells the app what to expect, for progress, the name and
  type of the download; a last change that differs from the first answer's
  means the file changed meanwhile, and the apps stop. Files over
  `MAX_DOWNLOAD` (2 GB) are refused (`Invalid`, saying both sizes); so are
  folders (no zips), devices and pipes (looked at before opening), and offsets
  past the end. The path is kept inside as `ReadFile`'s (`paths::inside`:
  links followed, never out of the folder); private tabs are refused; it
  changes nothing, so a view-only workspace answers too. Pieces are read on
  blocking threads, at most four at once over all connectors
  (`Ctx::byte_reads`), so downloads take turns rather than fill the nexus
  connection that screens and other answers share. Why pieces and not an
  HTTP download from the nexus: the relay stays as it is (requests answered
  by id, a 60 s timeout per piece, not per file; the nexus reads no calls),
  the link's policy applies as to every call, nothing new to sign in to, and
  each app asks for the next piece only when it has written the last, which
  is the throttle.

- **Markdown files' diagrams and math** (`Call::RenderMarkdownPicture`,
  `calls/render.rs`): the apps parse a Markdown file themselves (to show
  unsaved edits at once) but draw no diagrams: a ```mermaid or ```dot block,
  `$$` or ```math goes to the workspace as its source, kind, the app's
  theme colours (or just dark or light), the width it may take and the
  screen's scale, and comes back as a PNG (Base64) with the size to show
  it at. The link draws it with `shed_markdown::render` (built in with its
  `render` feature: pure Rust, so the TUI-only and server builds have it
  too), the same code and colours as the desktop's View, so the three
  look alike and the apps ship no mermaid.js, KaTeX or Graphviz. Sources
  over `MAX_MARKDOWN_SOURCE` (64 KB) are refused; widths are rounded up to
  steps of 160 (at most 2048) and the scale to a half (1 to 4), so a little
  resizing draws nothing again; pictures are at most 4096 pixels a side
  and 8 MB. At most two drawings run at once, on blocking threads; a call
  waits 20 s, and a drawing still going after that keeps its permit until
  it ends, so a pathological source cannot take every thread; the
  libraries' panics are caught (`render`). Results, and why a source cannot
  be drawn (`Invalid`, one line, which the apps show under the source), are
  kept by kind, source, colours, width step and scale (the newest 256, up
  to 48 MB). It changes nothing, so view-only workspaces draw too; it
  needs a project or AI tab that is not private. `mermaid-rs-renderer`
  keeps a copy of the font it measures with under `$XDG_CACHE_HOME/mmdr` on
  the workspace (the tests point it at a scratch folder).
  `Call::HighlightCode` colours a file's code blocks (at most 200, 1 MB in
  all) by their fences' languages (`shed_project::by_name`), as files are
  coloured, for the apps' own code colours.

Connectors must outlive newer workspaces: `AiEntry` and `Event` have an
`Unknown` variant that is never sent, which the apps read any variant they
do not know as (an unknown entry keeps its place, so indices stay right, and
shows as nothing; an unknown event is ignored). On Android `ShedJson` makes
`Unknown` their default deserializer and coerces unknown values of enums
without data to the field's default (null).
- **Notifications** from tree changes (`notify.rs`): an AI tab waiting for an
  answer, a turn done, a command that ran a minute ending. Before sending, the
  link asks the keeper who is here (`ClientMsg::AskPresence` →
  `KeeperMsg::Presence { idle_secs }`): the least of the time since a window
  or `shed tui` was used (`ClientMsg::UserActive`, sent at most every 15 s on
  a key, and keys into terminals from any client but the link) and, where the
  desktop tells, since the computer was (`shed-keeper/src/idle.rs`: X11's
  screen saver extension, GNOME's or KDE's idle time over D-Bus, macOS's
  `HIDIdleTime`). Under `[nexus] away_after_minutes` (5) the notification is
  marked `present`, and the nexus does not push it.

**Terminals as content** (`screen.rs`). For a watched pane the link attaches
its bench (detaching when nothing there is watched) and runs a `shed-emu`
emulator fed by the keeper's replay and output. At most ~30 times a second it
sends the rows that changed (the whole screen first, after a resize or a switch
of screens) as spans of styled text, with the cursor, title, alternate-screen
and mouse flags, the scrollback's length and how many lines scrolled off.
Colours stay as the program chose them (`Emulator::styled_line`): a palette
index (`"0"`…`"255"`) or `#rrggbb`, `None` for the terminal's own, so each
connector applies its theme; inverse and dim are flags. Keys come as named keys
with modifiers, text or pastes, encoded by `shed_emu::keys` for the pane's
modes (typed before its replay arrives, they wait for it). The mouse (press,
release, move, wheel, at a cell) goes on encoded by `shed_emu::mouse` only
while the program asks for it; the wheel on the alternate screen of a program
that does not (less) becomes arrow keys, as in the GUI. `TakeSize` resizes
the pane (`Resize`) and gives the old size back on `ReleaseSize` or when the
last subscriber of its screen goes. The keeper broadcasts the tree when a
pane's size changes, so the link replays a pane the GUI resized.

**Policy.** With `[nexus] control = "view"`, calls that change something
(`Call::changes`) are refused with `Forbidden`, and so are `Browse` and
`BrowseFolders`
(choosing a folder is for making tabs; a view-only connector sees no more of
the disk than its tabs' folders). A private tab shows as its id, kind and
place only (title "Private", no name, folders, tags, panes' titles or tools);
its screen, scrollback, input, logbook, files, Git and AI calls are refused,
its notifications never raised, and a connector cannot make it public.
Subscriptions to a tab (screen, AI transcript, project changes, search) end
with `Forbidden` when it becomes private. When a tab becomes private the keeper
marks its commands in the logbook private too (`Logbook::mark_private`), and
the link leaves out commands of tabs private now. Claude Code sessions a
private AI tab shows or keeps drafts for are left out of other AI tabs'
sessions lists (the same folder lists the same sessions), and cannot be opened
or renamed from them; a fork of one is listed with its original unnamed
(`AiSession::fork`, `AiFork` with `of` and `title` empty).

`shed nexus status` reads `link.json` in the runtime folder, which the link
keeps current (connecting, connected, offline, refused).

**Tunnels** (`tunnel.rs`). On `NexusFrame::TunnelOpen` the link refuses
(`TunnelClosed`, `Forbidden`, saying which setting) unless `shed.toml` has
`[nexus] desktop_clients = true` and control is `full`. Both, and the
`[nexus]` table it compares every 2 s to stop when the settings change, come
from one read of `shed.toml` (`Options::settings`); while the file does not
read, new tunnels are refused until it does (it logs the device either way). Otherwise it opens a
connection of its own to the keeper's socket, says `TunnelOpened`, and pipes
bytes as they are, after its own first frame, `ClientMsg::Tunnelled` (the
device the nexus says opened it): the desktop says `Hello` as
`ClientKind::Remote` and is the keeper's client like a window, though never
this machine's window process, so none of the link's policy applies (private tabs included; the
user's own signed-in desktops). Bytes from the keeper go to the nexus through
a bounded channel (64 pieces of up to 64 KB), so a tunnel reads no more from
the keeper while the nexus is behind; bytes for the keeper that do not fit in
the tunnel's own queue (256 pieces) close it. Between the nexus connection's
task and the link's loop, tunnel data is counted in bytes (`nexus::Backlog`,
at most 8 MB not yet taken): data that would go past it drops its tunnel
(`TunnelClosed`), and that tunnel's later data, instead of growing the queue. Tunnels close with the nexus
connection, on `TunnelClose`, and when the keeper ends the connection.

## Other workspaces in the window

Shed's window process shows one workspace at a time: this PC's keeper, or
another workspace's through a nexus (`AppState::workspace`, a `Workspace`:
`Local` or `Remote { id, name }`; `is_remote()`). The desktop signs in to the
nexus as a connector of kind `desktop` (`shed nexus signin`, or the Shed
window's switcher; `shed_link::pairing::sign_in`), apart from the workspace's
pairing: the token is in `nexus-client.json` in Shed's data folder (0600,
`shed_client::nexus_client::SignIn`, with when it ends), while `nexus.json`
grants no connector access. Signing in again (`sign_in_and_keep`) renews it
and revokes the sign-in before; the switcher says when one ends within a
week, or has ended, and offers Sign In Again…. Signing out (`shed_link::pairing::sign_out_from`) posts
`/api/v1/logout` with the token first (the nexus revokes the device and
closes its connections), then deletes the file, which goes even when the
nexus cannot be reached (then the user is told to revoke it in the web app). `nexus_client::workspaces` lists the nexus's workspaces (a short `/api`
connection: `Hello`, `Welcome`); the switcher leaves out this PC's own
pairing.

`keeper_conn::connect_remote` (`nexus_client::connect_tunnel`) dials `/api`
with the bearer token (rustls, the web's roots plus `[nexus] ca_file`, as the
link), opens a tunnel, sends the keeper's `Hello` and waits for its `Welcome`:
a keeper of another protocol version, an offline workspace and one that does
not let desktops in are refused there, in words, before anything changes
(the first `Hello` is as a CLI client, which every keeper reads; then it says
`ClientKind::Remote`). It
runs on a thread with its own small tokio runtime; frames to send are encoded
with shed-proto's framing and go in binary messages of at most 256 KB; bytes
that come back go through a `FrameDecoder` to the same kind of channel a
local socket gives, so the rest of the app cannot tell. `KeeperConn::close`
ends a connection (a local one shuts its socket down; a tunnel says
`TunnelClose`).

Switching (`AppState::switch_to`) connects first, in the background, and only
then leaves the shown workspace: its bench windows close without `Detach`
(the connection is closed, as when the window process quits, so the keeper
keeps them shown), the tree, views and the pegboard's data are dropped, and
which benches had windows is remembered for coming back (this session only).
Then the new connection says `Show(Shed)` and `Pegboard` and the remembered
benches are shown again, as at startup. Frames carry the generation of the
connection they came on; those of a connection let go of are dropped, and
only the shown one's end matters (this PC's: Shed quits; another's: back to
this PC, with a note). While another workspace is shown, a second connection
to this PC's keeper (`standby`, a window client attached to nothing) keeps this
process its window process: a second `shed` or a bench's launcher reaches it,
and its `Show` switches back to this PC; it also counts this PC's benches for
closing Shed, which closes them on this PC only.

For another workspace, nothing is read from this machine's disk as if it
were that workspace's. What the keeper's protocol does not carry (files, Git,
the logbook, Claude Code's session files, the review, folders to choose from)
comes as the nexus API's calls and topics, the ones the web and Android apps
use: `shed_client::nexus_api` keeps one `/api` connection as this desktop
(the `nexus-client.json` token), made when first needed and made again after
a drop while subscriptions are open (each subscribed again); calls answer as
futures any executor waits on (or blocking), subscriptions unsubscribe when
dropped, and `NexusApi::fake` answers at once for tests. `AppState::remote()`
gives the shown workspace's `RemoteWorkspace` (its calls) to the views made
for it; `workspace_api.rs` has what they share (relative paths, UTF-16
positions, Base64). Paths stay the workspace's own, absolute: views turn them
into the API's relative ones.

The backends are chosen where data is loaded, never on hot paths. A project
tab's `ProjectView` has `remote: Option<Remote>` (`project_remote.rs`):
`None` is the local code as it was (walk, watch, `std::fs`, `shed_git`);
`Some` lists folders as the tree needs them (`Remote::rows` notes those not
listed; the next render asks for them with `ListFolder`), reads files as they
open (`Content::Loading` until `ReadFile` answers; the cursor or a search
hit's selection waits in `Pending`), saves with `WriteFile` (marked saved if
the text did not change meanwhile), renames, moves, copies and deletes with
`RenameEntry`, `CopyEntry` and `DeleteEntry` (`remote_transfer`,
`remote_delete`), sends files dropped from this machine as `CreateEntry` for
folders and `UploadFile` (Base64, at most `MAX_UPLOAD`) for files
(`remote_upload`; links left out), asks `QuickOpen` for the search popup's
file names (`remote_names`), downloads files with `ReadFileBytes`
(`project_download.rs`: **Download…** asks where with
`prompt_for_new_path`, starting in the Downloads folder; pieces are asked
for one after another and written to a hidden `.name.part` beside the
target, renamed into place at the end and deleted on Cancel, an error or a
changed file; **Open** downloads to `opened/<workspace>/<hash of the
path>/<name>` under the runtime folder and opens it with the system's app,
never kinds that would run, as scripts), searches text with the `Search` topic
(`remote_search`, into the popup or the results panel), reads a preview's
file with `ReadFile`, and follows the `Project` topic (`FilesChanged`:
folders listed again and open files followed as from the disk; `GitChanged`:
the status read again). Text is coloured here from the text (`shed-project`),
as for local files, so the API's highlight spans are not used. Unsaved edits
are kept aside under `remote-<workspace>/<path>` (relative, so never one of
this machine's paths). The Git panel's operations are a `GitOp`: `run` with a
local `Repo`, or `call` as the API's `Git…` call; those it has no call for
(merge, rebase, delete branch, stash, finishing an operation, taking a side)
say so in the panel, the menu shows them disabled, and the three-way view
is not offered; blame is `Call::GitBlame`. A remote panel's `GitSession` holds a `Repo`
naming the workspace's repository (`GitStatus::root`) that nothing runs `git`
in; branches come with each status (`GitBranches`) for the menu. Files
opened from terminals or Claude's answers go to the bench's project tab
holding them (by path, without this disk's links), else to a new project tab
on the bench's folder or the file's.

The logbook search (`LogbookSearch::workspace`) is the `LogSearch` call. An
AI view of another workspace (`AiView::set_remote`, `ai_remote.rs`) lists,
renames and deletes sessions with `AiSessions` (draft rows left out: the tab
has its drafts), `AiRenameSession` and `AiDeleteSession`; reads the
conversation's pictures with `AiPicture`; uploads attached files (and a
draft's pictures) with `AiUpload` as they are attached, putting the path
there in the prompt; and reads the review with `AiReview` (the whole
session; the turn's scope is greyed out), converted to the
`shed_review::Found` the review draws (changes made meanwhile by
`ReviewChange::meanwhile`, `Review::commands` and `Review::fallback`, as the
web and Android apps get them too), with that workspace's Viewed marks
and explanations beside it (`Marks`; changed with `AiSetViewed`,
`AiExplain`); the review's Git actions are hidden there. `pick_folder`
opens `folder_browser.rs`, a small window over `Browse`. What another
workspace can make this desktop open (its benches' link chips, links in its
terminals and in Claude's answers) opens only if it is an `http` or `https`
address (`links::may_open`, `open_external`): never a file here or another
scheme's handler; its pictures open from a temporary copy, SVGs not at all. Its benches'
launchers are named by it (see "Windows and the desktop"). Bench windows'
titles end with the workspace's name and their app IDs are their launchers'; their places are not taken
from, or sent to, that keeper (it keeps its own screens' places).

**The Android app** (`android/`, Kotlin and Jetpack Compose) is a connector:
HTTP for sign-in, devices, pairing and push, and one WebSocket to `/api` with
the phone's device token as a bearer token. `NexusSocket` sends `Hello`, answers
requests by id (with timeouts), turns subscriptions into flows, and on a lost
connection dials again with a backoff and subscribes again under the same ids
(the first event of each is the whole thing again); a subscription that
`Ended` because its workspace went offline starts again when the workspace
comes back; `Goodbye` with `Unauthorized` signs the phone out. The socket runs
while the app is in the foreground and a minute after, and says `Visible`
(true from `ON_START`, false from `ON_STOP`); live notifications become a
snackbar in `Nav` whose Open follows the tab's `shed://` link, and otherwise
notifications come by push. The device token is sealed with an AES-GCM key kept in the Android
Keystore (`data/Account.kt`): while the app lock is on, a key that works only
for 30 seconds after the phone's own unlock (a strong biometric or the screen
credential; `setUserAuthenticationParameters`), so the token is read just after
the lock's prompt and a copy of the app's files is useless without the phone
unlocked; with the lock off, or no screen lock, a key without that condition.
A token kept the older way moves under the locked key at the first unlock;
one whose key Android dropped (the screen lock removed) signs the phone out,
keeping the address and user name. **The lock** (`lock/AppLock.kt`) locks at a
cold start and after the app was in the background `LockAfter` (Immediately,
1, 5 or 15 minutes, on `elapsedRealtime`; leaving for the prompt's own PIN
screen does not count). Locked, the account is not read at all after a cold
start; later, the screens stay composed (a photo being picked comes back to
them) but draw nothing and say nothing to accessibility under the opaque lock
screen, the socket stops and `NexusHttp` waits for the unlock, so nothing is
fetched. Notifications keep coming while locked: ntfy and the UnifiedPush
distributor deliver without the token (the connector library decrypts with
its own keys); only a new UnifiedPush endpoint needs the token, and it waits
(`Settings.pendingEndpoint`) until the unlock. The task switcher shows no
picture of the app while the lock is on (`setRecentsScreenshotEnabled(false)`
on Android 13 and later; before, `FLAG_SECURE` while the app is not in front,
so screenshots in the app still work). Terminals arrive as `Screen` events: the app keeps the rows, joins
those that wrap and cuts them again to the phone's width (the alternate screen
is shown as a grid, fitted or panned). Push is the nexus's ntfy topic when it
has one (`PushInfo::ntfy_topic`: Settings tells the user to subscribe to it in
the ntfy app, and the app leaves UnifiedPush; ntfy's `Click` opens the
`shed://` link through the activity's intent filter), else UnifiedPush: the
connector library keeps the RFC 8291 keys and decrypts; the app hands the
distributor's endpoint to `POST /api/v1/push/subscribe`. The app's own
preferences (the theme, the lock, "Hide parked benches") are `Settings`, in
SharedPreferences; Park and Unpark send `SetParked`. Downloads (`data/Download.kt`,
`ui/project/Downloads.kt`) write each piece as it comes into a MediaStore
Downloads entry (minSdk 29: no permission), pending until whole and removed
on failure or Cancel; **Open** is `ACTION_VIEW` on its `content://` URI
with the workspace's media type and a read grant.

## The code

| Crate | What it holds |
| --- | --- |
| `shed-model` | The bench → tab → pane tree, ids, colours, settings and themes, XDG paths, a bench's links as typed, tab groups (`groups.rs`) |
| `shed-proto` | The socket messages and framing |
| `shed-emu` | The `Emulator` trait and its `alacritty_terminal` backend, replay, key and mouse encoding, shell-mark parsing |
| `shed-keeper` | `shedd`: PTYs, the socket server, saving, closing, the shell marks |
| `shed-save` | Saved bench files, layouts as text, rack rules, scrollback, the session |
| `shed-logbook` | The logbook database, where it is, searches as typed (`tag:`), and the bash and zsh hooks |
| `shed-desktop` | Bench and app icons (and their marks), desktop entries, the panel's pins |
| `shed-text` | An editable text buffer: rope, selection, undo, the editor's edits, reload from disk |
| `shed-project` | A project's file list, a folder's entries and which project holds a path, folder watching, ranking files by name, colouring, pictures as data, unsaved edits kept aside |
| `shed-markdown` | Markdown as blocks of styled text, for Claude's answers and for files (pictures, diagrams, math, footnotes, anchors); with `render`, diagrams (Mermaid, dot) and math drawn as pictures |
| `shed-ai` | Claude Code conversations from its stream or session files; session lists, and their rows as shown (families, drafts, filter) |
| `shed-link` | `shed link`: a workspace's link to a nexus (state, calls, terminals as content, notifications), and `shed nexus join/status/leave` |
| `shed-git` | Git through the `git` program: status, diffs as hunks, staging hunks, commits, branches, log, blame, conflicts; diffs and changed files laid out as rows; a Git panel's data and operations (`session`) |
| `shed-review` | An AI tab's review as data: changes since a turn or the session by how far they went, their keys and fingerprints, Viewed marks, explanations and the request for them |
| `shed-client` | Talking to the keeper without GPUI: the connection (starting `shedd`), blocking requests, the CLI's keeper commands, bench edits routed to running or closed benches, the pegboard's list, remote shells over ssh |
| `shed-tui` | `shed tui`: Shed in a terminal (ratatui over crossterm) |
| `shed-app` | `shed`: the Shed and bench windows, terminal views, menus, the CLI (features `gui` and `tui`) |
| `shed-api` | The nexus API's types: frames, workspace state, calls, topics, HTTP bodies, errors |
| `shed-codegen` | The TypeScript and Kotlin API types for the web and Android apps, generated from `shed-api` |
| `shed-nexus` | `shed-nexus`: the account, devices, pairing, relaying, snapshots, push |

`web/` is the web app the nexus serves (Angular, `web/README.md`): it speaks
only the nexus API (`crates/shed-api`, whose TypeScript types are generated
into `web/src/api/gen/`). One WebSocket carries requests (answered by id) and
subscriptions (an AI tab's transcript, a pane's screen as lines of styled
text, a project's changes, a search), which the client sends again after a
reconnect and pauses while their workspace is offline; the workspaces and
their last states come with the welcome and with every change. Terminals are
drawn from that text, re-wrapped to the browser's width on the normal screen,
so the app has no terminal emulator. The socket sends `Visible` (the page
shown and focused) after the welcome and on every change; live notifications
(`LiveNotifications`, `src/api/notifications.ts`) become toasts that open
their tab, and pushes when no app is in view are the service worker's
(`public/sw.js`). Its own list preferences stay in the browser
(`localStorage`: "Hide parked benches" is `shed.hideParked`); parking itself is
the `SetParked` call, the bench's `parked` comes in the state. `web/mock/` is a
pretend nexus to develop against. Downloads (`project/download.ts`) ask for
a file's pieces one after another; with `showSaveFilePicker` (asked for in
the click) they are written straight to the chosen file, else kept and
saved as a Blob through an `a[download]`. **Open** shows a file in a new tab
from a Blob URL only for kinds the app lists by name (`openableType`: PDFs,
pictures but SVG, sound, video, plain text), typed by the app, never by the
workspace: a `blob:` URL has the app's origin, so HTML or SVG there could
run as the app. The CSP needs nothing more (a `blob:` document keeps the
app's policy; Chrome's PDF viewer works under it).

`browser/chrome/` is the browser extension (built into `shed`, written out by
`shed browser setup`). `vendor/` holds the patched copies of `alacritty_terminal`, `gpui_ce_wgpu`,
`gpui_ce_render` and `gpui_ce_linux`; `packaging/` the Debian and Arch packaging, desktop entry and
systemd unit, and the nexus's sample settings and unit (`packaging/nexus/`); `tools/screenshots/` the demo setup the docs' screenshots come from.
