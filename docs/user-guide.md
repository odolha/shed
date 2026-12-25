# Shed User Guide

This guide walks through how Shed is meant to be used, from the first start to the
settings file. Screenshots come from a demo setup (`tools/screenshots/`).

- [The idea](#the-idea)
- [The Shed window](#the-shed-window)
- [A bench's window](#a-benchs-window)
  - [Menus](#menus)
  - [Bookmarks](#bookmarks)
- [Project tabs](#project-tabs)
  - [Links](#links)
- [AI tabs](#ai-tabs)
- [Remote tabs](#remote-tabs)
- [Opening, hiding, closing](#opening-hiding-closing)
  - [Pinned benches kept by Shed](#pinned-benches-kept-by-shed)
- [Suites](#suites)
- [Setup: startup, teardown and aliases](#setup-startup-teardown-and-aliases)
- [History and the logbook](#history-and-the-logbook)
- [Asking for a command](#asking-for-a-command)
- [Finding, selecting, links](#finding-selecting-links)
- [Tags and private tabs](#tags-and-private-tabs)
- [Colours and appearance](#colours-and-appearance)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Shed in a terminal (shed tui)](#shed-in-a-terminal-shed-tui)
- [Reaching Shed from elsewhere](#reaching-shed-from-elsewhere): the nexus
  - [Linking a workspace](#linking-a-workspace)
  - [Notifications](#notifications)
  - [Other workspaces in this window](#other-workspaces-in-this-window)
- [Shed in a browser](#shed-in-a-browser)
- [Shed on your phone](#shed-on-your-phone)
- [A workspace on a server](#a-workspace-on-a-server)
- [The `shed` command](#the-shed-command)
- [Settings: shed.toml](#settings-shedtoml)
- [Where things are kept](#where-things-are-kept)
- [Updating](#updating)
- [Troubleshooting](#troubleshooting)

## The idea

Work on a project is spread over many things: terminals running its servers, its
code and Git, AI sessions, shells on its servers, its pages in the browser. Shed
puts them together, one **bench** per project or job, and keeps them running
whether or not you are looking.

- **Shed** itself: one window, with the Shed icon, that shows and manages every
  bench.
- **Benches**: each has its own window, colour and taskbar icon, a default folder,
  its links (web pages that go with its work), and tabs.
- **Tabs**, in a bench's window, of four kinds, each with its icon:

  | Kind | What it holds |
  | --- | --- |
  | **Terminal** | Shells, split into **panes** side by side or stacked, each with its own startup and teardown |
  | **Project** | A folder of code: file tree, editor, search, Git |
  | **AI** | Claude Code conversations, working in a folder of the bench |
  | **Remote** | A shell on a server, kept there, so it outlives the bench |

- **The keeper** (`shedd`), a background process that holds every shell, program
  and Claude Code session. You never deal with it directly; it is why closing a
  window does not stop anything.
- **Elsewhere**, optionally: a terminal interface (`shed tui`), and, through a
  server you host (a nexus), a web app and an Android app that reach your
  benches from anywhere (see [Reaching Shed from elsewhere](#reaching-shed-from-elsewhere)).

A bench is always in one of three states:

| State | What it means | Where you see it |
| --- | --- | --- |
| **Open** | Running, with its window | Its own taskbar icon |
| **Hidden** | Running, without a window | In Shed |
| **Closed** | Saved, nothing running | In Shed |

Apart from its state, a bench is **active** or **parked**. Parking a bench
puts it aside, for one you do not use these days: Shed can leave it out of
its list and of the [pinned benches it keeps](#pinned-benches-kept-by-shed),
unless it runs. A parked bench opens and works as any other, and stays parked
until you unpark it; new benches are active.

A bench is saved with everything needed to bring it back: its tabs and their
layout, each pane's folder, scrollback and setup, the files open in its project
tabs, its AI sessions with their drafts and queued messages, its links. Opening a
closed bench brings that back **quietly**: shells in their folders, files and
conversations as they were, and nothing started until you choose **Run Startup**.

Closing **Shed** closes everything. Starting Shed again shows every bench closed,
and nothing starts on its own: you open the benches you want. (To have Shed reopen
what was running instead, see [`auto_restore`](#settings-shedtoml).)

Hovering a control that is only an icon, or one whose name does not say it all,
shows a short tooltip with what it does, and its shortcut when it has one.

## The Shed window

Run `shed`, or pick Shed from your application menu.

![The Shed window](images/shed.png)

Along the top: the workspace switcher (**This PC ▾**, see
[Other workspaces in this window](#other-workspaces-in-this-window)), the
link to a nexus when there is one (**Linked**, see
[Linking a workspace](#linking-a-workspace)), **Settings**, the two views and
the light/dark switch.

Every bench is listed by name, with its state and its tabs. The state is a
coloured badge beside the name: green **Open**, amber **Hidden** ("running without
a window"), grey **Closed** (with when it was saved). Each tab is a card with a live
preview of its screen: running programs update as you watch, and closed benches
show, dimmed, what was on screen when they were saved.

**Compact view**: the two buttons left of the light/dark switch choose between
the cards and a compact list, to see everything at a glance. Each bench is a
framed box with a header line (its colour dot, filled while it runs and a ring when closed; its
name, click to open, double-click to rename; whether it is hidden or when it was
saved; its links; **Open** or **Go to**; **⋯**) with its tabs below in even
columns, each on a light ground of its own. Each tab has an icon for what it is (terminal, program running, project,
AI, remote; the waiting icon when it waits for you; a turning mark while
Claude works in an AI tab; an AI tab waiting on work Claude started in the
background, an hourglass and how many), its title, its tags as small
dots, and what runs in it or its folder, cut short with "…" (hover for all of it).
A short bar in the bench's colour marks the tab the bench shows. Tabs work like
cards: click, drag, middle-click, right-click; **New tab** shows when the mouse is
over the bench. Shed remembers the choice (`compact_pegboard` in `shed.toml`).

**Benches** (the row above the cards):

- **Open** opens a closed or hidden bench in its window; **Go to** brings an open
  one forward. Beside it, **Hide** closes its window and keeps it running,
  **Close…** stops its programs and runs its teardown, and **Delete…** removes it;
  the last two ask first.
- A bench **opens quietly**: its shells in their folders with their scrollback,
  and nothing else runs (remote tabs still connect). **Open and Run Startup**, in
  a closed bench's menu (**⋯** or right-click), opens it with its startup. A
  running bench's menu has **Run Startup** and **Run Teardown**. (With **Run
  startup when a bench opens** on in Settings, opening runs it, and the menu
  offers **Open Quietly** instead.)
- Double-click the **name**, or the pencil beside it, to rename the bench. Enter
  or clicking elsewhere keeps the new name; Escape leaves it as it was (this goes
  for every name and tag you type, in Shed and in bench windows).
- Click the **colour dot** to pick another colour.
- **⋯**, or a right-click anywhere on the bench, has everything else: new tab,
  rename, badge, colours, **Park** (or **Unpark**), **Suites ▸** (see
  [Suites](#suites)), hide, close, delete.
- A **parked** bench is drawn quieter: its name and colour dot dimmed, its
  previews dimmer, and a **Parked** mark (a parking sign) beside its state.
- **New bench**, top right, makes a bench and opens it.

**Tabs** (the cards):

- Click a card to go to that tab, opening the bench if needed.
- Double-click its title (or its pencil) to rename it. Middle-click, or **Close
  Tab…** in its right-click menu, closes it, after asking.
- **New tab** at the end of a bench's cards adds one.
- Drag a card onto another card to put it there, or onto another bench to move it
  there; **Move to Bench** in its menu does the same. Between running benches a
  tab moves with everything running in it. Into a closed bench, what runs in it
  stops (Shed asks first, and its teardown runs); it starts again when that bench
  opens. A closed bench's tab moved into a running one starts as opening would
  start it.
- Right-click a card for its menu: go to the tab (or open the bench at it),
  rename it, its tags, **Private**, **Duplicate Tab** (a running bench's: the
  copy opens to its right, see [Duplicate a tab](#a-benchs-window)), **Move to Bench**,
  **Close Tab…**, and for a remote tab **Reconnect**. **Setup…** opens the tab's
  [Setup](#setup-startup-teardown-and-aliases) right in Shed.

**Closed benches** are managed the same way: rename, recolour or badge them; add,
rename, tag, reorder or remove their tabs; change their setup and aliases. Each
change goes into the bench's saved file, and the bench opens with it next time.
Going to one of its tabs opens the bench.

Left of the filter, the **suite switcher** names the current
[suite](#suites), or **All Benches** when there is none; click it to switch
to another, or to make and edit suites.

Type in the field at the top to filter: by bench, tab, tag, folder or the program
running. Up and Down move through the tabs shown; Enter goes to the selected one;
Escape clears the filter. The toggle beside the field, **Open benches only**,
leaves closed benches out of the list (hidden ones, still running, stay); the
filter and the keys then work on what is left. The toggle after it, **Hide
parked benches** (the parking sign struck through), leaves parked benches out,
except those running (open or hidden), which stay listed with their mark: open
a parked bench (`shed load NAME`, or its pinned launcher) and it shows up
until it closes again. While a suite is current a third toggle shows, **This
suite only**, which leaves out the benches not in it, except those running
(open or hidden), listed as the exception. Shed remembers all three
(`open_only`, `hide_parked` and `suite_only` under `[pegboard]` in
`shed.toml`).

**Order**: drag a bench by its grip (the dots left of its colour) onto another
bench to put it there, or use **Move Up** and **Move Down** in its menu. The order
is kept, and Super+1 … Super+9 raise bench windows in it. A bench stays in its place
as it opens and closes; benches never moved come after the others, by name.

## A bench's window

![A bench with two panes](images/bench.png)

The coloured stripe and the tab bar carry the bench's colour; so does the border of
the focused pane, when a tab is split. The tab bar is set apart by a faint ground
of that colour and a line under it; the shown tab has a soft fill of the colour
and stronger type, and a tab's tags follow its title as small coloured words. How
large it is drawn is a setting (**Tab bar size** in Settings).

- **Tabs**: click to switch, double-click to rename, drag to reorder: dropped on
  a tab's left half it goes before it, on the right half after it (a caret in
  the bench's colour shows where), into that tab's group either way; a group's
  first tab leaving keeps the group, the next tab starting it. Middle-click
  or **Close Tab…** in the right-click menu closes one, after asking, so a slip
  does not stop what runs in it; closing a tab's only pane (Ctrl+Shift+W) asks
  the same. Each tab has one icon, the same as in Shed's compact view: what it is
  (terminal, program running, project, AI, remote), or, in the bench's colour,
  that it is working or that a command is [waiting for Enter](#opening-hiding-closing).
  While Claude works in an AI tab (here or in a session it went on with in the
  background), a ring of dots turns in place of its icon, on its card in Shed
  too; it stops, and nothing is drawn for it, once Claude is done.
  An AI tab whose turn is over while work Claude started still goes on in the
  background (an agent, a command, a watch, a wake-up to come) shows an
  hourglass and how many ("2"; hover it for "waiting on 2 background tasks"),
  on its card in Shed too.
- **New tab**: the new-tab button, first of the controls on the right of the
  tab bar, or Ctrl+Shift+T; it opens after the shown tab. A tab's right-click
  menu has **New Tab to the Left** and **New Tab to the Right**, each with the
  kinds the New Tab button's right-click menu has (a terminal, a project and
  its folder, an AI tab and where it works, a remote tab and its server): the
  new tab opens just before or after that tab, in its group. When the tabs do not fit on one
  row they wrap onto more, the bar growing to hold them. The controls on the
  right (New Tab, Bookmarks, Run Startup, Setup and the bench's name; the usage limits;
  the links, in that order) sit on a panel of their own as tall as the tab
  rows, centred in it: beside one row of tabs on one row; beside two, on two
  (the actions over the usage limits and links); otherwise on three (the
  actions; the usage limits; the links, wrapping if need be), so the tabs get
  the width.
- **Duplicate a tab**: a tab's right-click menu has **Duplicate Tab to the
  Left** and **Duplicate Tab to the Right**. The copy opens just before or
  after that tab, in its group, and is shown; it has the tab's name, tags,
  **Private**, aliases and zoom. A terminal tab's copy is split the same way,
  each pane a new shell in the folder that pane is in now, with its setup
  (startup, teardown, Starts after); nothing runs in it: not the startup, not
  what runs in the original, and no scrollback comes with it. A project tab's
  copy has the same folder and the same files open. An AI tab's copy works in
  the same folders with the same model, mode, effort and **Follow**, and shows
  the conversation as a [fork](#ai-tabs): what you send next goes to a copy of
  it, the original left as it is (a new conversation if the original had none
  yet); its prompt starts empty, nothing is queued, and it is not connected to
  the browser. A remote tab's copy is a new shell on the same server, not the
  same shell.
- **Groups**: tabs can be put in groups, set apart by a wider gap with a faint
  line in it; a group goes onto the next row whole (it wraps inside only when it
  alone is wider than the bar), and can start a row of its own. Groups have no
  names. Drag a tab onto another group's tabs to move it there; drop it in the
  gap between two groups to make it a group of its own there, or at the very
  start of a row to put it on a new row of its own (the caret shows which, with
  a stroke along the top for a new row). Right-click between a group's tabs or
  on the line before it for the group's menu: **New Tab in Group** (a terminal
  at its end), **Start on a New Row**, **Merge with Previous Group**, **Move
  Group Left** / **Right** (its tabs in their order), and **Close Group's
  Tabs…** (after asking). A tab's menu has **Move to Group** (the other groups,
  each by its first tab's title, or **New Group** at the end) and **New Group
  From Here**, which starts a group at that tab. Groups are saved with the bench.
- **Zoom**: Ctrl+= / Ctrl+- / Ctrl+0, or **Ctrl+wheel** anywhere in the tab
  (Cmd on macOS). A zoomed tab shows a small magnifier on the tab (with + when
  bigger, − when smaller); hover it for how much (`Zoomed to 120%`), right-click
  it, or choose **Reset Zoom** in the tab's menu, to go back to the usual size.
- **Splits**: Ctrl+Shift+E splits right, Ctrl+Shift+O splits down; drag the line
  between panes to resize; Alt+arrows move between panes.
- **Right-click** a pane for copy, paste, split and close; a tab for a new tab
  beside it, a copy of it beside it, rename, tags, groups, setup, private, **Move to Bench** and close; between tabs for their
  group; the bench's name (right of the tab bar) for rename,
  badge, colours, **Appearance** (Auto, Light or Dark, for all of Shed), Show Shed
  and Close Bench.
- On the right of the tab bar: the new-tab button (right-click it for a
  project, AI or remote tab); the [bookmarks](#bookmarks) button; for a terminal tab the **rack**, which opens the
  Setup panel (or Ctrl+Shift+S); the bench's name with its menu; on a bench
  with an AI tab, Claude's usage limits (see [AI tabs](#ai-tabs)); and the
  bench's [links](#links). Super+Space brings Shed forward.

A new tab or pane opens in the folder of the one you were in. (Set
`new_pane_dir = "bench"` to use the bench's folder instead.)

### Menus

Every right-click menu, and the menus of buttons, is one panel that stays where
it opened.

![A tab's menu in a bench's window](images/tab-menu.png)

An item with **›** opens its list in the panel's place, not beside
it: **New Tab to the Right › New AI Tab** shows the AI tab's folders where the tab's
menu was. Above a list opened this way, **‹ Back** goes up a level and the way
there (`New Tab to the Right › New AI Tab`) goes back to any step of it. Long lists
scroll, and the panel does not narrow as you go in and out.

![The same menu after New Tab to the Right › New AI Tab: the folders, with the way back above](images/menu-drill.png)

The menu takes the keyboard while it is open (nothing reaches the terminal):
**↑ ↓** light an item, **Enter** chooses it (**→** too, for an item with ›),
**←** goes back, **Esc** closes the whole menu from any level. Typing narrows the
list shown to the items whose name has what you type (shown at the top);
**Backspace** takes a letter off, then goes back. The mouse only lights an
item; nothing opens until you click. **Shift+F10** opens the shown tab's menu
from the keyboard.

### Bookmarks

A bench keeps **bookmarks**: files (at a line), folders, and messages of its AI
tabs' conversations, to come back to. Add them where they are:

- In a project tab, right-click a file or folder in Files and choose
  **Bookmark**.
- In a file, **Bookmark Line** in the editor's right-click menu, or
  Ctrl+Shift+B (Cmd+Shift+B on macOS), keeps the line the cursor is on.
- In an AI tab, hover one of your prompts or one of Claude's answers and click
  **Bookmark** beside Copy (or right-click it).

![A bench's bookmarks, under their button](images/bookmarks.png)

The bookmark button on the tab bar (after New Tab), or Ctrl+Shift+M
(Cmd+Shift+M), lists them under it, by kind (files, folders, messages), each
with its name and, dimmed, where it is: a path under the bench's folder, or
the first words of the message. A file is named by its name (and line), a folder
by its name, a message by its first words. Click one to go to it:

- a **file** opens in the project tab whose folder holds it, at its line (with
  none, a project tab opens for its project: its Git repository, else its
  folder);
- a **folder** shows in that project tab's Files, opened and selected;
- a **message** shows in its AI tab: the session it is in opens if another is
  shown, and the conversation scrolls to it, marked for a moment. It is found
  by Claude Code's id for it, or else by its words.

Hover a bookmark for an **×** that removes it; right-click it for **Open**,
**Rename…** and **Remove**. Bookmarks are saved with the bench (a closed bench
keeps them in its file). A file or folder that is gone, or a message whose AI
tab was closed, says so in the list. In another workspace's bench (through the
nexus) they work the same, the files read from that workspace.

## Project tabs

A **project tab** holds a folder of code instead of terminals. It is marked with a
folder icon in the bench's colour, in the tab bar and on its card in Shed, and it
is saved and loaded with the bench like any other tab.

![A project tab: the file tree, open files, the branch and its changes](images/project.png)

To open one:

- right-click the **new tab** button, or the bench's name, and choose **New Project
  Tab…**, then pick the folder;
- right-click a terminal and choose **Open Folder as Project**: the Git repository
  the terminal is in, or its folder;
- run `shed project` in a terminal of the bench (the same), or `shed project DIR`;
- in Shed, **New Project Tab…** in a bench's menu, running or closed.

**Files.** The folder's files are a tree on the left, under the project's
folder itself, its first row: click a folder (or press Right and Left) to open
and close it, a file to open it. **Ctrl+P** (or **Open File**) opens a file by
typing part of its name: `pv` finds `project_view.rs` (the search popup, in File
Names; see below). **Alt+F1** (or the target button at the top of Files, or
**Show in Files** on a file's tab, right-click) shows the open file in the tree:
the folders down to it open, and it is selected and scrolled to. The list
leaves out what Git ignores (`.gitignore`) and what
you exclude: right-click a file or folder and choose **Exclude from Project**;
the **⋯** menu brings excluded ones back. Right-click also opens a terminal
there, shows it in the file manager, or copies its path (**Copy Path**, **Copy
Relative Path**). **New File…** and **New Folder…** (right-click a folder or
file, the project's folder at the top for its own, the **+** at the right of the
Files panel, or the **⋯** menu) ask for a name in that folder (by default the
one selected); a name with slashes, `ui/button.rs`, makes the folders on the
way. A new file opens at once, a new folder opens in the tree. Above the tree,
**Terminal** opens a terminal tab in the project's folder, **File Manager**
opens the folder, and **Refresh** reads everything again.

Files and folders are changed from their menu, or with keys while the tree has
the keyboard (click it first):

| Keys | Does |
| --- | --- |
| F2 | **Rename…**: in the row, the name before its extension selected; Enter keeps it, Escape leaves it. A name with a slash, or one already in the folder, is refused |
| Delete | **Delete…**: asks, then moves it to the trash (restore it from there) |
| Ctrl+X, Ctrl+C | **Cut**, **Copy** (a cut entry shows dimmed; Escape forgets it) |
| Ctrl+V | **Paste** into the selected folder (or the selected file's): a cut entry moves there, a copied one is copied |
| | **Duplicate**: a copy next to it, `name copy.txt` |

**Drag** a file or folder onto a folder (or onto a file, for its folder; below
the rows, for the project's folder) to move it there; hold **Ctrl** while
dropping to copy it instead. The row it would go to lights up; resting on a
closed folder for a moment opens it. Files and folders dragged in from the file
manager are copied in. Nothing is ever written over: where the name is taken,
what arrives is named as a copy (`a copy.txt`, `a copy 2.txt`), and a folder
never goes into itself. Open files follow a rename or a move, unsaved changes
and all; open files deleted close, those with unsaved changes stay, marked as
deleted (saving writes them again). Bookmarks of what moved follow it. These are
plain file operations: Git sees a moved file as one deleted and one added until
you stage both. On macOS, Cmd takes Ctrl's place, Cmd+Backspace deletes too and
Option held while dropping copies. A project on another workspace does the same
there (deleted files go to that computer's trash; files dropped in are sent, up
to 16 MB each).

**Files that cannot be shown here** (a PDF, an archive, a video, anything
not text, or text too large) open in the editor's place with what can be done
with them. On this computer: **Open with Default App** (the app your system
opens that kind of file with) and **Show in File Manager**; the tree's
right-click menu has **Open with Default App** for every file too. In another
workspace's project: **Download…** asks where to save it (your Downloads
folder, by its name, to start with) and brings it over in pieces (files up to
2 GB), a line above the editor showing how far it got with **Cancel**, then
where it went with **Open** and **Show in Folder**; **Open** downloads a copy
to a temporary folder and opens it with your system's app (not for kinds that
would run as programs, such as scripts: download those and look first). Every
file of another workspace has **Download…** in the tree's right-click menu;
folders do not download (download the files in them). A file that changes on
that workspace while it comes stops the download, and nothing half-written is
left.

**Search.** A large popup over the tab searches the project as you type: the
files' **Text**, their **File Names** (fuzzily, as Ctrl+P), or **Both** (a few
names first, then text). Open it with:

- **Ctrl+Shift+F**, or **Search** above the tree: in Text (or Both, if you chose
  it last);
- **Ctrl+F** outside the editor (the tree, the other panels, no file open); in
  the editor Ctrl+F stays its own find in the file;
- **Shift twice** (tapped quickly, nothing between), anywhere in the tab, the
  editor too: in Both;
- **Ctrl+P** or **Open File**: in File Names.

It starts with the editor's selection, else your last query; it keeps its
scope and toggles. **Aa** matches case, **W** whole words, **.\*** takes a
regular expression (Alt+C, Alt+W, Alt+R). Text results come file by file;
under the list, the chosen line shows with the lines around it, coloured.
**Up** and **Down** choose (a click too), **Enter** (or a double-click) opens
the file there, the match selected, **Tab** and **Shift+Tab** switch between
Text, File Names and Both, **Escape** (or a click outside) closes it. In Text,
type a replacement (**Ctrl+H** goes to its field) and **Replace All…** (or
Enter in the field) changes every match in every file found, after asking;
files open with unsaved changes are skipped.

![The search popup: text results by file, the chosen line's surroundings below](images/search.png)

**Open in Panel** (**Ctrl+Enter**) moves the results into a panel under the
editor, across the tab, to go through them while you edit: click a line (or
Up and Down, Enter, with the panel focused) to open it there. Its header has
the query and its toggles (click one to search again with it changed),
**Refresh** searches again over the files as they are now, and **×** closes it;
drag its top edge to make it taller. The results stay as they were found
until you refresh; a new Open in Panel replaces them. Shift twice can be
turned off with `"shift shift" = "none"` in `[keys]`, or the popup bound to
another key as `search_everywhere`.

![Search results in the panel under the editor](images/search-panel.png)

**Editing.** Open files are tabs above the editor; middle-click or **×** closes
one (asking first if it has unsaved changes, marked with a dot). Right-click
one for **Close**, **Close Others**, **Close to the Right**, **Close All** and
**Copy Path**; closing several with unsaved changes asks once for all of them
(**Save All**, **Discard Changes**). The editor
colours Rust, JavaScript, TypeScript, HTML, CSS, Java, Kotlin, JSON, XML, YAML,
TOML, Markdown, Python, shell, Go, C and C++, and edits as editors do:

| Keys | Does |
| --- | --- |
| Ctrl+S | Saves |
| Ctrl+Z, Ctrl+Shift+Z (or Ctrl+Y) | Undo, redo |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste; with nothing selected, the whole line |
| Ctrl+D | Duplicates the line (or the selection) |
| Ctrl+Shift+K | Deletes the line |
| Alt+Shift+Up, Down | Moves the line |
| Tab, Shift+Tab | Indents, outdents |
| Ctrl+/ | Comments the lines out, or back in |
| Ctrl+F, Ctrl+H | Find, find and replace (Enter next, Shift+Enter back; Alt+C case, Alt+W whole word) |
| Ctrl+Shift+F, Shift twice | The project's search popup (text, file names, or both; see **Search** above) |
| Alt+F1 | Shows the open file in the tree (Files), the folders down to it opened |
| Ctrl+G | Goes to a line (`120`, or `120:8`) |
| Ctrl+W | Closes the file |
| Alt+Z | Wraps long lines at the edge, or not (also **Wrap** in the status bar) |

**Alt+drag** (Option+drag on a Mac) selects a rectangle, to copy: Ctrl+C
copies each line's part in those columns (tabs count to their stops; a shorter
line gives what it has). Any other key, or Escape, ends it at the cursor.

On a Mac, Cmd takes Ctrl's place. Wrapping applies to every open file and is
remembered (`[editor] wrap` in `shed.toml`); a wrapped line keeps one number.

**Pictures** (PNG, JPEG, GIF, WebP, SVG, BMP, ICO, TIFF) open as pictures,
with their size in pixels and bytes above: **Fit** shows the whole picture
(never enlarged), **100%** one pixel per point, **−** and **+** (or Ctrl+wheel)
zoom out and in, scrolling when it is larger than the space. A picture changed
on disk shows as it is now.

**Markdown files** (`.md`, `.markdown`) open drawn as a document, the
**View**: headings, paragraphs, lists (nested, numbered, task lists), quotes
and GitHub's alerts (`> [!NOTE]`), tables with their alignment, code coloured as
the editor colours it (each block with **Copy**), footnotes (at the end, as on
GitHub), and pictures of the project (PNG, JPEG, GIF, WebP, SVG, by a relative
path; fitted to the width, never enlarged). `mermaid` blocks become diagrams
(flowcharts, sequence, class, state, ER, Gantt, pie charts, mind maps, Git
graphs, timelines, journeys and more) and `dot` or `graphviz` blocks graphs, in
the theme's colours; math on a line of its own (`$$…$$` or a `math` block) is
set as math, and `$…$` in a sentence shows as its TeX, slanted. A diagram or
formula that cannot be drawn shows its source, with a line saying why. HTML in
the file shows as the words it holds (`<br>` breaks the line, `<img>` is a
picture). Pictures on the web are not fetched: their words show, as a link.

![A README in the View: a diagram, a table, math](images/markdown.png)

**Edit**, at the right of the status bar (or **Ctrl+Shift+V**, Cmd+Shift+V on a
Mac; again to go back), shows the file's text in the editor instead; one or
the other, never side by side, and each file keeps its choice while the tab is
open. The View shows unsaved changes as you make them, and follows the file on
disk as the editor does. Links work: one to a heading (`#usage`) scrolls there,
one to a file of the project opens it (at the heading it names, for another
Markdown file), others open in the browser. Text selects with the mouse, as in
an AI tab's answers; Ctrl+C copies it (as Markdown too, for programs that take
formatting), Ctrl+A selects everything. Arrows, Page Up and Down, Space, Home
and End scroll. Opening the file at a line (from a search result, a terminal's
link) shows the editor.

**Following the disk.** When a file changes on disk (the AI edited it, Git
switched branches, a build wrote it), an open file without unsaved changes
reloads at once: the changed lines flash, and the cursor stays with its text. The
tree marks files changed in the last few minutes with a dot, and the folders
they are in. A file with unsaved changes is not touched: a bar offers the disk's
version or keeping yours. Unsaved changes are also kept aside as you type, so if
Shed or the bench closes first, they come back the next time the file opens.

**Git.** When the folder is in a Git repository, the header shows the branch, how
far it is ahead (↑) and behind (↓) its upstream, and how many files changed; it
turns red during a merge or rebase. Shed fetches every five minutes while the tab
is open, so "behind" stays true (`[git] fetch_minutes` in `shed.toml`; 0 turns it
off). Click the branch for its menu: fetch, pull with rebase or with merge, push
(and force-push, asking first), new branch, switch (or check out a remote
branch), merge into the current branch, rebase onto another, delete (asking first),
stash, pop the stash, and history. An item with › opens its own list in the
menu's place (see [Menus](#menus)).

**Changes** (beside Files and Search) lists conflicted, staged and changed files.
Each file has a box: ticked, it goes in the next commit (it is staged); click
the box to add or leave out a file. The folder button at the right of Fetch,
Pull and Push shows the files by folder, as a tree (folders holding a single
folder joined, `src/app`); click a folder to close or open it, its box to add or
leave out every file under it. The list button goes back to the flat list; the
choice is remembered (`[git] tree`). Hover a file to stage (+), unstage (−) or
discard it (↺, after asking); **Stage All** and **Unstage All** do every file.
A new folder holding more than 300 files (an unignored `node_modules`, a build
folder) is one row, `name/` with how many files it has, staged or discarded
whole; a section lists at most 1000 rows and says how many files there are in all.
Click a file for its diff: hunk by hunk, each with **Stage**, **Unstage** or
**Discard…**, unified or **Side by Side**; a picture's diff is its two
versions side by side, **Before** and **After**, each with its size. **Go to
File** (above the diff, or the file icon when you hover a file in the list)
opens the file itself and shows where it is in **Files**. **Not Pushed** lists the commits the
upstream does not have yet (all of them, for a branch never pushed); click one
for its files. Below the list, write the message and **Commit N Files**, or
**Commit and Push…**; **Amend** changes the last commit (its message comes in to
edit). **Fetch**, **Pull** and **Push** are above, with the counts; right-click
Push to force-push (with lease). Every push asks first: it shows the branch, the
remote branch it goes to (and the remote's address), and the commits it sends,
with **Push N Commits** and **Cancel**. Git runs as in your terminal, with your credentials and SSH keys;
when it needs a password it cannot ask for, it says so.

**History** lists commits, newest first, with their branches and tags; click one
for its files, a file for what the commit changed in it. **History** in a file's
menu (or a diff's bar) shows that file's commits. **Blame**, at the right of the
editor's status bar, shows who last changed the cursor's line, when, and in which
commit. Shed's own cards for project tabs show the branch and how it stands.

**Conflicts.** After a merge or rebase stops on conflicts, Changes says so, with
**Continue** and **Abort**. Open a conflicted file: a bar takes **Ours**,
**Theirs** or **Both** for the conflict at the cursor, goes to the **Next**, asks
the AI tab to resolve it (**Ask AI**), and **Mark Resolved** saves and stages it.
**Three Ways** shows our version and theirs, whole, on either side of the file
you are resolving (which you edit and save as usual).
The − and + beside a conflicted file take our or their whole version.

### Links

A bench's web pages (the app running locally, staging, dashboards, the CI) are
the bench's **links**. They sit as chips on the right of its tab bar, whatever
tab is showing, and beside the bench in Shed (in both views). Add one with **Add
Link…** in the bench's menu (its name on the tab bar, or **⋯** in Shed) or in a
project tab's **⋯** menu, then type a name and the address: `local
localhost:3000`. Clicking one brings forward the browser tab already showing it
(anywhere under that address) instead of opening it again; right-click for **Open
in New Tab**, copying the address, **Rename…** (any name, spaces too; the address
stays), **Change Address…** or removing it. Links are saved with
the bench, and can be changed while it is closed. (Links that older versions kept
on project tabs move to their bench by themselves.)

Bringing a tab forward needs Shed's small browser extension, since browsers do
not let other programs find their tabs. Run `shed browser setup` once: it
registers Shed with Chrome, Chromium, Brave, Edge and Vivaldi and writes the
extension; then load it in the browser (its extensions page, Developer mode,
**Load unpacked**, and the folder it names). Without it, links open in a new tab
each time.

**From a terminal.** Ctrl+click a path in a terminal of the bench, such as a
compiler's `src/main.rs:12:5`, and it opens in the project tab whose folder holds
it, at that line.

The open files are saved with the bench and open again with it. Closing a
project tab asks first, as for any tab, and leaves its files alone. A bench whose
last terminal has exited stays open while it has a project tab.

## AI tabs

An **AI tab** is a [Claude Code](https://claude.com/claude-code) conversation with
an interface of its own: Claude Code does the work, Shed shows it. It works in one
folder (where Claude Code keeps its sessions) and can be given the bench's other
project folders too.

![An AI tab: sessions on the left, the conversation with its steps, the usage limits on the tab bar](images/ai.png)

To open one: **Ask AI** in a project tab's header (it goes to that project's AI
tab, or opens one), **New AI Tab** in the new-tab button's menu or the bench's
menu (pick one of the bench's folders or another), or `shed ai [DIR]` in a
terminal of the bench.

- **Prompts**: the switch over the list on the left shows **Prompts (N)**
  instead of sessions: one row per prompt of this session (its first line,
  number and time), filtered by the field above it; a click scrolls the
  conversation to it, and the prompt whose turn is in view is marked.
- **Sessions** are on the left, newest first, with Claude Code's own titles (else
  the first prompt), when they were last used, the Git branch and how many
  prompts. Claude Code sometimes carries a conversation on in a new session
  file (after a long one is compacted, say), and editing an earlier message
  branches one off; Shed lists such files as one conversation: one row, opening
  the most recent, every prompt once, read back from all its files ("3 parts").
  Its **▸** lists the files, each with **↳ continued** or **↳ branched after
  #29**. Hover a session for its whole title. **Rename…** in its right-click
  menu, or a double-click on it (or on the title above the conversation),
  names it: Enter (or clicking elsewhere) keeps the name, Escape leaves it, and an empty name gives
  Claude Code's own title back. The name is Claude Code's too (its `/rename`):
  it shows in `claude --resume`. Type to filter. Click one to show it and carry on with it; **New
  Session** starts afresh. **Fork into a New Session** (right-click a session)
  goes on from it in a new session that starts as a copy of it: the tab shows
  its conversation, titled "Fork of …", and what you send next goes to the
  copy, while the original stays as it was (Claude Code's `--fork-session`).
  A fork (this, or **Duplicate Tab** of an AI tab) is a conversation of its
  own in the list: its own row, marked **⑂ fork of “…” · after #12** (the
  original and the prompt it went on after), with what continues or branches
  from it listed under it; the original's row stays as it was. Shed notes
  which sessions are its forks itself (Claude Code's files do not say), so
  forks made before this version of Shed still show as parts of the
  original.
  A session Claude is at shows it in the list: the turning
  mark and **working** (or **waiting for you**, when it asks something; or the
  hourglass and **waiting on 2 background tasks**, its turn over while work it
  started goes on). One
  still working when you open another goes on in the background until it is
  done: its row keeps the mark, the tab's icon counts it too, and opening it
  again shows it as it goes. Right-click a session to continue it in a terminal
  (`claude --resume`), in Claude Code's own interface. **Delete Session…** (in red,
  in the same menu) gets rid of a session you do not want: it asks first, saying
  its title, date and prompts, and the later sessions that continue it, which go
  with it (on a conversation's row, that is the whole conversation). Forks
  made from it stay (each holds a whole copy of what it was forked from) and
  keep naming it. Claude
  Code's files for it move to Shed's trash, `~/.local/state/shed/ai-trash`,
  kept 30 days (each with a `restore.txt` saying how to move them back), then
  deleted; its drafts go too. A session open in another AI tab cannot be
  deleted until it is closed there; the tab you delete it from goes to a new
  session. The quick commands that the
  `> request` prompt makes are not saved as sessions, so they do not crowd the list.
- **Finding text**: **Ctrl+F** (or **Find in the Conversation…** in the **⋯**
  menu) finds in the conversation shown: your messages, Claude's answers
  (code too), and steps with their input and output. It goes to the first
  message with a match from what is in view, marks it, and says where it is
  ("3 of 12" messages); Enter (or ↓, or the arrow beside it) goes to the
  next, Shift+Enter (↑) to the previous, Escape closes it. Case is ignored.
- **Searching every conversation**: the magnifier beside the sessions filter
  (or **Ctrl+Shift+F** in the tab) turns the filter from titles to the
  conversations' text: what you typed in every session of the folder, and
  Claude's answers (code blocks too; not steps, their output or Claude's
  thinking), case ignored. It searches as you type (two characters at least),
  and lists each conversation once, as the sessions list does, newest first,
  with when it was last used and up to three snippets, the matches marked
  (**You** or **Claude**, and "more matches in it" when there are more). A
  click on a snippet opens that session at the message, with find on the
  same words, so Enter goes on to the next; a click on the conversation's
  title opens it at its first match. It stops after 50 conversations (and
  says so); searching a folder of hundreds of sessions takes about half a
  second. The magnifier again (or switching to **Prompts**) goes back to
  filtering titles.
- **The prompt** grows with what you type. Enter breaks the line; **Ctrl+Enter**
  (Cmd+Enter) or the send button sends. While Claude works, sending queues the
  message instead: queued messages show above the prompt (each with **Remove**)
  and go one by one as turns end, whether the bench's window is open or not.
  They are kept with the bench, so they wait across a restart; with Claude free
  again, **Send Now** sends one. What you have written in the prompt is kept too,
  and is there when the tab opens again. **Draft** (or Ctrl+S) keeps the message for
  later instead, with its files and pictures. Drafts belong to their session:
  **Drafts (N)** opens this session's (its tooltip says what they are), and each has **Send** (queued if Claude
  is busy), **Edit**, **Merge into Prompt** and **Delete…**. **Edit** opens the draft in the prompt
  (what you were writing is set aside) and marks it in the list: **Save Draft**
  (the ✓, or Ctrl+S) keeps the change in place, **Cancel** (or Esc) leaves it as
  it was, **Send** sends it; opening another draft puts the first back.
  **Merge into Prompt** adds the draft's text at the end of what is in the
  prompt, after a blank line, and leaves the draft in the list (delete it once
  you are done with it); while you edit another draft, it goes into that one.
  The web and Android apps and `shed tui` have it in their drafts too. In the sessions
  list, a session with drafts says how many. A draft kept in a new session, before
  anything is sent, makes it a **draft session**: listed first with the sessions
  (a pencil, titled by its first line, "Draft · N messages kept"), to come back
  to and add to. Sending from it starts the session, and its drafts stay with it;
  right-click it to delete it with its drafts. Drafts follow the conversation
  when Claude Code makes a copy of it (editing or reverting a message). They are
  kept with the bench, in no order. Typing `/` lists Claude Code's commands and
  skills to complete (Tab or Enter picks one). Ctrl+Up and Ctrl+Down go through earlier prompts; what you were writing is kept, and comes back below the newest one (or after sending an earlier one). Paste a
  screenshot with Ctrl+V, or drop pictures, and they go with the prompt: small
  thumbnails above it, each with a × to leave it out. Sent pictures stay in your
  message as thumbnails (a click opens one whole), also in sessions shown again;
  Shed keeps a copy in `~/.local/state/shed/ai-pictures` (deleted after 60 days
  unseen; showing the session again brings it back), and a picture missing from
  there says so instead. Screenshots and other pictures Claude reads show
  the same way under the step that read them. **Attach** (the paperclip below
  the prompt) picks files to go with the message (**Attach a Folder…** in the
  **⋯** menu, a folder); files copied in a file manager and pasted with Ctrl+V
  go too, as do dropped ones. Pictures go as pictures; other files (PDFs,
  documents, code) and folders show by name (the path on hover, a × to leave
  one out) and go as their paths, for Claude to read with its own tools. In a project tab, **Ctrl+Shift+A** sends the editor's selection (with
  its file and lines) or the file to the AI tab; **Send to AI** in the tree's menu
  sends a file or folder.
- **Files Claude names** (`src/main.rs`, `src/main.rs:42`, a path from its
  folder, the bench's projects or an absolute one, or just a file's name when one
  file of the bench's projects has it) are links when they exist: underlined in
  the bench's colour, the hand and a light ground under the mouse; a click opens
  the file in the project tab that holds it, at that line (a project tab opens
  for its project if none does). Code Claude quotes (`like this`) is set on a
  faint ground in the text's colour, so only links are coloured. Tool lines that read or change
  a file have **Open** for the same.
- **Times**: under each of your messages and over each response, in small text,
  when it was written and how long ago (`14:32 · 5 min ago`; another day with the
  date). Every part of Claude's answer, each step and each notice ("Done in
  12 s") has its own time too, shown when the mouse is over it, at its right
  (`14:32 · 3 min ago` within the hour, `14:32` after, with the date another
  day), so long answers with steps between say when each part came without
  cluttering the conversation. Sessions opened again keep their times, from
  Claude Code's record. In the web app the same shows on hover (on a phone's
  browser, beside Copy); in the Android app, tap a part of an answer or a
  notice to see when.
- **The conversation** streams in: answers drawn from their Markdown (headings,
  lists, tables, links, code blocks coloured by language), each tool Claude uses on
  one line (click it for the command, the change as a diff, and what came back,
  each in a block to select in or copy whole; hovering the line shows **Copy**
  for the whole command), thinking folded away. An opened step closes from its
  line, or from **▴ Collapse** at its end; **Collapse All Steps** in the
  right-click menu closes them all. A long conversation opens at its last 150
  entries; scrolling to the top brings in the next ones (or **Show Earlier**,
  **Show All**), and searching, the prompt list and the block jumps bring in what
  they need.
- **Sub-agents**: when Claude hands work to an agent of its own, its line
  says how it is doing as it goes: turning while it runs, with how long, what
  it is doing now and how many tool calls it has made ("Agent: Check every link
  in the guides · running 4 min · $ curl … · 4 tool calls"), then done (and in
  how long), failed or stopped. Opened, it shows the prompt Claude gave it, its
  steps (each tool call a line that opens to what it did and what came back,
  what it said in between) and its report. An agent's own messages never show
  as yours or Claude's. Agents and commands Claude leaves running **in the
  background** say so; they keep going while you write, and a note in the
  conversation says when one finishes ("Agent “Check every link…” finished",
  "Background command "Build the docs site" completed"). Sessions opened again
  show their agents' steps too (Claude Code keeps them beside the session).
  Agents stand out with their own icon and a line in the tab's colour; opened,
  their prompt stays folded (**Its prompt**) until clicked.
- **Background work above the prompt**: everything Claude started that goes on
  beside the conversation has a line just above the prompt, whatever you
  scrolled to, in the order it started: sub-agents (how long, how many tool
  calls, their latest step), commands left running in the background (how
  long, and the last line they printed, read from their output as they go),
  watches (how long, when they end, and what they last saw), wake-ups and
  scheduled jobs (counting down: "wakes up in 18 min", "scheduled, every
  minute"). An agent, command or watch that ended stays a minute, marked done,
  failed or stopped. Click a line to see where it started in the conversation
  (opened). Nothing shows when nothing goes on.
- **Waiting on background work**: when Claude's turn is over but something it
  started still goes on (or a wake-up is to come), the line under the prompt
  says so ("Idle · waiting on 2 background tasks"), and the tab shows an
  hourglass with the number, in the tab bar and on its card in Shed. When the
  work tells Claude something, Claude goes on by itself; no notification comes
  until that turn is over ("Claude finished").
- **Agent reports**: an agent that hands its report back as a message (rather
  than as its result) gets a note of its own, folded: "Agent report from “Count
  the guides' words”: Word count"; click it for the whole report, and **▴
  Collapse** at its end closes it. The report is the agent's too ("Its report",
  when opened). It never shows as your message. A long message of yours shows
  its start, with **Show all** to open it.

  ![Work Claude left going on above the prompt: a sub-agent, a build with its last line of output, a watch and a wake-up; the tab waits on all four](images/ai-agents.png)

- **Claude Code's notes**: what Claude Code adds to a conversation shows as a
  note of its own, never as if you had typed it: a background task finishing,
  a watch seeing something, a wake-up firing, a command run in Claude Code's
  own interface and its output (`/compact`, `! git status`), the summary left
  when a long conversation was compacted, context a hook added. A note with
  more to it opens with a click. Its internal reminders are left out.
- **Wake-ups, scheduled jobs and watches**: Claude can set itself to come back
  later (a wake-up, a scheduled job, maybe repeating) or watch a command's
  output. What is waiting shows above the prompt with the rest of the
  background work ("read the link check's report · wakes up in 18 min", "… ·
  scheduled, every minute", "the log · running 2 min, ends in 28 min"),
  counting down; the step that set it says when it fires. When it
  fires, Claude goes on by itself: a note says why, and the tab shows Claude
  working (a message you send meanwhile waits its turn). They belong to the
  tab's running Claude Code: closing the tab or its bench, changing the tab's
  folders or effort, or stopping Shed's keeper cancels them, and a note says
  so.
- **Going back**: hover one of your messages for **Edit**, **Send Again** and
  **Copy** (also in its right-click menu). **Edit** puts it in the prompt field;
  sending it goes back to that message: the messages after it go, the files
  Claude changed since then are put back as they were, and the edited message
  gets a new answer. **Send Again** does the same with the message as it was (for
  the last message at once; for an earlier one Shed asks first). Esc cancels an
  edit. The earlier conversation is kept as its own session in the list.
  **Revert…** (in red, also **Revert to Here…** in the right-click menu) goes
  back to before a message without sending anything: that message and
  everything after it leave the conversation, and Claude goes on from there
  with what you send next. Shed asks first, with **Revert, Files Too** (the
  files Claude changed since are put back) or **Revert the Conversation Only**
  (the files stay as they are); the conversation as it was stays in the list.
- **Copying**: drag over the text to select it (double-click a word, triple-click
  a paragraph, Shift+click to extend), then Ctrl+C. Part of a list item, heading,
  quote or code block copies just the characters selected; its bullet, number,
  `#`, `>` or code fences come along only when the selection starts at the start
  of its text (and, within one item, holds all of it). Each answer has a **Copy**
  button when the mouse is over it (on the last part of a response with tools in
  between, **Copy whole response** copies everything Claude said in it; also
  **Copy Response** in the right-click menu), and each code block one above it
  (the code only). Copies paste formatted where formatting is kept (mail, documents, chat;
  on Linux) and as text elsewhere; an answer's **Copy** gives its Markdown as the
  text. Right-click for **Copy as Markdown**, **Copy Message as Plain Text** and
  **Copy the Whole Conversation**. Clicking a link opens it.
- **Permission**: when Claude wants to change a file or run a command that needs
  your say, a card shows what and how, with **Allow**, **Allow for This Session**
  and **Deny**; the tab's icon shows it is waiting. **Stop** (or Escape at the
  prompt) interrupts.
- **Questions**: when Claude asks you something (to choose between ways to go),
  it shows as a card: each question with its options to click (a dot when one
  answer is wanted, a box when several may be), a description under each, and
  the one Claude recommends marked. **Other** lets you write your own answer
  (Enter sends). **Send Answers** sends them; with a single question, clicking an
  option is the answer. **Skip** declines. Afterwards the card shows what you
  answered.
- **Below the prompt**: while Claude works, three dots take turns beside what it
  is doing (the tool running, thinking, writing) and for how long. Then the model
  (the default one by name: "Opus 5.5 (default)"), its effort ("high effort";
  click for the efforts the model offers; while the model's context is smaller
  than 1M tokens, the same menu has **Context: 1M tokens**, Claude Code's
  `[1m]` model, "· 1M" after its name), the mode (new AI tabs start in
  **Auto**), and
  the eye, which makes files Claude edits open in their project tab as it goes,
  and the globe, which connects the tab to your browser (below).
  The modes: **Ask Before Edits**; **Accept Edits** (file changes go through,
  commands still ask); **Auto** (Claude Code's safety check approves routine
  actions and stops risky ones); **Read Only (Plan)** (looks and plans, changes
  nothing); and **Full Auto…** (everything without asking, shown in red; Shed
  asks first). The **⋯** menu finds text in the
  conversation (also Ctrl+F), inserts a file's text into the prompt (for long
  prompts kept on disk), and saves the prompt or the whole conversation as a file.
- **The browser**: the globe below the prompt (or **Connect to the Browser** in
  the **⋯** menu) lets this tab's Claude use your Chrome or Brave through the
  [Claude in Chrome](https://claude.com/chrome) extension: open pages, click,
  fill forms, read what is on them, take screenshots. One AI tab at a time is
  connected: connecting another lets go of the first. It takes effect at once,
  even while Claude is working. A connected tab says so above its prompt (and in
  which browsers the extension is), with **Disconnect**, and its icon is a globe
  on the tab bar and in Shed. In the browser, Claude works in a tab group of its
  own. Steps read as "Browser: open https://…", "Browser: click". Needs the
  extension installed and signed in, and the browser open; when no Chrome or
  Brave here has it, the strip says how to get it. Only you connect it, and
  never for long: after an hour (`[ai] browser_minutes`; the strip says until
  when), and whenever Shed restarts or the bench closes, the tab lets go, and
  you connect it again if you still want it.
- **After a turn**, the files it changed are listed above the prompt: click one to
  see its diff in its project tab, ready to stage or throw away. When Claude keeps
  a task list, it shows there too.
- **Conversation | Review**, under the session's title, switches between the
  conversation and its review; **Review** counts the changes there are to
  review (read again when a turn ends). **Review…** beside the files a turn
  changed, **Review Changes** in the **⋯** menu and Ctrl+Shift+R open it too
  (Ctrl+Shift+R again, Escape, or **Conversation** go back).
- **Review** shows, in place of the conversation, what changed in the
  repositories the tab works in during **This turn** (since the last message
  you sent, or since Claude last began a turn by itself: a wake-up, background
  work finishing) or **This session** (since its first message). As each turn
  begins, Shed takes a snapshot of those repositories (and of any the session
  already changed files in): every file, staged or not, untracked ones too
  (ignored ones are not). The review compares each file with how it was then:
  one diff per file, from the start of the turn (or session) to now, marked
  by how far it has gone since (not staged, staged, committed, pushed). So
  **This turn** and **This session** really differ: what an earlier turn did
  is only in the session's. Commits made since are listed, but their files
  show once, as they are now.
  Files that changed that none of the session's edits touched (another
  session's, yours, a tool's) are set apart under each repository in a group
  **Changed meanwhile, not by this session**, closed until you open it and not
  counted with the rest. When the session ran shell commands in that turn or
  session, the group is **Changed meanwhile, maybe by a command** instead: what
  a command changes cannot be told from its text.
  Repositories elsewhere are in the review only where the session edited
  files, each under its name marked **outside this tab's folders** (**outside
  the fence** when the tab is fenced); a
  repository it only went into (`cd`, `git -C`) is not listed. Where there is
  no snapshot from the start (a repository it first edited during the turn),
  only the files it edited are listed there. Files it changed outside any Git
  repository are listed by folder, marked **not in a Git repository**, and
  shown as they are now (there is no earlier version to compare with).
  Turns from before Shed took snapshots, and ones whose snapshot could not be
  taken (too long: over 5 seconds; more than 10 000 untracked files or 500 MB
  of them; untracked files over 50 MB are left out of it) list only the files
  Claude edited itself, plus the commits since, and a note above the list
  says so ("Older turn: only files Claude edited itself are shown"). A
  snapshot is kept in the repository as Git objects nothing refers to, so
  `git gc` may drop it after a couple of weeks; the review then says so too.
  Taking one never touches your index, branches or settings, and never holds
  up the message.
  Each repository (and each folder of files outside Git) is a row of its
  own at the top of its part of the list, even when there is only one: its
  name, where it is, an **outside** or **not in Git** mark (hover for more),
  the lines added and removed, and how many of its changes are viewed
  ("☑ 1/3"). Click it to close it, hiding its changes, and again to open
  it: a repository that has nothing to do with what you are reviewing gets
  out of the way. **Collapse All** above the list closes every repository,
  **Expand All** opens them and every folder. Right-click a repository's row
  for **Collapse Others**, **Mark All Viewed** (or **Mark All Not Viewed**),
  **Copy Path** and **Open in Project Tab** (its folder in the bench's
  project tab that holds it; one opens when none does). What is closed is
  kept with the tab and saved with the bench, as the review is read again
  and reopened. With the cursor on a repository's row, the diff's place
  shows its numbers and those actions.
  Each change is marked by how far it went, with what fits it:

  | Marked | What you can do |
  | --- | --- |
  | **Not staged** | Stage or discard it, whole or hunk by hunk (by hunk when its diff is against what is staged: not when it was staged or committed since the start) |
  | **Staged** | Unstage it, whole or by hunk (likewise); **Commit Staged** with a message, below |
  | **Committed** (not pushed), with its commit | **Undo (back to staged)**: the commit, and any after it, comes out and its changes stay staged, to change and commit again; **Amend with Staged** puts what is staged into the last commit |
  | **Pushed**, with its commit | **Revert…**: its opposite is staged, to adjust and commit as a new commit (pushed history is never rewritten) |

  The files and diffs look and work as in a project tab's Changes: the status
  letter in its colour, the folder button for files by folder (the same
  `[git] tree` setting), and **Side by Side** (or S) for the diff, with line
  numbers; pictures as their two versions side by side. **Go to File** opens
  the file in its project tab and shows it in that tab's **Files**. **Push…** sends the commits not pushed yet, after showing where and which.
  **Explain** (or E) asks what changed in the selected file and why, **Explain
  All** (Shift+E) for every change: a copy of the session, which knows the
  conversation, answers in a few sentences per change, shown as **Why** above
  its diff. The session itself never sees the question or the answer, so its
  context does not grow: the copy is a fork Claude Code does not save, and it
  cannot change anything. It uses the session's model and counts toward your
  usage like a prompt. Explanations are kept with the tab; one of an earlier
  version of a change says so.
  **Ask…** (or A) beside Explain opens a conversation on the side about the
  selected file's changes, beside its diff; **Ask About All…** (Shift+A) one
  about all the changes. Type a question and press Enter: a copy of the
  session answers, given the changes' diffs (and the files, which it may
  read), the answer streaming in. Follow-up questions keep the thread: each
  goes with the questions and answers before it. As with Explain, the copy
  is read-only and not saved, uses the session's model and counts toward
  your usage, and the session itself never sees any of it, so it does not
  break the flow of the conversation. Each file's thread (kept by file, so
  it follows the file from not staged to committed) and the one about all
  are kept with the tab and saved with the bench; the trash button clears
  one (it asks first), the close button only hides it.
  Each change has a **Viewed** box (Space); the header counts them ("2 of 5
  viewed", the session's own changes), and a change that differs since it was
  viewed is not viewed any more. ↑ and ↓ (or K and J) go through the list's repositories, folders and
  changes, past what is closed; on a repository's or folder's row, Enter or
  Space closes or opens it, ← closes it and → opens it (or goes into it);
  ← on a change goes up to its folder or repository. A change hidden by
  closing what holds it is never left selected: the cursor goes to that
  row. N goes to the next change shown not viewed, E / Shift+E explain, A / Shift+A ask, S side by side, Escape
  back to the conversation. Viewed marks are kept with the tab. Without a
  snapshot, where the branch was when the turn or session began comes from
  Git's own record (the reflog); further back than it goes, commits are not
  shown.

  ![Reviewing a turn: a change not staged on top of its commit, what changed meanwhile set apart, and a repository outside the tab's folders](images/review.png)
- **Notifications**: when Claude finishes, needs your answer, or was stopped
  at your spending limit (saying why) while you are not looking at its tab,
  the desktop says so. Clicking the notification (or its
  **Open**) brings the bench's window forward at that tab, opening the window if
  the bench was hidden. (On macOS the notification says it, but a click does not
  reach Shed.)
- **Above**: the session's title. Your usage limits for the 5-hour window and
  the week are on the bench's tab bar, as small bars (green, amber from 70 %,
  red from 90 %; the last ones Claude Code reported, kept across restarts until
  they reset, the tooltip saying how long ago when it was a while), each with its
  name and how much is used above it and the time left until it resets written
  small beneath (`2h 14m left`; hover for more).
  A thin line on each bar marks where a steady pace through the window would be
  now: past it, you are using it faster than that; when at that pace the limit
  would come before the reset, the time left turns amber and the tooltip says
  when (otherwise, how much you would have used by the reset). Beside the
  title: what the session has cost, and how full its
  context is ("84k / 1M context": used, and the window Claude Code reports for
  the model). **Also works in** lists the bench's other projects: click one to
  let Claude read and change it too.
- **Spending stop**: the chip below the prompt ("No stop", "Stops at 5h 80 %
  · week's pace") sets when Claude stops by itself to keep within your usage
  limits: **5 hours: stop at** a percentage of the 5-hour window (off, 50, 70,
  80, 90 or 95 %), **Week: stop at** one of the week's, and **Ahead of a
  steady pace** (off, the 5-hour window, the week, or either): usage past
  where a steady pace through the window would be now, the thin line on the
  usage bars (used 40 % with a third of the window gone, say; not in a
  window's first 2 %, too early to tell). A tab follows `[ai] stop_5h`,
  `stop_week` and `stop_pace` in shed.toml (off unless set) until you choose
  its own; **Use shed.toml's** goes back to those. Once usage gets there while
  Claude works, Shed stops the turn as **Stop** does, says so in the
  conversation ("Stopped: 5-hour usage reached 82 % (your limit: 80 %)") and
  notifies you, on the phone too ("Claude stopped: …"). As the stop starts to
  hold (and when it stops a turn), it also stops the **background agents**
  Claude left working, since they spend too, between turns as well, and the
  notice names them ("… Also stopped 2 background agents: “find where tabs are
  counted”, “check CI”."; one that would not stop is named too, "Could not
  stop …"). Background commands and watches are not stopped: they do not
  spend, and a dev server keeps running. A stopped agent cannot carry on where
  it was: when started again it starts over, and what it had not handed back
  is lost. The tab keeps the stopped agents (their descriptions, kinds and
  what they were asked; across a restart or the bench closing too), and once
  the stop lets go Shed sends Claude one message of its own, before any
  queued ones, listing them ("Shed stopped these background agents when your
  spending limit was reached: 1. find where tabs are counted (Explore) — …
  The limit has let go. Start again those still needed, and carry on."). It
  shows in the conversation as a note sent by Shed, not as your words. **Send
  Anyway** while it holds does not send it; only the stop letting go does.
  **Resume stopped agents when the limit lets go** in the chip's menu (on by
  default; shed.toml's `[ai] stop_resume_agents`) turns that off: then a strip
  above the prompt lists them once it lets go, with **Resume Agents** (sends
  that message) and **Dismiss**. While usage stays past the stop, a strip
  above the prompt says so: queued messages wait, a wake-up or background
  work that would have Claude go on by itself is stopped at once (with a note
  saying so; send a message to go on), and sending asks first: **Send
  Anyway** lets that message go, its turn not stopped for the limit (queued
  ones still wait). Once usage is back under (a window resets, the pace
  catches up) or you raise or turn off the stop, things go on as usual and
  queued messages go. The check is only as fresh as Claude Code's reports
  of usage, which come with each request to the model (several times a
  turn) and are checked again every 20 seconds, so a stop may land a little
  past the limit. The web and Android apps have the same in the tab's
  settings (**Stop when**), the strip, and **Send Anyway** when sending while
  it holds.
- **The fence**: AI tabs are **fenced** unless you say otherwise (shed.toml's
  `[ai] fence = true`). Fenced, Claude Code reads and changes files only in
  the tab's folder and its **Also works in** folders, plus what builds and
  tools need; the rest of your home folder, your other projects included, is
  hidden from it, both from its own file tools (Read, Write, Edit, …) and from
  its shell commands. In detail:
  - **Read and write**: the tab's folders; temporary folders (`/tmp`, and
    `$TMPDIR` on macOS); caches and toolchains: `~/.cache`, `~/.cargo`,
    `~/.rustup`, `~/.npm`, `~/.nvm`, `~/.yarn`, `~/.pnpm-store`,
    `~/.local/share/pnpm`, `~/.bun`, `~/.deno`, `~/.gradle`, `~/.m2`,
    `~/.ivy2`, `~/.sbt`, `~/.android`, `~/.nuget`, `~/.pub-cache`,
    `~/go/pkg`, `~/Library/Caches` (macOS); and more with `[ai]
    fence_write_also = ["~/.stack", …]`.
  - **Read only**: `~/.local/bin`, `~/.local/lib`, `~/bin`, `~/go/bin`,
    `~/.pyenv`, `~/.rbenv`, `~/.sdkman`, `~/.jdks`, `~/.dotnet`,
    `~/.gitconfig`, `~/.config/git`, and more with `[ai] fence_read_also`;
    everything outside your home folder (`/usr`, `/etc`, `/opt`, …) can be
    read, not changed. Of Claude Code's own folder (`~/.claude`) its file tools
    see only this project's session folder (its memory, long tool outputs),
    plans, to-do lists, skills, plugins, agents, commands and your
    `CLAUDE.md`, never other projects' sessions nor your login.
  - **Shell commands** run in Claude Code's sandbox (bubblewrap on Linux,
    which also needs `socat`: `sudo apt install bubblewrap socat`;
    `sandbox-exec` on macOS, built in), with the same folders; a command
    cannot leave the sandbox, and sandboxed commands run without asking, so
    **Auto** keeps going. Where the sandbox cannot run, the chip says
    **Fenced · files** (amber): Claude's file tools are still fenced, and
    Shed refuses commands that name files outside it (`cat ~/other/x`,
    `cd ../other`), following `cd` within a command (`cd web && cat
    ../README.md` stays inside) and leaving alone what is only text (a commit
    message, a search pattern, a file's content). The refusal says which
    part of the command it is about. It cannot see everything a command does:
    install bubblewrap and socat to fence commands too.
  - **Network**: unchanged for Claude's own web tools. Sandboxed commands
    reach package registries and code hosts without asking (crates.io,
    npm, PyPI, Maven, Gradle, Go, RubyGems, NuGet, GitHub, GitLab,
    Bitbucket; more with `[ai] fence_domains = ["*.example.com"]`); another
    host goes through Claude Code's permission flow (in **Auto** its safety
    check decides; otherwise you are asked). Keys in `~/.ssh` stay hidden,
    so `git push` over ssh from a fenced tab fails: push yourself.
  - Changing Claude Code's own settings in a project (`.claude/settings.json`,
    `settings.local.json`, `.mcp.json`) asks you first, since it could widen
    the fence.
  - Claude is told it is fenced, and where, when it starts, and to ask you
    for access when it needs more.

  **Grant Access…** (the fence chip's menu below the prompt, or the **⋯**
  menu) opens a form above the prompt: **Choose Folders…** (or **Whole Home
  Folder**), **Read only** or **Read & write**, and for how long: **15 min**,
  **1 hour**, **4 hours**, **This conversation** (until the tab shows
  another conversation, or closes), or **Until I take it back**. **Grant**
  gives it: Claude's file tools may use it at once; its shell commands once
  Claude Code starts again with it, which Shed does between turns (at once
  when Claude is idle; nothing is lost, the conversation goes on). A notice
  in the conversation says so ("Access granted: Claude may read
  ~/Work/other until 15:30"), and Claude is told with your next message. A
  strip above the prompt lists what is granted, with the time left and
  **Take Back**. When the time is up, or you take it back, the file tools
  lose it at once and Claude Code starts again without it at the end of the
  turn; taking back **write** access while Claude works stops the turn (as
  Stop does), since its commands could still change files there until then
  ("Stopped: write access was taken back…"). Up to 8 grants at a time.
  Grants are never saved: a restart of Shed (or of its keeper) takes them all
  back.
  **Turn the Fence Off…** in the chip's menu (it asks first) lets Claude go
  anywhere you can again; the chip then says **Not fenced**, dim, and **Fence
  It** (or **As shed.toml Says**) puts it back. The setting is saved with the
  bench; **Full Auto** is a separate thing (no permission prompts at all) and
  keeps its own warning. In the review, a repository changed outside the
  tab's folders while it is fenced is marked **outside the fence** (in red):
  through access you granted, or something got past the fence.
  The web and Android apps have the fence in the tab's settings (**Fence**:
  the switch, the grants with **Take Back**, and **Grant Access…** with a
  folder typed or picked), the grants above the prompt, and the review's
  mark; `shed tui` shows the grants and turns the fence on and off
  (**Fence…** in the tab menu). On macOS the sandbox is Apple's
  `sandbox-exec`, always there.
  To check the fence against the Claude Code you have, see
  `tools/fence-check.sh` (in [Development](development.md)).

Claude Code runs in the keeper, like a terminal's programs: hiding the bench or
closing its window does not stop it. Closing the tab or the bench does; the
session stays, and opens again with the tab.

## Remote tabs

A **remote tab** is a shell on a server that keeps running when the bench closes,
and comes back, screen and scrollback and all, when it opens again. It is marked
with a server icon.

Open one with **New Remote Tab** in the new-tab button's menu or the bench's menu:
pick a host, then **New Shell**, or **Other Host…** and type it as ssh takes it
(`user@host`). Or run `shed remote new HOST` in a terminal of the bench. The hosts
offered are first those remote tabs used, in any bench (open or closed), the
latest first (with a clock icon), then those in your `~/.ssh/config` (and the
files it includes). Hosts only for Git are left out: entries with `User git`, and
GitHub, GitLab, Bitbucket, Codeberg, sourcehut and Azure DevOps, unless a remote
tab used one. `shed tui` names the same hosts when it asks for one.

The first time, Shed copies its keeper (`shedd`) to `~/.local/bin` on the server
over ssh (again only when Shed changes); nothing else is installed and no root is
needed. The server's keeper holds the shell; the tab shows it over ssh. So:

- **Closing or hiding the bench** keeps the shell and whatever runs in it. Opening
  the bench joins it again.
- **A dropped connection** (network, sleep) is noticed within about 15 seconds;
  the tab says "Connection to HOST lost; joining again…" and joins at once. When
  joining fails it says why and tries again after 3 s, then 6 s, up to every 30 s,
  until it works or you press Ctrl+C.
- **Reconnect**, in a remote tab's menu (on the tab bar, or its card on the
  pegboard), drops the connection and joins again right away ("Reconnecting to
  HOST…"), for when the tab looks stuck. The shell on the server is the same, with
  everything in it. Other remote tabs to that server share the connection, so they
  join again too. After Ctrl+C stopped the joining, Reconnect starts it again.
  The web app, the Android app and `shed tui` (`C-b m`) offer it too.
- **A server restart** stops the shell, but its keeper saved it: the next time the
  tab connects, a new shell starts in the same folder, under the old scrollback.
- **Closing the tab** asks: **Close Here** (the default) only lets go of the shell,
  which keeps running on the server; **End the Shell** stops it, and what runs in
  it, for every PC.

### The same shell from several PCs

The shells live on the server, not in a bench, so any PC with Shed can join them,
like tmux sessions. A host's entry under **New Remote Tab** lists the shells the
server keeps besides **New Shell**: their folder, the program in front, and how
many PCs show them now (or *saved*, after a server restart). Pick one and it opens
as a tab of this bench, screen and scrollback and all; each PC keeps it in
whichever bench and tab it likes. From a terminal: `shed remote list HOST`, then
`shed remote new HOST --join ID`.

Every PC joined to a shell sees everything in it, and any of them can type. The
shell takes the size of the PC that typed last (or resized its window last).
Listing asks the server over ssh without a password, so it needs a key, or a
remote tab to that host already open on this PC (its connection is reused).

### History

Commands typed in a remote tab are kept on the server, in its own logbook,
whichever PC typed them, and not in this PC's. Ctrl+R in a remote tab searches the
server's history (a copy is fetched over ssh when it opens; *this tab* is the
shell, *all* is everything run on that server through Shed).

Passwords and 2FA prompts appear in the tab, since ssh runs there; the steps share
one connection, so you are asked once.

Servers must run Linux. The `shedd` copied is the one beside `shed`, which needs
a C library at least as new as this machine's (and the same architecture); for
older servers, other architectures, or when Shed runs on a Mac, put a static
build beside `shed` as `shedd-x86_64-static` or `shedd-aarch64-static` (see
[Development](development.md#remote-tabs)) and Shed copies that instead.

## Opening, hiding, closing

**Hiding** a bench closes its window and nothing else. Its programs keep running,
and opening it again shows every pane exactly as it is: the screen, the scrollback,
even a full-screen editor mid-edit. Hide a bench from its name's menu, with
Ctrl+Shift+H, or from Shed.

**Closing** a bench saves it, then stops what runs in it: each pane gets Ctrl+C (and
SIGTERM if that is not enough), then, if its startup ran since it opened, its
teardown commands run at the prompt, one by one (a teardown undoes a startup). Closing a bench's window asks whether to close the bench or only hide it.
Close a bench from Shed, from its name's menu, or with Ctrl+Shift+Q; that dialog
also offers to delete it.

Windows open as you left them: the same size and place, maximized or full screen,
and each tab at its zoom, whether the bench was hidden, closed, or Shed itself was
closed. The Shed window keeps its place too. (On Wayland the desktop decides where a
window goes; its size and state are still kept.)

**Opening** a closed bench rebuilds it: every tab and split, every pane in its
folder with its old scrollback dimmed above the prompt under a "restored" line;
project tabs with the files they had open (and unsaved edits kept aside); AI tabs
on their session, with their drafts, queued messages and unsent prompt; remote
tabs joined to their shells on the server. That is all, by default: nothing runs, which is safer now that benches hold
projects and AI sessions. **Run Startup** (the ▷ icon on the tab bar, shown when
the bench has a startup that has not run) starts it whenever you like, without
reopening; **Run Teardown** (the ■ icon, shown once it ran) stops what runs and runs the teardown, the
bench staying open. Both are in the bench's menu too.

Opened with its startup (**Open and Run Startup**, `shed load NAME --start`, or
always with `start_on_open = true`), then, for each pane:

- If it has **startup commands**, they run one after another, each at its prompt.
- If not, what was running when it was saved comes back according to the **rack**:
  editors, watchers and dev servers on the rack restart by themselves; anything
  else is typed at the prompt and waits for Enter; commands on the never list (`rm`,
  `git push`, `sudo`) are left out. A tab with a command waiting shows a small
  return-arrow icon.

Benches save themselves every minute, within a second of a change to their setup,
aliases or name, and when you log out or shut down. If Shed or the machine stops
unexpectedly, at most the last minute is lost.

**Deleting** a bench stops it if it runs and removes its saved file and its
launcher.

**Taskbar and dock.** Every bench writes a launcher for itself, so it shows as its
own app with its own icon, a terminal window on a workbench in the bench's colour. Pin it to your dock:
clicking it opens that bench (and Shed, if it is not running). Renaming the bench
keeps the pin working. Another workspace's benches, shown in Shed's window,
get launchers too (see [Other workspaces in this window](#other-workspaces-in-this-window)).

**Marks on the icons.** A bench window's icon carries two small marks, kept
quiet on purpose:

- a **mint dot** with a dark ring in the top right corner while something in
  the bench is at work: Claude in an AI tab (a turn, or work it started in the
  background: agents, background commands, watches; not while it waits for
  you), a terminal pane's AI prompt asking, or a command that has run for
  more than 3 seconds (short ones never show; editors, pagers, shells, ssh,
  tmux, top and the like do not count, since they wait on you). It goes once
  the work has stopped for 1.5 s, so the gaps between turns or commands do not
  flicker it.
- a **parked** bench that is open has its colours muted and a dim pause sign
  in the bottom left corner: it draws less attention than the others, not more.

Both can show at once; neither covers the badge. The icon only changes when a
mark does, and nothing in the windows redraws for it.

![Bench icons: plain, at work, parked, both; in three colours (the last with a badge), at 64 and 24 pixels, on dark and light](images/icon-marks.png)

Turn them off with **Marks on taskbar icons** in Settings
(`[desktop] icon_marks = false`). The marks are on the window's icon (X11's
`_NET_WM_ICON`), which window lists show for a window; some panels show the
pinned launcher's icon for an open window instead (Cinnamon's grouped window
list, GNOME's dash), and on Wayland the dock goes by the launcher's icon too.
For those there is an experiment, **Marks on launchers too**
(`[desktop] icon_marks_launchers = true`, Linux): a running bench's launcher
gets the marked icon as well (as a file of its own, which the launcher then
points at, since panels keep icons by file; the plain one comes back when the
bench closes or Shed quits), written at most every 10 seconds per bench, so the
panel is not asked to reload its apps more often; and docks that show counts
on icons (Ubuntu Dock, Dash to Dock, KDE's task manager, Plank: Unity's
launcher API) get the number of things at work in the bench. Whether a panel
picks the new icon up while the window is open depends on the panel. macOS
has one Dock icon for Shed and no marks.

### Pinned benches kept by Shed

Optional, on Cinnamon and GNOME: **This PC ▾ → Sync Pinned Benches** (or
**Sync pinned benches** in Settings; `[desktop] sync_pinned_benches = true`)
lets Shed keep the panel's bench launchers itself, so you do not pin and
unpin them by hand. While it is on, the panel's pinned benches are exactly:

- every **active** bench, open or closed, in the order of the Shed window (drag
  a bench there, or **Move Up**/**Move Down**, and its pin moves too);
- and each **parked** bench while it runs (open or hidden), in its place among
  them; it goes again once it closes.

While a [suite](#suites) is current, the pins follow it instead: the suite's
benches in the suite's order (parked ones too: they are in it on purpose),
then every other bench that runs, in the Shed window's order. With **All
Benches**, it is as above.

No other bench of Shed's stays pinned. Your other pins, and Shed's own
launcher, keep their places: Shed's bench pins go where the first of them was
(with none pinned yet, right after Shed's own launcher, else at the end). Shed
syncs as it starts, as it shows a workspace, and when benches are made,
deleted, reordered, parked or unparked, or a parked bench opens or closes,
after things settle for a moment (0.7 s), and only writes the panel when the
pins differ. **Sync Pins Now** in the same menu puts them back at once.
A bench you unpin by hand comes back at the next sync (as Shed starts, at
**Sync Pins Now**, or when the benches to pin change): to drop it from the
panel, park it. Each bench gets its launcher written before it is pinned,
closed ones too. On Cinnamon it changes the window list's pins (the window
lists that have one of Shed's pins, or every one the first time) and asks
Cinnamon to reload that applet, so the window list redraws for a moment; on
GNOME it changes the dash's favourites. Before the first change Shed copies
the panel's settings to `~/.local/state/shed/panel-backup/` (see [The taskbar
follows the workspace](#other-workspaces-in-this-window) to put them back).
Turning the option off leaves the pins as they are, for you to change again.
On other desktops the item is greyed out; macOS does not offer it (a Mac app
has one Dock icon).

## Suites

A **suite** is a named list of benches that work together: the benches of a
product, of a client, of what you do on Fridays. A bench can be in several
suites, open or closed. **Switching** to a suite sets your desk up for it in
one go:

- benches running now that are **not in the suite close**, as closing a
  bench does: each is saved, the programs running in it stop and its
  teardown runs;
- the suite's **closed benches open**, as opening a closed bench does
  (quietly, unless **Run startup when a bench opens** is on), parked ones
  too: you put them in the suite on purpose;
- its **hidden** benches get their windows;
- benches in the suite that run already **stay as they are**: nothing in
  them stops or starts again.

The Shed window then comes forward, its switcher naming the suite. When the
switch closes benches, Shed asks first and names them ("Close 3 benches:
api, web and docs"); **Ask before switching suites** in Settings
(`confirm_suite_switch = false` under `[pegboard]`) turns that off.
**All Benches**, in the same menu, leaves the suite without closing anything.

**The switcher**, left of the Shed window's filter (Ctrl+Alt+S brings Shed
forward with it open), lists the suites, the current one checked, then **All
Benches**, **New Suite…** and **Edit Suites…**. Its benches are listed in the
tooltip of each.

**A bench's menu** (**⋯** or right-click) has **Suites ▸**: a line per suite,
checked for those the bench is in; choose one to add the bench to it or take
it out. **New Suite with This Bench…** makes a suite with it.

**Edit Suites…** opens a panel on the right: **+ new suite**; per suite its
name (click to rename), **current** on the current one, arrows to move it up
or down, and the bin to delete it (it asks; its benches stay); under it its
benches with their state, arrows to put them in order (the order pins
follow) and × to take one out, and **+ add bench**.

**This suite only**, the toggle beside the list's other filters while a suite
is current, lists only the suite's benches and those running outside it.

Renaming a bench renames it in its suites; deleting a bench takes it out of
them. The current suite is remembered (with `auto_restore`, Shed reopens
what was running and keeps the suite current), and with **Sync Pinned
Benches** the panel's pins follow it (see
[Pinned benches kept by Shed](#pinned-benches-kept-by-shed)).

From a terminal:

```sh
shed suite list                       # the suites, the current one marked *
shed suite new web api frontend docs  # a suite with these benches, in this order
shed suite add web infra              # more benches, at its end
shed suite remove web docs            # out of it (the bench stays)
shed suite switch web                 # asks before closing benches; --yes does not
shed suite switch --all               # no suite: nothing closes
shed suite rename web product
shed suite delete product
```

`shed list` shows each bench's suites. Suites are kept in `suites.toml` in
Shed's data folder, the current one in `session.toml`. `shed tui` switches
with **S** in its bench list, the web app and the Android app from their
workspace screen.

## Setup: startup, teardown and aliases

The Setup panel (the rack button, Ctrl+Shift+S, or **Setup…** in a tab's menu)
shows how a tab's panes start and stop, and lets you change it:

![The Setup panel](images/setup.png)

For each pane:

- **Start in**: the folder the pane opens in. Empty: where it was last.
- **Startup**: commands run in order when the bench opens, instead of what was
  running when it was saved. **Wait for Enter** types them instead of running them.
  **Use running command** adds what runs in the pane now.
- **Teardown**: commands run, in order, when the bench is closed, after its running
  program has stopped. For example `docker compose down` after a `docker compose
  up -d`. Empty: closing just stops what runs.
- **Starts after**: other panes of the bench this one's startup waits for. Click a
  pane to pick it (again to drop it).
- **Ready when**: when this pane counts as ready, for the panes that start after it.
  Empty: once its startup commands have finished without an error. Or a text its
  output shows, for programs that keep running, such as `ready in` for a dev
  server or `Listening on` for a backend.

So a stack starts in order without `sleep`s: the database pane runs
`docker compose up -d`; the backend pane starts after it, runs `git pull` and
`make run`, and is ready when it prints `Listening on`; the frontend starts after
the backend. While a pane waits, a chip on it says for what (in red if that
failed), its tab shows the hourglass, and **Start Now** in its menu starts it
anyway.

Click a value to edit it, empty it (or use ×) to remove it. Changes are saved at
once and apply the next time the bench opens or closes.

**Aliases** live at four levels: **tab**, **bench**, **global** and your **shell**'s
own. A tab's shells see all of them, tab over bench over global over the shell's.
The panel lists every alias in effect with its level and what it overrides ("show
the shell's own" adds the shell's); add one as `name = command` and pick its level.
Every one can be changed or removed there, and shells pick up changes at their next
prompt, with nothing to reload.

The shell's own aliases you change in Shed go to `~/.config/shed/shell-aliases.sh`,
and the first change adds a line to `~/.bashrc` (and `~/.zshrc`, if you have one)
that sources it, so they work in every terminal, not only Shed's. Changing one
defined in `~/.bashrc` overrides it there; removing one adds an `unalias` line, so it
is gone everywhere. Other terminals see changes when they next start.

From a shell inside Shed, `shed setup` prints the same, `shed setup --edit` opens it
in your editor, and `shed alias add gs "git status"` (with `--bench`, `--global` or
`--shell`) or `shed alias rm gs` change aliases.

## History and the logbook

Every command you run in a Shed shell goes into the **logbook**, with its folder,
exit status, how long it took, and the tab and bench it ran in. Your history is then
available at three levels:

| Keys | Walks |
| --- | --- |
| Up / Down | This tab's history, as in any shell |
| Ctrl+Up / Ctrl+Down | Everything run in this bench |
| Ctrl+Shift+Up / Ctrl+Shift+Down | Everything run anywhere |

Type the start of a command first to walk only commands that start with it. While
walking the bench's or everyone's history, a small chip by the prompt shows where
you are (`bench 3/120`) and which tab a command came from.

**Ctrl+R**, at a prompt, opens the search. Type to search; Tab switches between this
tab, this bench and everything; `tag:prod` keeps only commands from tabs tagged
`prod`. Enter puts the command on the prompt, Alt+Enter runs it.

![The logbook search](images/logbook.png)

Commands typed with a leading space are not kept. `shed log` lists recent commands
from a shell (`shed log docker --scope bench`).

## Asking for a command

Start a line with `>` and say what you want, in your own words:

```
> start this project
> which process is using port 8080, and stop it
> undo my last commit but keep the changes
```

Press Enter and Shed asks an AI for the command, while a chip by the prompt says
it is asking (Escape stops it). The command it answers with is put on the prompt,
**not run**: read it, change it if needed, and press Enter to run it.

The AI runs in the pane's folder, so it can look at the project (its README,
`package.json`, `Makefile`, scripts) to answer questions like "start this
project". Along with your request it is told the shell and system, the folder,
the tab's recent commands and the text on the screen; private tabs send only the
request and the folder.

By default Shed asks [Claude Code](https://claude.com/claude-code) (`claude -p`),
with your own login. Any command that reads a request on its input and prints a
command works instead; set it under `[ai]` in [`shed.toml`](#settings-shedtoml),
or set `command = ""` to turn this off. With it off, a line starting with `>` is
an ordinary shell line again (in bash, a redirection).

## Finding, selecting, links

- **Ctrl+Shift+F** finds text in the scrollback. The newest match comes first; Enter
  goes to older ones, Shift+Enter to newer; Escape closes the bar. Matching ignores
  case unless you type a capital.

  ![Finding in the scrollback](images/find.png)

- **Selecting** text copies it to the primary selection; middle-click pastes it.
  Ctrl+Shift+C and Ctrl+Shift+V copy and paste with the clipboard. On X11,
  middle-click pastes whichever is newer: text copied in another program after
  your last selection (a page's copy button, say) is pasted rather than the
  older selection. In programs that
  use the mouse (vim, htop), hold Shift to select.
- **Alt+drag** (Option+drag on a Mac) selects a rectangle: copying it gives one
  line per row, without trailing spaces (a column of a listing, say). In
  programs that use the mouse, Shift+Alt+drag.
- **Ctrl+click** opens a link, or a file path (relative to the pane's folder).
- **Scrollbars**: whatever scrolls has one on its right edge (the AI
  conversation and sessions, the file tree, open files, Git lists and diffs,
  search results, Shed's list): drag the thumb, or press the track to bring the
  thumb there and drag on. Turning the wheel brings up **Top** and **End**
  buttons near the bottom right for a few seconds (only those that go
  somewhere); in an AI tab, **End** also follows the conversation again. In a
  terminal and an AI tab there are **Prev** and **Next** too, which go from
  command to command (the line you typed it on, Shed marks it from the shell's
  prompt marks and keeps it across reopening) or message to message (yours, and
  each response); Ctrl+Shift+↑ / ↓ do the same from the keyboard. A terminal's shows while it is scrolled back into its
  history, or under the mouse at the right edge.
- **Zoom**: Ctrl+= and Ctrl+-, Ctrl+0 to reset. Every kind of tab zooms: a
  project tab's code, file tree and lists, an AI tab's conversation and prompt.
  Each tab keeps its own zoom, also after the bench closes.

## Tags and private tabs

A **tag** is a short coloured label on a tab: `prod`, `staging`, `db`. Add one from
the tab's menu: **Add Tag** lists the tags Shed knows (on any tab, open or closed,
or set in Settings), each with its colour, and **New Tag…** takes a new one (type
`prod`, or `prod red` for a colour). From its shell:
`shed tag add prod --color red --tint`. A tag can **tint** the whole tab, which is a
useful warning on production shells.

**Settings → Tags** lists every tag with how many tabs have it. Pick a colour for
one and every tab with that tag takes it, in running and closed benches, and so do
tags added later; **Default** goes back to the tag's own colour. **Add a tag**
gives a new tag a colour before any tab has it, so it is offered when adding tags.
The colours are kept in `shed.toml`:

```toml
[tag_colors]
prod = "red"                  # red, orange, yellow, green, blue, violet, teal, grey, or #rrggbb
db = "violet"
```

Tags can also come from **rules** in `shed.toml`: for example, every tab running
`ssh` to a host with `prod` in its name gets a red `prod` tag.

A **private** tab keeps its commands to itself: they stay in its own history and
never show in the bench's or the global one. It also never leaves the machine:
the web and Android apps (see [Reaching Shed from elsewhere](#reaching-shed-from-elsewhere))
show that it is there, not what is in it.

## Colours and appearance

Each bench takes the next free colour when it is made. Pick another from its colour
dot in Shed or its name's menu: sixteen colours, or **Custom Colour…** for any
`#rrggbb` (or a colour's name).

![Bench colours](images/colours.png)

The colour shows in the bench's stripe, tabs, focused pane border, its card in Shed,
and its taskbar icon. A **badge** (one or two letters) can be drawn on the icon too,
for anyone running more benches than they can tell apart by colour (set
`icon_badges = true`).

**Light and dark.** By default Shed follows your desktop's light or dark setting
and switches with it. The switch at the top right of the Shed window sets **Auto**,
**Light** or **Dark**.

![The Shed window, light](images/shed-light.png)

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+Shift+T | New tab |
| Ctrl+Shift+W | Close pane |
| Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+PageDown, Ctrl+PageUp | Next / previous tab |
| Ctrl+1 … Ctrl+9 | Go to tab 1 … 9 |
| Ctrl+Shift+E / Ctrl+Shift+O | Split right / split down |
| Alt+arrows | Move between panes |
| F2 / Shift+F2 | Rename tab / bench (in a project tab's file tree, F2 renames the selected file) |
| Shift+F10 | The shown tab's menu ([Menus](#menus)) |
| Ctrl+Shift+S | Setup panel |
| Ctrl+Shift+M | The bench's [bookmarks](#bookmarks) |
| Ctrl+Shift+B (in a file) | Bookmark the cursor's line |
| Ctrl+Shift+Q | Close bench |
| Ctrl+Shift+H | Hide bench (it keeps running) |
| Super+Space, Ctrl+Shift+Space | Bring Shed forward |
| Super+1 … Super+9 | Raise bench window 1 … 9 |
| Ctrl+Shift+N (in Shed) | New bench |
| Ctrl+Alt+S | Bring Shed forward with the [suite](#suites) switcher open |
| Ctrl+Shift+C / Ctrl+Shift+V, Shift+Insert | Copy / paste |
| Ctrl+Shift+F | Find in scrollback |
| Ctrl+R (at a prompt) | Search the logbook |
| Up, Ctrl+Up, Ctrl+Shift+Up (at a prompt) | Walk tab / bench / all history |
| Shift+PageUp / Shift+PageDown | Scroll a page |
| Ctrl+= / Ctrl+- / Ctrl+0 | Zoom the tab in / out / reset, any kind of tab (kept with the tab, and saved) |
| Ctrl+Shift+↑ / ↓ | A terminal: to the line of the previous / next command typed; an AI tab: to the previous / next message (yours, or the response) |

In a **project tab**: Ctrl+P opens a file by name, Ctrl+Shift+F (Ctrl+F outside
the editor, Shift twice anywhere) opens the search popup, Ctrl+Shift+A sends the selection (or the file) to the AI tab, Ctrl+W closes
the file, Ctrl+Shift+V switches a Markdown file between View and Edit; in its
file tree F2 renames, Delete deletes (to the trash), Ctrl+X, Ctrl+C and Ctrl+V
cut, copy and paste files and folders; and the
editor's own keys are listed under [Project tabs](#project-tabs).
In an **AI tab**: Ctrl+Shift+R opens the review (and closes it again), Ctrl+Enter sends (or queues while Claude works), Enter breaks the line, Ctrl+Up and Ctrl+Down
go through earlier prompts, Escape stops a turn, Ctrl+F finds in the conversation,
Ctrl+Shift+F searches every conversation's text (in the sessions list).
`new_project_tab` can be bound to a key in `[keys]`, and so can `suite_1` …
`suite_9` (switch to the first … ninth suite, asking first as the switcher
does). On macOS, Cmd takes Ctrl's
place in these.

**On macOS** Cmd does what Ctrl+Shift does above, as in other Mac terminals:

| Keys | Action |
| --- | --- |
| Cmd+T / Cmd+W | New tab / close pane |
| Cmd+1 … Cmd+9, Cmd+Shift+] / Cmd+Shift+[ | Go to tab / next, previous tab |
| Cmd+D / Cmd+Shift+D | Split right / split down |
| Cmd+Option+arrows | Move between panes |
| Cmd+Shift+S / Cmd+Shift+W | Setup panel / close bench |
| Cmd+Shift+M, Cmd+Shift+B (in a file) | Bookmarks / bookmark the cursor's line |
| Cmd+Shift+H | Hide bench |
| Cmd+Shift+Space, Cmd+Option+1 … 9 | Bring Shed forward / raise bench window 1 … 9 |
| Cmd+N (in Shed) | New bench |
| Cmd+Option+S | The [suite](#suites) switcher |
| Cmd+C / Cmd+V, Cmd+F | Copy / paste, find in scrollback |
| Cmd+= / Cmd+- / Cmd+0 | Zoom |
| Cmd+↑ / ↓ | Previous / next command or message |
| Cmd+Q | Close Shed (as closing its window does) |

Ctrl+R, the history keys, F2 and Shift+F10 are the same. Option types characters, as it
does everywhere on a Mac; for shells' Alt keys (Alt+B, Alt+F) set
`option_as_alt = true` under `[macos]`.

Every key can be changed in [`shed.toml`](#settings-shedtoml).

## Shed in a terminal (shed tui)

`shed tui` shows Shed in the terminal it runs in: on a server over ssh
(`ssh -t server shed tui`), or anywhere a window cannot open. It talks to the
same keeper as the windows, so the benches, terminals and AI conversations are
the same ones, and a window and a terminal can show a bench at once. Leaving
it (`Ctrl+B d`), closing the terminal or a dropped connection ends only the
interface: everything keeps running in the keeper, and the next `shed tui`
finds it as it was. A Shed built without windows (see
[Working on Shed](development.md#a-build-without-windows)) runs it for plain
`shed`, and `shed new` and `shed load` too. For a server that keeps a
workspace of its own, see [A workspace on a server](#a-workspace-on-a-server).

It covers what a terminal can show: the benches, every kind of tab, terminal
panes and splits, AI tabs, project tabs with Git, and the logbook. Pictures
are described rather than shown; files are edited in `$EDITOR`; there are no
drag and drop, launchers or desktop notifications.

![shed tui showing an AI tab: the conversation, work Claude left going on in the background above the prompt, and the usage limits](images/tui.png)

**Benches.** The first screen lists every bench, running or closed, with its
tabs, as the Shed window does; the selected one's screen shows on the right
when there is room. Enter opens a bench (a closed one loads), `L` loads it
with its startup, `n` makes one (a name, then a folder), `r` renames, `c`
colours, `p` parks or unparks, `x` closes (saved; asks), `D` deletes (asks),
`/` filters, Esc goes back to the bench you were in. A parked bench says
"parked" beside its state; `H` hides parked benches that do not run, or lists
them again (it starts as `hide_parked` in `shed.toml` says). `S` opens the
[suites](#suites): choose one to switch to it (asking first, naming the
benches it closes), **All Benches**, or **List this suite's benches only**
(and back), which starts as `suite_only` says; the list's title line names
the current suite.

**A bench** has a tab bar on top (its name in its colour, then each tab: `▤`
project, `✻` AI, `⇄` remote; `●` an AI tab at work, `!` one waiting for you)
and a status line at the bottom: the bench, messages, whether the keeper is
there. Click a tab to show it. Usage limits of Claude, when known, sit at the
right of the tab bar. The tab and pane in front are the bench's, as in its
window: switching here switches a window showing the same bench too, and a
pane takes the size of whichever drew it last.

**The prefix.** Shed's own keys come after **Ctrl+B**, as in tmux, so every
other key (Ctrl+C included) goes to the program in the pane. `Ctrl+B Ctrl+B`
sends Ctrl+B itself. `Ctrl+B ?` lists all keys.

| Keys | Does |
| --- | --- |
| `C-b d` | Leave; everything keeps running |
| `C-b s` | The benches |
| `C-b c` / `C-b t` | New terminal tab here / new tab of any kind (terminal, project, AI, remote shell, command), asking for its folder |
| `C-b n`, `C-b p`, `C-b 1`…`9` | Next, previous, numbered tab |
| `C-b ,` / `C-b $` | Rename the tab / the bench |
| `C-b <` / `C-b >` | Move the tab left / right (to another bench: `C-b m`) |
| `C-b &` | Close the tab (asks; a remote tab can be let go or ended) |
| `C-b m` | Everything for this tab and its bench, as a menu (**Duplicate Tab**: a copy to its right; a remote tab's: **Reconnect** too) |
| `C-b %` / `C-b "` | Split right / down |
| `C-b` arrows, `C-b o` | Focus the pane that way / the next pane |
| `C-b x` | Close the pane (asks) |
| `C-b z` | Zoom the pane to the whole tab (again: back) |
| `C-b [` | Scroll back: arrows, PgUp/PgDn, `g`/`G`, `[`/`]` from prompt to prompt, `/` search, `n`/`N`, `q` leaves |
| `C-b r` | Search history (the logbook): Tab cycles this tab, bench, everything; Enter types the command into the pane, without running it |
| `C-b e` | Edit a file in `$EDITOR`, in a new terminal tab |
| `C-b b` | The bench's [bookmarks](#bookmarks): choose one to go to it; **Rename a Bookmark…**, **Remove a Bookmark…** at the end |

**Bookmarks** are added with `m` in a project tab (the file or folder chosen
in the list; in a file, the line at the top of the view, or the line a search
marked) and `Alt+B` in an AI tab (the last prompt or answer in view).

**Terminal panes** are drawn as the keeper sees them, splits with a line
between them (the lines around the focused pane in the bench's colour). Each
pane takes the size it is drawn at. Keys reach programs as they would in a
window, the kitty keyboard protocol included when a program asks; pastes are
bracketed when it asks. Programs that use the mouse get it (Shift+drag keeps
it for your terminal's own selection); for others the wheel scrolls back.

**AI tabs** show the conversation with Claude's Markdown set in bold, lists,
code (coloured) and tables. Tools are one line each; click one (or `Alt+T`
for all) to unfold its input, diff and result. Type below and Enter sends;
while Claude works it is queued (`Alt+Q` lists the queue: send now or take
out). Esc stops the turn. `/` completes Claude Code's commands (Tab takes
one). When Claude asks for a permission or asks questions, the choices show
above the prompt: arrows or `1`–`9`, Enter (Allow, Allow for this session,
Deny; for questions their options, your own answer, or skip); Tab types a
prompt instead. The line above the prompt says whether Claude works or waits,
the model, the mode (Full Auto in red), effort, cost, how full the context
is, and the usage limits.

A sub-agent's line says how it does (`running 3 min · $ cargo test · 4 tool
calls`, `done in 40 s`); with Claude's turn over and work it started still
going on, the state line says `◷ Ready · waiting on 2 background tasks` and
the tab's mark is `◷`; unfolded, it shows the kind of agent, its steps
(`N earlier steps not shown` before the latest) and its report. Claude Code's
own notes (a background task finished, a wake-up, a command's output, a
compaction) are lines of their own, one line each, their detail folded (a long
command in full, as code). A sub-agent's own background commands show in its
steps, not as notes. Wake-ups, scheduled
jobs and watches Claude set wait above the prompt, counting down (`⏰ Wakes up
in 18 min`), and the tool that set one says when it fires; so do running
sub-agents (the latest four, and those ended in the last minute). `Alt+I` attaches a
file or folder by its path: a picture goes as a picture, anything else as its
path in the message (under "Attached files:"), for Claude to read.

| Keys | Does |
| --- | --- |
| `Alt+Enter` | A new line in the prompt |
| `PgUp` / `PgDn` | Scroll the conversation |
| `Alt+S` / `Alt+N` | The sessions (Enter opens, `f` forks into a new session, → shows a conversation's files, `r` renames, `D` deletes after asking, `n` new, `/` filters titles, `t` searches the conversations' text: type and Enter, then Enter on a result opens its session at the message; `t` again for titles) / a new session |
| `Alt+M` / `Alt+O` / `Alt+E` | Model / mode (Full Auto asks first) / effort |
| `Alt+D` / `Alt+P` | Keep the prompt as a draft / the drafts (send, put back in the prompt, merge into the prompt, delete) |
| `Alt+I` / `Alt+X` | Attach a file, folder or picture by its path / remove what is attached |
| `Alt+R` | Review the changes: by layer, each file's diff; `v` marks it viewed, `e` asks Claude to explain it (`E` all not yet explained), `t` this turn or the whole session, `m` shows what changed meanwhile, not by the session |

**Project tabs** list the folder as a tree on the left (Enter opens folders
and files, ← closes) and show the file on the right, coloured as in the
windows; Tab moves between them. `o` (or Ctrl+P) opens a file by name, `/`
(or Ctrl+F) searches the files (results stream in; Esc stops; Alt+R regular
expression, Alt+C case, Alt+W whole word), `e` edits the file in `$EDITOR`.
`g` shows Git: the files changed, staged and not, and the selected one's
diff. `s`, `u`, `d` stage, unstage and discard a file (`S` stages everything;
discarding asks); in the diff (Enter), `[` and `]` go from hunk to hunk and
`s`, `u`, `d` do the same to one hunk. `c` commits what is staged, `C`
amends, `l` shows the history (Enter: a commit's files and diffs), `b` the
branches (switch, merge, rebase, delete, new, stash), `f` fetches, `F` pulls,
`p` pushes after showing what goes where (`P` force-pushes).

**Colours** are Shed's theme (`theme` in `shed.toml`; dark unless the terminal
says it is light through `COLORFGBG`), drawn as 24-bit colours. With
`NO_COLOR` set, nothing is coloured.

## Reaching Shed from elsewhere

Shed can be reached from anywhere, and can run where you are not. The pieces:

- a **nexus**: a server you host (see [Deploying a nexus](nexus-deploy.md)). It
  holds your account and the devices you paired, keeps the last state of each
  workspace, relays between them and the apps, and serves the web app;
- **workspaces**: the machines running Shed that you link to it, a PC, a
  laptop or a server;
- the **web app** ([Shed in a browser](#shed-in-a-browser)) and the **Android
  app** ([Shed on your phone](#shed-on-your-phone)), which see and drive the
  linked workspaces through the nexus;
- a **server workspace** ([A workspace on a server](#a-workspace-on-a-server)):
  Shed on a server, reached with `shed tui` over ssh, so benches and Claude Code
  keep working while your PCs are off.

None of it is needed: without a nexus, Shed works just the same on its own.

**The account** is made once. On its first start the nexus writes a one-time
setup link to a file in its data folder and its log says where ([Deploying a
nexus](nexus-deploy.md#4-the-account)); the code is in the link after `#`, so it
stays out of servers' logs. Open it, choose a user name and password, scan the
QR code with an authenticator app (or type in the key under it: 6 digits, 30
seconds, SHA-1), type the code it shows, and keep the recovery codes (each
signs you in once if the authenticator is lost). Authy's 7- or 8-digit codes
work too, wherever a code is asked for: type them all, or their last 6 digits.
**Signing in**, in the web app or the Android app, always asks for the user
name, the password and a code. How long a sign-in lasts (the nexus's
settings, in [Deploying a nexus](nexus-deploy.md#settings)):

| Signed in | Ends |
| --- | --- |
| A browser | 7 days after signing in (`session_days`) |
| Shed's desktop app | 30 days after signing in (`desktop_days`) |
| A phone | after 7 days unused (`phone_idle_days`; using the app starts the days again), and in any case 60 days after signing in (`phone_days`) |
| A workspace | when you revoke it |

The Devices list (web app and Android app) says when each phone's and
desktop's sign-in ends. A phone whose sign-in ended goes back to its
sign-in, saying why ("not used for 7 days", "the sign-in is older than 60
days"), with the nexus's address and your user name filled in. Phones signed
in before the nexus knew these limits count from its update.

### Linking a workspace

Link each machine to the nexus once:

```sh
shed nexus join https://nexus.example.com
```

It shows a code. In the web app or the Android app, **Devices** → **Approve a
Workspace…**, type that code, a name for the workspace and a code from your
authenticator. The list of workspaces asking to pair shows their name, version
and address, never their code, so only someone who sees the machine can approve
it. The address must be `https://` (plain `http://` only for a nexus on this
same machine).

From then on, while Shed runs, a small background process (the link) keeps
this workspace on the nexus: its benches, tabs, terminals, projects, history and
AI tabs, reachable from the apps. It connects again by itself after a network
drop. The Shed window's header says how it is doing (**Linked** with the
workspace's name, **Linking…**, **Link off**); clicking it switches the link off,
or on again, keeping the pairing. `shed nexus status` says the same; `shed nexus leave`
unlinks the machine (remove it in the apps' Devices too). Revoking a workspace
in Devices cuts it off at once.

In `shed.toml`:

```toml
[nexus]
url = "https://nexus.example.com"   # set by `shed nexus join`; must stay the paired nexus
enabled = true                      # false keeps the pairing but does not link
control = "full"                    # "view": the apps can look at tabs but change nothing
# ca_file = "~/nexus-ca.pem"        # for a nexus with a certificate of your own making
desktop_clients = false             # true: Shed on your other computers can show this one
away_after_minutes = 5              # push to phones only once nobody used this computer this long; 0: always
```

While you are at a workspace its notifications stay off your phone (see
[Notifications](#notifications)).

The pairing's token is not in `shed.toml` (which backups copy): it is in
`~/.local/share/shed/nexus.json`, readable only by you, with the nexus it belongs
to. The link sends it only there: if `url` is changed to another nexus, the link
does not connect (`shed nexus status` says why) until you pair with that one.

Private tabs show in the apps as "Private", with nothing of their folders,
screens, commands (also those run before the tab was made private), files or
Claude Code sessions, and cannot be made public from there; making a tab private
ends what the apps were watching of it. A project or AI tab's Git, seen from the
apps, covers only that tab's folder, even when the repository is larger. A
view-only workspace shows everything in the apps but offers no changes, and
does not let them browse the machine's folders. Whoever runs the nexus can see
and type into what it relays, so host it yourself.

### Notifications

A linked workspace tells the nexus about four things, never from a private
tab, and the nexus itself about your account (security alerts). Each but the
security alerts can be turned on or off in the web app's and the Android app's
Settings, and each comes at its own level:

| Notification | When | Level |
| --- | --- | --- |
| **Claude waits for an answer** | An AI tab asks for a permission or asks you something | High: sound, pops up |
| **Claude finished** | An AI tab's turn is over (work it left going on in the background brings another only when Claude's next turn on it ends) | Normal |
| **A command finished** | A command that ran a minute or more ends, in a terminal or remote tab | Normal |
| **A workspace went offline** | Its link to the nexus is gone (said by the nexus) | Low: silent, only in the list |
| **Security alerts** | Said by the nexus: a sign-in (browser, phone or desktop, its name, address and country), a workspace paired, the password changed, a device revoked, an address locked out after failed sign-ins | High; highest for a sign-in from an address not seen before, the password changed and a lockout |

Security alerts cannot be turned off. They go to every device but the one
that caused them, both inside an app in view and pushed, even while you are
at a workspace; a lockout is told at most once an hour per address (and a few
an hour in all). Tapping one opens **Devices**, where a device you do not know
can be revoked (then change the password). With a ntfy topic, the phone that
signed in sees its own sign-in there too (the topic is shared).

Where they show:

- **On the computer itself**, Shed's own desktop notifications say when
  Claude finishes or waits while you are not looking at its tab (see
  [AI tabs](#ai-tabs)); a click goes to the tab.
- **In an app in view**: while Shed in a browser (shown and focused) or the
  Android app (in front) is open, nothing is pushed to any of your devices; the
  open app shows the notification itself, as a toast or a banner with
  **Open** (none for the tab you are already on).
- **Pushed**, when no Shed app is in view: to browsers through Web Push, by
  way of the browser's own push service (**Turn On** in the web app's
  Settings); to phones through a ntfy topic your nexus publishes to, or
  UnifiedPush when it has none, never through Google (see
  [Shed on your phone](#shed-on-your-phone)).
- **Not while you are at the workspace**: a notification is pushed only once
  nobody has used that computer for `[nexus] away_after_minutes` (5; 0 pushes
  always). Used means a key, click or mouse move where the desktop tells (X11,
  GNOME and KDE on Wayland, macOS); elsewhere, and on a server, keys and
  clicks in Shed's windows and `shed tui`. What you type from the phone or a
  browser does not count. Apps in view still show them.

Tapping or clicking a notification opens its tab, in the app it reached (a
security alert, Devices).

### Other workspaces in this window

Shed's window can show another workspace linked to your nexus (a server, the
computer at the office) instead of this PC's, one at a time. Its terminals and
AI tabs work as they do here, because Shed speaks to that workspace's keeper
itself, through the nexus.

1. **Sign this desktop in** to the nexus: the switcher at the top of the Shed
   window (**This PC ▾**) → **Sign In to Nexus…** (the nexus's address, your
   user name, password and a code from the authenticator), or in a terminal:

   ```sh
   shed nexus signin https://nexus.example.com
   ```

   This desktop becomes a device of your account (**Shed desktop** in the apps'
   Devices, where revoking it cuts it off). Its sign-in lasts 30 days (the
   nexus's `desktop_days`); the switcher says when it ends within a week and
   offers **Sign In Again…**, which renews it, and `shed nexus status` shows
   how long is left. Changing the account's password signs desktops out too. Its token is kept in
   `~/.local/share/shed/nexus-client.json`, readable only by you. Signing in is
   apart from linking this PC (`shed nexus join`), which never lets anyone
   show other workspaces. `shed nexus signout` (or **Sign Out** in the
   switcher) has the nexus revoke this desktop, then forgets it here; if the
   nexus cannot be reached it is forgotten here only, and Shed says to revoke
   it in the web app's Devices.
2. **Let desktops in** on the workspace to show, in its `shed.toml`:

   ```toml
   [nexus]
   desktop_clients = true
   ```

   It needs `control = "full"`. Off by default: a desktop shown a workspace sees
   all of it, **private tabs too** (they are your own signed-in computers),
   and can do anything there that Shed's window can.
3. **Switch**: the switcher lists **This PC** and the nexus's workspaces;
   offline ones say so and cannot be chosen. Choosing one closes this
   workspace's bench windows (its benches keep running, as when Shed's window
   closes), connects, and shows the other's benches in the Shed window; the
   benches you had open there come back. The switcher then shows its name, and
   its bench windows' titles end with it (`Shed — api · office`). Choosing
   **This PC** comes back, with the benches you had open here; so does opening
   one of this PC's benches from its launcher. Shed starts on This PC each time.

If the workspace cannot be reached, or does not let desktops in, or runs
another version of Shed, a note above the benches says why and nothing
changes. If the connection drops, Shed comes back to This PC and says so.
Closing Shed's window closes this PC's benches as always; the other
workspace's keep running there. Someone at that workspace is not disturbed:
running `shed` or a bench's launcher there opens Shed's own window as usual,
and the benches you show from here are not that computer's open windows.

What lives on that workspace's disk comes through the nexus too. Its
**project tabs** work as here: the file tree, the editor (coloured here),
opening by name (Ctrl+P), search and replace in files, following changes made
there, and the Git panel (status, diffs, staging and discarding by file or by
hunk, commit, push, pull, fetch, switching and making branches, history,
blame). Files opened from its terminals (Ctrl+click) or from Claude's answers, and
those Claude edits, open in its project tabs. Unsaved edits are kept aside on
this PC under the workspace's name, never mixed with this PC's own files.
Not there for another workspace, and said so where they would be: the
three-way view of a conflict, merging, rebasing, deleting branches, the stash
and finishing a merge from the panel (use a terminal tab there), the file
manager, and what a private tab holds (the workspace keeps it to itself).

Ctrl+R searches that workspace's command history (by tab, bench or all,
`tag:` included). Its AI tabs list, rename and delete its Claude Code
sessions, show the conversation's pictures, and Review shows the whole
session's changes with Viewed and Explain (the turn's alone, and the
review's stage, commit and undo buttons, are not there for another
workspace: do those in a project tab there). Files you attach to a prompt
or a draft are sent to that workspace first (up to 16 MB each; not
folders), and their path there is what Claude reads. New project and AI
tabs choose a folder in a browser of that workspace's folders (Up, a path
to type, Open This Folder).

**Its benches' launchers.** Each of its benches, once it has run while
shown here, gets a launcher of its own on this PC, named after the bench
and the workspace (`Shed — api · office`, app ID
`dev.shed.bench.office.api`), and its windows go by the same ID, so a pinned
launcher and its windows are one icon. Clicking it switches Shed's window to
that workspace (starting Shed if needed) and opens the bench there, loading
it if it is closed (`shed load --workspace office api`). A bench deleted on
that workspace loses its launcher here the next time Shed shows it.

**The taskbar follows the workspace** (optional, Cinnamon and GNOME). With
**This PC ▾ → Taskbar Follows Workspace** (`[desktop]
taskbar_follows_workspace = true`), switching workspace also switches which
bench launchers are pinned in your panel: Shed remembers each workspace's
pinned benches, takes the shown one's out and puts the other's in where they
were. Only Shed's bench launchers (`dev.shed.bench.…`) are touched; your
other pins, and Shed's own launcher, stay as they are. Pin or unpin benches
as usual; what is pinned when you switch away is what that workspace gets
back. On Cinnamon it changes the window list applet's pins (the grouped
window list, or a fork of it) and asks Cinnamon to reload that applet, so the
window list redraws for a moment on each switch; on GNOME it changes the
dash's favourites. On other desktops the item is greyed out.
With [Sync Pinned Benches](#pinned-benches-kept-by-shed) on too, Shed does
not remember pins per workspace: switching workspace makes the panel's bench
pins the shown workspace's active benches (and its parked ones running), in
its order. With Sync Pinned Benches on and this off, the pins are this PC's
benches; while another workspace is shown they stay as they were, and sync
again once This PC is shown. (Turning syncing off later, each workspace keeps
what was last synced for it.)
Before changing anything the first time, Shed copies the panel's settings
to `~/.local/state/shed/panel-backup/`. To put them back, turn the option
off, then on Cinnamon copy `cinnamon/<applet>/<n>.json` from there to
`~/.config/cinnamon/spices/<applet>/<n>.json` and restart Cinnamon (or log
out and in); on GNOME run
`gsettings set org.gnome.shell favorite-apps "$(cat ~/.local/state/shed/panel-backup/gnome-favorite-apps.txt)"`.
Notifications from its AI tabs come here as usual. Links it shows (its
benches' links, Ctrl+click in its terminals, links in Claude's answers) open
here only if they are web pages (`http`, `https`); files and other kinds of
links are not opened from another workspace.

## Shed in a browser

The web app is served by the nexus, at its address
(`https://nexus.example.com`), on a computer or a phone. Sign in as
[Reaching Shed from elsewhere](#reaching-shed-from-elsewhere) says; it shows
every workspace linked there.

![The web app's overview: each workspace with its benches and tabs, and the usage limits](images/web/overview.png)

What the web app shows:

- **Workspaces**: each linked workspace with its benches as cards in their
  colours, each tab with its icon, tags, what runs in it and, for terminals,
  its last lines; AI tabs that work or wait for you say so. Usage limits are
  beside each workspace. Closed benches can be opened (or opened with their
  startup), renamed, recoloured or deleted. A bench's menu has **Park** (or
  **Unpark**): a parked bench is drawn quieter, with a **Parked** mark. The
  parking-sign button beside the filter is **Hide parked benches**: closed
  parked benches are left out (running ones stay listed); this browser keeps
  your choice. A workspace with [suites](#suites) has a row of them under its
  name: **All Benches** and each suite, the current one checked; choose one
  to switch to it (when that closes running benches, the app names them and
  asks first: "Close 3 benches: …?"). While a suite is current, **This suite
  only**, beside **Hide parked benches**, leaves out the closed benches not
  in it (kept by this browser too). A workspace that is offline still
  shows, read only, as it was when it was last seen. A workspace set to allow
  viewing only says **View only**, and nothing there can be changed.
- **A bench**: its tabs on a bar in its colour; **+** makes a terminal,
  project, AI or remote tab (choosing a folder on the workspace: its full
  path shows, `..` goes up, and a path can be typed, `~/…` too); a tab's
  menu (right-click, or the arrow after the tabs) renames it, makes it private
  or closes it, after asking; a remote tab's also has **Reconnect**. The bench's name opens its menu: rename, badge,
  Park or Unpark, colour, Run Startup, Run Teardown, the logbook, Close Bench…. A link to a tab
  (`…/w/<workspace>/b/<bench>/t/<tab>`) opens that tab.
- **AI tabs**, as in Shed: the conversation with its steps (click one for its
  detail, change and result), thinking folded, permission cards (**Allow**,
  **Allow for This Session**, **Deny**) and questions (pick options, or write
  your own answer). A sub-agent or a task in the background is a card: what
  it is for (up to two lines), how it does (`running 3 min · 4 tool calls ·
  Explore`, `done in 40 s`, failed in red) and, while it runs, its current step
  on a line of its own; click it for its steps (each opens to its change and
  result) and its report: in place on a computer, as a sheet on a phone.
  Claude Code's own notes (a background task finished, a wake-up, a command's
  output, a compaction) are lines of their own, their detail folded. What
  still runs and what Claude set to happen later wait above the prompt:
  sub-agents and background commands still running, and wake-ups, scheduled
  jobs and watches, counting down ("Wakes up in 18 min"; hover or tap for what
  it will tell Claude). One shows as it is; several fold to a line (`2 agents
  running · 1 background command · 1 timer`) that opens to the list. The
  conversation opens at its latest entry and follows Claude's output while
  you are at the end; scroll up and it stays where you are, with **↓** to
  jump back. **▲ ▼** at its side jump to your previous or next message, and
  a thin scrollbar shows while it scrolls (drag it to go far). **Find** (the
  magnifier in the tab's header, **Find in the Conversation** in its **⋯**
  menu, or Ctrl+F while the AI tab has the keyboard: elsewhere Ctrl+F is the
  browser's own) opens a bar over the conversation: it finds in your
  messages, Claude's answers (code too), the steps' lines and notes' titles,
  marks every match in what shows and the current one more strongly, and says
  "3 of 12"; Enter or ↓ goes to the next, Shift+Enter or ↑ to the previous,
  **Aa** matches case, Escape closes. It starts from what is in view and
  searches the whole conversation, earlier entries not drawn yet included
  (they come in as it goes to them). In the sessions list the magnifier
  beside the filter switches it to **searching the conversations' text**, as
  in the window: each conversation once, its snippets with the matches
  marked; a click opens the session at the message with find on the same
  words. The prompt sends with Enter on a computer (Shift+Enter
  breaks the line) and with its button on a phone; `/` lists Claude Code's
  commands. **Attach** adds files (as can pasting or dropping them): pictures
  go as pictures (they can be taken with the camera on a phone too); any other
  file, up to 16 MB, is copied to the workspace and its path goes with the
  message for Claude to read (the copies are deleted after 30 days unused).
  While Claude works, sending queues the message
  (**Edit**, **Send Now**, **Remove**); **Draft** keeps it for later; **Stop**
  interrupts. Below the prompt: the model, its effort, the mode (**Full Auto…**
  asks first), the spending stop (its chip opens the settings sheet's **Stop
  when**; see [AI tabs](#ai-tabs)), and the follow and browser switches; on a
  narrow screen these
  are behind the sliders beside **Send** (see below). The clock button lists the
  sessions (draft sessions first; double-click to rename; right-click for
  **Delete Session…**, which asks first and moves its files to Shed's trash,
  as in the window); **Conversation | Review** at the top switches to what
  Claude changed (counted once read), with **Viewed**, **Explain** and
  **Ask** (a thread under a change about its file, or **Ask About All**;
  answered on the workspace as in the window, the whole answer at once).
  Each repository's heading (its name, where it is, lines added and removed,
  how many viewed) closes and opens with a click, hiding its changes;
  **Collapse All** and **Expand All** are in the review's **⋯** menu, and
  what is closed is remembered while the browser tab stays open. Files that
  changed meanwhile, not by the session, are under **Changed meanwhile**
  below each repository's, closed until clicked; a session from before
  snapshots says it shows only the files Claude edited.
- **Terminals** show the text of the screen, re-flowed to the width of the
  browser, so a shell's output reads well on a phone; full-screen programs
  (vim, htop) show as they are, scaled to fit or panned. Scroll up for older
  lines. Tap the terminal to type; on a phone a bar of keys (Esc, Tab, Ctrl,
  Alt, arrows, `|`, `~`, `/`) sits above the keyboard. **Take the size** makes the
  terminal the size of your screen while you look at it (for a full-screen
  program on a phone); leaving gives the size back. A full-screen program that
  takes the mouse (htop, mc, vim with `mouse=a`) gets clicks and the wheel (a
  tap on a phone); hold Shift to select text instead. In less and man pages
  the wheel scrolls the page. The logbook button finds earlier commands and
  types one in.
- **Project tabs**: the file tree, files with their colours, **Go to File**
  (Ctrl+P), search in files, and **Changes**: stage, unstage or discard files
  and hunks (discarding asks), commit (or amend), branches, history, Fetch,
  Pull and Push. Files are read only, apart from small text files.
  **Download** is above every file and on a file's right-click (or long
  press) in the tree; a file that cannot be shown (a PDF, an archive, a
  video, anything binary or too large) shows **Download** in its place and,
  for PDFs, pictures, sound, video and plain text, **Open** (in a new tab of
  the browser). Files come in pieces (up to 2 GB), with progress and
  **Cancel** in the view and in a small list at the bottom right; in Chrome
  and Edge you choose where to save first and the file is written there as
  it comes, elsewhere the browser saves it when it is all here. Folders do
  not download.
  **Markdown files** (`.md`, `.markdown`, `.mdown`, `.mkd`, `.mdx`) open in
  **View**, drawn as on the desktop: headings, lists and tasks, tables
  (sideways scrolling when wide), code with its colours and **Copy**,
  GitHub's alerts (`> [!NOTE]`), footnotes, front matter, the project's own
  pictures, and diagrams (```mermaid, ```dot) and math (`$$`) drawn by the
  workspace in the app's colours (one that cannot be drawn shows its source
  and why). Tap a picture or diagram for its full size. Links to the web open
  in a new tab, `#anchors` go to their heading, links to the project's files
  open them (at the heading they name); others are not links. **Edit** shows
  the text (to change and save it where small files can be changed); what
  you type shows in View before it is saved (marked **Unsaved**). Each
  file stays in the mode you left it in while the app is open.
- **Logbook** (on each workspace, and in a bench's menu): commands with their
  exit status, folder and time; search a tab, its bench, or everything, and
  `tag:label`.
- **Devices**: browsers, phones, Shed desktops and workspaces with when and where they were
  last seen; rename or revoke them (revoking asks for a code); workspaces
  asking to pair, each with **Reject…** (asks first) and **Approve…**
  (approving needs the code the workspace printed; see
  [Linking a workspace](#linking-a-workspace)); the record of sign-ins and
  changes.
- **Settings**: notifications in this browser (Claude waiting for you, a turn
  done, a long command finished, a workspace gone offline: each can be on or
  off); clicking one opens its tab. **Turn On** subscribes this browser,
  **Turn Off** stops them here (your choices are kept for turning them on
  again). Change the password, sign out.
- **Notifications while Shed is open**: while the page is in front of you
  (shown and focused), or the Shed app on your phone is, nothing is pushed to
  any of your devices; the open app shows the notification itself, here as a
  toast at the bottom (**Open** goes to its tab; none for the tab you are
  already on). Only when no Shed app is in view does it come as a browser or
  phone notification, and not while you are at that workspace's computer (see
  [Notifications](#notifications)).

![An AI tab in the web app: a sub-agent and a background command as cards, what waits folded above the prompt](images/web/ai.png)

![A terminal tab in the web app: two panes, each re-flowed to its width](images/web/terminal.png)

![A video that cannot be shown in the web app, downloading: Download and Open in its place, progress below and in the list at the bottom right](images/web/download.png)

On a phone (a screen narrower than 700 pixels) the web app makes room:

- In an AI tab the sliders beside **Send** open the tab's settings as a sheet
  from the bottom: the model, its effort, the mode (**Full Auto…** asks first,
  and turns the sliders red), **Follow edits**, **Use the browser**, **Stop
  when** (the spending stop: 5 hours, the week, a steady pace, whether
  stopped background agents start again by themselves; **Use
  shed.toml's**) and the folders Claude works in besides the tab's (**Add a
  Folder…**, × to drop one). The usage limits are two thin bars (5 hours, the week) in the bench's
  bar; tap them for the percentages and when each resets.
- The prompt shows a few lines; while you type it takes the whole tab above
  the keyboard (the conversation, what runs and waits and **▲ ▼** make way,
  and the text scrolls in it, so all of a long message can be read and
  edited). With the keyboard up, Shed's top bar and the bench's bar make way
  too (the tabs stay); putting the keyboard away brings the conversation back
  where it was, the prompt folded to a few lines.
- Buttons and rows are at least finger-sized (small ones reach past their
  look), fields do not zoom the page, nothing scrolls sideways but code,
  terminals and the tab bar, and the screen keeps clear of a notch and the
  home bar. A long press opens what a right-click does on a computer (a tab's
  menu, a session's), on iPhone too.

<img src="images/web/phone-ai.png" alt="The web app's AI tab on a phone" width="300"> <img src="images/web/phone-markdown.png" alt="A README in its View on a phone: an alert, code, a table and a diagram drawn by the workspace" width="300">

**Add to Home Screen** installs it as an app (on iPhone, needed for
notifications). Private tabs are listed, never shown: what is in them stays on
their workspace.

## Shed on your phone

The Android app shows and drives your workspaces from anywhere, through your
nexus (see [Reaching Shed from elsewhere](#reaching-shed-from-elsewhere)).
Build and install it as [android/README.md](../android/README.md) says, then
sign in with the nexus's address (`https://nexus.example.com`), your user name,
password and a code from your authenticator.

**The lock.** The app asks for your fingerprint, face or the phone's screen
lock (PIN, pattern, password) when it starts, and when it was in the
background longer than **Settings → Lock when away**: Immediately, 1, 5 (the
default) or 15 minutes. Until then nothing of your workspaces is shown or
fetched, and the task switcher shows no picture of it. Its sign-in is kept
under a key that works only just after you unlock, so a copy of the phone's
files is no use to anyone. Notifications still come while it is locked;
tapping one asks to unlock, then opens it. **Off…** explains what it means
(anyone holding your unlocked phone could type into your workspaces' shells)
and asks for an unlock first. A phone with no screen lock cannot lock: Settings
says so, and the app works without. Removing the phone's screen lock later
signs the app out (Android drops the key with it). Screenshots inside the app
still work.

<img src="images/android/lock.png" alt="Shed locked on the phone" width="200"> <img src="images/android/settings-lock.png" alt="Settings: security alerts always on, and when the app locks" width="200"> <img src="images/android/devices.png" alt="Devices, with when each sign-in ends" width="200">

<img src="images/android/markdown.png" alt="A README in its View: an alert, coloured code, a table and a diagram" width="200"> <img src="images/android/markdown-light.png" alt="The same in the light theme" width="200"> <img src="images/android/ai.png" alt="An AI tab on the phone" width="200"> <img src="images/android/ai-agent.png" alt="A sub-agent's sheet: what it was asked, its steps" width="200"> <img src="images/android/ai-settings.png" alt="The AI tab's settings sheet: model, effort, mode, follow, browser, folders" width="200"> <img src="images/android/review.png" alt="The review in the AI tab: a repository outside the tab's folders, and a question asked about a file" width="200"> <img src="images/android/terminal.png" alt="A terminal on the phone, re-wrapped, with text selected" width="200"> <img src="images/android/download.png" alt="A PDF the phone cannot show, downloaded: Open in its place and in the row at the bottom" width="200">

- **Workspaces**: each linked computer, online or when it was last seen, with
  its benches (in their colours), how many AI tabs work or wait for you, and
  your usage limits. Closed benches can be loaded from there. A long press on
  a bench offers Open, Rename Bench…, **Park** (or **Unpark**) and Close
  Bench… (asks first); on a closed one, Open, Load, Load and Start, Rename
  Bench… and Park or Unpark (also in a bench's own menu). A parked bench is
  drawn quieter, with a **Parked** mark. The parking-sign button at the top is
  **Hide parked benches**: closed parked benches are left out (the workspace
  says how many), running ones stay; the app keeps your choice. A workspace
  with [suites](#suites) has a row of chips for them: **All Benches** and
  each suite, the current one ticked; tap one to switch to it (when that
  closes running benches, the app names them and asks first). While a suite
  is current, **This suite only**, left of **Hide parked benches**, leaves
  out the closed benches not in it (kept by the app too). Pull the list
  down to connect again and see everything afresh.
- **A bench**: its tabs in order, with tags; **New Tab** opens a terminal,
  project, AI or remote tab in a folder you pick (its full path shown, **..**
  going up); a long press renames or closes a tab (closing asks first), or
  reconnects a remote tab.
- **AI tabs** work as on the computer: the conversation with its steps
  (tap one for the command, the change and what came back), permission cards
  (**Allow**, **Allow for This Session**, **Deny**), Claude's questions, and the
  prompt. The conversation opens at its latest entry and follows Claude's
  output while you are at the end; scroll up and it stays where you are, with
  **↓** to jump back to the latest; **▲ ▼**, small and see-through beside it
  in the bottom corner, jump to your previous or next message. While you
  scroll, a thin scrollbar shows at the right edge for a second; drag it to
  move through a long conversation quickly. Under the title, what Claude is doing, the cost, the context
  and your usage limits as two thin bars (5 hours, the week): tap them for the
  percentages and when each resets. The prompt shows three lines; while you
  type it takes the whole screen under the top bar, the text full width and
  scrolling in it, with **+**, the settings and **Send** in a row under it;
  putting the keyboard away brings the conversation back where it was. **+** beside it
  attaches a **File…** (the system's file picker: any
  file up to 16 MB, copied to the workspace, its path sent with the message for
  Claude to read), a **Picture…** or **Take a Photo…**, or keeps what you wrote
  as a draft. The sliders beside **Send** open the tab's settings: the model,
  its effort, the mode (**Full Auto…** asks first, and turns the sliders red),
  **Follow edits** (files Claude edits open in their project tab on the
  computer), **Use the browser** (Claude in Chrome), **Stop when** (the
  spending stop, as on the desktop: a percentage of the 5 hours or the week,
  or a steady pace) and the folders Claude works in besides the tab's (**Add
  a Folder…**, × to drop one). While the stop holds, a line above the prompt
  says why (and which background agents it stopped), and sending (or **Send
  Again**, or an edit) asks first, with **Send Anyway**. With **Resume
  stopped agents when the limit lets go** off, once it lets go a strip lists
  the agents it stopped, with **Resume Agents** and **Dismiss**. A sub-agent or a
  command in the background is a card: what it was asked to do (two lines),
  its state (running, done, failed) with for how long and how many tool calls,
  and what it does now; tap it for a sheet with what it was asked, its steps
  (tap one for its change and output) and its report. Claude Code's own notes
  are rows of their own (tap for the detail). Above the prompt wait what runs
  in the background (agents first) and Claude's wake-ups, scheduled jobs and
  watches, counting down; several fold to one line (`2 agents running · 1
  background command · 2 timers`) that opens to the list. Tap an agent for its
  sheet, a timer for what it will tell Claude. While Claude works, messages
  queue. The magnifier in the top bar finds in the conversation: a bar under
  the status line (the keyboard's Search key goes to the next match, back
  closes it) says "3 of 12", with **Aa** to match case, previous and next;
  it finds in your messages, Claude's answers (code blocks and tables too),
  the steps' and notes' lines, marks the matches in the text and scrolls to
  the current one, starting from what is in view. The sessions sheet has a
  filter for titles, and beside it the switch that searches the
  conversations' text instead (as in the window: each conversation once, its
  snippets with the matches marked); tapping a snippet opens that session
  at the message, with find on the same words. Drafts, sessions, and **Review** with Viewed, **Explain** and **Ask**
  (a thread about a file, or **Ask About All**) are there too:
  **Conversation | Review** under the top bar switches between them. In the
  review a tap on a repository's row (its name, lines added and removed, how
  many viewed) closes or opens it; **Collapse All** and **Expand All** are in
  its **⋮** menu (with Refresh), and what is closed stays so while the app runs.
  What changed meanwhile, not by the session, is under **Changed meanwhile**,
  closed until tapped. Your messages have **Copy** beside their time; a long press offers
  Copy, **Select Text…** (to copy a part), Edit and Resend…, Send Again and
  Revert…; on a session in the sessions list, Rename… and Delete Session…
  (asks first).
- **Terminals** show the active pane's screen, its lines re-wrapped to the
  phone; scrolling up fetches earlier lines (a scrollbar shows while you
  scroll; drag it to go far quickly). A long press selects the word there
  (a path or an address stays whole), on the re-wrapped screen and on a
  full-screen program's alike; drag the handles under its ends to select
  more, **Lines** grows it to whole lines (a line the phone wrapped comes back
  whole), **All** takes everything, **Copy** copies it, and a tap lets it go. Type in the field (Enter sends) and
  use the key bar for Esc, Tab, Ctrl, Alt and the arrows. For a full-screen
  program (vim, htop), **Take the size** makes the program draw for the phone
  while you look; leaving gives the size back. When the program asks for the
  mouse (htop, vim with `mouse=a`), a tap clicks there and dragging up or down
  turns the wheel.
- **Logbook** (tap a command to copy it; a long press offers Copy Command,
  Copy Folder and **Run in a New Terminal…**, which asks, then opens a tab in
  its folder that runs it), **project files** (tree, Quick Open, search, a
  file viewer with colours; a long press on a file or folder offers Open,
  Copy Path and Copy Relative Path; Markdown files open in **View**, drawn
  as in the web app and on the desktop: alerts, coloured code with Copy,
  tables that scroll sideways, tasks, footnotes, the project's pictures, and
  diagrams and math drawn by the workspace in the app's colours; tap a
  picture or diagram for its full size; links to the project's files open
  them, `#anchors` scroll, the web's open in the browser; **Text** shows the
  file as text, and each file keeps its choice while the app runs;
  **Download** in a file's top bar and on a file's long press in the tree
  saves it to the phone's **Downloads** (up to 2 GB, in pieces, with
  progress and **Cancel** at the bottom), then offers **Open** in the
  phone's app for it, a PDF in its PDF viewer; a file the app cannot show
  has **Download** and then **Open** in its place; folders do not download)
  and **Git** (stage, unstage or discard by hunk, commit, history,
  branches, fetch, pull, push; pull down to look again, as in **Devices**).
- **Devices**: everything signed in or paired (with when a phone's or
  desktop's sign-in ends), revoking (with a code), and
  **Approve a Workspace…** with the code it showed (see
  [Linking a workspace](#linking-a-workspace)); **Reject…** on a waiting
  request you did not make.
- **Notifications**: Claude waiting for you, a turn done, a long command
  finished, a workspace gone offline, each on or off; security alerts, always
  on (see [Notifications](#notifications)), on a channel of their own at high
  importance. While the app (or Shed
  in a browser) is in front of you they show inside it, as a banner at the
  bottom with **Open**. Otherwise they come through ntfy, never through Google:
  usually a ntfy topic your nexus publishes to, which you subscribe to in the
  ntfy app (Settings → Notifications shows it, with **Copy**); with a nexus
  that has no topic, through UnifiedPush, where Settings shows whether the
  nexus pushes to this phone and turning notifications off tells it to stop.
  How loud each is: Claude waiting is urgent (sound, pops up); a turn or a
  command done is normal; a workspace gone offline is minor (silent, only in
  the list). In the ntfy app or Android's settings for Shed you can change any.
  Tapping a notification opens its tab, even with the app closed. While you
  are at the workspace's computer (used it in the last five minutes, its
  `away_after_minutes`), nothing is pushed (see [Notifications](#notifications)).

Private tabs show as private: what is in them never leaves the computer. A
workspace that allows viewing only shows everything and offers no changes.

## A workspace on a server

A server can run Shed itself, as a user of its own, so benches, terminals and
Claude Code keep working while your PCs are off. There, Shed is built without
windows (the CLI, `shed tui` and the keeper), the keeper runs as a user service
that stays up with nothing open, and Claude Code is signed in once (its usage
limits are the account's, shown on every workspace using it). [Deploying a
nexus](nexus-deploy.md#a-server-workspace-optional) has the steps. Then, from
anywhere:

```sh
ssh -t shed@server.example.com shed       # a build without windows runs shed tui
```

Leaving (`Ctrl+B d`) or a dropped connection ends only the interface; see
[Shed in a terminal](#shed-in-a-terminal-shed-tui) for its keys. `shed nexus
join` on the server links it like any workspace (see
[Linking a workspace](#linking-a-workspace)), so it shows in the web and
Android apps too. Remote tabs from your PCs to that user on the server use the
same keeper, so they show up there as benches of their own.

## The `shed` command

| Command | Does |
| --- | --- |
| `shed` | Opens the Shed window (starting the keeper if needed) |
| `shed new [--name N] [--cwd DIR]` | Makes a bench and opens it |
| `shed load NAME [--start\|--quiet]` | Opens a bench: raises it, shows it, or loads it if closed (quietly, unless `--start` or `start_on_open`) |
| `shed load --workspace WS NAME` | Opens another workspace's bench: Shed's window switches to WS (its name or id at the nexus) first; what that workspace's launchers run |
| `shed hide NAME` | Hides a running bench: closes its window, keeps it running |
| `shed list` | Lists benches: open, hidden and closed, which are parked, and their suites |
| `shed suite list`, `switch NAME [--yes]`, `switch --all`, `new NAME [BENCH…]`, `add NAME BENCH…`, `remove NAME BENCH…`, `rename NAME NEW`, `delete NAME` | [Suites](#suites): lists them, switches (asking before closing benches, unless `--yes`), makes and changes them |
| `shed park NAME`, `shed unpark NAME` | Parks a bench, running or closed (put aside: see [the Shed window](#the-shed-window)), or makes it active again |
| `shed save NAME [--as COPY]` | Saves a bench now; `--as` saves a copy, handy as a template |
| `shed delete NAME [--yes]` | Deletes a bench (after asking, unless `--yes`) |
| `shed setup [--edit]` | Shows (or edits) this tab's startup and teardown |
| `shed alias [add NAME CMD \| rm NAME] [--bench\|--global\|--shell]` | Lists or changes aliases |
| `shed project [DIR] [--bench NAME]` | Opens a folder (by default the Git repository you are in) as a project tab |
| `shed ai [DIR] [--bench NAME]` | Opens an AI tab working in a folder (by default the Git repository you are in) |
| `shed browser setup` | Registers Shed's browser extension, so links bring their open tab forward |
| `shed remote new HOST [--bench NAME] [--join ID]` | Opens a remote tab: a shell on HOST that outlives the bench, or joins one HOST keeps |
| `shed remote list HOST` | Lists the shells HOST keeps (ID, folder, program, PCs showing it) |
| `shed tag add LABEL [--color C] [--tint]`, `remove LABEL`, `list` | Tags this tab, takes a tag off, lists its tags |
| `shed log [QUERY] [--scope local\|bench\|global] [--tag T]` | Lists commands from the logbook |
| `shed status` | Shows whether the keeper runs and what it holds |
| `shed stop` | Saves everything and stops the keeper, and every program in it |
| `shed backup [list \| restore NAME]` | Backs up your setup now, lists the backups, or puts one back (see [Backups](#backups)) |
| `shed init bash`, `shed init zsh` | Prints the shell integration, for a shell Shed did not start |
| `shed nexus join URL [--name N]`, `status`, `leave` | Links this machine to a nexus, says how the link is doing, or unlinks it (see [Linking a workspace](#linking-a-workspace)) |
| `shed nexus signin [URL]`, `signout` | Signs this desktop in to a nexus, to show other workspaces in Shed's window, or out again (see [Other workspaces in this window](#other-workspaces-in-this-window)) |
| `shed tui [BENCH]` | Shed in this terminal (see [Shed in a terminal](#shed-in-a-terminal-shed-tui)); a build without windows runs it for plain `shed` |

## Settings: shed.toml

**Settings** in the Shed window's toolbar opens the ones most changed: appearance,
font and its size (the size is for everything: terminals and code, AI
conversations, project trees, menus and Shed's own windows; 14 is the usual),
**Reset Everywhere** for zoom (every tab of every bench, open or closed, back to
the usual size, to start alike everywhere), tab bar size, the Shed window's view, reopening benches at
start, where new tabs open, taskbar badges, marks on taskbar icons (and the
launcher experiment), Sync pinned benches and Taskbar
follows workspace (Cinnamon and GNOME), how often project tabs fetch, and
the colour of each tag ([Tags](#tags-and-private-tabs)). Each
change applies at once and is written to `shed.toml`, keeping the rest of the file
as you wrote it (a value that does not fit is refused and said). **Open shed.toml**
there opens the file for everything else.

Settings live in `~/.config/shed/shed.toml`. Every setting is optional, and changes
apply as soon as the file is saved.

```toml
theme = "auto"                 # follow the desktop; or "shed-light", "shed-dark",
                               # or the name of a file in ~/.config/shed/themes/
theme_light = "shed-light"     # what "auto" uses when the desktop is light
theme_dark = "shed-dark"       # and when it is dark
auto_restore = false           # reopen what was open or hidden when Shed last closed
start_on_open = false          # opening a bench runs its startup (off: it opens quietly)
autosave_seconds = 60

[keeper]
stay = false                   # keep the keeper running with nothing open (a server's)

[font]
family = "DejaVu Sans Mono"
size = 14
line_height = 1.25
emoji = "Noto Color Emoji"     # colour emoji ("Apple Color Emoji" on macOS)

[window]
padding = 6                    # pixels between the window edge and the text
new_pane_dir = "current"       # or "bench": where new tabs and panes open
icon_badges = false            # draw each bench's badge on its taskbar icon
compact_pegboard = false       # the Shed window as a compact list (its toolbar switches it)
tab_bar_scale = 1.0            # how large a bench window's tab bar is drawn (0.7 to 2)

[shell]
integration = true             # load Shed's bash or zsh integration into its shells

[macos]
option_as_alt = false          # Option sends Alt to the shell instead of typing é, @, …

[pegboard]
open_only = false              # the Shed window lists open benches only (the toggle beside its filter)
hide_parked = false            # and leaves out parked benches that do not run (the toggle after it)
suite_only = false             # with a suite current, only its benches and those running (This suite only)
confirm_suite_switch = true    # switching suites asks first when it closes benches

[desktop]
taskbar_follows_workspace = false  # Cinnamon, GNOME: each workspace keeps its own pinned benches
sync_pinned_benches = false    # Cinnamon, GNOME: Shed keeps the pins: active benches (and parked ones running), in order
icon_marks = true              # bench window icons: a dot while at work, a dim pause sign while parked
icon_marks_launchers = false   # experiment (Linux): launchers' icons get the marks too, and docks a count

[nexus]                        # the link to a nexus: see "Linking a workspace"
url = ""                       # set by `shed nexus join`
enabled = true                 # false keeps the pairing but does not link
control = "full"               # or "view": the apps look, change nothing
desktop_clients = false        # Shed on your other computers may show this one
away_after_minutes = 5         # push to phones only once nobody used this computer this long

[ai]                           # the "> request" prompt
command = "claude -p --no-session-persistence"   # request on stdin, prints a command; "" turns it off
history = true                 # send the tab's recent commands along
screen = true                  # send the text on the screen along
browser_minutes = 60           # an AI tab connected to the browser lets go after this; 0: no limit
stop_5h = 80                   # AI tabs' spending stop, unless a tab has its own: % of the 5-hour window (unset: none)
stop_week = 90                 # … % of the week's window (unset: none)
stop_pace = "off"              # … ahead of a steady pace: "off", "5h", "week", "both" (true: both)
stop_resume_agents = true      # background agents the stop stopped start again (Shed tells Claude) when it lets go
fence = true                   # AI tabs keep to their folders unless a tab says otherwise (see "The fence")
fence_write_also = []          # more folders a fenced Claude may read and write ("~/.stack"), besides caches and toolchains
fence_read_also = []           # more folders or files it may read
fence_domains = []             # more hosts its sandboxed commands reach without asking ("*.example.com")

[git]                          # Git in project tabs
fetch_minutes = 5              # fetch this often while a project tab is open; 0: never
tree = false                   # changed files by folder (the toggle in Changes)

[editor]                       # the editor in project tabs
wrap = false                   # wrap long lines at the edge (Wrap, or Alt+Z)

[tag_colors]                   # a colour per tag label, for every tab with it
prod = "red"

[rack]                         # what restarts by itself when a bench opens
auto = ["nvim", "vim", "hx", "ssh", "htop", "btop", "less", "tail -f", "cargo watch", "npm run dev"]
never = ["rm", "git push", "sudo"]

[keys]                         # key = action, or "none" to unbind
"ctrl-shift-d" = "split_right"
"alt-left" = "none"

[[tag_rule]]                   # tag tabs by what they run, or where
tool = "ssh *prod*"            # a pattern over the running command
tag = "prod"
color = "red"
tint_tab = true

[[tag_rule]]
cwd = "~/work/infra/*"         # a pattern over the folder
tag = "infra"
```

**Rack rules** look at the last step of a `&&` or `;` chain, and the first program
of a pipe: `cd app && npm run dev` restarts, `tail -f log | grep ERROR` restarts.

**Key actions**: `copy`, `paste`, `zoom_in`, `zoom_out`, `zoom_reset`,
`scroll_page_up`, `scroll_page_down`, `logbook`, `search`, `new_tab`, `close_tab`,
`close_pane`, `next_tab`, `prev_tab`, `split_right`, `split_down`, `focus_left`,
`focus_right`, `focus_up`, `focus_down`, `new_bench`, `close_bench`, `hide_bench`, `rename_tab`,
`rename_bench`, `tab_menu`, `setup`, `shed`, `activate_tab_1` … `activate_tab_9`,
`focus_bench_1` … `focus_bench_9`, `search_everywhere` (a project tab's search
popup, in Both), `locate_file` (a project tab's open file shown in the tree). Keys are written like `ctrl-shift-t`,
`alt-left`, `super-space`, `f2`; `"shift shift"` is Shift tapped twice
(`"shift shift" = "none"` turns it off).

**Themes** are TOML files in `~/.config/shed/themes/`: `foreground`, `background`,
`cursor`, `cursor_text`, `selection`, sixteen `ansi` colours, and an optional `[ui]`
section for Shed's own colours (`background`, `tab_active`, `tab_hover`, `text`,
`text_dim`, `divider`, `accent`, `danger`). The built-in `shed-dark` and
`shed-light` are good starting points.

**Global aliases** are in `~/.config/shed/aliases.toml`, as `name = "command"`;
bench and tab aliases are saved with their bench, and the shell's own that you
change in Shed are in `~/.config/shed/shell-aliases.sh`.

## Where things are kept

| What | Where |
| --- | --- |
| Settings, themes, global aliases | `~/.config/shed/` |
| Saved benches (`<name>.toml`, plain TOML you can edit) and their scrollback | `~/.local/share/shed/benches/` |
| What ran when Shed last closed (and the current suite); the order of benches; the suites | `~/.local/share/shed/session.toml`, `order.toml`, `suites.toml` |
| The logbook (SQLite), per-tab shell history, the keeper's log | `~/.local/state/shed/` |
| Pictures from AI prompts and screenshots Claude read (60 days unseen); the last usage limits | `~/.local/state/shed/ai-pictures/`, `ai-limits.json` |
| Claude Code's own sessions (Claude Code keeps them; AI tabs read them) | `~/.claude/projects/` |
| Claude Code sessions deleted in AI tabs (30 days, each with a `restore.txt`) | `~/.local/state/shed/ai-trash/` |
| Unsaved edits of open files, kept aside until saved | `~/.local/state/shed/recovery/` |
| Files and folders deleted in a project tab | The system's trash: `~/.local/share/Trash/` (or the drive's `.Trash-<uid>`), the Trash on macOS |
| Browser extension and its native host | `~/.local/share/shed/browser-extension/`, `browser-host/` |
| Launchers and icons for Shed and each bench (Linux) | `~/.local/share/applications/`, `~/.local/share/icons/` |
| Backups of your setup | `~/.local/share/shed/backups/` |
| The pairing with a nexus (0600, not backed up); the link's log | `~/.local/share/shed/nexus.json`; `~/.local/state/shed/link.log` |

macOS uses the same folders under your home (`~/.config/shed/` and so on).

### Backups

Once a day, while Shed runs (when the keeper starts, and when the day turns),
the keeper copies your setup into `~/.local/share/shed/backups/<date>/`:
`shed.toml`, `aliases.toml`, `shell-aliases.sh`, your themes, every saved bench
and `session.toml` / `order.toml` / `window.toml` (scrollback is left out). The
last 14 backups are kept. Settings files are also always written whole (to a
file beside them, then swapped in), so a crash never leaves one half written; a
`shed.toml` that is a link (dotfiles) stays a link.

```sh
shed backup                  # one now
shed backup list             # the backups there are
shed stop                    # benches are saved first
shed backup restore 2026-11-12
```

A restore puts that backup's files back, after backing up what is there now (a
`…-before-restore` backup), so it can be undone. Benches saved since then and not
in the backup stay as they are.

## Updating

Each part is updated where it runs. From a checkout of Shed's repository
(`git pull` first), it is one command each:

| What | How |
| --- | --- |
| Shed on this computer (Linux) | `tools/reinstall.sh`: builds `shed` and `shedd` in release into `~/.cargo/bin`, then offers to restart Shed (benches are saved first; what runs in them stops, Claude Code sessions too). Safe to run from a Shed terminal. Installed with `cargo install` or a package instead: install the new version the same way, then `shed stop` |
| Shed on a Mac | `packaging/macos/bundle.sh` again, and copy `Shed.app` over the old one; then `shed stop` |
| A nexus, and a server workspace beside it | `shed-nexus-update` as root on the server, or `tools/deploy-nexus.sh root@nexus.example.com` from your computer (see [Deploying a nexus](nexus-deploy.md#backups-and-upgrades)) |
| The web app | Comes with the nexus: reload the page |
| The Android app | `tools/android-install.sh`, with the phone on USB or paired over Wi-Fi (see [android/README.md](../android/README.md#install-on-a-phone)); its sign-in and settings stay |
| Remote tabs' servers | Nothing: Shed copies its new `shedd` there the next time a remote tab connects; the shells there keep running under the keeper that holds them |

After an update the keeper still running is the old one: `shed stop` stops it
(benches are saved first) and the next `shed` starts the new one; `shed`
offers to do that when it finds the old one. Shed's windows and `shed tui` refuse a keeper of another version and
say so, and showing [another workspace](#other-workspaces-in-this-window) in
Shed's window needs the same version there. Workspaces linked to a nexus
reconnect by themselves after it restarts.

## Troubleshooting

- **"The running keeper is from another version of Shed"**: after an update, the
  old keeper is still running. Run `shed stop` (benches are saved first), or answer
  yes when `shed` offers to restart it.
- **Something went wrong**: the keeper writes `~/.local/state/shed/shedd.log`;
  `SHED_LOG=debug shed` logs more. If Shed's windows close by themselves (a
  crash), why is in `~/.local/state/shed/shed.log`, with where it happened; the
  benches keep running, and `shed` opens them again.
- **The keeper at login**: packages include a systemd user unit,
  `systemctl --user enable --now shedd.service`, so the first Shed window opens at
  once. Shells started this way inherit systemd's environment.
- **Shells other than bash and zsh** work as terminals, without the logbook,
  history keys and aliases.
