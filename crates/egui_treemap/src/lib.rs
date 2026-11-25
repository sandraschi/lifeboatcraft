#![forbid(unsafe_code)]
//! egui_treemap: generic squarified cushion treemap widget for egui.
//! Fleet-shared crate candidate (crates.io names `egui_treemap` / `egui_cushion_treemap`
//! checked free 2026-11-24; do NOT publish without Sandra's go).
//! No dependency on any lifeboat-* crate. Vendored logic source: wincraft
//! squarified hierarchical layout + cushion drawing (same author, MIT OR Apache-2.0).

use egui::{Color32, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Anything renderable as a treemap tile.
pub trait TreemapNode {
    fn size(&self) -> f64;
    fn label(&self) -> &str;
    fn color(&self) -> Color32;
}

#[derive(Debug, Clone)]
pub struct Tile {
    pub rect: Rect,
    pub index: usize,
}

/// Lay out `sizes` (must be non-negative, same order as nodes) inside `rect`.
/// Areas are proportional to sizes; tiles never overlap and exactly fill `rect`
/// up to float rounding. Zero/negative sizes get zero-area tiles.
pub fn squarified_layout(rect: Rect, sizes: &[f64]) -> Vec<Rect> {
    let total: f64 = sizes.iter().map(|s| s.max(0.0)).sum();
    let n = sizes.len();
    let mut out = vec![Rect::from_min_size(rect.min, Vec2::ZERO); n];
    if n == 0 || total <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return out;
    }
    let area = (rect.width() * rect.height()) as f64;
    let mut items: Vec<(usize, f64)> = sizes
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.max(0.0) / total * area))
        .filter(|(_, a)| *a > 0.0)
        .collect();
    // Largest first: better aspect ratios, deterministic order.
    items.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let mut left = rect;
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut row_area = 0.0;
    let mut worst = f64::INFINITY;

    let layout_row = |row: &[(usize, f64)], row_area: f64, space: Rect, out: &mut [Rect]| {
        if row.is_empty() || row_area <= 0.0 {
            return;
        }
        let horizontal = space.width() >= space.height();
        if horizontal {
            let row_w = (row_area / space.height() as f64) as f32;
            let mut y = space.top();
            for (idx, a) in row {
                let h = (*a / row_area) as f32 * space.height();
                out[*idx] = Rect::from_min_size(Pos2::new(space.left(), y), Vec2::new(row_w, h));
                y += h;
            }
        } else {
            let row_h = (row_area / space.width() as f64) as f32;
            let mut x = space.left();
            for (idx, a) in row {
                let w = (*a / row_area) as f32 * space.width();
                out[*idx] = Rect::from_min_size(Pos2::new(x, space.top()), Vec2::new(w, row_h));
                x += w;
            }
        }
    };

    let row_worst = |row: &[(usize, f64)], row_area: f64, short: f64| -> f64 {
        if row.is_empty() || row_area <= 0.0 || short <= 0.0 {
            return f64::INFINITY;
        }
        let mut max_a = 0.0_f64;
        let mut min_a = f64::INFINITY;
        for (_, a) in row {
            max_a = max_a.max(*a);
            min_a = min_a.min(*a);
        }
        if min_a <= 0.0 {
            return f64::INFINITY;
        }
        let s2 = row_area * row_area;
        let c2 = short * short;
        (c2 * max_a / s2).max(s2 / (c2 * min_a))
    };

    for (idx, a) in items {
        let short = left.width().min(left.height()) as f64;
        row.push((idx, a));
        row_area += a;
        let w = row_worst(&row, row_area, short);
        if w <= worst {
            worst = w;
        } else {
            row.pop();
            row_area -= a;
            let horizontal = left.width() >= left.height();
            let used = if horizontal {
                (row_area / left.height() as f64) as f32
            } else {
                (row_area / left.width() as f64) as f32
            };
            layout_row(&row, row_area, left, &mut out);
            left = if horizontal {
                Rect::from_min_size(
                    Pos2::new(left.left() + used, left.top()),
                    Vec2::new((left.width() - used).max(0.0), left.height()),
                )
            } else {
                Rect::from_min_size(
                    Pos2::new(left.left(), left.top() + used),
                    Vec2::new(left.width(), (left.height() - used).max(0.0)),
                )
            };
            row.clear();
            row.push((idx, a));
            row_area = a;
            let short = left.width().min(left.height()) as f64;
            worst = row_worst(&row, row_area, short);
        }
    }
    if !row.is_empty() {
        layout_row(&row, row_area, left, &mut out);
    }
    out
}

/// Convenience: layout directly from nodes.
pub fn layout_nodes<N: TreemapNode>(rect: Rect, nodes: &[N]) -> Vec<Tile> {
    let sizes: Vec<f64> = nodes.iter().map(|nd| nd.size()).collect();
    squarified_layout(rect, &sizes)
        .into_iter()
        .enumerate()
        .map(|(index, r)| Tile { rect: r, index })
        .collect()
}

