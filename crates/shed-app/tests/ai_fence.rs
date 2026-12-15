//! An AI tab's fence end to end, with a stand-in for Claude Code: it starts
//! with Shed's settings (the hook, the sandbox when it can run) and a note
//! for Claude; the hook (`shed hook fence`, run as Claude Code would)
//! refuses a sibling project and lets the tab's own folder be; access
//! granted for a while reaches the hook at once and Claude Code with its
//! next start, between turns; taking back write access mid-turn stops the
//! turn; grants for the conversation go with it, are never saved, and the
//! fence can be turned off.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{Client, start_in};
use shed_ai::Entry;
use shed_model::{AiActivity, BenchId, GrantFor, Shed, TabId};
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

fn has_notice(entries: &[Entry], start: &str) -> bool {
    entries.iter().any(|e| matches!(e, Entry::Notice { text, .. } if text.starts_with(start)))
}

fn wait_for(what: &str, ok: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !ok() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Each start of the stand-in: its arguments.
fn starts(log: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(log).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("start\x1f")).map(|l| l.split('\x1f').map(String::from).collect()).collect()
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// Runs the hook as Claude Code does (`sh -c`, the call on stdin): its output.
fn hook(command: &str, home: &Path, cwd: &Path, tool: &str, input: serde_json::Value) -> String {
    use std::io::Write;
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .env("HOME", home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let call = serde_json::json!({"session_id": "s", "cwd": cwd, "hook_event_name": "PreToolUse", "permission_mode": "auto", "tool_name": tool, "tool_input": input, "tool_use_id": "t"});
    child.stdin.take().unwrap().write_all(call.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_fenced_tab_keeps_to_its_folders_and_grants_open_more() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    // A home folder of its own, holding the project and a sibling.
    let home = base.join("home");
    let proj = home.join("Work/proj");
    let other = home.join("Work/other");
    for d in [&proj, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(other.join("secret.txt"), "secret").unwrap();
    // SAFETY: set before the keeper starts, read by this test's keeper only.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::remove_var("CLAUDE_CONFIG_DIR");
    }
    let log = base.join("claude.log");
    // "work" goes on until interrupted; anything else is a short turn.
    let fake = base.join("claude");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, sys, time
log = open("{log}", "a")
log.write("start\x1f" + "\x1f".join(sys.argv[1:]) + "\n"); log.flush()
def out(m):
    print(json.dumps(m), flush=True)
for line in sys.stdin:
    m = json.loads(line)
    if m.get("type") == "control_request":
        sub = m["request"]["subtype"]
        log.write("control " + sub + "\n"); log.flush()
        if sub == "initialize":
            out({{"type": "control_response", "response": {{"subtype": "success", "request_id": m["request_id"], "response": {{"commands": [], "models": []}}}}}})
        elif sub == "interrupt":
            out({{"type": "result", "subtype": "error_during_execution", "duration_ms": 10}})
    elif m.get("type") == "user":
        text = m["message"]["content"]
        log.write("user " + text + "\n"); log.flush()
        out({{"type": "system", "subtype": "init", "session_id": "s-fence", "model": "claude-test", "cwd": "{cwd}"}})
        out({{"type": "assistant", "message": {{"id": "m" + str(time.time()), "content": [{{"type": "text", "text": "On it: " + text}}]}}}})
        if text != "work":
            out({{"type": "result", "subtype": "success", "duration_ms": 10, "total_cost_usd": 0.01}})
"#,
            log = log.display(),
            cwd = proj.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: only the keeper's AI code reads it, and only this test sets it.
    unsafe { std::env::set_var("SHED_CLAUDE", &fake) };

    let env = start_in(&base, "shedd.sock");
    let mut c = Client::connect(&env.socket);
    c.msg(ClientMsg::Show(ShowTarget::NewBench { name: Some("fenced".into()), cwd: None }));
    let bench: BenchId = c.until("show", |f, _| match f {
        Frame::Keeper(KeeperMsg::Show { bench }) => Some(*bench),
        _ => None,
    });
    c.msg(ClientMsg::Attach { bench: Some(bench) });
    tree_until(&mut c, "bench", |t| t.bench(bench).is_some());
    c.msg(ClientMsg::NewAiTab { bench, folder: proj.clone() });
    let tree = tree_until(&mut c, "ai tab", |t| t.bench(bench).is_some_and(|b| b.tabs.iter().any(|t| t.ai_info().is_some())));
    let tab = tree.bench(bench).unwrap().tabs.iter().find(|t| t.ai_info().is_some()).unwrap().id;
    c.msg(ClientMsg::AiWatch { tab });
    let tree = tree_until(&mut c, "fenced by default", |t| ai(t, tab).fence_default);
    assert!(ai(&tree, tab).fenced() && ai(&tree, tab).fence.is_none(), "shed.toml's default: fenced");
    assert_eq!(ai(&tree, tab).sandbox, shed_ai::fence::sandbox_available());

    let mut entries = Vec::new();
    let idle = |c: &mut Client, what: &str| {
        tree_until(c, what, |t| ai(t, tab).activity == AiActivity::Idle);
    };
    let turn = |c: &mut Client, text: &str| {
        let users = std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.starts_with("user ")).count();
        c.msg(ClientMsg::AiSend { tab, text: text.into(), images: Vec::new() });
        wait_for("the message reached Claude Code", || std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.starts_with("user ")).count() > users);
    };

    // Started with the fence: Shed's settings, a note for Claude.
    turn(&mut c, "hello");
    idle(&mut c, "first turn over");
    let first = starts(&log).pop().unwrap();
    let settings_file = PathBuf::from(arg_after(&first, "--settings").expect("--settings"));
    assert!(settings_file.starts_with(base.join("state/ai-fence")), "{}", settings_file.display());
    let note = arg_after(&first, "--append-system-prompt").expect("a note for Claude");
    assert!(note.contains("fences you") && note.contains(&proj.display().to_string()) && note.contains("Grant Access"), "{note}");
    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap();
    let command = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"].as_str().unwrap().to_string();
    assert_eq!(settings["hooks"]["PreToolUse"][0]["hooks"][0]["onFailure"], "block", "a hook that fails refuses the call");
    assert!(command.contains("'hook' 'fence' '--state'"), "{command}");
    assert_eq!(settings.get("sandbox").is_some(), shed_ai::fence::sandbox_available(), "the sandbox only where it can run");

    // The hook refuses the sibling and lets the project be.
    let read = |p: PathBuf| serde_json::json!({"file_path": p});
    let denied = |out: &str| out.contains("\"permissionDecision\":\"deny\"") && out.contains("Shed's fence");
    assert!(denied(&hook(&command, &home, &proj, "Read", read(other.join("secret.txt")))));
    assert!(denied(&hook(&command, &home, &proj, "Write", serde_json::json!({"file_path": "../other/x.txt", "content": ""}))));
    assert_eq!(hook(&command, &home, &proj, "Read", read(proj.join("README.md"))), "", "inside: nothing to say");

    // Read access granted for 15 minutes: the hook at once, a notice, and
    // Claude Code (idle) starts again with it for the next message.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Grant { path: other.clone(), write: false, duration: GrantFor::Minutes(15) } });
    let tree = tree_until(&mut c, "granted", |t| !ai(t, tab).grants.is_empty());
    let g = &ai(&tree, tab).grants[0];
    assert_eq!((&g.path, g.write), (&other, false));
    assert!((now + 890..=now + 910).contains(&g.until.unwrap()), "{:?}", g.until);
    entries_until(&mut c, tab, &mut entries, "granted notice", |e| has_notice(e, &format!("Access granted: Claude may read {} until", other.display())));
    assert_eq!(hook(&command, &home, &proj, "Read", read(other.join("secret.txt"))), "", "granted: the hook lets it read");
    assert!(denied(&hook(&command, &home, &proj, "Write", read(other.join("new.txt")))), "for reading only");
    let before = starts(&log).len();
    turn(&mut c, "now look");
    idle(&mut c, "second turn over");
    let second = starts(&log);
    assert_eq!(second.len(), before + 1, "started again for the grant");
    let note = arg_after(second.last().unwrap(), "--append-system-prompt").unwrap();
    assert!(note.contains(&format!("you may read {} until", other.display())), "Claude is told: {note}");
    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap();
    assert_eq!(settings["permissions"]["allow"][0], format!("Read(/{}/**)", other.display()));

    // Taken back: the hook refuses again at once; Claude Code starts again.
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Revoke { path: other.clone() } });
    tree_until(&mut c, "taken back", |t| ai(t, tab).grants.is_empty());
    entries_until(&mut c, tab, &mut entries, "taken back notice", |e| has_notice(e, &format!("Access taken back: {}", other.display())));
    assert!(denied(&hook(&command, &home, &proj, "Read", read(other.join("secret.txt")))));

    // Write access, then taken back while Claude works: the turn stops.
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Grant { path: other.clone(), write: true, duration: GrantFor::UntilRevoked } });
    tree_until(&mut c, "write granted", |t| ai(t, tab).grants.iter().any(|g| g.write && g.until.is_none()));
    assert_eq!(hook(&command, &home, &proj, "Write", read(other.join("new.txt"))), "", "writable at once for the file tools");
    turn(&mut c, "work");
    let working = starts(&log).pop().unwrap();
    assert_eq!(arg_after(&working, "--add-dir"), Some(other.display().to_string().as_str()), "a folder granted for writing is an added one: {working:?}");
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Revoke { path: other.clone() } });
    entries_until(&mut c, tab, &mut entries, "stopped for it", |e| has_notice(e, "Stopped: write access was taken back"));
    wait_for("interrupted", || std::fs::read_to_string(&log).unwrap().contains("control interrupt"));
    idle(&mut c, "the stopped turn is over");
    let before = starts(&log).len();
    turn(&mut c, "go on");
    idle(&mut c, "after the stop");
    let after = starts(&log);
    assert_eq!(after.len(), before + 1, "started again without the grant");
    assert!(!after.last().unwrap().iter().any(|a| a == &other.display().to_string()), "no --add-dir for it any more");

    // For this conversation only: another one shown takes it back.
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Grant { path: other.clone(), write: false, duration: GrantFor::Session } });
    tree_until(&mut c, "session grant", |t| ai(t, tab).grants.iter().any(|g| g.this_session));
    // Never saved with the bench (the fence setting is).
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Fence(Some(true)) });
    let saved = || {
        std::fs::read_dir(base.join("benches")).into_iter().flatten().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).find(|t| t.contains("fence = true"))
    };
    wait_for("saved with its fence setting", || saved().is_some());
    assert!(!saved().unwrap().contains(&other.display().to_string()), "grants are never saved");
    c.msg(ClientMsg::AiOpenSession { tab, session: None });
    tree_until(&mut c, "went with the conversation", |t| ai(t, tab).grants.is_empty());

    // At most a few at a time.
    for i in 0..shed_model::AiTab::GRANTS_MAX {
        let d = home.join(format!("g{i}"));
        std::fs::create_dir_all(&d).unwrap();
        c.msg(ClientMsg::AiChange { tab, change: AiChange::Grant { path: d, write: false, duration: GrantFor::UntilRevoked } });
    }
    tree_until(&mut c, "many grants", |t| ai(t, tab).grants.len() == shed_model::AiTab::GRANTS_MAX);
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Grant { path: other.clone(), write: false, duration: GrantFor::UntilRevoked } });
    let error = c.until("too many", |f, _| match f {
        Frame::Keeper(KeeperMsg::Error(e)) => Some(e.clone()),
        _ => None,
    });
    assert!(error.starts_with("At most"), "{error}");

    // The fence off: Claude Code starts without Shed's settings, and there
    // is nothing to grant.
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Fence(Some(false)) });
    tree_until(&mut c, "unfenced", |t| !ai(t, tab).fenced());
    turn(&mut c, "anywhere");
    idle(&mut c, "unfenced turn over");
    let last = starts(&log).pop().unwrap();
    assert!(arg_after(&last, "--settings").is_none() && arg_after(&last, "--append-system-prompt").is_none(), "{last:?}");
    c.msg(ClientMsg::AiChange { tab, change: AiChange::Grant { path: other.clone(), write: false, duration: GrantFor::UntilRevoked } });
    let error = c.until("not fenced", |f, _| match f {
        Frame::Keeper(KeeperMsg::Error(e)) => Some(e.clone()),
        _ => None,
    });
    assert!(error.contains("not fenced"), "{error}");
    c.msg(ClientMsg::CloseTab { tab });
    tree_until(&mut c, "closed", |t| t.tab(tab).is_none());
}
