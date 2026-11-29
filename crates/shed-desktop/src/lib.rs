//! Per-bench window identity: generated icons and desktop entries.
//!
//! Linux has no single way to give one app's windows different taskbar
//! icons. Each bench window gets its own app ID (`dev.shed.bench.<launcher>`,
//! the X11 `WM_CLASS`), and a hidden desktop entry with the same
//! `StartupWMClass` and a generated icon in the bench colour, so docks treat
//! every bench as its own app and pinning one gives a launcher for it.
//!
//! Everything is keyed by the bench's launcher key (see
//! [`shed_model::Bench::launcher`]), not its name, so renaming a bench
//! rewrites its entry in place and a pinned launcher keeps working. Another
//! workspace's benches (shown through a nexus) get launchers of their own,
//! `dev.shed.bench.<workspace>.<launcher>`, which switch Shed to that
//! workspace (`shed load --workspace`).
//!
//! `taskbar` swaps the panel's pinned bench launchers as Shed switches
//! workspace. `marks` follows which benches are at work or parked, for
//! small marks on their icons; `launcher_entry` tells docks that read
//! Unity's `LauncherEntry` signal (Linux, feature `launcher-entry`).

pub mod launcher_entry;
pub mod marks;
pub mod taskbar;

pub use marks::Marks;

use std::io;
use std::path::{Path, PathBuf};

use shed_model::{BenchColor, Rgb};

/// Shed's own icon, for the Shed window and its launcher.
pub const SHED_ICON: &str = include_str!("../../../assets/icons/app/shed.svg");
/// The app ID of the Shed window.
pub const SHED_APP_ID: &str = "dev.shed";

const TEMPLATE: &str = include_str!("../../../assets/icons/bench/bench-template.svg");
const TEMPLATE_BADGE: &str = include_str!("../../../assets/icons/bench/bench-template-badge.svg");

pub use shed_model::slug;

/// The app ID (X11 `WM_CLASS`, Wayland `app_id`) of a bench's window.
pub fn app_id(launcher: &str) -> String {
    format!("dev.shed.bench.{}", slug(launcher))
}

/// The app ID of another workspace's bench window: the workspace's slug
/// first (a dot apart, which a bench of this PC's never has).
pub fn remote_app_id(workspace: &str, launcher: &str) -> String {
    format!("dev.shed.bench.{}.{}", slug(workspace), slug(launcher))
}

/// Another workspace, as its launchers name it.
#[derive(Clone, Copy, Debug)]
pub struct WorkspaceRef<'a> {
    /// Its id at the nexus (what `shed load --workspace` is given).
    pub id: &'a str,
    pub name: &'a str,
}

fn hex(c: Rgb) -> String {
    format!("#{:06X}", c.to_hex())
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The shed icon in the bench colour, with an optional one- or two-letter badge.
pub fn icon_svg(color: BenchColor, badge: Option<&str>) -> String {
    marked_icon_svg(color, badge, Marks::NONE)
}

/// The working mark: a mint dot with a dark ring, in the top right corner
/// (centre and outer radius in the icon's 256 units). The ring keeps it
/// apart from the bench colour and from light panels; the mint from dark ones.
pub const WORKING_MARK: (f32, f32, f32) = (214.0, 42.0, 38.0);
/// The parked mark: a small dark disc with two grey bars (a pause sign),
/// bottom left, over the bench's leg: dim on purpose.
pub const PARKED_MARK: (f32, f32, f32) = (42.0, 214.0, 34.0);
/// The badge's disc (white edge included).
pub const BADGE_DISC: (f32, f32, f32) = (190.0, 186.0, 66.0);

/// The grey a parked bench's colours are pulled towards, and how far.
const MUTED: Rgb = Rgb::hex(0x858B96);
const MUTE: f32 = 0.45;

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgb { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b) }
}

