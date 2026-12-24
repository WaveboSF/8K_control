//! The 16 colour themes (`assets/look/themes.json`, shared with the Android app) and which one the user has chosen.

use std::sync::LazyLock;

use serde::{Deserialize, Deserializer};

use crate::{config, text};

pub type Rgb = [f32; 3];

/// The picture of each theme, in the order of `themes.json`. `tools/pictures.py` makes them.
macro_rules! pictures {
    ($($key:literal),* $(,)?) => { &[$(($key, include_bytes!(concat!("../assets/look/", $key, ".jpg")) as &[u8])),*] };
}
pub const PICTURES: &[(&str, &[u8])] = pictures![
    "amber", "ember", "rose", "amethyst", "sapphire", "emerald", "platinum", "onyx", // patterns
    "dunes", "meadow", "mountains", "sea", // nature
    "milky_way", "earth", "nebula", "gold_nebula", // space
];
/// A small part of each of them.
pub const SAMPLES: &[u8] = include_bytes!("../assets/look/samples.jpg");

#[derive(Deserialize)]
pub struct Theme {
    pub key: String,
    de: String,
    en: String,
    #[serde(flatten)]
    pub colours: Colours,
}

impl Theme {
    pub fn name(&self) -> &str {
        if text::language() == "de" { &self.de } else { &self.en }
    }
}

/// The colour of the buttons, and the second one of the picture.
#[derive(Clone, Copy, Deserialize)]
pub struct Colours {
    #[serde(deserialize_with = "rgb")]
    pub main: Rgb,
    #[serde(deserialize_with = "rgb")]
    pub glint: Rgb,
}

impl Colours {
    pub fn mix(&self, to: &Colours, t: f32) -> Colours {
        let mix = |a: Rgb, b: Rgb| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        Colours { main: mix(self.main, to.main), glint: mix(self.glint, to.glint) }
    }

    /// The same without colour, as bright as before.
    pub fn grey(&self) -> Colours {
        let grey = |c: Rgb| [0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]; 3];
        Colours { main: grey(self.main), glint: grey(self.glint) }
    }
}

fn rgb<'de, D: Deserializer<'de>>(d: D) -> Result<Rgb, D::Error> {
    let n = u32::from_str_radix(&String::deserialize(d)?, 16).map_err(serde::de::Error::custom)?;
    Ok([16, 8, 0].map(|shift| (n >> shift & 0xff) as f32 / 255.0))
}

pub static THEMES: LazyLock<Vec<Theme>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../assets/look/themes.json")).expect("themes.json is part of the program"));

/// In the file before the name of the theme, when the lamps choose it.
const AUTO: &str = "auto:";

/// The theme shown last, else the first, and whether the lamps choose it.
pub fn load() -> (usize, bool) {
    read(&config::file("theme").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default())
}

fn read(kept: &str) -> (usize, bool) {
    let (key, auto) = kept.trim().strip_prefix(AUTO).map_or((kept.trim(), false), |key| (key, true));
    (THEMES.iter().position(|t| t.key == key).unwrap_or(0), auto)
}

pub fn save(index: usize, auto: bool) {
    let text = [if auto { AUTO } else { "" }, &THEMES[index].key].concat();
    if let Some(path) = config::file("theme")
        && let Err(e) = config::write_private(&path, text.as_bytes())
    {
        eprintln!("cannot save the theme: {e}");
    }
}

/// A colour without its brightness, as the eye tells colours apart (the a and b of Oklab): the direction is the hue, the length how full it is.
/// Lamps are fuller than any theme, so everything above that counts the same.
fn tint(c: Rgb) -> [f32; 2] {
    let [r, g, b] = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let l = (0.41222147 * r + 0.53633254 * g + 0.05144599 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171884 * g + 0.6299787 * b).cbrt();
    let bright = (0.21045426 * l + 0.7936178 * m - 0.00407205 * s).max(0.01);
    let (a, b) = ((1.9779985 * l - 2.4285922 * m + 0.4505937 * s) / bright, (0.02590404 * l + 0.78277177 * m - 0.80867577 * s) / bright);
    let less = (0.25 / a.hypot(b).max(0.001)).min(1.0);
    [a * less, b * less]
}

