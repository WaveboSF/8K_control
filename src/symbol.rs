//! The symbols for rooms and devices, drawn with lines (`assets/look/symbols.json`, for all versions of the app).
//!
//! Each stroke is a letter and numbers on a square of 24: `L` line, `Z` closed line, `R` rectangle (x y width height corner),
//! `O` circle, `D` dot (x y radius), `A` arc (x y radius from to, in degrees).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

static SYMBOLS: LazyLock<BTreeMap<String, Vec<String>>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../assets/look/symbols.json")).expect("symbols.json is part of the program"));

/// Draws the symbol into the square. An unknown name draws nothing.
pub fn draw(painter: &Painter, name: &str, square: Rect, ink: Color32) {
    let k = square.width() / 24.0;
    let at = |x: f32, y: f32| -> Pos2 { square.min + vec2(x, y) * k };
    let line = Stroke::new((1.6 * k).max(1.2), ink);
    for stroke in SYMBOLS.get(name).into_iter().flatten() {
        let (kind, rest) = stroke.split_at(1);
        let n: Vec<f32> = rest.split([' ', ',']).filter_map(|v| v.parse().ok()).collect();
        let shape = match (kind, n.as_slice()) {
            ("L", points) => Shape::line(points.chunks_exact(2).map(|p| at(p[0], p[1])).collect(), line),
            ("Z", points) => Shape::closed_line(points.chunks_exact(2).map(|p| at(p[0], p[1])).collect(), line),
            ("R", &[x, y, w, h, r]) => {
                let rect = Rect::from_min_size(at(x, y), vec2(w, h) * k);
                Shape::Rect(eframe::epaint::RectShape::stroke(rect, CornerRadius::same((r * k).round() as u8), line, StrokeKind::Middle))
            }
            ("O", &[x, y, r]) => Shape::circle_stroke(at(x, y), r * k, line),
            ("D", &[x, y, r]) => Shape::circle_filled(at(x, y), (r * k).max(0.8), ink),
            ("A", &[x, y, r, from, to]) => {
                let point = |i: u8| {
                    let (sin, cos) = (from + (to - from) * f32::from(i) / 32.0).to_radians().sin_cos();
                    pos2(x + r * cos, y + r * sin)
                };
                Shape::line((0..=32).map(point).map(|p| at(p.x, p.y)).collect(), line)
            }
            _ => continue,
        };
        painter.add(shape);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stroke_can_be_drawn() {
        for (name, strokes) in SYMBOLS.iter() {
            for s in strokes {
                let (kind, rest) = s.split_at(1);
                let n = rest.split([' ', ',']).filter(|v| !v.is_empty()).inspect(|v| assert!(v.parse::<f32>().is_ok())).count();
                let fits = match kind {
                    "L" | "Z" => n >= 4 && n % 2 == 0,
                    "R" | "A" => n == 5,
                    "O" | "D" => n == 3,
                    _ => false,
                };
                assert!(fits, "{name}: {s}");
            }
        }
    }
}
