//! What a finger on the glass means. egui takes it for a mouse with its button held: whoever strokes over the rooms to see more of them would
//! set the brightness of the lamp below. So a touch waits until it is clear what it wants: up and down moves the page, everything else presses.
//! At the left edge of a phone up and down is for the brightness of its display.

use eframe::egui::{Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, TouchId, TouchPhase, Vec2, pos2, vec2};
use std::collections::VecDeque;
use std::time::Duration;

/// So far a finger may slip and still mean the place it has touched. Then a press by it is a click, too.
const SLIP: f32 = 8.0;
/// A finger that rests this long presses (seconds).
const REST: f64 = 0.3;
/// One that has rested longer than this on the edge of a phone only holds it. Elsewhere egui itself takes no press this long for a click.
const HOLD: f64 = 1.1;
/// How fast the page comes to rest after a stroke (seconds), and below which speed it stops (points per second).
const GLIDE: f32 = 0.33;
const SLOW: f32 = 25.0;
/// So wide is the left edge.
const EDGE: f32 = 36.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum State {
    #[default]
    None,
    /// Not clear yet: where it has touched, and when.
    Open(Pos2, f64),
    Presses,
    Moves,
    /// Has stopped the page that still moved, at the edge.
    Stops(Pos2),
    /// Changes the brightness of the display.
    Dims,
}

/// What a stroke at the left edge has done since it was asked for last.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edge {
    /// So far up (points); down is negative.
    Up(f32),
    /// The system has taken the finger for itself: the stroke does not count.
    Off,
}

#[derive(Default)]
pub struct Finger {
    id: Option<TouchId>,
    state: State,
    at: Pos2,
    /// The way of the last moments, to know how fast it was.
    way: VecDeque<(f64, f32)>,
    /// The page moves on by itself with this speed.
    speed: f32,
    last: f64,
    /// It was only a tap there: the button goes up in the next picture, so that the press is to be seen.
    up: Option<Pos2>,
    /// Touches that wait for the next picture, because egui takes only one press in each to its place.
    later: Vec<Event>,
    /// The left edge of the pages, and where the part for the display ends. There is none on a computer.
    left: f32,
    pub strip: f32,
    pub edge: Option<Edge>,
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

impl Finger {
    /// Puts what the finger means in the place of the mouse that egui makes of it. A real mouse stays as it is.
    pub fn read(&mut self, ctx: &Context, input: &mut RawInput, phone: bool) {
        let now = input.time.unwrap_or(self.last);
        let mut out = Vec::with_capacity(input.events.len());
        if let Some(at) = self.up.take() {
            out.extend([button(at, false), Event::PointerGone]);
        }
        self.left = input.screen_rect.map_or(0.0, |r| r.left()) + input.safe_area_insets.map_or(0.0, |i| i.0.left);
        self.strip = if phone { self.left + EDGE } else { f32::NEG_INFINITY };
        let mut made = false; // the events after a touch are the mouse made of it
        let waiting = std::mem::take(&mut self.later);
        let old = waiting.len();
        for (n, event) in waiting.into_iter().chain(input.events.drain(..)).enumerate() {
            if n == old {
                made = false;
            }
            match event {
                // A stroke for the display that has ended is taken before the next one begins.
                Event::Touch { .. } if self.edge.is_some() && self.state == State::None => {
                    made = true;
                    self.later.push(event);
                }
                Event::Touch { .. } if !self.later.is_empty() || out.iter().any(|e| matches!(e, Event::PointerButton { pressed: true, .. })) => {
                    made = true;
                    self.later.push(event);
                }
                Event::Touch { id, phase, pos, .. } => {
                    made = true;
                    ctx.options_mut(|o| o.input_options.max_click_dist = SLIP);
                    self.touch(ctx, id, phase, pos, now, &mut out);
                    out.push(event);
                }
                Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone if made => {}
                event => {
                    made = false;
                    out.push(event);
                }
            }
        }
        if let State::Open(from, since) = self.state
            && now - since >= REST
            && from.x >= self.strip
        {
            self.press(from, &mut out);
        }
        if self.speed != 0.0 {
            let dt = ((now - self.last) as f32).clamp(0.0, 0.05);
            self.scroll(self.speed * dt, &mut out);
            self.speed *= (-dt / GLIDE).exp();
            if self.speed.abs() < SLOW {
                self.speed = 0.0;
                out.push(Event::PointerGone);
            }
        }
        if self.up.is_some() || self.speed != 0.0 || !self.later.is_empty() {
            ctx.request_repaint();
        }
        self.last = now;
        input.events = out;
    }

