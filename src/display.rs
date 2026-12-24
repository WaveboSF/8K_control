//! The display of a phone gets brighter and darker by a stroke at its left edge. That counts in this app only; elsewhere, and after a long
//! time away, the phone decides.

use std::f32::consts::TAU;
use std::time::Duration;

use eframe::egui::{Align2, Color32, Context, FontId, Id, LayerId, Order, Rect, Stroke, StrokeKind, pos2, vec2};

use crate::finger::{Edge, Finger};
use crate::look::{Look, TEXT};
use crate::platform;

/// The way of the finger from the darkest to the brightest (points).
const WAY: f32 = 400.0;
/// So long the gauge stays after the stroke, and so long it fades (seconds).
const STAYS: f64 = 0.8;
const FADES: f64 = 0.25;
/// No display shall go out completely.
const DARKEST: f32 = 0.004;

/// The eye tells more steps apart in the dark, so they are finer there. `level` is the share of the way.
fn light(level: f32) -> f32 {
    DARKEST + (1.0 - DARKEST) * level * level
}

pub fn level(light: f32) -> f32 {
    ((light - DARKEST) / (1.0 - DARKEST)).clamp(0.0, 1.0).sqrt()
}

#[derive(Default)]
pub struct Display {
    /// How far it is on the way; `None` while the phone decides.
    level: Option<f32>,
    /// The same when the finger that strokes now has come.
    before: Option<Option<f32>>,
    /// What the gauge shows, at which height, and until when.
    shown: f32,
    at: f32,
    until: f64,
}

impl Display {
    /// The phone decides again, whatever a finger has done until now.
    pub fn release(&mut self, finger: &mut Finger) {
        (finger.edge, self.before) = (None, None);
        self.give(None);
    }

    fn give(&mut self, level: Option<f32>) {
        if self.level != level {
            self.level = level;
            platform::set_light(level.map(light));
        }
    }

    pub fn follow(&mut self, ctx: &Context, look: &Look, finger: &mut Finger) {
        let now = ctx.input(|i| i.time);
        match finger.edge.take() {
            Some(Edge::Up(way)) => {
                self.before.get_or_insert(self.level);
                let old = self.level.unwrap_or_else(|| level(platform::light()));
                let new = (old + way / WAY).clamp(0.0, 1.0);
                self.give(Some(new));
                (self.shown, self.at, self.until) = (new, finger.height(), now + STAYS);
            }
            Some(Edge::Off) => {
                if let Some(before) = self.before {
                    self.give(before);
                }
                self.until = now;
            }
            None => {}
        }
        if finger.dims() {
            self.until = now + STAYS; // it rests there
        } else {
            self.before = None;
        }
        if now < self.until {
            self.gauge(ctx, look, ((self.until - now) / FADES).min(1.0) as f32);
            ctx.request_repaint_after(Duration::from_secs_f64((self.until - now - FADES).max(0.0)));
        }
    }

    /// The gauge beside the finger. Nothing below it changes its place, and nothing in it can be pressed.
    fn gauge(&self, ctx: &Context, look: &Look, ink: f32) {
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("display")));
        let all = ctx.content_rect().shrink(8.0);
        let size = vec2(42.0, all.height().min(210.0));
        let top = (self.at - 195.0).min(all.bottom() - size.y).max(all.top());
        let rect = Rect::from_min_size(pos2(all.left() + 54.0, top), size);
        let (x, text) = (rect.center().x, TEXT.gamma_multiply(ink));
        painter.rect(rect, 21.0, Color32::from_black_alpha(215).gamma_multiply(ink), (1.0, text.gamma_multiply(0.45)), StrokeKind::Inside);
        let sun = pos2(x, rect.top() + 24.0);
        painter.circle_stroke(sun, 5.0, (1.8, text));
        for ray in 0..8 {
            let to = eframe::egui::Vec2::angled(ray as f32 * TAU / 8.0);
            painter.line_segment([sun + 8.5 * to, sun + 12.0 * to], Stroke::new(1.8, text));
        }
        let whole = Rect::from_min_max(pos2(x - 4.0, rect.top() + 46.0), pos2(x + 4.0, rect.bottom() - 38.0));
        painter.rect_filled(whole, 4.0, text.gamma_multiply(0.2));
        let part = Rect::from_min_max(pos2(whole.left(), whole.bottom() - whole.height() * self.shown), whole.max);
        painter.rect_filled(part, 4.0, look.shine().gamma_multiply(ink));
        painter.text(pos2(x, rect.bottom() - 21.0), Align2::CENTER_CENTER, format!("{:.0}{}", 100.0 * self.shown, crate::text::t().percent), FontId::proportional(12.0), text);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    thread_local! {
        /// What the phone was told last, and how bright it is by itself.
        pub static GIVEN: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
        pub static PHONE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.25) };
    }

    #[test]
    fn every_step_is_brighter_and_finer_in_the_dark() {
        for n in 0..=100 {
            let share = n as f32 / 100.0;
            assert!((level(light(share)) - share).abs() < 0.001, "{share}");
            assert!((DARKEST..=1.0).contains(&light(share)));
        }
        assert!(light(0.1) - light(0.0) < (light(1.0) - light(0.9)) / 10.0);
        assert_eq!((level(0.0), level(1.0)), (0.0, 1.0));
    }
}
