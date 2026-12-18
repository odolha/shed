//! The terminal interface against a real keeper (in this process, with real
//! bash), driven through its events and drawn on ratatui's test backend:
//! no terminal is touched.

mod common;

use common::*;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use shed_proto::ShowTarget;
use shed_tui::Screen;

#[test]
fn a_bench_a_new_tab_and_a_command_echoed() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut h = Harness::new(dir.path());

    // The keeper makes the bench and tells this client to show it.
    h.app.start(ShowTarget::NewBench { name: Some("tui".into()), cwd: Some(work.clone()) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);

    // A new terminal tab: Ctrl+B, then c.
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('c'), KeyModifiers::NONE);
    h.until("the second tab, shown", |a| tabs(a) == 2 && a.active_tab().is_some_and(|t| a.current_bench().unwrap().tabs[1].id == t.id));
    let pane = h.app.focused_pane().unwrap();
    h.until("its prompt", |a| a.pane_text(pane).is_some_and(|t| t.contains('$')));

    h.type_text("echo hi\n");
    h.until("hi on a line of its own", |a| a.pane_text(pane).is_some_and(|t| t.lines().any(|l| l.trim() == "hi")));

    // Drawn: the tab bar names the bench, the pane shows the output.
    h.draw();
    let screen = h.screen_text();
    assert!(screen.lines().next().unwrap().contains("tui"), "{screen}");
    assert!(screen.lines().any(|l| l.trim() == "hi"), "{screen}");

    // Split it: two panes side by side, a line between them.
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('%'), KeyModifiers::NONE);
    h.until("the split", |a| a.active_tab().is_some_and(|t| t.panes.len() == 2));
    h.draw();
    assert!(h.screen_text().contains('│'));

    // The benches screen lists it; Esc goes back.
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('s'), KeyModifiers::NONE);
    h.until("the benches", |a| a.screen == Screen::Benches);
    assert!(h.screen_text().contains("running · shown here"), "{}", h.screen_text());
    h.key(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(h.app.screen, Screen::Bench);

    // Leaving: C-b d quits the interface; the keeper keeps the bench.
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('d'), KeyModifiers::NONE);
    assert!(h.app.quit);
}

#[test]
fn the_tab_menu_duplicates_a_tab() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut h = Harness::new(dir.path());
    h.app.start(ShowTarget::NewBench { name: Some("dup".into()), cwd: Some(work.clone()) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('%'), KeyModifiers::NONE);
    h.until("the split", |a| a.active_tab().is_some_and(|t| t.panes.len() == 2));
    let first = h.app.active_tab().unwrap().id;

    // C-b m, then the item by name: a copy to the right, shown, split the same.
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('m'), KeyModifiers::NONE);
    h.type_text("duplicate\n");
    h.until("the copy", |a| tabs(a) == 2);
    h.until("the copy, shown", |a| a.active_tab().is_some_and(|t| t.id != first && t.panes.len() == 2));
    assert_eq!(h.app.current_bench().unwrap().tabs[0].id, first);
}

#[test]
fn a_project_tab_lists_files_and_opens_one_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("proj");
    std::fs::create_dir_all(work.join("src")).unwrap();
    std::fs::write(work.join("src/main.rs"), "fn main() {\n    println!(\"hello\");\n}\n").unwrap();
    std::fs::write(work.join("README.md"), "# proj\n").unwrap();
    let mut h = Harness::new(dir.path());
    h.app.start(ShowTarget::NewBench { name: Some("p".into()), cwd: Some(work.clone()) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);
    let bench = h.app.current_bench().unwrap().id;
    h.app.send(shed_proto::ClientMsg::NewProjectTab { bench, root: work.clone() });
    h.until("the project tab", |a| a.active_tab().is_some_and(|t| t.project_info().is_some()));
    h.until_screen("src");
    h.until_screen("README.md");

    // Open by name: o, part of the name, Enter: the file shows.
    h.key(KeyCode::Char('o'), KeyModifiers::NONE);
    h.type_text("main");
    h.until_screen("src/main.rs");
    h.key(KeyCode::Enter, KeyModifiers::NONE);
    h.until_screen("println!(\"hello\")");
}

#[test]
fn bookmarks_are_listed_and_gone_to() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(work.join("src")).unwrap();
    let text: String = (1..=80).map(|n| format!("line number {n}\n")).collect();
    std::fs::write(work.join("src/lib.rs"), text).unwrap();
    let mut h = Harness::new(dir.path());
    h.app.start(ShowTarget::NewBench { name: Some("marks".into()), cwd: Some(work.clone()) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);
    let bench = h.app.current_bench().unwrap().id;
    let mark = shed_model::Bookmark::file(work.join("src/lib.rs"), Some(60));
    h.app.send(shed_proto::ClientMsg::AddBookmark { bench, bookmark: mark });
    h.until("bookmarked", |a| a.current_bench().is_some_and(|b| b.bookmarks.len() == 1));

    // C-b b lists them; choosing one opens a project tab for its file, at its line.
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('b'), KeyModifiers::NONE);
    h.until_screen("lib.rs:60");
    h.key(KeyCode::Enter, KeyModifiers::NONE);
    h.until("a project tab", |a| a.active_tab().is_some_and(|t| t.project_info().is_some()));
    h.until_screen("line number 60");

    // m in the file bookmarks the line marked (already a bookmark: not
    // twice), or the one at the top of the view.
    h.key(KeyCode::Char('m'), KeyModifiers::NONE);
    h.until_screen("bookmarked lib.rs:60");
    h.key(KeyCode::PageDown, KeyModifiers::NONE);
    h.key(KeyCode::Char('m'), KeyModifiers::NONE);
    h.until("bookmarked again", |a| a.current_bench().is_some_and(|b| b.bookmarks.len() == 2));
    let second = h.app.current_bench().unwrap().bookmarks[1].clone();
    assert!(matches!(second.kind, shed_model::BookmarkKind::File { line: Some(l), .. } if l > 60), "{second:?}");
}

