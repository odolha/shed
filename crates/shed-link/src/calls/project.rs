//! Projects' files: a folder's entries, quick open, reading (with colours),
//! light writing, renaming, moving, copying and deleting (to the trash), files
//! dropped in; and folders on the machine to choose from.

use std::path::{Path, PathBuf};

use base64::Engine;
use shed_api::calls::{self as api, Call, FileKind, Reply};
use shed_api::topics::Highlight;
use shed_api::{ApiError, ErrorCode};
use shed_model::Shed;

use super::{Ctx, invalid, not_found, open_tab};
use crate::keeper;

/// Larger files are not sent.
pub(crate) const MAX_TEXT: u64 = 2 * 1024 * 1024;

/// A project or AI tab's folder, and what its file list leaves out.
pub(crate) fn root_of(tree: &Shed, tab: &str) -> Result<(PathBuf, Vec<String>), ApiError> {
    let (_, t) = open_tab(tree, tab)?;
    match &t.kind {
        shed_model::TabKind::Project(p) => Ok((p.root.clone(), p.exclude.clone())),
        shed_model::TabKind::Ai(a) => Ok((a.folder.clone(), Vec::new())),
        _ => Err(invalid("not a project or AI tab")),
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, ApiError> + Send + 'static) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| keeper::failed(e.to_string()))?
}

pub(super) async fn call(ctx: &std::sync::Arc<Ctx>, tree: &Shed, call: Call) -> Result<Reply, ApiError> {
    match call {
        Call::ListFolder(a) => {
            let (root, exclude) = root_of(tree, &a.tab)?;
            let dir = crate::paths::inside(&root, &a.path)?;
            blocking(move || {
                if !dir.is_dir() {
                    return Err(not_found("no such folder"));
                }
                let excluder = shed_project::Excluder::new(&root, &exclude);
                Ok(Reply::Folder(
                    shed_project::read_folder(&dir)
                        .into_iter()
                        .map(|e| api::FolderEntry { ignored: excluder.excludes(&e.path, e.dir), name: e.name, dir: e.dir })
                        .collect(),
                ))
            })
            .await
        }
        Call::QuickOpen(a) => {
            let (root, exclude) = root_of(tree, &a.tab)?;
            let ctx = ctx.clone();
            let limit = if a.limit == 0 { 50 } else { a.limit.min(500) } as usize;
            blocking(move || {
                let files = ctx.files(&root, &exclude);
                Ok(Reply::Files(
                    shed_project::fuzzy::rank(&a.query, &files, limit)
                        .into_iter()
                        .map(|(i, hits)| {
                            let path = slash(&files[i]);
                            let hits = utf16_of_chars(&path, &hits);
                            api::FileMatch { path, hits }
                        })
                        .collect(),
                ))
            })
            .await
        }
        Call::ReadFile(a) => {
            let (root, _) = root_of(tree, &a.tab)?;
            let path = crate::paths::inside(&root, &a.path)?;
            blocking(move || read(&path, a.path).map(Reply::File)).await
        }
        Call::WriteFile(a) => {
            let (root, _) = root_of(tree, &a.tab)?;
            let path = crate::paths::inside(&root, &a.path)?;
            if a.path.is_empty() {
                return Err(invalid("no file named"));
            }
            let ctx = ctx.clone();
            blocking(move || {
                if path.is_dir() {
                    return Err(invalid("that is a folder"));
                }
                if !path.parent().is_some_and(Path::is_dir) {
                    return Err(not_found("no such folder"));
                }
                shed_model::paths::write_whole(&path, a.text.as_bytes()).map_err(|e| keeper::failed(e.to_string()))?;
                ctx.forget_files(&root);
                Ok(Reply::Done)
            })
            .await
        }
        Call::CreateEntry(a) => {
            let (root, _) = root_of(tree, &a.tab)?;
            let folder = a.path.ends_with('/');
            let rel = a.path.trim_end_matches('/');
            if rel.is_empty() {
                return Err(invalid("no name given"));
            }
            let path = crate::paths::inside(&root, rel)?;
            let ctx = ctx.clone();
            blocking(move || {
                if path.exists() {
                    return Err(invalid("it is there already"));
                }
                let made = if folder {
                    std::fs::create_dir_all(&path)
                } else {
                    path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(drop))
                };
                made.map_err(|e| keeper::failed(e.to_string()))?;
                ctx.forget_files(&root);
                Ok(Reply::Done)
            })
            .await
        }
        Call::RenameEntry(a) => move_or_copy(ctx, tree, a, false).await,
        Call::CopyEntry(a) => move_or_copy(ctx, tree, a, true).await,
        Call::DeleteEntry(a) => {
            let (root, _) = root_of(tree, &a.tab)?;
            let path = entry_inside(&root, &a.path)?;
            let trash = match &ctx.trash {
                Some(dir) => shed_project::ops::Trash::Folder(dir.clone()),
                None => shed_project::ops::Trash::System,
            };
            let ctx = ctx.clone();
            blocking(move || {
                shed_project::ops::trash(&path, &trash).map_err(io_error)?;
                ctx.forget_files(&root);
                Ok(Reply::Done)
            })
            .await
        }
        Call::UploadFile(a) => {
            let (root, _) = root_of(tree, &a.tab)?;
            let path = entry_inside(&root, &a.path)?;
            if a.data.len() as u64 > (api::MAX_UPLOAD as u64).div_ceil(3) * 4 + 4 {
                return Err(invalid("the file is too large"));
            }
            let data = base64::engine::general_purpose::STANDARD.decode(a.data.as_bytes()).map_err(|_| invalid("the file is not base64"))?;
            if data.len() as u64 > api::MAX_UPLOAD as u64 {
                return Err(invalid("the file is too large"));
            }
            let ctx = ctx.clone();
            blocking(move || {
                if !path.parent().is_some_and(Path::is_dir) {
                    return Err(not_found("no such folder"));
                }
                let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(io_error)?;
                std::io::Write::write_all(&mut file, &data).map_err(io_error)?;
                ctx.forget_files(&root);
                Ok(Reply::Done)
            })
            .await
        }
        Call::ReadFileBytes(a) => {
            let (root, _) = root_of(tree, &a.tab)?;
            let path = crate::paths::inside(&root, &a.path)?;
            if !(a.offset.is_finite() && a.offset >= 0.0 && a.offset.fract() == 0.0) {
                return Err(invalid("the offset must be a whole number of bytes"));
            }
            let _turn = ctx.byte_reads.acquire().await.map_err(|e| keeper::failed(e.to_string()))?;
            blocking(move || read_bytes(&path, a.offset as u64, a.len.min(api::MAX_FILE_CHUNK)).map(Reply::FileBytes)).await
        }
        Call::BrowseFolders(a) => {
            let dir = crate::paths::expand(&a.path)?;
            blocking(move || Ok(Reply::Folder(folders_in(&dir)?))).await
        }
        Call::Browse(a) => {
            let dir = crate::paths::expand(&a.path)?;
            blocking(move || {
                // Where it looked, as one path (no `..` nor links in it).
                let dir = std::fs::canonicalize(&dir).map_err(|e| not_found(format!("{}: {e}", dir.display())))?;
                let entries = folders_in(&dir)?;
                Ok(Reply::Browsed(api::Browsed {
                    path: dir.to_string_lossy().into_owned(),
                    parent: dir.parent().map(|p| p.to_string_lossy().into_owned()),
                    entries,
                }))
            })
            .await
        }
        _ => Err(ApiError::new(ErrorCode::Unsupported, "not a project call")),
    }
}