/// How well each theme goes with the lamps: their colours, and how much each counts. Near colours add up, so the one that prevails wins; the
/// plain average of a red and a green room would be grey.
fn marks(lamps: &[(Rgb, f32)]) -> Vec<f32> {
    let of = |theme: &Theme| {
        let [a, b] = tint(theme.colours.main);
        lamps.iter().map(|(colour, much)| {
            let [x, y] = tint(*colour);
            much / (1.0 + ((x - a).powi(2) + (y - b).powi(2)) / 0.0064)
        }).sum()
    };
    THEMES.iter().map(of).collect()
}

/// The theme that follows the lamps.
#[derive(Default)]
pub struct Automatic {
    pub on: bool,
    /// What would fit better, and since when.
    next: Option<(usize, f64)>,
    /// Nothing changes before this time.
    calm: f64,
}

impl Automatic {
    /// So long another colour has to prevail (seconds).
    pub const PATIENCE: f64 = 2.0;

    /// The theme to change to, if any. `at_once` when it was just turned on.
    /// Without lamps nobody knows their colours at the moment.
    pub fn follow(&mut self, lamps: Option<&[(Rgb, f32)]>, shown: usize, now: f64, at_once: bool) -> Option<usize> {
        let Some(lamps) = lamps else {
            (self.next, self.calm) = (None, now + Self::PATIENCE); // what comes first may still be old
            return None;
        };
        let marks = marks(lamps);
        let best = (0..marks.len()).max_by(|a, b| marks[*a].total_cmp(&marks[*b]))?;
        // Two that fit nearly alike do not take turns.
        if !self.on || lamps.is_empty() || best == shown || !at_once && marks[best] < 1.1 * marks[shown] {
            self.next = None;
            return None;
        }
        let since = self.next.filter(|n| n.0 == best).map_or(now, |n| n.1);
        self.next = Some((best, since));
        if !at_once && now - since < Self::PATIENCE || now < self.calm {
            return None;
        }
        self.next = None;
        Some(best)
    }

    pub fn waits(&self) -> bool {
        self.next.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Rgb) -> f32 {
        let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    }

    #[test]
    fn sixteen_different_themes_have_their_own_picture() {
        assert_eq!(THEMES.len(), 16);
        assert!(THEMES.iter().map(|t| t.key.as_str()).eq(PICTURES.iter().map(|p| p.0)));
        for (i, t) in THEMES.iter().enumerate() {
            assert!(THEMES[..i].iter().all(|o| o.key != t.key && o.de != t.de && o.en != t.en && o.colours.main != t.colours.main), "{}", t.key);
        }
    }

    #[test]
    fn the_theme_follows_the_colour_that_prevails() {
        let fits = |lamps: &[(Rgb, f32)]| {
            let m = marks(lamps);
            THEMES[(0..16).max_by(|a, b| m[*a].total_cmp(&m[*b])).unwrap()].key.clone()
        };
        let hue = |h: f32| crate::colour::calm(h, 1.0);
        let white = crate::colour::white;
        for (colour, key) in [(white(500.0), "amber"), (white(367.0), "gold_nebula"), (white(153.0), "platinum"), (hue(0.045), "ember"), (hue(0.0), "nebula"), (hue(0.9), "rose"),
            (hue(0.75), "amethyst"), (hue(0.64), "sapphire"), (hue(0.56), "earth"), (hue(0.51), "sea"), (hue(0.42), "emerald"), (hue(0.2), "meadow")] {
            assert_eq!(fits(&[(colour, 1.0)]), key, "{colour:?}");
        }
        assert_eq!(fits(&[(hue(0.0), 0.3), (hue(0.38), 0.2), (hue(0.0), 0.3)]), "nebula", "not the grey between red and green");
        assert_eq!(fits(&[(white(480.0), 0.6), (white(450.0), 0.5), (hue(0.64), 0.7)]), "amber");
        assert_eq!(fits(&[(white(480.0), 0.1), (hue(0.64), 1.0)]), "sapphire");
    }

