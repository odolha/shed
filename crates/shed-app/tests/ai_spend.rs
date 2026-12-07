//! An AI tab's spending stop end to end, with a stand-in for Claude Code
//! that reports usage past the stop mid-turn: the turn is stopped as Stop
//! does, a notice says why, queued messages wait, a turn Claude starts by
//! itself is held, a new message waits unless the user says to go on, and
//! raising the stop lets everything go again.

mod common;

use std::os::unix::fs::PermissionsExt;

use common::{Client, start_in};
use shed_ai::Entry;
use shed_model::{AiActivity, BenchId, PaceStop, Shed, SpendStop, TabId};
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

fn ai(t: &Shed, tab: TabId) -> shed_model::AiTab {
    t.tab(tab).and_then(|t| t.ai_info()).cloned().unwrap()
}

/// Follows the conversation until `done` says so.
fn entries_until(c: &mut Client, tab: TabId, entries: &mut Vec<Entry>, what: &str, done: impl Fn(&[Entry]) -> bool) {
    if done(entries) {
        return;
    }
    c.until(what, |f, _| {
        if let Frame::Keeper(KeeperMsg::AiUpdate { tab: t, from, entries: e, .. }) = f
            && *t == tab
        {
            entries.truncate(*from as usize);
            entries.extend(e.iter().cloned());
        }
        done(entries).then_some(())
    });
}

fn notices(entries: &[Entry], start: &str) -> usize {
    entries.iter().filter(|e| matches!(e, Entry::Notice { text, .. } if text.starts_with(start))).count()
}

fn log_lines(log: &std::path::Path, start: &str) -> usize {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter(|l| l.starts_with(start)).count()
}

#[test]
fn a_spending_stop_stops_holds_and_lets_go() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("claude.log");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // Every turn reports 85 % of the 5-hour window used. "work" goes on until
    // interrupted; after the first interrupt Claude goes on by itself once (as
    // when background work finishes), until interrupted again.
    let fake = dir.path().join("claude");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, sys, threading, time
log = open("{log}", "a")
def out(m):
    print(json.dumps(m), flush=True)
def usage():
    out({{"type": "rate_limit_event", "rate_limit_info": {{"unifiedWindows": {{"five_hour": {{"utilization": 0.85, "resetsAt": {five}}}, "seven_day": {{"utilization": 0.2, "resetsAt": {week}}}}}}}}})
def turn(text):
    out({{"type": "system", "subtype": "init", "session_id": "s-spend", "model": "claude-test", "cwd": "{cwd}"}})
    out({{"type": "assistant", "message": {{"id": "m" + str(time.time()), "content": [{{"type": "text", "text": text}}]}}}})
    usage()
interrupts = 0
for line in sys.stdin:
    m = json.loads(line)
    if m.get("type") == "control_request":
        sub = m["request"]["subtype"]
        if sub == "initialize":
            out({{"type": "control_response", "response": {{"subtype": "success", "request_id": m["request_id"], "response": {{"commands": [], "models": []}}}}}})
        elif sub == "interrupt":
            interrupts += 1
            log.write("interrupt\n"); log.flush()
            out({{"type": "result", "subtype": "error_during_execution", "duration_ms": 10}})
            if interrupts == 1:
                threading.Timer(1.0, lambda: turn("Back by myself")).start()
    elif m.get("type") == "user":
        text = m["message"]["content"]
        log.write("user " + text + "\n"); log.flush()
        turn("On it: " + text)
        if text != "work":
            out({{"type": "result", "subtype": "success", "duration_ms": 10, "total_cost_usd": 0.01}})
