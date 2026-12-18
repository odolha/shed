//! Searching the conversations of an AI tab's folder through the link:
//! results grouped by conversation, positions in UTF-16 units, private
//! tabs' sessions never found, and queries kept within limits.

mod common;

use common::*;
use shed_api::ErrorCode;
use shed_api::calls::*;
use shed_api::state::WorkspaceState;
use shed_api::wire::Policy;

fn bench_tab<'a>(s: &'a WorkspaceState, tab: &str) -> Option<&'a shed_api::state::Tab> {
    s.benches.iter().flat_map(|b| &b.tabs).find(|t| t.id == tab)
}

fn write_session(dir: &std::path::Path, id: &str, at: &str, prompt: &str, answer: &str) {
    let lines = [
        serde_json::json!({"type": "user", "uuid": format!("{id}-p"), "parentUuid": null, "timestamp": at, "sessionId": id, "message": {"role": "user", "content": prompt}}),
        serde_json::json!({"type": "assistant", "uuid": format!("{id}-a"), "parentUuid": format!("{id}-p"), "timestamp": at, "sessionId": id, "message": {"role": "assistant", "content": [{"type": "text", "text": answer}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(dir.join(format!("{id}.jsonl")), text).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conversations_are_searched_through_the_link() {
    let dir = tempfile::tempdir().unwrap();
    // SAFETY: set before the keeper starts; nothing else in this process sets it.
    unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", dir.path().join("claude-config")) };
    unsafe { std::env::set_var("SHED_CLAUDE", "/nonexistent/claude") };
    let folder = dir.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let sessions = shed_ai::sessions::sessions_dir(&folder);
    std::fs::create_dir_all(&sessions).unwrap();
    write_session(&sessions, "s1", "2026-11-13T08:00:00Z", "🦀 fix the Shelf colours", "The shelf is coral now.");
    write_session(&sessions, "s2", "2026-11-14T08:00:00Z", "plan the shelf of secrets", "Planned.");
    write_session(&sessions, "s3", "2026-11-15T08:00:00Z", "nothing about it", "Right.");

    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::Full);
    let (mut nexus, _) = accept(&listener).await;
    let call = Call::NewBench(NewBench { name: Some("work".into()), cwd: Some(env.home.display().to_string()) });
    let Reply::Bench(bench) = nexus.call(call).await.unwrap() else { panic!("not a bench") };
    let mut tabs = Vec::new();
    for _ in 0..2 {
        let kind = NewTabKind::Ai(Folder { folder: folder.display().to_string() });
        let Reply::Tab(tab) = nexus.call(Call::NewTab(NewTab { bench: BenchRef::Running(bench.clone()), kind })).await.unwrap() else { panic!("not a tab") };
        nexus.state_where("the new tab", |s| bench_tab(s, &tab).is_some()).await;
        tabs.push(tab);
    }
    let (here, other) = (tabs[0].clone(), tabs[1].clone());
    let search = |tab: &str, query: &str| Call::AiSearch(AiSearch { tab: tab.into(), query: query.into(), limit: None });

    let Reply::AiFound(found) = nexus.call(search(&here, "SHELF")).await.unwrap() else { panic!("not found") };
    assert!(found.complete);
    assert_eq!((found.read, found.total), (3, 3));
    let ids: Vec<&str> = found.conversations.iter().map(|c| c.session.as_str()).collect();
    assert_eq!(ids, ["s2", "s1"], "newest first");
    let s1 = &found.conversations[1];
    assert_eq!(s1.hits.len(), 2, "the prompt and the answer");
    let hit = &s1.hits[0];
    assert_eq!((hit.role.as_str(), hit.session.as_str(), hit.nth), ("user", "s1", 0));
    // The crab is two UTF-16 units: "🦀 fix the " is 11.
    assert_eq!(hit.ranges, [11, 16]);
    let units: Vec<u16> = hit.text.encode_utf16().collect();
    assert_eq!(String::from_utf16(&units[11..16]).unwrap(), "Shelf");
    assert_eq!(s1.hits[1].role, "assistant");

    // The other tab shows s2, then goes private: s2 is never found from outside.
    nexus.call(Call::AiOpenSession(AiOpenSession { tab: other.clone(), session: Some("s2".into()) })).await.unwrap();
    let on_s2 = |s: &WorkspaceState| bench_tab(s, &other).is_some_and(|t| matches!(&t.kind, shed_api::state::TabKind::Ai(a) if a.session.as_deref() == Some("s2")));
    nexus.state_where("the other tab on s2", on_s2).await;
    nexus.call(Call::SetPrivate(SetPrivate { bench: BenchRef::Running(bench.clone()), tab: other.clone(), private: true })).await.unwrap();
    nexus.state_where("the other tab private", |s| bench_tab(s, &other).is_none_or(|t| t.private)).await;
    let Reply::AiFound(found) = nexus.call(search(&here, "shelf")).await.unwrap() else { panic!("not found") };
    let ids: Vec<&str> = found.conversations.iter().map(|c| c.session.as_str()).collect();
    assert_eq!(ids, ["s1"], "a private tab's session is not searched");
    let Reply::AiFound(found) = nexus.call(search(&here, "secrets")).await.unwrap() else { panic!("not found") };
    assert!(found.conversations.is_empty());
    // Nor is anything searched from the private tab.
    assert_eq!(nexus.call(search(&other, "shelf")).await.unwrap_err().code, ErrorCode::Forbidden);

    // Limits: an empty query, one too long, a cap on conversations.
    assert_eq!(nexus.call(search(&here, "  ")).await.unwrap_err().code, ErrorCode::Invalid);
    let long = "x".repeat(MAX_AI_QUERY as usize + 1);
    assert_eq!(nexus.call(search(&here, &long)).await.unwrap_err().code, ErrorCode::Invalid);
    let one = Call::AiSearch(AiSearch { tab: here.clone(), query: "t".into(), limit: Some(1) });
    let Reply::AiFound(found) = nexus.call(one).await.unwrap() else { panic!("not found") };
    assert_eq!(found.conversations.len(), 1);
    assert!(!found.complete, "stopped at the limit");
    // Not an AI tab.
    let kind = NewTabKind::Terminal(OptionalFolder { folder: None });
    let Reply::Tab(term) = nexus.call(Call::NewTab(NewTab { bench: BenchRef::Running(bench.clone()), kind })).await.unwrap() else { panic!("not a tab") };
    nexus.state_where("the terminal", |s| bench_tab(s, &term).is_some()).await;
    assert_eq!(nexus.call(search(&term, "shelf")).await.unwrap_err().code, ErrorCode::Invalid);
}
