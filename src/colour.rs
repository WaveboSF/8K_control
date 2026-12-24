//! Colours of lamps: from the field in the window to the Bridge and back, and calm versions of them for the glass.

use crate::theme::Rgb;

/// White tones by their mirek (warm is a high number), as they look on the glass.
const WHITES: [(f64, Rgb); 4] = [(153.0, [0.66, 0.72, 0.82]), (250.0, [0.80, 0.74, 0.60]), (370.0, [0.84, 0.66, 0.38]), (500.0, [0.86, 0.50, 0.20])];

/// Red, green and blue as the makers of the lamps lay them, wide enough that a full colour reaches the edge of what a lamp can do.
const TO_XYZ: [[f64; 3]; 3] = [[0.664511, 0.154324, 0.162028], [0.283881, 0.668433, 0.047685], [0.000088, 0.072310, 0.986039]];
const FROM_XYZ: [[f64; 3]; 3] = [[1.656492, -0.354851, -0.255038], [-0.707196, 1.655397, 0.036152], [0.051713, -0.121364, 1.011530]];

fn times(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row.iter().zip(v).map(|(a, b)| a * b).sum())
}

/// Red, green and blue of a full colour (`full` 1) down to white (0). The hue goes once around from 0 to 1.
fn rgb(hue: f32, full: f32) -> [f64; 3] {
    let at = |shift: f32| {
        let k = (shift + hue * 6.0).rem_euclid(6.0);
        f64::from(1.0 - full * k.min(4.0 - k).clamp(0.0, 1.0))
    };
    [at(5.0), at(3.0), at(1.0)]
}

/// The same for lamps that take red, green and blue, from 0 to 255 each.
pub fn to_rgb(hue: f32, full: f32) -> [u8; 3] {
    rgb(hue, full).map(|c| (c * 255.0).round() as u8)
}

/// The hue, and how full the colour is. A lamp's own white goes into all three.
pub fn from_rgb([r, g, b]: [f64; 3]) -> (f32, f32) {
    let (top, low) = (r.max(g).max(b), r.min(g).min(b));
    let range = top - low;
    if range < 0.01 * top.max(1e-6) {
        return (0.0, 0.0);
    }
    let sixth = if r >= g && r >= b { (g - b) / range } else if g >= b { 2.0 + (b - r) / range } else { 4.0 + (r - g) / range };
    ((sixth / 6.0).rem_euclid(1.0) as f32, (range / top) as f32)
}

/// The point in the colour space of the lamps.
pub fn to_xy(hue: f32, full: f32) -> [f64; 2] {
    let [x, y, z] = times(&TO_XYZ, rgb(hue, full).map(|c| c.powf(2.2)));
    let sum = x + y + z;
    [x / sum, y / sum]
}

/// The hue, and how full the colour is.
pub fn from_xy([x, y]: [f64; 2]) -> (f32, f32) {
    let y = y.max(0.01);
    let linear = times(&FROM_XYZ, [x / y, 1.0, (1.0 - x - y) / y]).map(|c| c.max(0.0));
    let top = linear.iter().copied().fold(1e-6, f64::max);
    from_rgb(linear.map(|c| (c / top).powf(1.0 / 2.2)))
}

/// The colour on the glass, never glaring.
pub fn calm(hue: f32, full: f32) -> Rgb {
    rgb(hue, full).map(|c| (0.18 + 0.66 * c) as f32)
}

pub fn white(mirek: f64) -> Rgb {
    let mirek = mirek.clamp(153.0, 500.0);
    let next = WHITES.iter().position(|w| w.0 >= mirek).unwrap_or(3).max(1);
    let ((a, from), (b, to)) = (WHITES[next - 1], WHITES[next]);
    let k = ((mirek - a) / (b - a)) as f32;
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_comes_back_as_it_was_chosen() {
        for i in 0..24 {
            for full in [0.2, 0.5, 1.0] {
                let hue = i as f32 / 24.0;
                let (h, f) = from_xy(to_xy(hue, full));
                let apart = (h - hue).abs().min(1.0 - (h - hue).abs());
                assert!(apart < 0.01 && (f - full).abs() < 0.02, "{hue} {full}: {h} {f}");
            }
        }
        assert!(from_xy(to_xy(0.3, 0.0)).1 < 0.02);
        let [x, y] = to_xy(0.0, 1.0);
        assert!(x > 0.69 && y < 0.31, "red reaches the edge: {x} {y}");
    }

    #[test]
    fn colours_stay_calm() {
        let all = [white(1.0), white(153.0), white(320.0), white(500.0), calm(0.0, 1.0), calm(0.6, 1.0), calm(0.2, 0.0)];
        assert!(all.iter().flatten().all(|c| (0.1..=0.9).contains(c)), "{all:?}");
    }
}
