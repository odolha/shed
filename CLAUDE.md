# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Shed is a workbench for Linux (X11 and Wayland) and macOS, in Rust: per project a
**bench** (its own window, colour and dock icon) whose **tabs** are terminals (split
into **panes**), project folders (files, editor, search, Git), Claude Code
conversations (AI tabs) or shells on servers (remote tabs). A background keeper
(`shedd`) owns every PTY and Claude Code process; windows (`shed`) draw, and run a
project tab's file and Git work themselves. The Shed window itself is only the
overview ("pegboard") of all benches. Read `docs/architecture.md` before larger changes; `docs/user-guide.md`
describes the product as users see it.

## Commands

```sh
cargo build                          # both binaries: target/debug/shed, target/debug/shedd
cargo clippy --workspace --all-targets  # must stay clean (the libxkbcommon-x11 build warning is expected)
cargo test --workspace               # all tests; the shed-app ones run real bash (and zsh if found)
cargo test -p shed-app --test benches closed_benches   # one integration test, by name filter
cargo test -p shed-save closed_benches_change_tab_by_tab
tools/mac-check.sh                   # clippy for aarch64-apple-darwin from Linux (no linking)
tools/reinstall.sh                   # the user's: fresh release shed+shedd into ~/.cargo/bin, restarts their Shed (agents never run it)
cargo run -p shed-codegen            # after changing crates/shed-api: regenerates the web/Android API types
tools/check-codegen.sh               # fails if those generated types are stale
cargo build -p shed-app --no-default-features --features tui   # shed without windows (CLI + shed tui)
cargo clippy -p shed-app --no-default-features --features tui --all-targets   # must stay clean too
cd web && npm run build && npm test  # the web app (Angular, Node 24.15+); npm run mock + npm start to try it
. tools/android-env.sh; cd android; ./gradlew assembleDebug testDebugUnitTest lintDebug   # the Android app
tools/deploy-nexus.sh USER@HOST      # the user's: updates their nexus server over ssh (pull, build, install, restart; agents never run it)
tools/android-install.sh             # builds the Android app and installs it on the phone over adb (--build-only for just the APK)
tools/e2e.sh                         # end to end, isolated in /tmp/shed-e2e: nexus, keeper, link, web app in headless Chrome
PATH=~/.nvm/versions/node/v24.15.0/bin:$PATH CARGO_TARGET_DIR=target/agent cargo build --release -p shed-nexus   # the nexus with the web app built in (release builds need Node 24.15+; never into target/release)
```

Integration tests live in `crates/shed-keeper/tests/` (protocol, logout) and
`crates/shed-app/tests/` (benches, workspace, logbook). Both drive an in-process
keeper over a real socket with a fake window client (`crates/shed-app/tests/common/mod.rs`:
`start_in`, `Client::connect`, `Client::until`; small helpers such as `tree_until`
are repeated per test file). `crates/shed-nexus/tests/` (account, pairing, relay,
limits) run the nexus in-process with fake links and connectors;
`crates/shed-link/tests/` run a keeper and the link against a fake nexus (one
against the real one).
`crates/shed-emu/tests/replay.rs` replays recordings in `crates/shed-emu/tests/recordings/`.

## Running a dev build safely

The user runs their own Shed on this machine, with the same window titles. A dev
build must never touch it:

```sh
export SHED_RUNTIME_DIR=/tmp/shed-dev XDG_CONFIG_HOME=/tmp/shed-dev/config \
       XDG_DATA_HOME=/tmp/shed-dev/data XDG_STATE_HOME=/tmp/shed-dev/state
./target/debug/shed
./target/debug/shed stop             # with the same env: stops only this keeper
```

- After changing keeper code, `shed stop` (same env) so the next launch starts the new keeper.
- Find dev windows by owning PID (process env `SHED_RUNTIME_DIR`), never by title.
- Stop Shed instances with the scoped `shed stop`, not `pkill`/`kill`.
- Don't send synthetic input or raise windows while the user is at the keyboard.
- `tools/screenshots/take.sh` builds a demo world (fake projects, prompt `you@shed`,
  a made-up Claude session) and retakes `docs/images/*.png` headless, on its own
  Xvfb display (`XVFB=~/.cache/shed-dev/xvfb/root/usr/bin/Xvfb` on this machine), so
  it is safe while the user works. Keys reach that display; mouse clicks do not.
  Screenshots must not show usernames or hostnames. Web app shots:
  `tools/screenshots/web.mjs` (its own headless Chrome against `web/mock/`);
  Android ones come from the Robolectric screen tests (`docs/development.md`).