/// Moves (or copies) a file or folder of a project within it.
async fn move_or_copy(ctx: &std::sync::Arc<Ctx>, tree: &Shed, a: api::EntryMove, copy: bool) -> Result<Reply, ApiError> {
    let (root, _) = root_of(tree, &a.tab)?;
    let (from, to) = (entry_inside(&root, &a.from)?, entry_inside(&root, &a.to)?);
    let ctx = ctx.clone();
    blocking(move || {
        let done = if copy { shed_project::ops::copy_entry(&from, &to) } else { shed_project::ops::move_entry(&from, &to) };
        done.map_err(io_error)?;
        ctx.forget_files(&root);
        Ok(Reply::Done)
    })
    .await
}

/// A file or folder of the project that a call moves, copies, deletes or
/// makes: `rel` names it (not the project's folder itself), in plain parts
/// (no `.`, `..`, nor an absolute path). Its folder is kept inside the
/// project as `paths::inside` keeps a path (links followed); the entry
/// itself may be a link, which is moved, copied or deleted as a link, never
/// followed.
fn entry_inside(root: &Path, rel: &str) -> Result<PathBuf, ApiError> {
    let rel = rel.trim_end_matches('/');
    let p = Path::new(rel);
    if rel.is_empty() || p.is_absolute() || rel.starts_with('~') || !p.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return Err(invalid(format!("{rel:?} is not a file or folder in the project")));
    }
    let name = p.file_name().ok_or_else(|| invalid("no name given"))?;
    let parent = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(crate::paths::inside(root, &parent)?.join(name))
}

