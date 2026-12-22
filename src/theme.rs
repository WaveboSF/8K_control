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

/// The theme chosen last, else the first.
pub fn load() -> usize {
    let key = config::file("theme").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    THEMES.iter().position(|t| t.key == key.trim()).unwrap_or(0)
}

pub fn save(index: usize) {
    if let Some(path) = config::file("theme")
        && let Err(e) = config::write_private(&path, THEMES[index].key.as_bytes())
    {
        eprintln!("cannot save the theme: {e}");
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