- Logs: `$XDG_STATE_HOME/shed/shedd.log`; `SHED_LOG=debug`; `shedd --foreground`.
- `shed tui` with the same env talks to the dev keeper; test it through
  `crates/shed-tui/tests/` (TestBackend), not in a terminal the user is using.

## Architecture

Crates (`crates/`), lowest first:

- `shed-model`: the tree (`Shed` → `Bench` → `Tab` → `PaneNode`/`Pane`), ids,
  `BenchColor`, settings (`config.rs`: `shed.toml`, themes, aliases), XDG paths,
  a bench's links as typed (`links.rs`), a bench's tab groups and their
  rearranging (`groups.rs`).
  Built-in themes are `crates/shed-model/themes/*.toml`.
- `shed-proto`: socket framing and messages (`ClientMsg`, `KeeperMsg`, `Frame`).
- `shed-emu`: `Emulator` trait over vendored `alacritty_terminal`, replay snapshot,
  key/mouse encoding (xterm and kitty), OSC 133/7/7777 shell-mark parsing.
- `shed-save`: saved bench TOML (`SavedBench`), layouts as text, rack rules,
  zstd scrollback, `session.toml`.
- `shed-logbook`: SQLite command history (its paths, `tag:` queries); embeds the
  shell hooks `shell/shed.bash` and `shell/shed.zsh` (keep them doing the same
  things; the keeper writes them to the runtime dir and points bash/zsh at them).
- `shed-desktop`: bench icons (SVG template recoloured, resvg) and desktop entries.
- `shed-text`: an editable text buffer (rope, selection, undo, editor edits, reload).
- `shed-project`: a project's file list, folder watching, fuzzy file ranking,
  tree-sitter colouring, search in files, a folder's entries and project roots
  (`folder.rs`), pictures as data (`picture.rs`), unsaved edits kept aside
  (`recovery.rs`).
- `shed-markdown`: Markdown parsed into blocks to draw (`parse` for Claude's
  answers, `parse_doc` for files: footnotes, pictures, diagrams, math, HTML as
  text, anchors), HTML/text for the clipboard; feature `render` turns Mermaid,
  Graphviz and math into pictures (`render.rs`). Drawn by
  `shed-app/src/md_draw.rs` (AI tab and `md_view.rs`, a Markdown file's View).
- `shed-ai`: Claude Code conversations from its stream-json events and session
  files, the sessions list's rows (`listing.rs`); the keeper runs `claude` per
  AI tab (`shed-keeper/src/server/ai.rs`).
- `shed-git`: Git through the `git` program (status, diffs, hunk patches,
  commits, branches, log), diff rows and changed files by folder (`layout.rs`),
  a Git panel's data and blocking operations (`session.rs`); the UI is
  `shed-app/src/project_git.rs`.
- `shed-review`: an AI tab's review as data (changes by layer, keys, Viewed,
  explain requests); the UI is `shed-app/src/ai_review.rs`.