/// A file operation's failure, as calls say it.
fn io_error(e: std::io::Error) -> ApiError {
    match e.kind() {
        std::io::ErrorKind::NotFound => not_found(e.to_string()),
        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::InvalidInput => invalid(e.to_string()),
        _ => keeper::failed(e.to_string()),
    }
}

/// The folders in `dir`, hidden ones left out, by name.
fn folders_in(dir: &Path) -> Result<Vec<api::FolderEntry>, ApiError> {
    let entries = std::fs::read_dir(dir).map_err(|e| not_found(format!("{}: {e}", dir.display())))?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    Ok(names.into_iter().map(|name| api::FolderEntry { name, dir: true, ignored: false }).collect())
}

/// A byte offset in `text` as a position in UTF-16 code units, which is
/// how the API counts (JavaScript and Kotlin strings index so).
pub(crate) fn utf16_at(text: &str, byte: usize) -> u32 {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].encode_utf16().count() as u32
}

/// Character positions in `text` (as the fuzzy matcher gives them) as
/// UTF-16 positions.
pub(crate) fn utf16_of_chars(text: &str, chars: &[u32]) -> Vec<u32> {
    let mut at = Vec::with_capacity(text.len() + 1);
    let mut units = 0u32;
    for c in text.chars() {
        at.push(units);
        units += c.len_utf16() as u32;
    }
    at.push(units);
    chars.iter().filter_map(|&i| at.get(i as usize).copied()).collect()
}

/// A relative path with `/` between its parts.
pub(crate) fn slash(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// A file as connectors get it: text with its colours, a picture, or just
/// what it is (binary, too large).
pub(crate) fn read(path: &Path, rel: String) -> Result<api::FileContent, ApiError> {
    let meta = std::fs::metadata(path).map_err(|_| not_found("no such file"))?;
    if meta.is_dir() {
        return Err(invalid("that is a folder"));
    }
    let size = meta.len() as f64;
    let empty = |kind| api::FileContent { path: rel.clone(), kind, text: String::new(), lang: None, highlights: Vec::new(), picture: None, size };
    if shed_project::picture::is_picture(path) {
        return Ok(match shed_project::picture::PictureData::read(path) {
            Some(p) => api::FileContent { picture: Some(super::ai::picture_of(&p)), ..empty(FileKind::Picture) },
            None => empty(FileKind::TooLarge),
        });
    }
    if meta.len() > MAX_TEXT {
        return Ok(empty(FileKind::TooLarge));
    }
    let bytes = std::fs::read(path).map_err(|e| keeper::failed(e.to_string()))?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return Ok(empty(FileKind::Binary));
    }
    let Ok(text) = String::from_utf8(bytes) else { return Ok(empty(FileKind::Binary)) };
    let lang = shed_project::detect(path);
    let highlights = lang.and_then(|l| shed_project::highlight(l, &text)).map(|spans| highlights(&text, &spans)).unwrap_or_default();
    Ok(api::FileContent { text, lang: lang.map(|l| l.name.to_string()), highlights, ..empty(FileKind::Text) })
}

