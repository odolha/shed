//! The bench icon's marks, for the docs: per colour, plain, at work, parked,
//! and both, at 64 px and at a panel's 24 px, on dark and on light:
//! `cargo run -p shed-desktop --example icon_marks -- docs/images/icon-marks.png`.

use resvg::tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
use shed_desktop::Marks;
use shed_model::BenchColor;

fn main() {
    let out = std::env::args().nth(1).expect("usage: icon_marks <out.png>");
    let looks = [
        Marks::NONE,
        Marks { working: true, parked: false },
        Marks { working: false, parked: true },
        Marks { working: true, parked: true },
    ];
    let benches = [(BenchColor::Blue, None), (BenchColor::Coral, None), (BenchColor::Teal, Some("ws"))];
    let (big, small, pad, gap) = (64u32, 24u32, 12u32, 28u32);
    let group = looks.len() as u32 * (big + pad) - pad;
    let width = pad + benches.len() as u32 * (group + gap) - gap + pad;
    let band = pad + big + pad + small + pad;
    let mut sheet = Pixmap::new(width, 2 * band).unwrap();
    for (i, background) in [Color::from_rgba8(0x22, 0x25, 0x2C, 255), Color::from_rgba8(0xEC, 0xEC, 0xF0, 255)].into_iter().enumerate() {
        let y0 = i as u32 * band;
        let mut fill = Pixmap::new(width, band).unwrap();
        fill.fill(background);
        sheet.draw_pixmap(0, y0 as i32, fill.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        for (b, (color, badge)) in benches.iter().enumerate() {
            for (l, marks) in looks.iter().enumerate() {
                let svg = shed_desktop::marked_icon_svg(*color, *badge, *marks);
                let x = pad + b as u32 * (group + gap) + l as u32 * (big + pad);
                for (size, x, y) in [(big, x, y0 + pad), (small, x + (big - small) / 2, y0 + pad + big + pad)] {
                    let png = shed_desktop::icon_png(&svg, size).expect("the icon renders");
                    let icon = Pixmap::decode_png(&png).unwrap();
                    sheet.draw_pixmap(x as i32, y as i32, icon.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                }
            }
        }
    }
    sheet.save_png(&out).expect("the preview is written");
}
