//! Asking aside through the link: the review takes in a repository the
//! session changed elsewhere, a question about a change's file (or all of
//! them) is answered by a copy of the session (a fake Claude Code, run
//! read-only and not saved), its thread comes with the review, and a
//! thread is cleared. The session's own file is left as it was.

mod common;

use common::*;
use shed_api::calls::*;
use shed_api::state::WorkspaceState;
use shed_api::wire::Policy;

fn bench_tab<'a>(s: &'a WorkspaceState, tab: &str) -> Option<&'a shed_api::state::Tab> {
    s.benches.iter().flat_map(|b| &b.tabs).find(|t| t.id == tab)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn questions_are_asked_aside_through_the_link() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = repo(dir.path());
    // Another repository, which the session wrote a file in.
    let other = dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    std::fs::write(other.join("b.txt"), "b\n").unwrap();

    // The session, as Claude Code keeps it: a prompt, an Edit of the tab's
    // file (from before snapshots: only edited files are in its review),
    // then a Write elsewhere.
    // SAFETY: set before the keeper starts; nothing else in this process sets them.
    unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", dir.path().join("claude-config")) };
    let sessions = shed_ai::sessions::sessions_dir(&folder);
    std::fs::create_dir_all(&sessions).unwrap();
    let b = other.join("b.txt").display().to_string();
    let a = folder.join("a.txt").display().to_string();
    let lines = [
        r#"{"type":"user","uuid":"u1","parentUuid":null,"timestamp":"2026-11-13T08:00:00Z","sessionId":"s1","message":{"role":"user","content":"write b"}}"#.to_string(),
        format!(r#"{{"type":"assistant","uuid":"a0","parentUuid":"u1","timestamp":"2026-11-13T08:00:02Z","sessionId":"s1","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"t0","name":"Edit","input":{{"file_path":"{a}","old_string":"two","new_string":"TWO"}}}}]}}}}"#),
        r#"{"type":"user","uuid":"u0","parentUuid":"a0","timestamp":"2026-11-13T08:00:03Z","sessionId":"s1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t0","content":"Edited"}]}}"#.to_string(),
        format!(r#"{{"type":"assistant","uuid":"a1","parentUuid":"u0","timestamp":"2026-11-13T08:00:05Z","sessionId":"s1","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"t1","name":"Write","input":{{"file_path":"{b}","content":"b\n"}}}}]}}}}"#),
        r#"{"type":"user","uuid":"u2","parentUuid":"a1","timestamp":"2026-11-13T08:00:06Z","sessionId":"s1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"File created"}]}}"#.to_string(),
    ];
    let session_file = sessions.join("s1.jsonl");
    std::fs::write(&session_file, lines.join("\n") + "\n").unwrap();
    let before = std::fs::read(&session_file).unwrap();
    // A fake Claude Code that answers what it is asked, keeping how it ran.
    let log = dir.path().join("run");
    let fake = dir.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> {log}.args\ncat >> {log}.stdin\necho '{{\"type\":\"result\",\"is_error\":false,\"result\":\"Because of the test.\"}}'\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    unsafe { std::env::set_var("SHED_CLAUDE", &fake) };

    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::Full);
    let (mut nexus, _) = accept(&listener).await;
    let call = Call::NewBench(NewBench { name: Some("work".into()), cwd: Some(env.home.display().to_string()) });
    let Reply::Bench(bench) = nexus.call(call).await.unwrap() else { panic!("not a bench") };
    let kind = NewTabKind::Ai(Folder { folder: folder.display().to_string() });
    let Reply::Tab(tab) = nexus.call(Call::NewTab(NewTab { bench: BenchRef::Running(bench.clone()), kind })).await.unwrap() else { panic!("not a tab") };
    nexus.call(Call::AiOpenSession(AiOpenSession { tab: tab.clone(), session: Some("s1".into()) })).await.unwrap();
    nexus
        .state_where("the session shown", |s| bench_tab(s, &tab).is_some_and(|t| matches!(&t.kind, shed_api::state::TabKind::Ai(a) if a.session.as_deref() == Some("s1"))))
        .await;

    // The review: the tab's repository, and the other one, marked.
    let review = || Call::AiReview(TabOnly { tab: tab.clone() });
    let mut read = None;
    for _ in 0..50 {
        let Reply::Review(r) = nexus.call(review()).await.unwrap() else { panic!("not a review") };
        if r.repos.len() == 2 {
            read = Some(r);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let r = read.expect("the other repository is in the review");
    assert_eq!(r.repos.iter().map(|r| r.outside).collect::<Vec<_>>(), [false, true]);
    // A session from before snapshots: it says so, and lists the files it edited.
    assert_eq!(r.fallback, "older");
    assert!(!r.commands && r.repos.iter().all(|r| r.changes.iter().all(|c| !c.meanwhile)));
    assert!(r.repos[1].only_edited);
    let key = r.repos[0].changes[0].key.clone();

    // About a change's file; then about all of them.
    let ask = |about: Option<String>, question: &str| Call::AiAsk(AiAsk { tab: tab.clone(), about, question: question.into() });
    assert_eq!(nexus.call(ask(Some(key.clone()), "Why TWO?")).await.unwrap(), Reply::Text("Because of the test.".into()));
    assert_eq!(nexus.call(ask(None, "All good?")).await.unwrap(), Reply::Text("Because of the test.".into()));
    let args = std::fs::read_to_string(format!("{}.args", log.display())).unwrap();
    for wanted in ["--resume\ns1\n", "--fork-session\n", "--no-session-persistence\n", "--permission-mode\nplan\n", "--disallowed-tools\nEdit\nWrite\nNotebookEdit\nBash\n"] {
        assert!(args.contains(wanted), "{wanted:?} in {args}");
    }
    let asked = std::fs::read_to_string(format!("{}.stdin", log.display())).unwrap();
    assert!(asked.contains("+TWO") && asked.contains("b.txt"), "the diffs go along: {asked}");
    let mut threads = None;
    for _ in 0..50 {
        let Reply::Review(r) = nexus.call(review()).await.unwrap() else { panic!("not a review") };
        if !r.thread.is_empty() && !r.repos[0].changes[0].thread.is_empty() {
            threads = Some(r);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let r = threads.expect("the threads come with the review");
    assert_eq!(r.repos[0].changes[0].thread, [AskTurn { question: "Why TWO?".into(), answer: "Because of the test.".into() }]);
    assert!(r.repos[1].changes[0].thread.is_empty());
    assert_eq!(r.thread.len(), 1);

    // An empty question, or about a change not there, is refused.
    assert!(nexus.call(ask(None, "  ")).await.is_err());
    assert!(nexus.call(ask(Some("/nowhere|worktree|x".into()), "?")).await.is_err());

    // Cleared: that thread only.
    assert_eq!(nexus.call(Call::AiForgetAsked(AiAskAbout { tab: tab.clone(), about: Some(key) })).await.unwrap(), Reply::Done);
    let mut cleared = false;
    for _ in 0..50 {
        let Reply::Review(r) = nexus.call(review()).await.unwrap() else { panic!("not a review") };
        if r.repos[0].changes[0].thread.is_empty() {
            assert_eq!(r.thread.len(), 1);
            cleared = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(cleared, "the file's thread is cleared");
    assert_eq!(std::fs::read(&session_file).unwrap(), before, "the session's file is as it was");
}
