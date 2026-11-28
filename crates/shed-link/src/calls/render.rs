//! A Markdown file's diagrams and math drawn for the apps, by the same code
//! as the desktop's View (`shed_markdown::render`), and its code blocks
//! coloured as files are. The apps carry no renderer of their own: a
//! diagram is a PNG they show.
//!
//! Drawing takes milliseconds to seconds and the libraries are not made for
//! hostile input, so: sources are capped, at most two drawings run at once
//! on blocking threads (never the runtime's own), a call waits at most
//! `TOO_LONG` (a drawing still going after that keeps its permit until it
//! ends, so a few pathological ones cannot pile up threads), panics are
//! caught (`render` catches them) and pictures are capped in pixels and
//! bytes. What is drawn, or why it cannot be, is kept by everything that
//! makes it look different, so a document shown again costs nothing.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use shed_api::calls::{self as api, MarkdownPictureKind, Reply};
use shed_api::{ApiError, ErrorCode};
use shed_markdown::DiagramKind;
use shed_markdown::render::{Colors, Source};
use tokio::sync::Semaphore;

use super::invalid;

/// How long a call waits for its drawing.
const TOO_LONG: Duration = Duration::from_secs(20);
/// Drawings at once.
const AT_ONCE: usize = 2;
/// The longest side of a picture, in pixels.
const MAX_SIDE: f32 = 4096.0;
/// The largest PNG sent (its Base64 stays well inside a frame).
const MAX_PNG: usize = 8 * 1024 * 1024;
/// What the cache keeps at most: entries, and bytes of pictures.
const KEPT: usize = 256;
const KEPT_BYTES: usize = 48 * 1024 * 1024;
/// The size of the text around a picture, in logical pixels (math is set
/// a little larger).
const FONT_PX: f32 = 15.0;
/// Widths are rounded up to a step of this, so a window resized a little
/// draws nothing again.
const WIDTH_STEP: u32 = 160;
const MAX_WIDTH: u32 = 2048;
/// Code to colour at most, per call.
const MAX_BLOCKS: usize = 200;
const MAX_CODE: usize = 1024 * 1024;

/// What a drawing looks like: everything that changes its pixels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    kind: MarkdownPictureKind,
    source: String,
    colors: Colors,
    /// Rounded up to `WIDTH_STEP`.
    width: u32,
    /// Halves of a pixel per logical pixel.
    halves: u32,
}

type Drawn = Arc<Result<api::MarkdownPicture, String>>;

/// The drawings made, newest last, and the permits to draw.
pub(crate) struct Drawings {
    kept: Mutex<VecDeque<(Key, Drawn, usize)>>,
    permits: Arc<Semaphore>,
    #[cfg(test)]
    pub(crate) drawn: std::sync::atomic::AtomicUsize,
}

impl Default for Drawings {
    fn default() -> Self {
        Drawings {
            kept: Mutex::new(VecDeque::new()),
            permits: Arc::new(Semaphore::new(AT_ONCE)),
            #[cfg(test)]
            drawn: Default::default(),
        }
    }
}

impl Drawings {
    fn get(&self, key: &Key) -> Option<Drawn> {
        let mut kept = self.kept.lock().unwrap();
        let i = kept.iter().position(|(k, _, _)| k == key)?;
        let entry = kept.remove(i)?;
        let drawn = entry.1.clone();
        kept.push_back(entry);
        Some(drawn)
    }

    fn keep(&self, key: Key, drawn: Drawn) {
        let bytes = match &*drawn {
            Ok(p) => p.picture.data.len(),
            Err(e) => e.len(),
        } + key.source.len();
        let mut kept = self.kept.lock().unwrap();
        kept.retain(|(k, _, _)| *k != key);
        kept.push_back((key, drawn, bytes));
        let mut total: usize = kept.iter().map(|(_, _, b)| b).sum();
        while kept.len() > KEPT || (total > KEPT_BYTES && kept.len() > 1) {
            if let Some((_, _, b)) = kept.pop_front() {
                total -= b;
            }
        }
    }