/// The bench icon with its marks: at work (a dot, top right) and parked
/// (colours muted, a dim pause sign bottom left). Neither touches the badge.
pub fn marked_icon_svg(color: BenchColor, badge: Option<&str>, marks: Marks) -> String {
    let (mut top, mut bottom) = color.gradient();
    if marks.parked {
        (top, bottom) = (mix(top, MUTED, MUTE), mix(bottom, MUTED, MUTE));
    }
    let template = if badge.is_some() { TEMPLATE_BADGE } else { TEMPLATE };
    let badge: String = badge.unwrap_or_default().chars().take(2).collect();
    let mut svg = template
        .replace("{{TOP}}", &hex(top))
        .replace("{{BOTTOM}}", &hex(bottom))
        .replace("{{BADGE}}", &escape_xml(&badge.to_uppercase()));
    let mut extra = String::new();
    if marks.parked {
        let (x, y, r) = PARKED_MARK;
        extra.push_str(&format!(
            r##"<g class="shed-mark-parked"><circle cx="{x}" cy="{y}" r="{r}" fill="#20242D"/><rect x="{a}" y="{top}" width="11" height="30" rx="3" fill="#8A919E"/><rect x="{b}" y="{top}" width="11" height="30" rx="3" fill="#8A919E"/></g>"##,
            a = x - 14.5,
            b = x + 3.5,
            top = y - 15.0,
        ));
    }
    if marks.working {
        let (x, y, r) = WORKING_MARK;
        extra.push_str(&format!(
            r##"<g class="shed-mark-working"><circle cx="{x}" cy="{y}" r="{r}" fill="#0E1116"/><circle cx="{x}" cy="{y}" r="{inner}" fill="#5EE6A0"/></g>"##,
            inner = r - 10.0,
        ));
    }
    if !extra.is_empty()
        && let Some(end) = svg.rfind("</svg>")
    {
        svg.insert_str(end, &format!("{extra}\n"));
    }
    svg
}

/// Rasterizes an icon to straight (not premultiplied) RGBA, `size` × `size`.
pub fn icon_rgba(svg: &str, size: u32) -> Option<Vec<u8>> {
    let pixmap = render(svg, size)?;
    Some(
        pixmap
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    )
}

/// Rasterizes an icon to PNG, `size` × `size`.
pub fn icon_png(svg: &str, size: u32) -> Option<Vec<u8>> {
    render(svg, size)?.encode_png().ok()
}

fn render(svg: &str, size: u32) -> Option<resvg::tiny_skia::Pixmap> {
    let mut options = resvg::usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_str(svg, &options).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width().max(tree.size().height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

/// What a bench's launcher shows and runs.
pub struct BenchIdentity<'a> {
    /// The key its files and app ID go by.
    pub launcher: &'a str,
    pub name: &'a str,
    pub color: BenchColor,
    /// Letters drawn on the icon, if badges are on.
    pub badge: Option<&'a str>,
    /// The `shed` binary the launcher runs.
    pub shed: &'a Path,
    /// Another workspace's bench; `None` for this PC's.
    pub workspace: Option<WorkspaceRef<'a>>,
    /// Marks for the launcher's icon (`[desktop] icon_marks_launchers`, an
    /// experiment); none otherwise.
    pub marks: Marks,
}

impl BenchIdentity<'_> {
    /// Its windows' app ID, which its launcher's files are named by.
    pub fn app_id(&self) -> String {
        match self.workspace {
            None => app_id(self.launcher),
            Some(w) => remote_app_id(w.name, self.launcher),
        }
    }
}

/// Where desktop entries and icons go: `~/.local/share` by default.
pub struct Desktop {
    pub data_home: PathBuf,
}

impl Desktop {
    pub fn new(data_home: PathBuf) -> Self {
        Self { data_home }
    }

    pub fn entry_path(&self, launcher: &str) -> PathBuf {
        self.entry_path_of(&app_id(launcher))
    }

    pub fn icon_path(&self, launcher: &str) -> PathBuf {
        self.icon_path_of(&app_id(launcher))
    }

    /// A launcher's desktop entry, by its app ID.
    pub fn entry_path_of(&self, app_id: &str) -> PathBuf {
        self.data_home.join("applications").join(format!("{app_id}.desktop"))
    }

