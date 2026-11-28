//! A Markdown file's diagrams and math drawn by the workspace for the apps,
//! and its code blocks coloured: through the link, for project tabs that
//! are not private, on view-only workspaces too.

mod common;

use base64::Engine;
use common::*;
use shed_api::ErrorCode;
use shed_api::calls::*;
use shed_api::state::WorkspaceState;
use shed_api::wire::Policy;

/// Mermaid keeps a copy of a font in `$XDG_CACHE_HOME/mmdr`: this test
/// binary keeps it in a scratch folder, set before anything else runs.
fn scratch_cache() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let cache = std::env::temp_dir().join("shed-link-markdown-tests");
    ONCE.call_once(|| {
        // SAFETY: first thing in each test, before the keeper or link
        // start threads that read the environment.
        unsafe { std::env::set_var("XDG_CACHE_HOME", cache) };
    });
}

fn bench_tab<'a>(s: &'a WorkspaceState, tab: &str) -> Option<&'a shed_api::state::Tab> {
    s.benches.iter().flat_map(|b| &b.tabs).find(|t| t.id == tab)
}

fn draw(tab: &str, kind: MarkdownPictureKind, source: &str) -> Call {
    Call::RenderMarkdownPicture(RenderMarkdownPicture { tab: tab.into(), kind, source: source.into(), dark: false, colors: None, width: 600, scale: 2.0 })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn diagrams_and_math_are_drawn_for_the_apps() {
    let dir = tempfile::tempdir().unwrap();
    scratch_cache();
    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::Full);
    let (mut nexus, _) = accept(&listener).await;
    let root = env.home.join("project");
    std::fs::create_dir_all(&root).unwrap();
    let Reply::Bench(bench) = nexus.call(Call::NewBench(NewBench { name: Some("docs".into()), cwd: Some(env.home.display().to_string()) })).await.unwrap() else {
        panic!("not a bench")
    };
    let Reply::Tab(tab) = nexus
        .call(Call::NewTab(NewTab { bench: BenchRef::Running(bench.clone()), kind: NewTabKind::Project(Folder { folder: root.display().to_string() }) }))
        .await
        .unwrap()
    else {
        panic!("not a tab")
    };
    nexus.state_where("the project tab", |s| bench_tab(s, &tab).is_some()).await;

    // Each kind, as a PNG of the size it says, no wider than asked.
    for (kind, source) in [
        (MarkdownPictureKind::Mermaid, "flowchart LR\n  A[Start] --> B{Ok?}\n  B -->|yes| C[Done]"),
        (MarkdownPictureKind::Dot, "digraph { rankdir=LR; a -> b -> c }"),
        (MarkdownPictureKind::Math, r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}"),
    ] {
        let Reply::MarkdownPicture(p) = nexus.call(draw(&tab, kind, source)).await.unwrap() else { panic!("{kind:?}: not a picture") };
        assert_eq!(p.picture.media_type, "image/png");
        let png = base64::engine::general_purpose::STANDARD.decode(&p.picture.data).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "{kind:?}");
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        assert!(p.width > 4.0 && p.width <= 640.0 && p.height > 4.0, "{kind:?}: {}×{}", p.width, p.height);
        // Drawn at the scale asked for.
        assert!((w as f32 - p.width * 2.0).abs() <= 2.0, "{kind:?}: {w} px for {}", p.width);
    }

    // What cannot be drawn says why, in a line; too long is not tried.
    for (kind, source) in [(MarkdownPictureKind::Mermaid, "not a diagram at all"), (MarkdownPictureKind::Dot, "digraph { a -> ; }"), (MarkdownPictureKind::Math, r"\frac{1}{")] {
        let e = nexus.call(draw(&tab, kind, source)).await.unwrap_err();
        assert_eq!(e.code, ErrorCode::Invalid, "{kind:?}");
        assert!(!e.message.is_empty() && !e.message.contains('\n'), "{kind:?}: {}", e.message);
    }
    let long = format!("graph TD\n{}", "  A --> B\n".repeat(MAX_MARKDOWN_SOURCE as usize / 10));
    assert_eq!(nexus.call(draw(&tab, MarkdownPictureKind::Mermaid, &long)).await.unwrap_err().code, ErrorCode::Invalid);

    // Code blocks, coloured by their fences' languages.
    let blocks = vec![
        CodeBlock { lang: "rust".into(), code: "fn main() {\n    let x = \"hi\";\n}".into() },
        CodeBlock { lang: "no-such-language".into(), code: "whatever".into() },
    ];
    let Reply::CodeHighlights(h) = nexus.call(Call::HighlightCode(HighlightCode { tab: tab.clone(), blocks })).await.unwrap() else { panic!("not highlights") };
    assert_eq!(h.len(), 2);
    assert_eq!(h[0].len(), 3, "a line each");
    assert!(h[0][0].iter().any(|x| x.kind == "keyword" && (x.start, x.end) == (0, 2)), "{:?}", h[0][0]);
    assert!(h[0][1].iter().any(|x| x.kind == "string"), "{:?}", h[0][1]);
    assert!(h[1].is_empty());

    // Not for a tab that is not there, nor a private one.
    let gone = shed_model::TabId::new().to_string();
    assert_eq!(nexus.call(draw(&gone, MarkdownPictureKind::Dot, "digraph { a }")).await.unwrap_err().code, ErrorCode::NotFound);
    nexus.call(Call::SetPrivate(SetPrivate { bench: BenchRef::Running(bench), tab: tab.clone(), private: true })).await.unwrap();
    nexus.state_where("the tab private", |s| bench_tab(s, &tab).is_some_and(|t| t.private)).await;
    assert_eq!(nexus.call(draw(&tab, MarkdownPictureKind::Dot, "digraph { a }")).await.unwrap_err().code, ErrorCode::Forbidden);
    let blocks = vec![CodeBlock { lang: "rust".into(), code: "fn x() {}".into() }];
    assert_eq!(nexus.call(Call::HighlightCode(HighlightCode { tab: tab.clone(), blocks })).await.unwrap_err().code, ErrorCode::Forbidden);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_only_workspace_draws_too() {
    let dir = tempfile::tempdir().unwrap();
    scratch_cache();
    let env = keeper(dir.path());
    let (listener, url) = listen().await;
    let _link = link(&env, url, "token", Policy::View);
    let (mut nexus, _) = accept(&listener).await;
    // No tab can be made here: a tab not there is not found, not refused.
    let tab = shed_model::TabId::new().to_string();
    assert_eq!(nexus.call(draw(&tab, MarkdownPictureKind::Dot, "digraph { a }")).await.unwrap_err().code, ErrorCode::NotFound);
    let blocks = vec![CodeBlock { lang: "rust".into(), code: "fn x() {}".into() }];
    assert_eq!(nexus.call(Call::HighlightCode(HighlightCode { tab, blocks })).await.unwrap_err().code, ErrorCode::NotFound);
}