"#,
            log = log.display(),
            cwd = dir.path().display(),
            five = now + 3600,
            week = now + 86400,
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: only the keeper's AI code reads it, and only this test sets it.
    unsafe { std::env::set_var("SHED_CLAUDE", &fake) };
    // shed.toml's stop, which the tab follows.
    std::fs::write(dir.path().join("shed.toml"), "[ai]\nstop_5h = 80\n").unwrap();

    let env = start_in(dir.path(), "shedd.sock");
    let mut c = Client::connect(&env.socket);
    c.msg(ClientMsg::Show(ShowTarget::NewBench { name: Some("ai".into()), cwd: None }));
    let bench: BenchId = c.until("show", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    tree_until(&mut c, "bench", |t| t.bench(bench).is_some());
    c.msg(ClientMsg::NewAiTab { bench, folder: dir.path().to_path_buf() });
    let tree = tree_until(&mut c, "ai tab", |t| t.bench(bench).is_some_and(|b| b.tabs.iter().any(|t| t.ai_info().is_some())));
    let tab = tree.bench(bench).unwrap().tabs.iter().find(|t| t.ai_info().is_some()).unwrap().id;
    c.msg(ClientMsg::AiWatch { tab });
    let tree = tree_until(&mut c, "shed.toml's stop", |t| ai(t, tab).spend_default.five_hour == Some(80));
    assert_eq!((ai(&tree, tab).spend, ai(&tree, tab).held), (None, None), "follows shed.toml; nothing known yet");

    // A turn reports usage past the stop: stopped, as Stop does, and said so.
    // The message sent meanwhile waits in the queue, and stays there.
    let mut entries = Vec::new();
    c.msg(ClientMsg::AiSend { tab, text: "work".into(), images: Vec::new() });
    c.msg(ClientMsg::AiSend { tab, text: "queued one".into(), images: Vec::new() });
    entries_until(&mut c, tab, &mut entries, "stopped for the limit", |e| notices(e, "Stopped: 5-hour usage reached 85 % (your limit: 80 %)") == 1);
    let tree = tree_until(&mut c, "held, idle", |t| ai(t, tab).held.is_some() && ai(t, tab).activity != AiActivity::Working);
    assert_eq!(ai(&tree, tab).queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["queued one"], "the queue waits");
    assert_eq!(log_lines(&log, "interrupt"), 1);

    // Claude going on by itself meanwhile is held: stopped, with a note.
    entries_until(&mut c, tab, &mut entries, "held", |e| {
        e.iter().any(|x| matches!(x, Entry::Notice { text, .. } if text.starts_with("Held: 5-hour usage reached 85 %") && text.contains("by itself")))
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while log_lines(&log, "interrupt") < 2 {
        assert!(std::time::Instant::now() < deadline, "the turn it started by itself was not stopped");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // A new message while over: it waits too, and the window hears why.
    c.msg(ClientMsg::AiSend { tab, text: "more".into(), images: Vec::new() });
    let said = c.until("why it waits", |f, _| match f {
        Frame::Keeper(KeeperMsg::Error(e)) if e.contains("spending limit") => Some(e.clone()),
        _ => None,
    });
    assert!(said.contains("Send Now"), "{said}");
    tree_until(&mut c, "queued too", |t| ai(t, tab).queued.len() == 2);
    // Send Now without saying to go on: refused, stays queued.
    c.msg(ClientMsg::AiQueued { tab, index: 0, text: "queued one".into(), send: true });
    c.until("refused", |f, _| matches!(f, Frame::Keeper(KeeperMsg::Error(e)) if e.contains("spending limit")).then_some(()));

    // Said to go on: that message goes, and its turn is not stopped though
    // it reports usage past the stop. The queue still waits after it.
    c.msg(ClientMsg::AiAllowOver { tab });
    c.msg(ClientMsg::AiSend { tab, text: "forced".into(), images: Vec::new() });
    entries_until(&mut c, tab, &mut entries, "the forced turn done", |e| notices(e, "Done") == 1);
    assert_eq!(log_lines(&log, "user"), 2, "work and forced only");
    assert_eq!(log_lines(&log, "interrupt"), 2, "the forced turn ran to its end");
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(ai(&c.tree, tab).queued.len(), 2, "queued messages still wait");

    // The tab's own stop, higher: the hold lets go and the queue goes, one
    // message after the other.
    let higher = SpendStop { five_hour: Some(90), week: None, pace: PaceStop::Off };
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Spend(Some(higher)) });
    let tree = tree_until(&mut c, "let go", |t| ai(t, tab).held.is_none() && ai(t, tab).spend == Some(higher));
    assert_eq!(ai(&tree, tab).spend_stop(), higher);
    entries_until(&mut c, tab, &mut entries, "the queue sent", |e| notices(e, "Done") == 3);
    tree_until(&mut c, "queue empty", |t| ai(t, tab).queued.is_empty());
    assert_eq!(log_lines(&log, "user"), 4);
    assert!(std::fs::read_to_string(&log).unwrap().contains("user queued one\n"));

    // Back to shed.toml's 80 %: it holds again (nothing running, nothing stopped).
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Spend(None) });
    tree_until(&mut c, "held again", |t| ai(t, tab).spend.is_none() && ai(t, tab).held.is_some());
    assert_eq!(log_lines(&log, "interrupt"), 2);
}
