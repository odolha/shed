//! Searching the conversations' text from an AI tab's sessions list in the
//! terminal interface, and opening a result: its session, at the message.
//! (A test binary of its own: it points Claude Code's folder elsewhere.)

mod common;

use common::*;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use shed_proto::{ClientMsg, ShowTarget};
use shed_tui::Screen;

fn write_session(dir: &std::path::Path, id: &str, at: &str, messages: &[(&str, &str)]) {
    let mut lines = vec![serde_json::json!({"type": "ai-title", "aiTitle": format!("Talk {id}"), "sessionId": id}).to_string()];
    let mut parent: Option<String> = None;
    for (n, (role, text)) in messages.iter().enumerate() {
        let uuid = format!("{id}-{n}");
        let content = if *role == "user" { serde_json::json!(text) } else { serde_json::json!([{"type": "text", "text": text}]) };
        lines.push(serde_json::json!({"type": role, "uuid": uuid, "parentUuid": parent, "timestamp": at, "sessionId": id, "message": {"role": role, "content": content}}).to_string());
        parent = Some(uuid);
    }
    std::fs::write(dir.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
}

#[test]
fn conversations_are_searched_and_a_result_opens_at_its_message() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: set before the keeper starts; this binary's only test.
    unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", dir.path().join("claude-config")) };
    unsafe { std::env::set_var("SHED_CLAUDE", "/nonexistent/claude") };
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let sessions = shed_ai::sessions::sessions_dir(&work);
    std::fs::create_dir_all(&sessions).unwrap();
    write_session(&sessions, "s1", "2026-11-13T08:00:00Z", &[("user", "plan the garden"), ("assistant", "Planned.")]);
    let mut long: Vec<(&str, String)> = (0..60).map(|n| ("assistant", format!("Step {n} of the build."))).collect();
    long.insert(0, ("user", "fix the build".into()));
    long[20] = ("assistant", "The zanzibar flag is set in build.rs.".into());
    let long: Vec<(&str, &str)> = long.iter().map(|(r, t)| (*r, t.as_str())).collect();
    write_session(&sessions, "s2", "2026-11-12T08:00:00Z", &long);

    let mut h = Harness::new(dir.path());
    h.app.start(ShowTarget::NewBench { name: Some("talks".into()), cwd: Some(work.clone()) });
    h.until("the bench", |a| a.screen == Screen::Bench && tabs(a) == 1);
    let bench = h.app.current_bench().unwrap().id;
    h.app.send(ClientMsg::NewAiTab { bench, folder: work.clone() });
    h.until("the AI tab", |a| a.active_tab().is_some_and(|t| t.ai_info().is_some()));

    // Alt+S lists the sessions; t searches their text.
    h.key(KeyCode::Char('s'), KeyModifiers::ALT);
    h.until_screen("Talk s1");
    h.key(KeyCode::Char('t'), KeyModifiers::NONE);
    h.until_screen("Search the conversations");
    h.type_text("ZANZIBAR\n");
    h.until_screen("Talk s2");
    let screen = h.screen_text();
    assert!(screen.contains("Claude: The zanzibar flag is set in build.rs."), "{screen}");
    assert!(!screen.contains("Talk s1"), "only the conversation that has it: {screen}");

    // The hit (under its conversation's row): its session opens, at the message.
    h.key(KeyCode::Down, KeyModifiers::NONE);
    h.key(KeyCode::Enter, KeyModifiers::NONE);
    h.until("s2 shown", |a| a.active_tab().and_then(|t| t.ai_info()).is_some_and(|ai| ai.session.as_deref() == Some("s2")));
    h.until_screen("The zanzibar flag is set");
    // Scrolled up to it: the conversation's last answer is out of view.
    assert!(!h.screen_text().contains("Step 59 of the build."), "{}", h.screen_text());
}
