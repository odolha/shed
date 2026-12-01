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

/// Asks for a file's pieces from the start until `done`, as the apps do.
async fn download(nexus: &mut FakeNexus, tab: &str, path: &str) -> Result<(Vec<u8>, FileBytes), shed_api::ApiError> {
    let mut bytes = Vec::new();
    loop {
        let call = Call::ReadFileBytes(ReadFileBytes { tab: tab.into(), path: path.into(), offset: bytes.len() as f64, len: MAX_FILE_CHUNK });
        let Reply::FileBytes(piece) = nexus.call(call).await? else { panic!("not bytes") };
        assert_eq!(piece.offset, bytes.len() as f64);
        bytes.extend(base64::engine::general_purpose::STANDARD.decode(&piece.data).unwrap());
        assert!(bytes.len() as u32 <= piece.size as u32);
        if piece.done {
            return Ok((bytes, piece));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_files_download_in_pieces() {
    let dir = tempfile::tempdir().unwrap();
    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::Full);
    let (mut nexus, _) = accept(&listener).await;
    nexus.state_where("a first state", |_| true).await;
    let root = env.home.join("project");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    // Two pieces and a bit, so the last is short.
    let pdf: Vec<u8> = (0..(2 * MAX_FILE_CHUNK + 12_345)).map(|i| (i % 251) as u8).collect();
    std::fs::write(root.join("docs/manual.pdf"), &pdf).unwrap();
    // Exactly one piece: done with it, not after an empty one.
    let one: Vec<u8> = (0..MAX_FILE_CHUNK).map(|i| (i % 13) as u8).collect();
    std::fs::write(root.join("one.bin"), &one).unwrap();
    std::fs::write(root.join("empty.txt"), b"").unwrap();
    let outside = env.home.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("out")).unwrap();
    std::os::unix::fs::symlink(root.join("one.bin"), root.join("one-link")).unwrap();
    // Over the cap (sparse: takes no room).
    std::fs::File::create(root.join("huge.iso")).unwrap().set_len(MAX_DOWNLOAD as u64 + 1).unwrap();

    let Reply::Bench(bench) = nexus.call(Call::NewBench(NewBench { name: Some("work".into()), cwd: Some(env.home.display().to_string()) })).await.unwrap() else {
        panic!("not a bench")
    };
    let Reply::Tab(tab) = nexus
        .call(Call::NewTab(NewTab { bench: BenchRef::Running(bench.clone()), kind: NewTabKind::Project(Folder { folder: root.display().to_string() }) }))
        .await
        .unwrap()
    else {
        panic!("not a tab")
    };
    nexus.state_where("the project tab", |s| s.benches.iter().flat_map(|b| &b.tabs).any(|t| t.id == tab)).await;

    let (got, last) = download(&mut nexus, &tab, "docs/manual.pdf").await.unwrap();
    assert!(got == pdf, "the pieces make the file");
    assert_eq!((last.size, last.media_type.as_str()), (pdf.len() as f64, "application/pdf"));
    let (got, last) = download(&mut nexus, &tab, "one.bin").await.unwrap();
    assert!(got == one && last.offset == 0.0, "one piece");
    assert_eq!(last.media_type, "application/octet-stream");
    let (got, _) = download(&mut nexus, &tab, "empty.txt").await.unwrap();
    assert!(got.is_empty());
    // A link inside the project, to a file in it, is followed.
    assert!(download(&mut nexus, &tab, "one-link").await.unwrap().0 == one);

    // What it is, first: size, type, last change; asking for more than a
    // piece gets a piece.
    let ask = |path: &str, offset: f64, len: u32| Call::ReadFileBytes(ReadFileBytes { tab: tab.clone(), path: path.into(), offset, len });
    let Reply::FileBytes(head) = nexus.call(ask("docs/manual.pdf", 0.0, 0)).await.unwrap() else { panic!() };
    assert!(head.data.is_empty() && !head.done && head.modified > 0.0 && head.size == pdf.len() as f64);
    let Reply::FileBytes(big) = nexus.call(ask("docs/manual.pdf", 0.0, u32::MAX)).await.unwrap() else { panic!() };
    assert_eq!(base64::engine::general_purpose::STANDARD.decode(&big.data).unwrap().len(), MAX_FILE_CHUNK as usize);
    let code = |r: Result<Reply, shed_api::ApiError>| r.unwrap_err().code;
    assert_eq!(code(nexus.call(ask("docs/manual.pdf", pdf.len() as f64 + 1.0, 10)).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(ask("docs/manual.pdf", 1.5, 10)).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(ask("docs/manual.pdf", -1.0, 10)).await), ErrorCode::Invalid);

    // Too large, said so; folders and what is not there.
    let too_large = nexus.call(ask("huge.iso", 0.0, 10)).await.unwrap_err();
    assert_eq!(too_large.code, ErrorCode::Invalid);
    assert!(too_large.message.contains("at most 2 GB"), "{}", too_large.message);
    assert_eq!(code(nexus.call(ask("docs", 0.0, 10)).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(ask("", 0.0, 10)).await), ErrorCode::Invalid);
    assert_eq!(code(nexus.call(ask("nope.pdf", 0.0, 10)).await), ErrorCode::NotFound);

    // Never out of the project: `..`, absolute, `~`, through a link.
    for path in ["../outside/secret.txt", "/etc/hostname", "~/outside/secret.txt", "out/secret.txt", "docs/../../outside/secret.txt"] {
        assert_eq!(code(nexus.call(ask(path, 0.0, 10)).await), ErrorCode::Invalid, "{path}");
    }

    // A view-only workspace lets its files download (another link, same keeper).
    let (view_listener, view_url) = listen().await;
    let _view = link(&env, view_url, "token", Policy::View);
    let (mut view, _) = accept(&view_listener).await;
    view.state_where("the project tab, seen", |s| s.benches.iter().flat_map(|b| &b.tabs).any(|t| t.id == tab)).await;
    assert!(download(&mut view, &tab, "docs/manual.pdf").await.unwrap().0 == pdf);

    // A private tab's files stay on the workspace.
    nexus.call(Call::SetPrivate(SetPrivate { bench: BenchRef::Running(bench), tab: tab.clone(), private: true })).await.unwrap();
    nexus.state_where("the tab private", |s| s.benches.iter().flat_map(|b| &b.tabs).any(|t| t.id == tab && t.private)).await;
    assert_eq!(code(nexus.call(ask("docs/manual.pdf", 0.0, 10)).await), ErrorCode::Forbidden);
}