    /// The drawing `a` asks for, from the cache or drawn now.
    pub(crate) async fn draw(&self, a: api::RenderMarkdownPicture) -> Result<Reply, ApiError> {
        let key = key_of(&a)?;
        if let Some(drawn) = self.get(&key) {
            return answer(&drawn);
        }
        let permits = self.permits.clone();
        let k = key.clone();
        #[cfg(test)]
        self.drawn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let made = tokio::time::timeout(TOO_LONG, async move {
            let permit = permits.acquire_owned().await.map_err(|e| e.to_string())?;
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                draw(&k)
            })
            .await
            .map_err(|e| e.to_string())?
        })
        .await;
        let drawn = match made {
            Ok(made) => Arc::new(made),
            // Kept too, so a source that takes this long is not drawn
            // again and again.
            Err(_) => Arc::new(Err(format!("took longer than {} s to draw", TOO_LONG.as_secs()))),
        };
        self.keep(key, drawn.clone());
        answer(&drawn)
    }
}

fn answer(drawn: &Drawn) -> Result<Reply, ApiError> {
    match &**drawn {
        Ok(p) => Ok(Reply::MarkdownPicture(p.clone())),
        Err(why) => Err(invalid(why.clone())),
    }
}

/// `#rrggbb` as RGB.
fn rgb(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The apps' built-in themes (shed-dark and shed-light's `[ui]`).
fn theme(dark: bool) -> Colors {
    if dark {
        Colors { text: [0xdd, 0xe1, 0xe8], ground: [0x0e, 0x11, 0x16], accent: [0xff, 0x8a, 0x57] }
    } else {
        Colors { text: [0x24, 0x29, 0x2f], ground: [0xec, 0xee, 0xf2], accent: [0xd4, 0x5a, 0x28] }
    }
}

pub(crate) fn key_of(a: &api::RenderMarkdownPicture) -> Result<Key, ApiError> {
    if a.source.len() > api::MAX_MARKDOWN_SOURCE as usize {
        return Err(invalid(format!("too long to draw (over {} KB)", api::MAX_MARKDOWN_SOURCE / 1024)));
    }
    if a.source.trim().is_empty() {
        return Err(invalid("nothing to draw"));
    }
    let colors = match &a.colors {
        Some(c) => Colors {
            text: rgb(&c.text).ok_or_else(|| invalid(format!("{:?} is not a colour", c.text)))?,
            ground: rgb(&c.background).ok_or_else(|| invalid(format!("{:?} is not a colour", c.background)))?,
            accent: rgb(&c.accent).ok_or_else(|| invalid(format!("{:?} is not a colour", c.accent)))?,
        },
        None => theme(a.dark),
    };
    let width = a.width.clamp(WIDTH_STEP, MAX_WIDTH).div_ceil(WIDTH_STEP) * WIDTH_STEP;
    let scale = if a.scale.is_finite() { a.scale } else { 1.0 };
    let halves = (scale * 2.0).round().clamp(2.0, 8.0) as u32;
    Ok(Key { kind: a.kind, source: a.source.clone(), colors, width: width.min(MAX_WIDTH), halves })
}

/// Draws it (on a blocking thread).
fn draw(key: &Key) -> Result<api::MarkdownPicture, String> {
    let source = match key.kind {
        MarkdownPictureKind::Mermaid => Source::Diagram(DiagramKind::Mermaid, &key.source),
        MarkdownPictureKind::Dot => Source::Diagram(DiagramKind::Dot, &key.source),
        MarkdownPictureKind::Math => Source::Math(&key.source),
    };
    let png = shed_markdown::render::png(source, &key.colors, FONT_PX, key.width as f32, key.halves as f32 / 2.0, MAX_SIDE)?;
    if png.bytes.len() > MAX_PNG {
        return Err("the picture is too large".into());
    }
    Ok(api::MarkdownPicture {
        picture: api::Picture { media_type: "image/png".into(), data: base64::engine::general_purpose::STANDARD.encode(&png.bytes) },
        width: png.size.0,
        height: png.size.1,
    })
}

