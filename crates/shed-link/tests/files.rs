//! A project's files renamed, moved, copied, deleted and dropped in through
//! the link: inside the project only, never over something, deleted to the
//! trash (a folder of the test's own here), refused by a view-only workspace.

mod common;

use base64::Engine;
use common::*;
use shed_api::ErrorCode;
use shed_api::calls::*;
use shed_api::wire::Policy;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_files_change_through_the_link() {
    let dir = tempfile::tempdir().unwrap();
    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::Full);
    let (mut nexus, _) = accept(&listener).await;
    nexus.state_where("a first state", |_| true).await;
    let root = env.home.join("project");
    std::fs::create_dir_all(root.join("src/ui")).unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(root.join("src/ui/button.rs"), "// button\n").unwrap();
    std::fs::write(root.join("README.md"), "# hi\n").unwrap();
    let outside = env.home.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();
    // A link in the project to a folder outside it.
    std::os::unix::fs::symlink(&outside, root.join("out")).unwrap();

    let Reply::Bench(bench) = nexus.call(Call::NewBench(NewBench { name: Some("work".into()), cwd: Some(env.home.display().to_string()) })).await.unwrap() else {
        panic!("not a bench")
    };
    let Reply::Tab(tab) = nexus
        .call(Call::NewTab(NewTab { bench: BenchRef::Running(bench), kind: NewTabKind::Project(Folder { folder: root.display().to_string() }) }))
        .await
        .unwrap()
    else {
        panic!("not a tab")
    };
    nexus.state_where("the project tab", |s| s.benches.iter().flat_map(|b| &b.tabs).any(|t| t.id == tab)).await;
    let mv = |from: &str, to: &str| EntryMove { tab: tab.clone(), from: from.into(), to: to.into() };
    let at = |path: &str| ProjectPath { tab: tab.clone(), path: path.into() };
    let code = |r: Result<Reply, shed_api::ApiError>| r.unwrap_err().code;

    // Renamed, and moved into a folder.
    nexus.call(Call::RenameEntry(mv("src/main.rs", "src/app.rs"))).await.unwrap();
    assert!(root.join("src/app.rs").is_file() && !root.join("src/main.rs").exists());
    nexus.call(Call::RenameEntry(mv("README.md", "src/ui/README.md"))).await.unwrap();
    assert!(root.join("src/ui/README.md").is_file());
    // Never over something, never a folder into itself, nor into a folder not there.
    assert_eq!(code(nexus.call(Call::RenameEntry(mv("src/app.rs", "src/ui/button.rs"))).await), ErrorCode::Invalid);
    assert_eq!(std::fs::read_to_string(root.join("src/ui/button.rs")).unwrap(), "// button\n");
    assert_eq!(code(nexus.call(Call::RenameEntry(mv("src", "src/ui/src"))).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(Call::RenameEntry(mv("src/app.rs", "nope/app.rs"))).await), ErrorCode::NotFound);

    // A folder copied whole.
    nexus.call(Call::CopyEntry(mv("src/ui", "ui copy"))).await.unwrap();
    assert_eq!(std::fs::read_to_string(root.join("ui copy/button.rs")).unwrap(), "// button\n");
    assert!(root.join("src/ui/button.rs").is_file(), "the original stays");
    assert_eq!(code(nexus.call(Call::CopyEntry(mv("src", "src/ui/again"))).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(Call::CopyEntry(mv("src/app.rs", "ui copy/button.rs"))).await), ErrorCode::Invalid);

    // Out of the project, by any way: `..`, an absolute path, `~`, a link.
    for (from, to) in [("../outside/secret.txt", "stolen.txt"), ("src/app.rs", "../app.rs"), ("/etc/hostname", "h"), ("src/app.rs", "/tmp/app.rs"), ("~/x", "x")] {
        assert_eq!(code(nexus.call(Call::CopyEntry(mv(from, to))).await), ErrorCode::Invalid, "{from} → {to}");
        assert_eq!(code(nexus.call(Call::RenameEntry(mv(from, to))).await), ErrorCode::Invalid, "{from} → {to}");
    }
    assert_eq!(code(nexus.call(Call::CopyEntry(mv("out/secret.txt", "stolen.txt"))).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(Call::RenameEntry(mv("src/app.rs", "out/app.rs"))).await), ErrorCode::Invalid);
    assert!(root.join("src/app.rs").is_file() && !outside.join("app.rs").exists() && !root.join("stolen.txt").exists());
    assert_eq!(code(nexus.call(Call::DeleteEntry(at("out/secret.txt"))).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(Call::DeleteEntry(at("../outside"))).await), ErrorCode::Invalid);
    // The project's folder itself is not deleted.
    assert_eq!(code(nexus.call(Call::DeleteEntry(at(""))).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(Call::DeleteEntry(at("."))).await), ErrorCode::Invalid);
    // The link itself is the project's: copied as a link, never followed.
    nexus.call(Call::CopyEntry(mv("out", "out2"))).await.unwrap();
    assert!(root.join("out2").symlink_metadata().unwrap().file_type().is_symlink());

    // Deleted: to the trash, not gone; the link goes, not what it leads to.
    nexus.call(Call::DeleteEntry(at("ui copy"))).await.unwrap();
    nexus.call(Call::DeleteEntry(at("out2"))).await.unwrap();
    assert!(!root.join("ui copy").exists() && outside.join("secret.txt").is_file());
    let trashed: Vec<String> = std::fs::read_dir(env.dir.join("state/trash")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(trashed.iter().any(|t| t.ends_with("-ui copy")), "{trashed:?}");
    assert!(std::fs::read_dir(env.dir.join("state/trash")).unwrap().flatten().any(|e| e.path().join("button.rs").is_file()));
    assert_eq!(code(nexus.call(Call::DeleteEntry(at("ui copy"))).await), ErrorCode::NotFound);

    // A file dropped in: its bytes, whole; not over another, not outside.
    let bytes: Vec<u8> = (0..=255u8).collect();
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    nexus.call(Call::UploadFile(UploadFile { tab: tab.clone(), path: "src/blob.bin".into(), data: data.clone() })).await.unwrap();
    assert_eq!(std::fs::read(root.join("src/blob.bin")).unwrap(), bytes);
    let again = nexus.call(Call::UploadFile(UploadFile { tab: tab.clone(), path: "src/blob.bin".into(), data: data.clone() })).await;
    assert_eq!(code(again), ErrorCode::Invalid);
    let out = nexus.call(Call::UploadFile(UploadFile { tab: tab.clone(), path: "out/blob.bin".into(), data: data.clone() })).await;
    assert_eq!(code(out), ErrorCode::Invalid);
    assert!(!outside.join("blob.bin").exists());
    let bad = nexus.call(Call::UploadFile(UploadFile { tab: tab.clone(), path: "x.bin".into(), data: "not base64!".into() })).await;
    assert_eq!(code(bad), ErrorCode::Invalid);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_only_workspace_changes_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::View);
    let (mut nexus, _) = accept(&listener).await;
    let tab = shed_model::TabId::new().to_string();
    let mv = EntryMove { tab: tab.clone(), from: "a.txt".into(), to: "b.txt".into() };
    for call in [
        Call::RenameEntry(mv.clone()),
        Call::CopyEntry(mv),
        Call::DeleteEntry(ProjectPath { tab: tab.clone(), path: "a.txt".into() }),
        Call::UploadFile(UploadFile { tab, path: "a.txt".into(), data: String::new() }),
    ] {
        assert_eq!(nexus.call(call.clone()).await.unwrap_err().code, ErrorCode::Forbidden, "{call:?}");
    }
}