    /// Asks for the picture in which a resting finger presses. Only counts while a picture is being made, so `read` cannot do it.
    pub fn wait(&self, ctx: &Context) {
        if let State::Open(from, since) = self.state
            && from.x >= self.strip
        {
            ctx.request_repaint_after(Duration::from_secs_f64((REST - (self.last - since)).clamp(0.01, REST)));
        }
    }

    /// A finger strokes at the edge.
    pub fn dims(&self) -> bool {
        self.state == State::Dims
    }

    /// How high the finger is, or was last.
    pub fn height(&self) -> f32 {
        self.at.y
    }

    fn touch(&mut self, ctx: &Context, id: TouchId, phase: TouchPhase, pos: Pos2, now: f64, out: &mut Vec<Event>) {
        if phase == TouchPhase::Start {
            // Two thumbs on the keys: the first one has meant its key when the second one touches the next.
            let mut second = false;
            if crate::pad::is_open(ctx) {
                match self.state {
                    State::Open(from, since) => {
                        if !self.holds(from, now - since) {
                            self.press(from, out);
                            self.up = Some(from);
                        }
                        (self.id, second) = (None, true);
                    }
                    State::Presses => {
                        out.extend([button(self.at, false), Event::PointerGone]);
                        self.id = None;
                    }
                    _ => {}
                }
            }
            if self.id.is_none() {
                if let Some(at) = self.up.take_if(|_| !second) {
                    out.extend([button(at, false), Event::PointerGone]);
                }
                // A touch while the page still moves only holds it.
                self.state = match self.speed == 0.0 {
                    true => State::Open(pos, now),
                    false if pos.x < self.strip => State::Stops(pos),
                    false => State::Moves,
                };
                (self.id, self.at, self.speed) = (Some(id), pos, 0.0);
                self.way = [(now, pos.y)].into();
            }
            return;
        }
        if self.id != Some(id) {
            return; // a second finger
        }
        if phase != TouchPhase::Cancel {
            if let State::Open(from, _) | State::Stops(from) = self.state {
                let way = pos - from;
                let nothing = match self.state {
                    State::Open(_, since) => self.holds(from, now - since),
                    _ => true,
                };
                if way.length() > SLIP {
                    if way.y.abs() > way.x.abs() && from.x < self.strip {
                        self.state = State::Dims;
                        out.push(Event::PointerGone); // it may still be there from the page that moved
                    } else if way.y.abs() > way.x.abs() || nothing {
                        self.state = State::Moves;
                        // At the edge, where nothing lies that could light up.
                        out.push(Event::PointerMoved(pos2(self.left + 1.0, from.y)));
                    } else {
                        self.press(from, out);
                    }
                }
            }
            match self.state {
                State::Presses if pos != self.at => out.push(Event::PointerMoved(pos)),
                State::Moves => self.scroll(pos.y - self.at.y, out),
                State::Dims => {
                    let before = if let Some(Edge::Up(way)) = self.edge { way } else { 0.0 };
                    self.edge = Some(Edge::Up(before + self.at.y - pos.y));
                }
                _ => {}
            }
            self.at = pos;
            self.way.push_back((now, pos.y));
            self.way.retain(|(t, _)| now - t < 0.1);
        }
        if phase == TouchPhase::Move {
            return;
        }
        match (self.state, phase) {
            (State::Open(from, since), TouchPhase::End) if !self.holds(from, now - since) => {
                self.press(from, out);
                self.up = Some(from);
            }
            (State::Stops(_), _) => out.push(Event::PointerGone),
            (State::Presses, phase) => {
                if phase == TouchPhase::Cancel {
                    // Off and back again: then it is no click, and a slider keeps its value.
                    out.extend([Event::PointerMoved(self.at + vec2(0.0, 100.0)), Event::PointerMoved(self.at)]);
                }
                out.extend([button(self.at, false), Event::PointerGone]);
            }
            (State::Dims, TouchPhase::Cancel) => self.edge = Some(Edge::Off),
            (State::Moves, _) => {
                if let (Some(a), Some(b), TouchPhase::End) = (self.way.front(), self.way.back(), phase)
                    && b.0 - a.0 > 0.01
                {
                    self.speed = ((b.1 - a.1) / (b.0 - a.0) as f32).clamp(-6000.0, 6000.0);
                }
                if self.speed.abs() < 4.0 * SLOW {
                    self.speed = 0.0;
                    out.push(Event::PointerGone);
                }
            }
            _ => {}
        }
        (self.id, self.state) = (None, State::None);
    }