/// Code blocks coloured by the languages their fences name.
pub(crate) async fn highlight(a: api::HighlightCode) -> Result<Reply, ApiError> {
    if a.blocks.len() > MAX_BLOCKS {
        return Err(invalid(format!("at most {MAX_BLOCKS} code blocks at once")));
    }
    if a.blocks.iter().map(|b| b.code.len()).sum::<usize>() > MAX_CODE {
        return Err(invalid("too much code to colour at once"));
    }
    tokio::task::spawn_blocking(move || {
        a.blocks
            .iter()
            .map(|b| {
                shed_project::by_name(&b.lang)
                    .and_then(|lang| shed_project::highlight(lang, &b.code))
                    .map(|spans| super::project::highlights(&b.code, &spans))
                    .unwrap_or_default()
            })
            .collect()
    })
    .await
    .map(Reply::CodeHighlights)
    .map_err(|e| ApiError::new(ErrorCode::Failed, e.to_string()))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;

    /// Mermaid keeps a copy of a font in `$XDG_CACHE_HOME/mmdr`: kept in a
    /// scratch folder here.
    fn scratch_cache() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // SAFETY: before any drawing, and these tests read no other
            // environment.
            unsafe { std::env::set_var("XDG_CACHE_HOME", std::env::temp_dir().join("shed-link-render-tests")) };
        });
    }

    fn ask(kind: MarkdownPictureKind, source: &str, width: u32, scale: f32) -> api::RenderMarkdownPicture {
        api::RenderMarkdownPicture { tab: String::new(), kind, source: source.into(), dark: true, colors: None, width, scale }
    }

    #[tokio::test]
    async fn a_drawing_is_kept_by_how_it_looks() {
        scratch_cache();
        let d = Drawings::default();
        let dot = "digraph { a -> b }";
        let Reply::MarkdownPicture(p) = d.draw(ask(MarkdownPictureKind::Dot, dot, 600, 2.0)).await.unwrap() else { panic!() };
        assert_eq!(p.picture.media_type, "image/png");
        // A little narrower, or a scale a little off, is the same picture.
        d.draw(ask(MarkdownPictureKind::Dot, dot, 590, 2.1)).await.unwrap();
        assert_eq!(d.drawn.load(Ordering::Relaxed), 1);
        // Other colours or another scale are not.
        let mut light = ask(MarkdownPictureKind::Dot, dot, 600, 2.0);
        light.dark = false;
        d.draw(light).await.unwrap();
        d.draw(ask(MarkdownPictureKind::Dot, dot, 600, 3.0)).await.unwrap();
        assert_eq!(d.drawn.load(Ordering::Relaxed), 3);
        // What cannot be drawn is kept too.
        let bad = || ask(MarkdownPictureKind::Math, r"\frac{1}{", 600, 1.0);
        let e = d.draw(bad()).await.unwrap_err();
        assert_eq!(e.code, ErrorCode::Invalid);
        assert!(!e.message.contains('\n'));
        d.draw(bad()).await.unwrap_err();
        assert_eq!(d.drawn.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn keys_round_and_cap() {
        let k = key_of(&ask(MarkdownPictureKind::Mermaid, "graph TD; A-->B", 10_000, 99.0)).unwrap();
        assert_eq!((k.width, k.halves), (MAX_WIDTH, 8));
        let k = key_of(&ask(MarkdownPictureKind::Mermaid, "graph TD; A-->B", 0, f32::NAN)).unwrap();
        assert_eq!((k.width, k.halves), (WIDTH_STEP, 2));
        assert_eq!(key_of(&ask(MarkdownPictureKind::Mermaid, "graph TD; A-->B", 161, 1.0)).unwrap().width, 320);
        let long = "a".repeat(api::MAX_MARKDOWN_SOURCE as usize + 1);
        assert_eq!(key_of(&ask(MarkdownPictureKind::Mermaid, &long, 600, 1.0)).unwrap_err().code, ErrorCode::Invalid);
        assert!(key_of(&ask(MarkdownPictureKind::Dot, "  ", 600, 1.0)).is_err());
        let mut odd = ask(MarkdownPictureKind::Dot, "digraph { a }", 600, 1.0);
        odd.colors = Some(api::MarkdownColors { text: "red".into(), background: "#000000".into(), accent: "#ffffff".into() });
        assert!(key_of(&odd).is_err());
    }

    #[test]
    fn the_cache_keeps_the_newest() {
        let d = Drawings::default();
        for i in 0..KEPT + 10 {
            let key = key_of(&ask(MarkdownPictureKind::Dot, &format!("digraph {{ n{i} }}"), 600, 1.0)).unwrap();
            d.keep(key, Arc::new(Err("x".into())));
        }
        assert_eq!(d.kept.lock().unwrap().len(), KEPT);
        let newest = key_of(&ask(MarkdownPictureKind::Dot, &format!("digraph {{ n{} }}", KEPT + 9), 600, 1.0)).unwrap();
        assert!(d.get(&newest).is_some());
        let oldest = key_of(&ask(MarkdownPictureKind::Dot, "digraph { n0 }", 600, 1.0)).unwrap();
        assert!(d.get(&oldest).is_none());
    }
}