/// Cushion shading: nested frames with brightness falloff toward the center,
/// giving the van Wijk / van de Wetering relief look in pure egui vectors.
pub fn paint_cushion(painter: &Painter, rect: Rect, base: Color32, intensity: f32) {
    let layers = 5;
    let t = intensity.clamp(0.0, 1.0);
    for i in 0..layers {
        let f = i as f32 / layers as f32;
        let inset = 1.0 + f * 6.0;
        let r = Rect::from_min_max(
            Pos2::new(rect.min.x + inset, rect.min.y + inset),
            Pos2::new(rect.max.x - inset, rect.max.y - inset),
        );
        if r.width() <= 0.0 || r.height() <= 0.0 {
            break;
        }
        let lift = (t * 28.0 * (1.0 - f)) as u8;
        let c = Color32::from_rgb(
            base.r().saturating_add(lift),
            base.g().saturating_add(lift),
            base.b().saturating_add(lift),
        );
        painter.rect_stroke(r, 1.0, Stroke::new(1.0, c), egui::StrokeKind::Inside);
    }
    painter.rect_filled(rect, 2.0, Color32::from_rgba_unmultiplied(0, 0, 0, 0));
}

/// Interaction events emitted by [`show_treemap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreemapEvent {
    Hovered(usize),
    Clicked(usize),
}

/// Render tiles for `nodes` in the available width (fixed height), with hover
/// highlight, click events and cushion shading. Returns the tile index clicked,
/// if any. Drill-down stacks live in the caller.
pub fn show_treemap<N: TreemapNode>(
    ui: &mut Ui,
    nodes: &[N],
    height: f32,
    cushion: f32,
    hovered: &mut Option<usize>,
) -> Option<TreemapEvent> {
    let width = ui.available_width().max(120.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, height), Sense::click());
    let tiles = layout_nodes(resp.rect, nodes);
    let mut event = None;
    if let Some(pos) = resp.hover_pos() {
        let mut found = None;
        for t in &tiles {
            if t.rect.contains(pos) {
                found = Some(t.index);
                break;
            }
        }
        *hovered = found;
        if let Some(i) = found {
            event = Some(TreemapEvent::Hovered(i));
        }
    }
    for t in &tiles {
        let nd = &nodes[t.index];
        let mut c = nd.color();
        if *hovered == Some(t.index) {
            c = Color32::from_rgb(
                c.r().saturating_add(30),
                c.g().saturating_add(30),
                c.b().saturating_add(30),
            );
        }
        painter.rect_filled(t.rect.shrink(1.0), 2.0, c);
        paint_cushion(&painter, t.rect.shrink(1.0), c, cushion);
        if t.rect.width() > 48.0 && t.rect.height() > 20.0 {
            painter.text(
                t.rect.center(),
                egui::Align2::CENTER_CENTER,
                nd.label(),
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
        }
    }
    if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            for t in &tiles {
                if t.rect.contains(pos) {
                    event = Some(TreemapEvent::Clicked(t.index));
                    break;
                }
            }
        }
    }
    event
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct N {
        size: f64,
    }
    impl TreemapNode for N {
        fn size(&self) -> f64 {
            self.size
        }
        fn label(&self) -> &str {
            "n"
        }
        fn color(&self) -> Color32 {
            Color32::GRAY
        }
    }

    fn rect(w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))
    }

    #[test]
    fn areas_are_proportional() {
        let r = rect(400.0, 300.0);
        let tiles = squarified_layout(r, &[1.0, 1.0, 1.0, 1.0]);
        let areas: Vec<f32> = tiles.iter().map(|t| t.width() * t.height()).collect();
        for a in &areas {
            assert!((a - 30_000.0).abs() < 1500.0, "{areas:?}");
        }
    }

    #[test]
    fn tiles_never_overlap_and_fill_parent() {
        let r = rect(500.0, 400.0);
        let sizes = [30.0, 20.0, 15.0, 10.0, 8.0, 5.0, 4.0, 3.0, 2.0, 1.0];
        let tiles = squarified_layout(r, &sizes);
        for (i, a) in tiles.iter().enumerate() {
            for b in tiles.iter().skip(i + 1) {
                let inter = a.intersect(*b);
                let overlap = inter.width().max(0.0) * inter.height().max(0.0);
                assert!(overlap < 0.5, "overlap: {a:?} vs {b:?}");
            }
        }
        let covered: f32 = tiles.iter().map(|t| t.width() * t.height()).sum();
        let parent = r.width() * r.height();
        assert!(
            (covered - parent).abs() / parent < 0.05,
            "covered={covered} parent={parent}"
        );
    }

    #[test]
    fn zero_and_empty_are_safe() {
        assert_eq!(squarified_layout(rect(100.0, 100.0), &[]).len(), 0);
        let tiles = squarified_layout(rect(100.0, 100.0), &[0.0, 0.0]);
        assert!(tiles.iter().all(|t| t.width() == 0.0));
        let one = squarified_layout(rect(100.0, 50.0), &[7.0]);
        assert!((one[0].width() - 100.0).abs() < 1.0);
    }

    #[test]
    fn layout_nodes_keeps_index_order() {
        let nodes = vec![N { size: 3.0 }, N { size: 1.0 }, N { size: 2.0 }];
        let tiles = layout_nodes(rect(300.0, 200.0), &nodes);
        assert_eq!(tiles.len(), 3);
        let mut idx: Vec<usize> = tiles.iter().map(|t| t.index).collect();
        idx.sort_unstable();
        assert_eq!(idx, vec![0, 1, 2]);
    }

    #[test]
    fn known_split_two_equal_halves() {
        let tiles = squarified_layout(rect(200.0, 100.0), &[1.0, 1.0]);
        assert_eq!(tiles.len(), 2);
        assert!((tiles[0].width() - 100.0).abs() < 2.0);
        assert!((tiles[1].width() - 100.0).abs() < 2.0);
    }
}