    /// A finger that has rested there for so long means nothing below it.
    fn holds(&self, from: Pos2, rest: f64) -> bool {
        from.x < self.strip && rest >= HOLD
    }

    fn press(&mut self, at: Pos2, out: &mut Vec<Event>) {
        if let Some(before) = self.up.take() {
            out.push(button(before, false));
        }
        self.state = State::Presses;
        out.extend([Event::PointerMoved(at), button(at, true)]);
    }

    fn scroll(&self, y: f32, out: &mut Vec<Event>) {
        let wheel = |phase, delta: Vec2| Event::MouseWheel { unit: MouseWheelUnit::Point, delta, phase, source: MouseWheelSource::Trackpad, modifiers: Modifiers::NONE };
        // Begun anew each time: egui ends it by itself when the finger rests, and would then smooth what comes after.
        out.extend([wheel(TouchPhase::Start, Vec2::ZERO), wheel(TouchPhase::Move, vec2(0.0, y))]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Rect, TouchDeviceId};

    /// Two fingers at the edge and beside it, touches in any order, several in one picture, with short and long pauses.
    #[test]
    fn whatever_two_fingers_do_nothing_is_left_behind() {
        for phone in [true, false] {
            for seed in 1..=4000_u64 {
                let mut dice = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                let mut pick = |of: &[f32]| {
                    dice ^= dice << 13;
                    dice ^= dice >> 7;
                    dice ^= dice << 17;
                    of[(dice >> 11) as usize % of.len()]
                };
                let (ctx, mut finger) = (Context::default(), Finger::default());
                let (mut now, mut at, mut down, mut there, mut edge) = (1.0, [None::<Pos2>; 2], false, false, false);
                for n in 0..340 {
                    now += if n < 15 { pick(&[0.004, 0.016, 0.016, 0.1, 0.31, 1.0, 1.2, 3.0]) as f64 } else { 0.016 };
                    let mut events = vec![];
                    for f in 0..if n < 15 { pick(&[0.0, 1.0, 2.0, 4.0]) as usize } else { 0 } {
                        let f = f % 2;
                        let (phase, pos) = match at[f] {
                            None => (TouchPhase::Start, pos2(pick(&[5.0, 35.9, 36.0, 200.0]), 300.0)),
                            Some(p) if n < 13 && pick(&[0.0, 1.0, 1.0]) == 1.0 => (TouchPhase::Move, p + vec2(pick(&[0.0, 2.0, 12.0]), pick(&[0.0, 2.0, -10.0, 60.0]))),
                            Some(p) => (if pick(&[0.0, 1.0]) == 0.0 { TouchPhase::End } else { TouchPhase::Cancel }, p),
                        };
                        if phase == TouchPhase::Start && n > 12 {
                            continue;
                        }
                        edge |= phone && phase == TouchPhase::Start && pos.x < EDGE;
                        at[f] = matches!(phase, TouchPhase::Start | TouchPhase::Move).then_some(pos);
                        events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(f as u64), phase, pos, force: None });
                    }
                    if n == 15 {
                        for (f, p) in at.iter().enumerate().filter_map(|(f, p)| p.map(|p| (f, p))) {
                            events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(f as u64), phase: TouchPhase::End, pos: p, force: None });
                        }
                    }
                    let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(440.0, 760.0)));
                    let mut input = RawInput { screen_rect, time: Some(now), events, ..Default::default() };
                    finger.read(&ctx, &mut input, phone);
                    for event in input.events {
                        match event {
                            Event::PointerMoved(_) => there = true,
                            Event::PointerGone => there = false,
                            Event::PointerButton { pressed, .. } => {
                                assert_ne!(down, pressed, "{phone} {seed}: twice");
                                (down, there) = (pressed, true);
                            }
                            _ => {}
                        }
                    }
                    assert!(finger.edge.take().is_none() || edge, "{phone} {seed}: only from the edge");
                }
                assert!(!down && !there && finger.id.is_none() && finger.state == State::None && finger.later.is_empty() && finger.speed == 0.0, "{phone} {seed}: {down} {there} {:?}", finger.state);
            }
        }
    }
}