    pub fn icon_path_of(&self, app_id: &str) -> PathBuf {
        self.data_home.join("icons/hicolor/scalable/apps").join(format!("{app_id}.svg"))
    }

    /// A launcher's marked icon: a file of its own per look
    /// (`<app id>@working-<hash>.svg`), since panels keep icons by path.
    /// (`@` is never in an app ID.)
    pub fn marked_icon_path_of(&self, app_id: &str, marks: Marks, svg: &str) -> PathBuf {
        self.data_home.join("icons/hicolor/scalable/apps").join(format!("{app_id}@{}-{:08x}.svg", marks.name(), fnv(svg)))
    }

    /// Removes a launcher's marked icons, all but `keep`.
    fn remove_marked_icons(&self, app_id: &str, keep: Option<&Path>) {
        let dir = self.data_home.join("icons/hicolor/scalable/apps");
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        let prefix = format!("{app_id}@");
        for e in entries.flatten() {
            let path = e.path();
            if e.file_name().to_str().is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".svg")) && Some(path.as_path()) != keep {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    /// Writes the bench's icon and desktop entry. Files already up to date
    /// are left alone, so docks are not prodded to reload for nothing.
    /// Desktop entries are a Linux thing: elsewhere this does nothing.
    pub fn install(&self, bench: &BenchIdentity<'_>) -> io::Result<()> {
        if !cfg!(target_os = "linux") {
            return Ok(());
        }
        let class = bench.app_id();
        let mut icon = self.icon_path_of(&class);
        write_if_changed(&icon, &icon_svg(bench.color, bench.badge))?;
        if bench.marks.is_empty() {
            self.remove_marked_icons(&class, None);
        } else {
            // Written before the entry points at it; the others go after.
            let svg = marked_icon_svg(bench.color, bench.badge, bench.marks);
            icon = self.marked_icon_path_of(&class, bench.marks, &svg);
            write_if_changed(&icon, &svg)?;
        }
        let (name, workspace) = match bench.workspace {
            None => (bench.name.to_string(), String::new()),
            Some(w) => (format!("{} · {}", bench.name, w.name), format!("--workspace {} ", desktop_quote(w.id))),
        };
        let entry = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Shed — {name}\n\
             Comment=Shed bench “{name}”\n\
             Exec={exe} load {workspace}{key}\n\
             Icon={icon}\n\
             StartupWMClass={class}\n\
             Terminal=false\n\
             Categories=System;TerminalEmulator;\n\
             NoDisplay=true\n",
            name = desktop_value(&name),
            exe = desktop_quote(&bench.shed.to_string_lossy()),
            // By launcher key: it outlives renames, which the name does not.
            key = desktop_quote(bench.launcher),
            icon = icon.display(),
        );
        write_if_changed(&self.entry_path_of(&class), &entry)?;
        if !bench.marks.is_empty() {
            self.remove_marked_icons(&class, Some(&icon));
        }
        Ok(())
    }

    /// Writes Shed's own launcher and icon, which the Shed window goes by,
    /// unless an installed package provides them; then any copy written
    /// before, by a build run from its source tree, is removed.
    pub fn install_shed(&self, shed: &Path) -> io::Result<()> {
        if !cfg!(target_os = "linux") {
            return Ok(());
        }
        let entry_path = self.data_home.join("applications").join(format!("{SHED_APP_ID}.desktop"));
        let icon = self.data_home.join("icons/hicolor/scalable/apps").join(format!("{SHED_APP_ID}.svg"));
        if packaged_launcher() {
            let _ = std::fs::remove_file(&entry_path);
            let _ = std::fs::remove_file(&icon);
            return Ok(());
        }
        write_if_changed(&icon, SHED_ICON)?;
        let entry = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=Shed\n\
             Comment=Terminals, code, Claude Code and servers, per project, kept running\n\
             Exec={exe}\n\
             Icon={icon}\n\
             StartupWMClass={SHED_APP_ID}\n\
             Terminal=false\n\
             Categories=System;TerminalEmulator;\n",
            exe = desktop_quote(&shed.to_string_lossy()),
            icon = icon.display(),
        );
        write_if_changed(&entry_path, &entry)
    }

    /// Removes a bench's desktop entry and icon.
    pub fn remove(&self, launcher: &str) {
        self.remove_app(&app_id(launcher));
    }

    /// Removes a launcher's desktop entry and icon, by its app ID.
    pub fn remove_app(&self, app_id: &str) {
        let _ = std::fs::remove_file(self.entry_path_of(app_id));
        let _ = std::fs::remove_file(self.icon_path_of(app_id));
        self.remove_marked_icons(app_id, None);
    }

    /// The app IDs of the launchers written here for another workspace's
    /// benches (`remote_app_id`).
    pub fn remote_launchers(&self, workspace: &str) -> Vec<String> {
        let prefix = format!("dev.shed.bench.{}.", slug(workspace));
        let Ok(entries) = std::fs::read_dir(self.data_home.join("applications")) else { return Vec::new() };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".desktop").map(str::to_string))
            .filter(|id| id.starts_with(&prefix))
            .collect();
        ids.sort();
        ids
    }
}

