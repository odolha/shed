//! Ask, in an AI tab's review: a question goes to a copy of the session (a
//! separate Claude Code run, read-only, not saved; a fake one here), the
//! thread goes along with a follow-up, and the keeper keeps the questions
//! and answers with the tab, saved with the bench, until cleared. The
//! session's own file is never touched.

mod common;

use std::path::Path;

use common::{Client, start_in};
use shed_model::{AiTab, BenchId, Shed, TabId};
use shed_proto::{AiChange, ClientMsg, Frame, KeeperMsg, ShowTarget};

fn tree_until(c: &mut Client, what: &str, ok: impl Fn(&Shed) -> bool) -> Shed {
    if ok(&c.tree) {
        return c.tree.clone();
    }
    c.until(what, |f, _| match f {
        Frame::Keeper(KeeperMsg::TreeChanged(t)) if ok(t) => Some(t.clone()),
        _ => None,
    })
}

fn ai(t: &Shed, tab: TabId) -> Option<&AiTab> {
    t.tab(tab).and_then(|t| t.ai_info())
}

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
}

#[test]
fn questions_asked_aside_are_kept_with_the_tab_and_leave_the_session_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("lib.rs"), "fn add() {}\n").unwrap();

    // Claude Code's file of the session, as it keeps it.
    let session_file = dir.path().join("claude/projects/work/s1.jsonl");
    std::fs::create_dir_all(session_file.parent().unwrap()).unwrap();
    std::fs::write(&session_file, "{\"type\":\"user\",\"sessionId\":\"s1\"}\n").unwrap();
    let before = std::fs::read(&session_file).unwrap();
    // A fake Claude Code: keeps how it was run and what it was asked, then
    // streams its answer as Claude Code's stream-json does.
    let log = dir.path().join("run");
    let fake = dir.path().join("fake-claude");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nn=$(ls {log}.* 2>/dev/null | wc -l)\nprintf '%s\\n' \"$@\" > {log}.args.$n\ncat > {log}.stdin.$n\n\
             echo '{{\"type\":\"stream_event\",\"event\":{{\"type\":\"content_block_delta\",\"delta\":{{\"type\":\"text_delta\",\"text\":\"Adds \"}}}}}}'\n\
             echo '{{\"type\":\"stream_event\",\"event\":{{\"type\":\"content_block_delta\",\"delta\":{{\"type\":\"text_delta\",\"text\":\"a function.\"}}}}}}'\n\
             echo '{{\"type\":\"result\",\"is_error\":false,\"result\":\"Adds a function.\"}}'\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: only this test binary's AI code reads them.
    unsafe {
        std::env::set_var("SHED_CLAUDE", &fake);
        std::env::set_var("CLAUDE_CONFIG_DIR", dir.path().join("claude"));
    }

    let env = start_in(dir.path(), "shedd.sock");
    let mut c = Client::connect(&env.socket);
    c.msg(ClientMsg::Show(ShowTarget::NewBench { name: Some("asks".into()), cwd: None }));
    let bench: BenchId = c.until("show", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    tree_until(&mut c, "bench", |t| t.bench(bench).is_some());
    c.msg(ClientMsg::NewAiTab { bench, folder: work.clone() });
    let tree = tree_until(&mut c, "ai tab", |t| t.bench(bench).is_some_and(|b| b.tabs.iter().any(|t| t.ai_info().is_some())));
    let tab = tree.bench(bench).unwrap().tabs.iter().find(|t| t.ai_info().is_some()).unwrap().id;

    // Asked as the window asks: about the file's changes, of a copy of "s1".
    let found = shed_review::read(vec![work.clone()], None);
    let about = found.file_key(&found.changes[0]);
    let request = found.explain_request(&found.about(&about));
    let mut streamed = Vec::new();
    let answer = request.ask_question(&work, "s1", None, &[], "What does it add?", &mut |t| streamed.push(t.to_string())).unwrap();
    assert_eq!(answer, "Adds a function.");
    assert_eq!(streamed, ["Adds ", "a function."], "it streams");
    let args = std::fs::read_to_string(format!("{}.args.0", log.display())).unwrap();
    for wanted in ["--resume\ns1\n", "--fork-session\n", "--no-session-persistence\n", "--permission-mode\nplan\n", "--disallowed-tools\nEdit\nWrite\nNotebookEdit\nBash\n"] {
        assert!(args.contains(wanted), "{wanted:?} in {args}");
    }
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Asked { about: about.clone(), question: "What does it add?".into(), answer } });
    let t = tree_until(&mut c, "asked", |t| ai(t, tab).is_some_and(|a| a.asked.len() == 1));

    // A follow-up takes the thread along, from what the keeper keeps.
    let thread = shed_review::thread(&ai(&t, tab).unwrap().asked, &about);
    request.ask_question(&work, "s1", None, &thread, "Is it tested?", &mut |_| {}).unwrap();
    let asked = std::fs::read_to_string(format!("{}.stdin.2", log.display())).unwrap();
    assert!(asked.contains("**Question:** What does it add?\n\n**Answer:** Adds a function.") && asked.ends_with("**Question:** Is it tested?\n"), "{asked}");
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Asked { about: shed_review::ALL.into(), question: "All good?".into(), answer: "Yes.".into() } });
    tree_until(&mut c, "two threads", |t| ai(t, tab).is_some_and(|a| a.asked.len() == 2));
    // The session's own file is as it was: the copies are not saved.
    assert_eq!(std::fs::read(&session_file).unwrap(), before);

    // Saved with the bench, and back with it.
    c.msg(ClientMsg::CloseBench { bench });
    tree_until(&mut c, "closed", |t| t.bench(bench).is_none());
    let saved = std::fs::read_to_string(dir.path().join("benches/asks.toml")).unwrap();
    assert!(saved.contains("What does it add?") && saved.contains("All good?"), "{saved}");
    c.msg(ClientMsg::Show(ShowTarget::LoadAndStart { name: "asks".into() }));
    c.until("loaded", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { .. }) => Some(()),
        _ => None,
    });
    let t = tree_until(&mut c, "back", |t| t.benches.iter().flat_map(|b| &b.tabs).any(|t| t.ai_info().is_some_and(|a| a.asked.len() == 2)));
    let tab = t.benches.iter().flat_map(|b| &b.tabs).find(|t| t.ai_info().is_some()).unwrap().id;

    // Cleared: that thread only.
    c.msg(ClientMsg::AiChange { tab, change: AiChange::ForgetAsked { about: about.clone() } });
    let t = tree_until(&mut c, "cleared", |t| ai(t, tab).is_some_and(|a| a.asked.len() == 1));
    assert_eq!(ai(&t, tab).unwrap().asked[0].0, shed_review::ALL);
}
