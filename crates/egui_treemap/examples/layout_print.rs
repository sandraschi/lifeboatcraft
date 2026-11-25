//! Headless layout demo: squarified tiles for a fake source folder, by rule outcome.
//! Run: cargo run -p egui_treemap --example layout_print
//! (No window: proves the layout math outside egui. Rendering lives in show_treemap.)

use egui::{Color32, Pos2, Rect, Vec2};
use egui_treemap::squarified_layout;

fn main() {
    let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 500.0));
    // Fake scan: (label, bytes)
    let items = [
        ("target/", 900.0),
        ("node_modules/", 600.0),
        ("src/", 120.0),
        ("docs/", 40.0),
        (".git/", 200.0),
        ("README.md", 4.0),
    ];
    let sizes: Vec<f64> = items.iter().map(|(_, s)| *s).collect();
    let tiles = squarified_layout(rect, &sizes);
    let colors = [
        Color32::DARK_RED,
        Color32::DARK_RED,
        Color32::DARK_GREEN,
        Color32::DARK_GREEN,
        Color32::GRAY,
        Color32::DARK_GREEN,
    ];
    for (i, (label, size)) in items.iter().enumerate() {
        let t = tiles[i];
        println!(
            "{label:15} bytes={size:7.0} rect=({:.0},{:.0},{:.0},{:.0}) color=#{:02X}{:02X}{:02X}",
            t.min.x,
            t.min.y,
            t.max.x,
            t.max.y,
            colors[i].r(),
            colors[i].g(),
            colors[i].b(),
        );
    }
}