/// A desktop entry's string value: no line breaks.
fn desktop_value(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Whether an installed package provides Shed's launcher, in the system
/// data directories (`XDG_DATA_DIRS`).
fn packaged_launcher() -> bool {
    let dirs = std::env::var("XDG_DATA_DIRS").ok().filter(|d| !d.is_empty());
    let dirs = dirs.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.split(':').any(|d| Path::new(d).join("applications").join(format!("{SHED_APP_ID}.desktop")).exists())
}

/// Quotes an `Exec` argument per the desktop entry spec.
fn desktop_quote(arg: &str) -> String {
    if arg.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)) {
        return arg.to_string();
    }
    let escaped: String = arg
        .chars()
        .flat_map(|c| match c {
            '"' | '`' | '$' | '\\' => vec!['\\', c],
            '%' => vec!['%', '%'],
            c => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

/// FNV-1a, for marked icons' file names.
fn fnv(text: &str) -> u32 {
    text.bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193))
}

fn write_if_changed(path: &Path, contents: &str) -> io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|c| c == contents) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_ids() {
        assert_eq!(app_id("backend"), "dev.shed.bench.backend");
        assert_eq!(slug("My Web Site!"), "my-web-site");
        assert_eq!(slug("!!!"), "bench");
    }

    #[test]
    fn icons_take_the_bench_colours() {
        let svg = icon_svg(BenchColor::Coral, None);
        assert!(svg.contains("#FF9A5A") && svg.contains("#F0475E") && !svg.contains("{{"));
        let badged = icon_svg(BenchColor::Teal, Some("be"));
        assert!(badged.contains(">BE<"));
        let rgba = icon_rgba(&svg, 32).unwrap();
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.chunks(4).any(|p| p[3] == 255), "something is drawn");
    }

    /// Whether an icon, at 256 px, has a pixel close to `rgb` within `r` of `(x, y)`.
    fn has_colour_near(rgba: &[u8], (x, y, r): (f32, f32, f32), rgb: [u8; 3]) -> bool {
        (0..256 * 256).any(|i| {
            let (px, py) = ((i % 256) as f32 + 0.5, (i / 256) as f32 + 0.5);
            let p = &rgba[i * 4..i * 4 + 4];
            (px - x).hypot(py - y) <= r && p[3] == 255 && p[..3].iter().zip(rgb).all(|(a, b)| a.abs_diff(b) <= 6)
        })
    }

    #[test]
    fn marks_go_in_their_corners_and_leave_the_badge_alone() {
        const MINT: [u8; 3] = [0x5E, 0xE6, 0xA0];
        const PAUSE: [u8; 3] = [0x8A, 0x91, 0x9E];
        let plain = marked_icon_svg(BenchColor::Coral, None, Marks::NONE);
        assert_eq!(plain, icon_svg(BenchColor::Coral, None));
        assert!(!plain.contains("shed-mark"));
        let working = marked_icon_svg(BenchColor::Coral, None, Marks { working: true, parked: false });
        assert!(working.contains("shed-mark-working") && !working.contains("shed-mark-parked"));
        assert!(working.contains("#FF9A5A"), "colours as they are");
        let parked = marked_icon_svg(BenchColor::Coral, None, Marks { working: false, parked: true });
        assert!(parked.contains("shed-mark-parked") && !parked.contains("shed-mark-working"));
        assert!(!parked.contains("#FF9A5A") && !parked.contains("#F0475E"), "colours muted");
        let both = marked_icon_svg(BenchColor::Coral, Some("ws"), Marks { working: true, parked: true });
        assert!(both.contains("shed-mark-working") && both.contains("shed-mark-parked") && both.contains(">WS<"));

        // Drawn where they say, and nowhere near each other or the badge.
        let rgba = icon_rgba(&both, 256).unwrap();
        assert!(has_colour_near(&rgba, WORKING_MARK, MINT));
        assert!(has_colour_near(&rgba, PARKED_MARK, PAUSE));
        let plain_rgba = icon_rgba(&plain, 256).unwrap();
        assert!(!has_colour_near(&plain_rgba, (128.0, 128.0, 400.0), MINT));
        let apart = |(ax, ay, ar): (f32, f32, f32), (bx, by, br): (f32, f32, f32)| (ax - bx).hypot(ay - by) > ar + br;
        assert!(apart(WORKING_MARK, BADGE_DISC) && apart(PARKED_MARK, BADGE_DISC) && apart(WORKING_MARK, PARKED_MARK));
        // The working dot changes nothing of a badged icon's badge.
        let badged = icon_rgba(&marked_icon_svg(BenchColor::Teal, Some("be"), Marks::NONE), 256).unwrap();
        let badged_working = icon_rgba(&marked_icon_svg(BenchColor::Teal, Some("be"), Marks { working: true, parked: false }), 256).unwrap();
        let (bx, by, br) = BADGE_DISC;
        for i in 0..256 * 256 {
            let (px, py) = ((i % 256) as f32 + 0.5, (i / 256) as f32 + 0.5);
            if (px - bx).hypot(py - by) <= br {
                assert_eq!(badged[i * 4..i * 4 + 4], badged_working[i * 4..i * 4 + 4], "badge pixel at {px},{py}");
            }
        }
        // Both inside the icon.
        for (x, y, r) in [WORKING_MARK, PARKED_MARK] {
            assert!(x - r >= 0.0 && x + r <= 256.0 && y - r >= 0.0 && y + r <= 256.0);
        }
    }

    #[test]
    fn marked_launchers_get_an_icon_file_per_look() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = Desktop::new(dir.path().to_path_buf());
        let shed = Path::new("/usr/bin/shed");
        let bench = BenchIdentity { launcher: "api", name: "api", color: BenchColor::Blue, badge: None, shed, workspace: None, marks: Marks::NONE };
        let icon_of = || {
            let entry = std::fs::read_to_string(desktop.entry_path("api")).unwrap();
            PathBuf::from(entry.lines().find_map(|l| l.strip_prefix("Icon=")).unwrap())
        };
        let marked = || -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(dir.path().join("icons/hicolor/scalable/apps"))
                .unwrap()
                .flatten()
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter(|n| n.contains('@'))
                .collect();
            names.sort();
            names
        };
        desktop.install(&bench).unwrap();
        assert_eq!(icon_of(), desktop.icon_path("api"));

        let working = Marks { working: true, parked: false };
        desktop.install(&BenchIdentity { marks: working, ..bench }).unwrap();
        let icon = icon_of();
        assert_ne!(icon, desktop.icon_path("api"), "a new path, for panels that keep icons by path");
        assert!(icon.file_name().unwrap().to_str().unwrap().starts_with("dev.shed.bench.api@working-"));
        assert!(std::fs::read_to_string(&icon).unwrap().contains("shed-mark-working"));
        assert!(desktop.icon_path("api").exists(), "the plain one stays");

        // Another look replaces it; the same look again changes nothing.
        desktop.install(&BenchIdentity { marks: Marks { working: true, parked: true }, ..bench }).unwrap();
        assert_eq!(marked().len(), 1);
        assert!(marked()[0].starts_with("dev.shed.bench.api@working-parked-"));
        let before = icon_of();
        desktop.install(&BenchIdentity { marks: Marks { working: true, parked: true }, ..bench }).unwrap();
        assert_eq!(icon_of(), before);

        // A bench of a key that starts the same is left alone.
        let other = BenchIdentity { launcher: "api-v2", name: "api v2", marks: working, ..bench };
        desktop.install(&other).unwrap();
        desktop.install(&bench).unwrap();
        assert_eq!(icon_of(), desktop.icon_path("api"));
        assert_eq!(marked().len(), 1, "api-v2's: {:?}", marked());
        assert!(marked()[0].starts_with("dev.shed.bench.api-v2@"));
        desktop.remove("api-v2");
        assert!(marked().is_empty());
    }

    #[test]
    fn install_rename_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = Desktop::new(dir.path().to_path_buf());
        let shed = Path::new("/opt/shed bin/shed");
        let bench = BenchIdentity { launcher: "web-site", name: "web site", color: BenchColor::Green, badge: None, shed, workspace: None, marks: Marks::NONE };
        desktop.install(&bench).unwrap();
        let entry = std::fs::read_to_string(desktop.entry_path("web-site")).unwrap();
        assert!(entry.contains("StartupWMClass=dev.shed.bench.web-site\n"));
        assert!(entry.contains("Exec=\"/opt/shed bin/shed\" load web-site\n"));
        assert!(desktop.icon_path("web-site").exists());

        // Renamed: the same entry, so a pinned launcher still finds it, now loading the new name.
        desktop.install(&BenchIdentity { name: "shop", ..bench }).unwrap();
        let entry = std::fs::read_to_string(desktop.entry_path("web-site")).unwrap();
        assert!(entry.contains("Name=Shed — shop\n") && entry.contains(" load web-site\n"), "{entry}");
        assert!(entry.contains("StartupWMClass=dev.shed.bench.web-site\n"));

        desktop.remove("web-site");
        assert!(!desktop.entry_path("web-site").exists());
    }

    #[test]
    fn another_workspaces_launchers_go_by_it() {
        let dir = tempfile::tempdir().unwrap();
        let desktop = Desktop::new(dir.path().to_path_buf());
        let shed = Path::new("/usr/bin/shed");
        let office = WorkspaceRef { id: "w-1f3a", name: "Office PC" };
        let bench = BenchIdentity { launcher: "api", name: "api", color: BenchColor::Blue, badge: None, shed, workspace: Some(office), marks: Marks::NONE };
        assert_eq!(bench.app_id(), "dev.shed.bench.office-pc.api");
        desktop.install(&bench).unwrap();
        // This PC's bench of the same key is another launcher.
        desktop.install(&BenchIdentity { workspace: None, ..bench }).unwrap();
        let entry = std::fs::read_to_string(desktop.entry_path_of("dev.shed.bench.office-pc.api")).unwrap();
        assert!(entry.contains("Exec=/usr/bin/shed load --workspace w-1f3a api\n"), "{entry}");
        assert!(entry.contains("StartupWMClass=dev.shed.bench.office-pc.api\n"));
        assert!(entry.contains("Name=Shed — api · Office PC\n"));
        assert!(desktop.icon_path_of("dev.shed.bench.office-pc.api").exists());
        assert!(std::fs::read_to_string(desktop.entry_path("api")).unwrap().contains(" load api\n"));

        // Listed by workspace (never this PC's), and removed one by one.
        desktop.install(&BenchIdentity { launcher: "db", ..bench }).unwrap();
        assert_eq!(desktop.remote_launchers("Office PC"), ["dev.shed.bench.office-pc.api", "dev.shed.bench.office-pc.db"]);
        assert!(desktop.remote_launchers("office").is_empty());
        desktop.remove_app("dev.shed.bench.office-pc.db");
        assert_eq!(desktop.remote_launchers("Office PC"), ["dev.shed.bench.office-pc.api"]);
        assert!(desktop.entry_path("api").exists());
    }
}