- `shed-keeper`: `shedd`. Nearly everything is in `src/server.rs`.
- `shed-client`: talking to the keeper without GPUI: `keeper_conn.rs` (socket
  connection; starts `shedd` if needed; version check), `cli.rs` (blocking
  `request`, the CLI's keeper commands: status, list, stop, …), `bench_edit.rs`
  (edits to running or closed benches), `pegboard.rs` (the pegboard's list and
  filter), `remote.rs` (remote shells over ssh).
- `shed-tui`: `shed tui`, Shed in a terminal (ratatui + crossterm): `App`
  (`app.rs`) takes `Event`s and draws into a ratatui frame; `run.rs` is the
  real terminal. Tested against an in-process keeper on `TestBackend`
  (`tests/tui.rs`). Never run it in the user's terminal.
- `shed-app`: `shed` binary: GPUI windows and the CLI. Features `gui` (GPUI,
  the window modules, `gui.rs` starts them) and `tui`, both default; without
  `gui` plain `shed` runs the TUI.
- `shed-api`: the nexus API's JSON types (frames, state, calls, topics, HTTP).
- `shed-codegen`: generates the TypeScript (`web/src/api/gen/`) and Kotlin
  (`android/…/api/Api.kt`) types from `shed-api`; never edit those by hand.
- `shed-link`: `shed link`, a workspace's link to a nexus (no GPUI): keeper
  client (`ClientKind::Link`) and WSS client; `run.rs` (the task owning tree,
  subscriptions, watched terminals), `state.rs` (tree → `shed_api` state,
  private tabs scrubbed), `calls/` (calls → `ClientMsg`s, files, Git, logbook,
  AI; `render.rs` Markdown diagrams and math as PNGs for the apps), `screen.rs` (terminals as styled text, key encoding), `topics.rs`,
  `notify.rs`, `pairing.rs` (`shed nexus join/status/leave`). The keeper starts
  it (`link_loop` in `server.rs`). Tests: `crates/shed-link/tests/` (fake nexus;
  one with the real one).
- `shed-nexus`: `shed-nexus` binary, the server workspaces link to (axum,
  SQLite); reads only the API's envelope (`src/raw.rs`). Release builds carry
  the web app (`build.rs` builds `web/` with npm into `OUT_DIR`, `src/web.rs`
  serves it; debug builds skip it unless `SHED_NEXUS_WEB=1`,
  `SHED_NEXUS_NO_WEB=1` skips it always). `packaging/nexus/install.sh` deploys
  it. See `docs/nexus-plan.md`, `docs/nexus-deploy.md`.

Outside `crates/`: `web/` is the web app the nexus serves (Angular, signals,
zoneless; `web/README.md`, `web/mock/` a pretend nexus); `android/` the Android
app (Kotlin, Compose, UnifiedPush; `android/README.md`). Both are connectors:
they speak only the nexus API.

### How a change flows

Every mutation goes through the keeper; windows render from the tree it broadcasts.

1. A window or CLI sends a `ClientMsg` (`shed-proto/src/lib.rs`).
2. `Keeper::handle_msg` in `shed-keeper/src/server.rs` mutates `State.tree` (under
   `self.lock()`) and calls `broadcast_tree()`, which sends `KeeperMsg::TreeChanged`
   to every client.
3. In the app, `AppState` (`shed-app/src/state.rs`, one GPUI entity) stores the tree
   and opens, closes or updates windows; views re-render from it.

Closed (saved, not running) benches are edited differently: the app sends
`ClientMsg::EditSaved { name, edit: SavedEdit }`; `Keeper::edit_saved` loads the
file, applies the edit through `SavedBench` methods in `shed-save`, and saves it.
The pegboard reads closed benches from `KeeperMsg::Pegboard(PegboardInfo)`, kept in
the `PegboardData` GPUI global. UI that edits a bench (`pegboard.rs`,
`setup_panel.rs`) says what changes as a `shed_client::BenchEdit` and lets
`to_msg(&BenchRef)` pick the message (`BenchRef::Running` live, `Saved` as
`EditSaved`); `shed_client::pegboard::list` makes the pegboard's filtered list.

Terminal bytes bypass control messages: `Frame::Input`/`Frame::Output` carry raw
bytes per pane. The keeper runs an emulator per pane (answers terminal queries,
produces replay on attach); each window runs its own emulator per visible pane
(`terminal_view.rs`), fed by `KeeperMsg::Replay` then live output.

### shed-app map

- `main.rs`: CLI (clap) and app start; the window process is single-instance
  (a second `shed` asks the keeper to `Show` something instead). The keeper
  connection and the CLI's keeper commands are in `shed-client`.
- `state.rs`: `AppState`: tree, settings, per-pane `TerminalView`s, window handles,
  notices; handles every `KeeperMsg`.
- `shed_window.rs` hosts `pegboard.rs` (the overview: bench rows, tab cards,
  menus, drag and drop, inline editors). `bench_window.rs`: a bench's window (tab
  bar, splits). `setup_panel.rs`: startup/teardown/aliases drawer.
  `logbook_view.rs`: Ctrl+R history. `project_view.rs`: a project tab (file
  tree, open files, following the disk; tabs have a `TabKind`,
  project tabs no panes); `project_search.rs`: its search popup (text, file
  names or both; Ctrl+Shift+F, Ctrl+P, double Shift) and the results panel;
  `project_files.rs`: the tree's file commands (rename, delete to the trash,
  duplicate, cut/copy/paste, drag and drop), on `shed_project::ops`. `text_view.rs`: the editor view over a `shed-text` buffer.
  `ai_view.rs`: an AI tab (sessions, conversation, prompt). `menu.rs`: shared context menus and tooltips.
  `line_editor.rs`: the single-line text field. `actions.rs`: keybindings.
  `window_place.rs`: windows reopen at their last size, position and state.