    #[test]
    fn what_was_kept_is_understood() {
        assert_eq!([read("rose\n"), read("auto:rose"), read(""), read("auto:gone"), read("gone")], [(2, false), (2, true), (0, false), (0, true), (0, false)]);
    }

    #[test]
    fn the_theme_changes_only_after_a_moment() {
        let (red, blue) = (crate::colour::calm(0.0, 1.0), crate::colour::calm(0.64, 1.0));
        let at = |key: &str| THEMES.iter().position(|t| t.key == key).unwrap();
        let (amber, nebula, sapphire) = (0, at("nebula"), at("sapphire"));
        let mut a = Automatic::default();
        assert_eq!(a.follow(Some(&[(red, 1.0)]), amber, 0.0, true), None, "it is off");
        a.on = true;
        assert_eq!(a.follow(Some(&[(red, 1.0)]), amber, 0.0, true), Some(nebula));
        assert_eq!(a.follow(Some(&[(blue, 1.0)]), nebula, 1.0, false), None);
        assert_eq!(a.follow(Some(&[(red, 1.0)]), nebula, 2.0, false), None);
        assert_eq!(a.follow(Some(&[(blue, 1.0)]), nebula, 3.5, false), None, "begins anew");
        assert!(a.waits());
        assert_eq!(a.follow(Some(&[(blue, 1.0)]), nebula, 5.6, false), Some(sapphire));
        assert_eq!(a.follow(Some(&[]), sapphire, 99.0, false), None, "all lamps off: it stays");
        // Two rooms of the same brightness do not take turns.
        assert_eq!(a.follow(Some(&[(blue, 1.0), (red, 1.01)]), sapphire, 100.0, false), None);
        assert!(!a.waits());
        // After a film the lamps need a moment to come back.
        assert_eq!(a.follow(None, sapphire, 200.0, false), None);
        assert_eq!(a.follow(Some(&[(red, 1.0)]), sapphire, 200.1, true), None);
        assert_eq!(a.follow(Some(&[(red, 1.0)]), sapphire, 201.9, false), None);
        assert_eq!(a.follow(Some(&[(red, 1.0)]), sapphire, 202.2, false), Some(nebula));
    }

    /// The app is used in the evening and at night: no colour may be glaring, and the text on it stays easy to read.
    #[test]
    fn every_theme_is_calm_and_readable() {
        let text = luminance([crate::look::TEXT.r(), crate::look::TEXT.g(), crate::look::TEXT.b()].map(|v| v as f32 / 255.0));
        for t in THEMES.iter() {
            let main = luminance(t.colours.main);
            assert!((text + 0.05) / (main + 0.05) >= 4.5, "{}: text on a chosen button", t.key);
            assert!(luminance(t.colours.glint) < 0.32, "{}: second colour", t.key);
        }
    }

    #[test]
    fn every_picture_is_dark_and_fits_a_phone() {
        for (name, jpeg) in PICTURES {
            let (width, height, pixels) = crate::glass::decode(jpeg).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((width, height), (1080, 2400), "{name}");
            // Every 7th pixel is enough. The files hold square roots.
            let mut light: Vec<f32> =
                pixels.as_chunks::<3>().0.iter().step_by(7).map(|p| luminance(p.map(|v| (v as f32 / 255.0).powi(2)))).collect();
            let mean = light.iter().sum::<f32>() / light.len() as f32;
            light.sort_by(f32::total_cmp);
            let bright = light[light.len() * 95 / 100];
            assert!(mean < 0.055 && bright < 0.17, "{name}: mean {mean}, bright {bright}");
        }
        let (width, height, _) = crate::glass::decode(SAMPLES).unwrap();
        assert_eq!((width % 4, height % 4), (0, 0));
    }
}