/// `len` bytes of a file from `offset`, with its size, type and last
/// change (`Call::ReadFileBytes`). Only plain files (links to them followed,
/// as `paths::inside` allowed): a folder, a device or a pipe is refused.
pub(crate) fn read_bytes(path: &Path, offset: u64, len: u32) -> Result<api::FileBytes, ApiError> {
    use std::io::{Read, Seek, SeekFrom};
    // Looked at before opening: opening a pipe would wait for a writer.
    let meta = std::fs::metadata(path).map_err(io_error)?;
    if meta.is_dir() {
        return Err(invalid("that is a folder: only files download"));
    }
    if !meta.is_file() {
        return Err(invalid("not a file"));
    }
    let mut file = std::fs::File::open(path).map_err(io_error)?;
    let meta = file.metadata().map_err(io_error)?;
    let size = meta.len();
    if size > api::MAX_DOWNLOAD as u64 {
        return Err(invalid(format!("the file is {}: downloads are at most {}", bytes_text(size), bytes_text(api::MAX_DOWNLOAD as u64))));
    }
    if offset > size {
        return Err(invalid(format!("the file has {size} bytes, not {offset}")));
    }
    let mut data = Vec::with_capacity(len.min((size - offset).min(u32::MAX as u64) as u32) as usize);
    if len > 0 {
        file.seek(SeekFrom::Start(offset)).map_err(io_error)?;
        file.by_ref().take(len as u64).read_to_end(&mut data).map_err(io_error)?;
    }
    let modified = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_millis() as f64);
    Ok(api::FileBytes {
        done: offset + data.len() as u64 >= size,
        data: base64::engine::general_purpose::STANDARD.encode(&data),
        offset: offset as f64,
        size: size as f64,
        modified,
        media_type: media_type(path).into(),
    })
}

/// A size for people: `3.1 GB`, `512 KB`.
fn bytes_text(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} bytes");
    }
    let mut v = n as f64 / 1024.0;
    let mut unit = 0;
    while v >= 1024.0 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    if v < 10.0 && v.fract() != 0.0 { format!("{v:.1} {}", UNITS[unit]) } else { format!("{v:.0} {}", UNITS[unit]) }
}

/// A file's media type, guessed from its name; `application/octet-stream`
/// when the name says nothing.
pub(crate) fn media_type(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" | "aac" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "txt" | "log" | "text" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "tar" => "application/x-tar",
        "bz2" => "application/x-bzip2",
        "xz" => "application/x-xz",
        "zst" => "application/zstd",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "jar" => "application/java-archive",
        "apk" => "application/vnd.android.package-archive",
        "deb" => "application/vnd.debian.binary-package",
        "iso" => "application/x-iso9660-image",
        "wasm" => "application/wasm",
        "epub" => "application/epub+zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "sqlite" | "sqlite3" | "db" => "application/vnd.sqlite3",
        _ => "application/octet-stream",
    }
}

/// Per line, its coloured ranges in UTF-16 positions (the highlighter gives
/// bytes), each with its kind's name: `keyword`, `string`…
pub(crate) fn highlights(text: &str, spans: &shed_project::Spans) -> Vec<Vec<Highlight>> {
    text.split('\n')
        .zip(spans)
        .map(|(line, spans)| {
            spans
                .iter()
                .filter(|(r, _)| line.is_char_boundary(r.start.min(line.len())) && line.is_char_boundary(r.end.min(line.len())))
                .map(|(r, style)| Highlight { start: utf16_at(line, r.start), end: utf16_at(line, r.end), kind: style_name(*style).into() })
                .collect()
        })
        .collect()
}