- `theme.rs`: `UiColors` (chrome colours from the theme's `[ui]` section, with
  `accent` and `danger`). Use `ui.ink(color)` for text/icons in a bench or tag
  colour, so they stay readable on light themes.
- `assets.rs`: UI icons from `assets/icons/ui/*.svg`; a new icon must be added to
  the `icons![...]` list there. Use them with `svg().path(icon("name"))`.

### Vendored crates

`vendor/` holds patched `alacritty_terminal` (read-only accessors for replay),
`gpui_ce_wgpu` (first full-window quad becomes the clear colour; border-only quads
drawn as edge strips), `gpui_ce_render` (quads rasterized only inside their clip)
and `gpui_ce_linux` (copies can carry HTML; X11: key releases not dropped; windows open where asked,
maximized or full screen, and report their real position; an idle window's frame
timer parks), wired in through
`[patch.crates-io]`. Each has a `SHED_PATCHES.md`; patched lines are marked
`// Shed patch`. GPUI is `gpui-ce =0.3.0`, pinned exactly.

## Rules

- **Protocol**: postcard encodes enum variants by position. Append new variants at
  the end of their enum, never reorder, bump `PROTOCOL_VERSION` with any message
  change. `Hello`, `Shutdown` and `Error` keep their positions (a test pins them).
- **Saved files** (`shed-save`, `shed-model` config): new fields need serde
  defaults so older files still load.
- **Drawing**: keep a frame to one window-sized layer; every extra full-window
  quad costs ~4 ms on integrated GPUs with fractional scaling. Never use
  `.opacity()`: gpui-ce draws it through a window-sized offscreen layer per
  element; dim with colour alpha instead. Every hover change redraws the whole
  window, so a frame must stay cheap (`SHED_PERF=1 SHED_PERF_FRAMES=60` measures it).
- **UI**: actions get icon + text where there is room; icon-only is for mode
  toggles (with a tooltip). Shed's accent is coral, kept distinct from `danger` red;
  destructive actions use `danger` and ask first (with "…" in the label).
  Everything clickable shows the pointing hand (`.cursor_pointer()`; painted
  controls set it on a hitbox, as `scrollbar.rs` does).
- **Docs**: a visible change updates `docs/user-guide.md` (and screenshots); a
  change in how things work updates `docs/architecture.md`; build/test changes
  update `docs/development.md`. Same commit as the code. Something done from
  `docs/roadmap.md` comes off it; `docs/history/` holds past plans, not updated.
- **Commits**: a sentence-case summary of what changed for the user, no
  conventional-commit prefix; bullet details in the body.
- **Platforms**: Linux and macOS (Windows via WSL may come later). OS-specific
  code is kept to `shed-keeper/src/procinfo.rs`, `shed-keeper/src/idle.rs`, `shed-client/src/keeper_conn.rs` (peer pid),
  `shed-model/src/paths.rs`, `shed-desktop` (Linux desktop entries),
  `shed-app/src/macos.rs` (menus, Dock) and `cfg!`s for keys, fonts and the
  primary selection. Keep `tools/mac-check.sh` clean; CI runs both.

## Packaging

`packaging/deb/build.sh` builds the `shed-terminal` .deb (Debian already has a
`shed` package); `packaging/arch/PKGBUILD` builds `shed-terminal-git` from GitHub;
`packaging/linux/` has the desktop entry (`dev.shed`), optional `shedd.service`;
`packaging/macos/bundle.sh` builds `Shed.app` on a Mac.
App icons: `cargo run -p shed-desktop --example app_icons -- <dir>`.
