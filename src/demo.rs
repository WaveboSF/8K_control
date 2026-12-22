//! Test aid, only in debug builds: shows the window with made-up data, without any box, and saves pictures of it.
//!
//! `CONTROL_8K_DEMO=themes=amber,rose;open;at=120,300;down;full;zoom=2;out=/tmp/x target/debug/control_8k`
//! saves /tmp/x-amber.ppm and so on: `open` with the themes open, `open=info` with the info, `at` with the pointer there, `down` with its button held, `full` maximised, `lang=en` in English.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, ViewportCommand, pos2};

use crate::api::Status;
use crate::look::Panel;
use crate::theme::THEMES;

const STATUS: &str = r#"{"device":{"name":"Box","deviceType":"HSB2","firmwareVersion":"3.6.0"},
  "hue":{"connectionState":"streaming","groupId":"a","groups":{"a":{"name":"Living room","numLights":8}}},
  "execution":{"mode":"video","syncActive":true,"hdmiSource":"input2","brightness":130,"video":{"intensity":"moderate"}},
  "hdmi":{"input1":{"name":"TV","status":"linked"},"input2":{"name":"PC","status":"linked"},"input3":{"name":"Console","status":"unplugged"},
    "input4":{"name":"Player","status":"linked"},"contentSpecs":"3840 x 2160 @ 59940 - SDR"}}"#;

#[derive(Default)]
pub struct Demo {
    themes: Vec<usize>,
    pub open: Option<Panel>,
    at: Option<Pos2>,
    down: bool,
    full: bool,
    zoom: Option<f32>,
    out: String,
    frame: u32,
}

impl Demo {
    pub fn from_env() -> Option<Self> {
        let mut demo = Self::default();
        for part in std::env::var("CONTROL_8K_DEMO").ok()?.split(';') {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            match key {
                "themes" => demo.themes = value.split(',').filter_map(|k| THEMES.iter().position(|t| t.key == k)).collect(),
                "open" => demo.open = Some(if value == "info" { Panel::Info } else { Panel::Themes }),
                "at" => demo.at = value.split_once(',').and_then(|(x, y)| Some(pos2(x.parse().ok()?, y.parse().ok()?))),
                "down" => demo.down = true,
                "lang" => crate::text::set_language(value),
                "full" => demo.full = true,
                "zoom" => demo.zoom = value.parse().ok(),
                "out" => demo.out = value.into(),
                _ => {}
            }
        }
        Some(demo)
    }

    pub fn status() -> Status {
        serde_json::from_str(STATUS).unwrap()
    }

    pub fn input(&mut self, input: &mut egui::RawInput) {
        if let Some(pos) = self.at {
            input.events.push(Event::PointerMoved(pos));
            if self.down && self.frame == 3 {
                input.events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            }
        }
    }

    /// Once per frame. Gives the theme to show; when all of them are saved, the window closes.
    pub fn step(&mut self, ctx: &egui::Context) -> Option<usize> {
        ctx.request_repaint();
        if self.out.is_empty() {
            return None;
        }
        if let Some(zoom) = self.zoom {
            ctx.set_zoom_factor(zoom);
        }
        if self.frame == 8
            && self.full
        {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        self.frame += 1;
        let theme = *self.themes.first()?;
        if self.frame == 40 {
            let name = format!("{}-{}.ppm", self.out, THEMES[theme].key);
            ctx.request_screenshot(move |image| {
                let mut data = format!("P6 {} {} 255\n", image.width(), image.height()).into_bytes();
                data.extend(image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]));
                std::fs::write(name, data).unwrap();
            });
        }
        if self.frame == 44 {
            self.themes.remove(0);
            self.frame = 1;
            if self.themes.is_empty() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        Some(theme)
    }
}