pub(crate) fn style_name(s: shed_project::Style) -> &'static str {
    use shed_project::Style;
    match s {
        Style::Keyword => "keyword",
        Style::String => "string",
        Style::Comment => "comment",
        Style::Function => "function",
        Style::Type => "type",
        Style::Number => "number",
        Style::Constant => "constant",
        Style::Property => "property",
        Style::Tag => "tag",
        Style::Attribute => "attribute",
        Style::Builtin => "builtin",
        Style::Escape => "escape",
        Style::Label => "label",
        Style::Heading => "heading",
        Style::Punctuation => "operator",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_in_utf16_units() {
        let text = "let é = \"ü\"; // x\nfn f() {}";
        let lang = shed_project::by_name("rust").unwrap();
        let spans = shed_project::highlight(lang, text).unwrap();
        let lines = highlights(text, &spans);
        assert_eq!(lines.len(), 2);
        let string = lines[0].iter().find(|h| h.kind == "string").unwrap();
        // `"ü"` starts at character 8 (byte 9: é is two bytes) and is 3 long.
        assert_eq!((string.start, string.end), (8, 11));
        let comment = lines[0].iter().find(|h| h.kind == "comment").unwrap();
        assert_eq!((comment.start, comment.end), (13, 17));
        assert_eq!(lines[1][0], Highlight { start: 0, end: 2, kind: "keyword".into() });
        // An emoji is two UTF-16 units (four bytes, one character).
        let text = "let s = \"🦀\"; // 🦀 ok";
        let spans = shed_project::highlight(lang, text).unwrap();
        let line = &highlights(text, &spans)[0];
        let string = line.iter().find(|h| h.kind == "string").unwrap();
        assert_eq!((string.start, string.end), (8, 12));
        let comment = line.iter().find(|h| h.kind == "comment").unwrap();
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(String::from_utf16(&units[comment.start as usize..comment.end as usize]).unwrap(), "// 🦀 ok");
    }

    #[test]
    fn positions_in_utf16_units() {
        let text = "a🦀b€c";
        assert_eq!([0, 1, 5, 6, 9, 10].map(|b| utf16_at(text, b)), [0, 1, 3, 4, 5, 6]);
        // Inside a character: where it starts.
        assert_eq!(utf16_at(text, 2), 1);
        assert_eq!(utf16_of_chars(text, &[0, 1, 2, 3, 4, 5]), vec![0, 1, 3, 4, 5, 6]);
        assert_eq!(utf16_of_chars(text, &[9]), Vec::<u32>::new());
    }

    #[test]
    fn folders_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("b/c")).unwrap();
        std::fs::create_dir_all(dir.path().join("A")).unwrap();
        std::fs::create_dir_all(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("file"), "").unwrap();
        let names: Vec<String> = folders_in(dir.path()).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["A", "b"]);
    }

    #[test]
    fn files_by_kind() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn main() {}\n").unwrap();
        std::fs::write(dir.path().join("b.bin"), [0u8, 1, 2]).unwrap();
        let a = read(&dir.path().join("a.rs"), "a.rs".into()).unwrap();
        assert_eq!((a.kind, a.lang.as_deref()), (FileKind::Text, Some("Rust")));
        assert_eq!(a.highlights.len(), 2);
        assert_eq!(read(&dir.path().join("b.bin"), "b.bin".into()).unwrap().kind, FileKind::Binary);
        assert_eq!(read(&dir.path().join("none"), "none".into()).unwrap_err().code, ErrorCode::NotFound);
    }

    #[test]
    fn bytes_in_pieces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Report.PDF");
        let bytes: Vec<u8> = (0..2500u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).unwrap();
        let mut got = Vec::new();
        let mut at = 0;
        loop {
            let piece = read_bytes(&path, at, 1000).unwrap();
            assert_eq!((piece.size, piece.offset, piece.media_type.as_str()), (2500.0, at as f64, "application/pdf"));
            got.extend(b64(&piece.data));
            at = got.len() as u64;
            if piece.done {
                break;
            }
        }
        assert_eq!(got, bytes);
        // Just what it is; the end, empty; past it, refused.
        let head = read_bytes(&path, 0, 0).unwrap();
        assert!(head.data.is_empty() && !head.done && head.modified > 0.0);
        assert!(read_bytes(&path, 2500, 10).unwrap().done);
        assert_eq!(read_bytes(&path, 2501, 10).unwrap_err().code, ErrorCode::Invalid);
        assert_eq!(read_bytes(dir.path(), 0, 10).unwrap_err().code, ErrorCode::Invalid);
        assert_eq!(read_bytes(&dir.path().join("none"), 0, 10).unwrap_err().code, ErrorCode::NotFound);
        // An empty file is done at once.
        std::fs::write(dir.path().join("empty"), b"").unwrap();
        let empty = read_bytes(&dir.path().join("empty"), 0, 10).unwrap();
        assert!(empty.done && empty.data.is_empty());
        assert_eq!(empty.media_type, "application/octet-stream");
    }

    #[test]
    fn sizes_for_people() {
        assert_eq!(bytes_text(512), "512 bytes");
        assert_eq!(bytes_text(2 * 1024 * 1024 * 1024), "2 GB");
        assert_eq!(bytes_text(3_328_599_655), "3.1 GB");
    }
}