#[test]
fn benches_park_and_parked_ones_hide_unless_they_run() {
    use shed_model::{Bench, BenchColor, BenchId, Pane, PaneId, Tab};
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    // A closed bench, parked.
    let tab = Tab::with_pane(Pane::new(PaneId::new(), work.clone()));
    let old = Bench {
        id: BenchId::new(),
        name: "old".into(),
        color: BenchColor::Teal,
        badge: None,
        cwd: work.clone(),
        active_tab: tab.id,
        tabs: vec![tab],
        aliases: Default::default(),
        closing: false,
        launcher: "old".into(),
        window: None,
        started: false,
        links: Vec::new(),
        bookmarks: Vec::new(),
        parked: true,
    };
    let saved = shed_save::SavedBench::from_bench(&old, |_| Default::default());
    shed_save::Store::new(dir.path().join("benches")).save(&saved, &[]).unwrap();
    let mut h = Harness::new(dir.path());
    h.app.start(ShowTarget::NewBench { name: Some("tui-park".into()), cwd: Some(work) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('s'), KeyModifiers::NONE);
    h.until_screen("parked · closed");

    // H leaves the parked closed bench out.
    h.key(KeyCode::Char('H'), KeyModifiers::NONE);
    h.draw();
    assert!(!h.screen_text().contains(" old "), "{}", h.screen_text());
    // p parks the running one, which stays listed.
    h.key(KeyCode::Char('p'), KeyModifiers::NONE);
    h.until("parked", |a| a.current_bench().is_some_and(|b| b.parked));
    h.until_screen("parked · running");
    // H again lists every bench.
    h.key(KeyCode::Char('H'), KeyModifiers::NONE);
    h.until_screen("parked · closed");
}

#[test]
fn s_switches_suites_after_asking_and_lists_the_suite_only() {
    use shed_model::{Bench, BenchColor, BenchId, Pane, PaneId, Suite, Tab};
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    // A closed bench, alone in the suite "side"; "other" closed outside it.
    let store = shed_save::Store::new(dir.path().join("benches"));
    for name in ["side-bench", "other"] {
        let tab = Tab::with_pane(Pane::new(PaneId::new(), work.clone()));
        let bench = Bench {
            id: BenchId::new(),
            name: name.into(),
            color: BenchColor::Teal,
            badge: None,
            cwd: work.clone(),
            active_tab: tab.id,
            tabs: vec![tab],
            aliases: Default::default(),
            closing: false,
            launcher: name.into(),
            window: None,
            started: false,
            links: Vec::new(),
            bookmarks: Vec::new(),
            parked: false,
        };
        store.save(&shed_save::SavedBench::from_bench(&bench, |_| Default::default()), &[]).unwrap();
    }
    store.save_suites(&[Suite { name: "side".into(), benches: vec!["side-bench".into()] }]).unwrap();
    let mut h = Harness::new(dir.path());
    h.app.start(ShowTarget::NewBench { name: Some("tui-here".into()), cwd: Some(work) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);
    h.key(KeyCode::Char('b'), KeyModifiers::CONTROL);
    h.key(KeyCode::Char('s'), KeyModifiers::NONE);
    h.until_screen("other");

    // S: the suites, All Benches; choosing "side" asks, naming what closes.
    h.key(KeyCode::Char('S'), KeyModifiers::NONE);
    h.until_screen("All Benches");
    h.key(KeyCode::Enter, KeyModifiers::NONE);
    h.until_screen("Close 1 bench: tui-here");
    h.key(KeyCode::Enter, KeyModifiers::NONE);
    h.until("switched", |a| a.tree.suite.as_deref() == Some("side") && a.tree.benches.iter().any(|b| b.name == "side-bench") && !a.tree.benches.iter().any(|b| b.name == "tui-here"));

    // This suite only: "other" (closed, outside) goes; the suite's bench stays.
    h.key(KeyCode::Char('S'), KeyModifiers::NONE);
    h.until_screen("List this suite's benches only");
    h.key(KeyCode::Down, KeyModifiers::NONE);
    h.key(KeyCode::Down, KeyModifiers::NONE);
    h.key(KeyCode::Enter, KeyModifiers::NONE);
    h.until_screen("Only the current suite's benches listed");
    let screen = h.screen_text();
    assert!(screen.contains("side-bench") && !screen.contains(" other "), "{screen}");
}
