//! Presses the controls of the pages without a window and looks at what they ask for.

use eframe::egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

use super::*;
use crate::demo::Demo;

struct Screen {
    ctx: Context,
    look: Look,
    view: View,
    pages: Pages,
    time: f64,
    width: f32,
    /// What stood there in the last picture, beside the controls.
    texts: Vec<String>,
    /// From where to where they go.
    words: Vec<(String, (f32, f32))>,
}

impl Screen {
    fn new(options: &str) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let look = Look::with(&ctx, None, 0);
        Self { ctx, look, view: Demo::parse(options).view(), pages: Pages::default(), time: 0.0, width: 440.0, texts: vec![], words: vec![] }
    }

    /// One picture. Gives what was asked for, and the name and middle of every control.
    fn draw(&mut self, page: Page, events: Vec<Event>) -> (Vec<Do>, Vec<(String, Pos2)>) {
        self.time += 0.2;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 2400.0))), time: Some(self.time), events, ..Default::default() };
        let mut out = vec![];
        let (look, view, pages) = (&mut self.look, &self.view, &mut self.pages);
        let mut output = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                look.begin(ui);
                match page {
                    Page::Sync => {
                        main_button(look, ui, true, view.running, true, &mut out);
                        cinema(look, ui, view, &mut out);
                    }
                    Page::Hue if no_lights(view) => nothing_yet(look, ui, view, "bridge", [t().no_bridge_yet, t().bridge_forgot], is_bridge, &mut out),
                    Page::Hue => lights(look, ui, view, pages, &mut out),
                    Page::Devices => {
                        note(look, ui, view, &mut out);
                        devices(look, ui, view, pages, &mut out);
                    }
                }
            });
        });
        output.textures_delta.clear();
        let nodes = output.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        let (labels, controls): (Vec<_>, Vec<_>) = nodes.iter().map(|n| &n.1).partition(|n| n.role() == egui::Role::Label);
        self.words = labels.iter().filter_map(|n| { let b = n.bounds()?; Some((n.value().or(n.label())?.to_owned(), (b.x0 as f32, b.x1 as f32))) }).collect();
        self.texts = labels.iter().filter_map(|n| Some(n.value().or(n.label())?.to_owned())).collect();
        let named = controls.iter().filter_map(|n| Some((n.label().or(n.value())?.to_owned(), n.bounds()?)));
        (out, named.map(|(name, b)| (name, pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0))).collect())
    }

    /// Presses the control whose name begins like this, or the second or third one of them from above.
    fn press(&mut self, page: Page, name: &str, which: usize) -> Vec<Do> {
        self.draw(page, vec![]);
        let (_, controls) = self.draw(page, vec![]);
        let mut found: Vec<Pos2> = controls.iter().filter(|c| c.0.starts_with(name)).map(|c| c.1).collect();
        found.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap());
        let pos = *found.get(which).unwrap_or_else(|| panic!("no {name} number {which} in {controls:?}"));
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut out = self.draw(page, vec![Event::PointerMoved(pos)]).0;
        out.extend(self.draw(page, vec![button(true)]).0);
        out.extend(self.draw(page, vec![button(false)]).0);
        for _ in 0..3 {
            out.extend(self.draw(page, vec![]).0);
        }
        self.draw(page, vec![Event::PointerGone]);
        out
    }
}

fn room(name: &str) -> Target {
    Target::Room(name.into())
}

fn set(target: Target, want: Want) -> Do {
    Do::Set { bridge: "a".into(), target, want, moving: false }
}

/// What was sent while the hand was on the slider, and what at the end.
fn levels(out: &[Do]) -> (Vec<u32>, Vec<u32>) {
    let of = |wanted: bool| out.iter().filter_map(|d| match d {
        Do::Set { target, want: Want { on: None, brightness: Some(b), tone: None }, moving, .. } if *moving == wanted && *target == room("Attic") => Some(*b),
        Do::Set { moving, .. } if *moving != wanted => None,
        other => panic!("{other:?}"),
    }).collect();
    (of(true), of(false))
}

#[test]
fn every_control_asks_for_the_right_thing() {
    let mut s = Screen::new("");
    let t = t();
    assert_eq!(s.press(Page::Sync, t.sync_running, 0), [Do::Cinema(false)]);
    assert_eq!(s.press(Page::Sync, t.amplifier, 0), [Do::One("amplifier".into())]);

    assert_eq!(s.press(Page::Hue, t.all_off, 0), [Do::AllOff]);
    assert_eq!(s.press(Page::Hue, "Arbeitszimmer", 0), [set(room("Office"), Want::on(true))]);
    assert_eq!(s.press(Page::Hue, "Dachboden", 0), [set(room("Attic"), Want::on(false))]);

    assert_eq!(s.press(Page::Devices, t.look_for, 0), [Do::Search(None)]);
    assert_eq!(s.press(Page::Devices, t.earlier, 0), [Do::Swap(1, 0)]);
    assert_eq!(s.press(Page::Devices, t.longer, 2), [Do::Pause(2, 9)]);
    assert_eq!(s.press(Page::Devices, t.shorter, 0), [Do::Pause(0, 4)]);
    assert_eq!(s.press(Page::Devices, t.takes_part, 1), [Do::TakesPart(1, false)]);
    let switches = s.draw(Page::Devices, vec![]).1.into_iter().filter(|c| c.0 == t.takes_part).count();
    assert_eq!(switches, s.view.devices.len() - 1, "the Sync Box always takes part");
    assert_eq!(s.press(Page::Devices, t.dim_others, 0), [Do::Dim(Dim { on: false, ..Dim::default() })]);
    assert_eq!(s.press(Page::Devices, t.brighter, 0), [Do::Dim(Dim { level: 25, ..Dim::default() })]);
    assert_eq!(s.press(Page::Devices, "Küche", 0), [Do::Dim(Dim { rooms: Some(vec!["Living room".into(), "Kitchen".into()]), ..Dim::default() })]);

    // Taking a device out needs a second press, and the first can be taken back.
    assert_eq!(s.press(Page::Devices, t.remove, 1), []);
    assert_eq!(s.press(Page::Devices, t.cancel, 0), []);
    assert_eq!(s.press(Page::Devices, t.remove, 1), []);
    assert_eq!(s.press(Page::Devices, t.remove, 2), [Do::Remove("amplifier".into())]);
}

#[test]
fn while_devices_are_switched_a_tap_only_stops_it() {
    let mut s = Screen::new("running");
    assert_eq!(s.press(Page::Sync, t().starting, 0), [Do::Cancel]);
    assert_eq!(s.press(Page::Sync, t().amplifier, 0), []);
}

/// The address or number of everything that is made up here.
fn all(view: &View) -> Vec<String> {
    view.open.iter().map(|o| o.what.id().to_owned()).collect()
}

#[test]
fn pairing_and_the_first_start() {
    let mut s = Screen::new("found");
    assert_eq!(s.press(Page::Devices, t().close, 0), [Do::Close]);
    // One key for everything, and one for each.
    let mut s = Screen::new("all");
    assert_eq!(s.press(Page::Devices, t().pair_all, 0), [Do::PairAll]);
    assert!(s.texts.iter().any(|n| n == t().none_yet), "{:?}", s.texts);
    for (i, o) in s.view.open.clone().into_iter().enumerate() {
        assert_eq!(s.press(Page::Devices, t().pair, i), [Do::Add(o.what.clone())]);
        assert_eq!(s.press(Page::Devices, t().not_wanted, i), [Do::Hide(o.what.id().into())]);
    }
    assert_eq!(s.press(Page::Devices, t().look_on, 0), [Do::Search(None)]);
    // All of them wait at the same time, each with its own words.
    let mut s = Screen::new("all;now");
    let ids = all(&s.view);
    for (i, id) in ids[..4].iter().enumerate() {
        assert_eq!(s.press(Page::Devices, t().cancel, i), [Do::StopPairing(Some(id.clone()))]);
    }
    assert_eq!(s.press(Page::Devices, t().pairing_waits, 0), [Do::StopPairing(None)]);
    for words in [t().press, t().press_bridge, t().tv_code, t().paired] {
        assert!(s.texts.iter().any(|n| n == words), "{words}: {:?}", s.texts);
    }
    assert_eq!(s.press(Page::Devices, "OK", 0), [], "no code yet");
    s.pages.code = "1a2b3c".into();
    assert_eq!(s.press(Page::Devices, "OK", 0), [Do::Code("1a2b3c".into())]);
    let mut s = Screen::new("all;done");
    assert_eq!(s.press(Page::Devices, t().done, 0), [Do::Finish]);
    assert!(s.texts.iter().any(|n| *n == format!("5 {}", t().count_paired)), "{:?}", s.texts);
    // Nothing is there, and nothing was found.
    let mut s = Screen::new("first;nobox");
    assert_eq!(s.press(Page::Hue, t().to_devices, 0), [Do::Show]);
    assert_eq!(s.press(Page::Devices, t().look_for, 0), [Do::Search(None)]);
}

/// Exactly what the line above the bar speaks of is paired with its key.
#[test]
fn the_other_pages_speak_only_of_what_they_need() {
    let told = |view: &View| speak(view, Open::told).map(|s| format!("{} {}", s.1, s.2));
    let new = Demo::parse("new").view();
    assert_eq!(told(&new), Some(format!("2 Hue Bridges {} ", t().was_found)));
    assert!(has_strip(&new, Page::Sync, false) && !has_strip(&new, Page::Hue, true) && !has_strip(&new, Page::Devices, false));
    // A television of a guest, or an amplifier, is only listed.
    assert_eq!(told(&Demo::parse("guest").view()), None);
    let everything = Demo::parse("all").view();
    assert_eq!(ids(core(&everything, Open::told)), ["10.0.0.7", "c", "d"]);
    assert_eq!(told(&everything), Some(format!("3 {} {} ", t().devices, t().was_found)));
    // Refused once: they stay listed, and a page that is empty without them still offers them.
    let mut quiet = Demo::parse("new").view();
    quiet.open.iter_mut().for_each(|o| o.quiet = true);
    assert!(!has_strip(&quiet, Page::Sync, false));
    let mut s = Screen::new("new");
    s.view = quiet;
    assert_eq!(s.press(Page::Hue, t().pair, 0), [Do::Pair(vec!["c".into(), "d".into()])]);
    assert_eq!(s.press(Page::Devices, t().pair_all, 0), [Do::PairAll]);
    // While it is being paired, the way back is shown.
    let waits = Demo::parse("new;now").view();
    assert_eq!(told(&waits), Some(format!("{} {}", t().pairing_waits, t().at_devices)));
    let mut s = Screen::new("new;now");
    s.view.bridges.clear();
    assert_eq!(s.press(Page::Hue, t().show, 0), [Do::Show]);
}

#[test]
fn the_lamps_follow_a_slider_calmly() {
    let mut s = Screen::new("");
    s.draw(Page::Hue, vec![]);
    let card = s.draw(Page::Hue, vec![]).1.into_iter().find(|c| c.0.starts_with("Dachboden: ")).unwrap().1;
    let at = |x: f32| pos2(x, card.y + 15.0);
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut out = s.draw(Page::Hue, vec![Event::PointerMoved(at(250.0))]).0;
    out.extend(s.draw(Page::Hue, vec![button(at(250.0), true)]).0);
    for x in [260.0, 280.0, 300.0, 320.0] {
        out.extend(s.draw(Page::Hue, vec![Event::PointerMoved(at(x))]).0);
        // Meanwhile the Bridge still reports the old value.
        assert!(s.pages.held(&room("Attic")).brightness.is_some_and(|b| b != 55));
    }
    out.extend(s.draw(Page::Hue, vec![button(at(320.0), false)]).0);
    out.extend(s.draw(Page::Hue, vec![]).0);
    let (moving, end) = levels(&out);
    assert!((1..=2).contains(&moving.len()), "one in a second at most: {out:?}");
    assert!(matches!(end[..], [78..=92]), "{out:?}");
}

#[test]
fn a_double_click_on_pair_does_not_cancel() {
    for (name, wanted) in [(t().pair, 1), (t().pair_all, 0)] {
        let mut s = Screen::new("new");
        s.time = 100.0;
        s.draw(Page::Devices, vec![]);
        let pos = s.draw(Page::Devices, vec![]).1.into_iter().filter(|c| c.0.starts_with(name)).map(|c| c.1).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
        s.draw(Page::Devices, vec![Event::PointerMoved(pos)]);
        let mut out = vec![];
        for _ in 0..2 {
            for pressed in [true, false] {
                s.time -= 0.15; // 0.05 s after the one before
                out.extend(s.draw(Page::Devices, vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]).0);
            }
            s.view.open.iter_mut().take(if wanted == 1 { 1 } else { 2 }).for_each(|o| o.state = Need::Now(Step::Preparing));
        }
        assert!(matches!(&out[..], [Do::Add(_)] | [Do::PairAll]), "{out:?}");
        // An impatient finger a little later does not end it either, but a press after a moment does.
        s.time += 0.3;
        for later in [0.0, 1.0] {
            s.time += later;
            out.clear();
            for pressed in [true, false] {
                s.time -= 0.15;
                out.extend(s.draw(Page::Devices, vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]).0);
            }
            if name == t().pair_all {
                assert_eq!(out, if later == 0.0 { vec![] } else { vec![Do::StopPairing(None)] });
            }
        }
    }
}

/// A film needs one click; the second half of a double click must not stop it.
#[test]
fn a_double_click_starts_and_does_not_stop() {
    let mut s = Screen::new("");
    s.time = 100.0;
    s.draw(Page::Sync, vec![]);
    let pos = s.draw(Page::Sync, vec![]).1.into_iter().find(|c| c.0.starts_with(t().sync_running)).unwrap().1;
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    s.draw(Page::Sync, vec![Event::PointerMoved(pos)]);
    let mut out = vec![];
    for _ in 0..2 {
        for pressed in [true, false] {
            s.time -= 0.15; // 0.05 s after the one before
            out.extend(s.draw(Page::Sync, vec![button(pressed)]).0);
        }
        s.view.running = Some(false);
    }
    assert_eq!(out, [Do::Cinema(false)]);
}

#[test]
fn a_slider_stays_in_the_hand_when_a_line_appears_above_it() {
    let mut s = Screen::new("");
    s.draw(Page::Hue, vec![]);
    let card = s.draw(Page::Hue, vec![]).1.into_iter().find(|c| c.0.starts_with("Dachboden: ")).unwrap().1;
    let at = |x: f32| pos2(x, card.y + 15.0);
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    s.draw(Page::Hue, vec![Event::PointerMoved(at(250.0))]);
    s.draw(Page::Hue, vec![button(at(250.0), true)]);
    s.draw(Page::Hue, vec![Event::PointerMoved(at(270.0))]);
    s.view.bridges.push(Bridge { id: "b".into(), name: "Second".into(), answers: Some(false), forgot: false });
    let mut out = s.draw(Page::Hue, vec![Event::PointerMoved(at(300.0))]).0;
    out.extend(s.draw(Page::Hue, vec![Event::PointerMoved(at(320.0))]).0);
    out.extend(s.draw(Page::Hue, vec![button(at(320.0), false)]).0);
    out.extend(s.draw(Page::Hue, vec![]).0);
    assert!(matches!(levels(&out).1[..], [78..=92]), "{out:?}");
    assert!(s.pages.held.is_none());
}

/// On a narrow phone too the state of a device ends before its keys begin.
#[test]
fn the_state_of_a_device_lies_under_no_key() {
    let mut s = Screen::new("");
    forgotten(&mut s);
    s.width = 344.0; // the window has a wider margin, so this is a phone of 360
    s.draw(Page::Devices, vec![]);
    let (_, controls) = s.draw(Page::Devices, vec![]);
    let key = controls.iter().find(|c| c.0 == t().pair).unwrap().1.x - 55.0;
    let words = s.words.iter().find(|w| w.0 == t().forgot).unwrap();
    assert!(words.1.1 <= key, "{words:?} {key}");
}

#[test]
fn rooms_of_a_silent_bridge_stay_chosen() {
    let mut s = Screen::new("");
    s.view.dim.rooms = Some(vec!["Living room".into(), "Upstairs".into()]); // that one belongs to a Bridge without answer
    let out = s.press(Page::Devices, "Küche", 0);
    assert!(matches!(&out[..], [Do::Dim(Dim { rooms: Some(rooms), .. })] if *rooms == ["Living room", "Upstairs", "Kitchen"]), "{out:?}");
}

/// A view in which this Bridge does not know the app any more, as the director lists it.
fn forgotten(s: &mut Screen) {
    s.view.bridges[0] = Bridge::of("a", "Downstairs".into(), &bridge::Phase::Failed(crate::net::Error::NotPaired), false);
    s.view.open = vec![Open { what: Found::Bridge { about: bridge::About { name: "Downstairs".into(), id: "a".into() }, host: "10.0.0.8".into() }, state: Need::Forgot, lost: true, together: true, quiet: false }];
}

#[test]
fn a_bridge_that_forgot_the_app_says_so() {
    let mut s = Screen::new("");
    forgotten(&mut s);
    assert_eq!(speak(&s.view, Open::told), Some(("bridge", "Hue Bridge".into(), t().forgot)));
    assert!(has_strip(&s.view, Page::Hue, false), "its rooms are still known");
    let what = s.view.open[0].what.clone();
    assert_eq!(s.press(Page::Devices, t().pair, 0), [Do::Add(what)]);
    assert!(s.texts.iter().any(|n| n == t().forgot), "{:?}", s.texts);
    assert_eq!(s.texts.iter().filter(|n| *n == "Hue Bridge").count(), 1, "listed once: {:?}", s.texts);
    assert!(s.texts.iter().any(|n| *n == format!("4 {}", t().count_paired)), "it does not count: {:?}", s.texts);
    // Its removal is asked for, because its place and its pause go with it.
    assert_eq!(s.press(Page::Devices, t().remove, 0), []);
    assert_eq!(s.press(Page::Devices, t().cancel, 0), []);
    assert_eq!(s.press(Page::Devices, t().remove, 0), []);
    assert_eq!(s.press(Page::Devices, t().remove, 1), [Do::RemoveBridge("a".into())]);
    // Without any rooms the page of the lamps says it itself.
    s.view.rooms.clear();
    assert!(no_lights(&s.view) && !has_strip(&s.view, Page::Hue, true) && has_strip(&s.view, Page::Sync, false));
    assert_eq!(s.press(Page::Hue, t().pair, 0), [Do::Pair(vec!["a".into()])]);
    assert!(s.texts.iter().any(|n| n == t().bridge_forgot), "{:?}", s.texts);
    // While it waits its page still says why, and after it has not worked it is not taken for a new one.
    s.view.open[0].state = Need::Now(Step::Button);
    s.press(Page::Hue, t().show, 0);
    assert!([t().bridge_forgot, t().pairing_waits].iter().all(|w| s.texts.iter().any(|n| n == w)), "{:?}", s.texts);
    s.view.open[0].state = Need::Missed;
    assert_eq!(s.press(Page::Devices, t().remove, 0), []);
    assert_eq!(s.press(Page::Devices, t().remove, 1), [Do::RemoveBridge("a".into())]);
    // A Sync Box cannot be removed.
    let mut s = Screen::new("forgot");
    s.view.open[0].state = Need::Missed;
    let (_, controls) = { s.draw(Page::Devices, vec![]); s.draw(Page::Devices, vec![]) };
    assert!(!controls.iter().any(|c| c.0 == t().not_wanted), "{controls:?}");
    s.view.open[0].state = Need::Forgot;
    s.draw(Page::Devices, vec![]);
    let (_, controls) = s.draw(Page::Devices, vec![]);
    assert_eq!(controls.iter().filter(|c| c.0 == t().remove).count(), 4, "three devices and a Bridge: {controls:?}");
    // A television that forgot the app is not counted and not listed twice.
    let mut s = Screen::new("");
    let tv = crate::devices::Device::new(Role::Tv, Kind::AndroidTv, "tv", "TV 4K");
    s.view.open = vec![Open { what: Found::Device(tv), state: Need::Forgot, lost: true, together: true, quiet: false }];
    s.draw(Page::Devices, vec![]);
    s.draw(Page::Devices, vec![]);
    assert!(s.texts.iter().any(|n| *n == format!("4 {}", t().count_paired)), "{:?}", s.texts);
    assert_eq!(s.texts.iter().filter(|n| n.contains(t().tv)).count(), 1, "{:?}", s.texts);
}


#[test]
fn a_room_opens_with_scenes_colours_and_lamps() {
    let mut s = Screen::new("");
    assert_eq!(s.press(Page::Hue, "Nordlicht, Dachboden", 0), [Do::Scene { bridge: "a".into(), id: "Northern lights".into() }]);
    let name = format!("Wohnzimmer: {}", t().more);
    assert_eq!(s.press(Page::Hue, &name, 0), [Do::Fresh]);
    assert_eq!(s.pages.room, Some(room("Living room")));
    assert_eq!(s.press(Page::Hue, "Tiefsee", 0), [Do::Scene { bridge: "a".into(), id: "Deep sea".into() }]);
    assert_eq!(s.press(Page::Hue, "Wohnzimmer", 0), [set(room("Living room"), Want::on(false))]);
    assert_eq!(s.press(Page::Hue, "Deckenlampe", 0), [set(Target::Lamp("Ceiling lamp".into()), Want::on(true))]);

    // The middle of the fields: a pale cyan, and the white in the middle of what the lamps know.
    let tone = |out: Vec<Do>, of: Target| match out.last() {
        Some(Do::Set { target, want: Want { on: None, brightness: None, tone: Some(tone) }, moving: false, .. }) if *target == of => *tone,
        other => panic!("{other:?}"),
    };
    let colour = tone(s.press(Page::Hue, &format!("Wohnzimmer: {}", t().colour), 0), room("Living room"));
    assert!(matches!(colour, Tone::Colour(hue, full) if (hue - 0.5).abs() < 0.01 && (full - 0.5).abs() < 0.02), "{colour:?}");
    let white = tone(s.press(Page::Hue, &format!("Wohnzimmer: {}", t().white), 0), room("Living room"));
    assert!(matches!(white, Tone::White(325..=328)), "{white:?}");

    // A lamp shows its colours only after a press, and hides them after the next one.
    let of_lamp = format!("Regal: {}", t().colour);
    let there = |s: &mut Screen| s.draw(Page::Hue, vec![]).1.iter().any(|c| c.0 == of_lamp);
    assert!(!there(&mut s));
    assert_eq!(s.press(Page::Hue, &format!("Regal: {}", t().more_colour), 0), []);
    assert!(there(&mut s));
    // The tile above it has a name that begins the same way.
    tone(s.press(Page::Hue, &of_lamp, 1), Target::Lamp("Shelf".into()));
    s.press(Page::Hue, &format!("Regal: {}", t().more_colour), 0);
    assert!(!there(&mut s));

    assert_eq!(s.press(Page::Hue, t().back, 0), []);
    assert_eq!(s.pages.room, None);
}

/// A colour would light a dark lamp, so there its key is without effect. It switches nothing either.
#[test]
fn a_dark_lamp_shows_no_colours() {
    let mut s = Screen::new("room");
    s.pages.room = Some(room("Living room"));
    assert_eq!(s.press(Page::Hue, &format!("Deckenlampe: {}", t().more_colour), 0), []);
    assert_eq!(s.pages.lamp, None);
}

/// What the Sync Box leads would not obey: a press on its card switches nothing, but its room can be opened.
#[test]
fn a_room_that_the_sync_box_leads_is_not_switched() {
    let mut s = Screen::new("");
    s.view.rooms.iter_mut().find(|r| r.light.name == "Wohnzimmer").unwrap().light.led = true;
    assert_eq!(s.press(Page::Hue, "Wohnzimmer", 0), []);
    assert!(s.texts.iter().any(|w| w == t().sync_running), "{:?}", s.texts);
    assert!(s.draw(Page::Hue, vec![]).1.iter().any(|c| c.0.starts_with(t().all_off) && c.0.ends_with(t().ends_sync)));
    assert_eq!(s.press(Page::Hue, "Wohnzimmer", 1), [Do::Fresh]);
}

/// One key: all lamps off, and at the same place on again. It says what it does and for how many.
#[test]
fn one_key_for_all_lamps() {
    let says = |s: &mut Screen| s.draw(Page::Hue, vec![]).1.into_iter().find(|c| c.0.starts_with(t().all_off) || c.0.starts_with(t().again)).unwrap().0;
    let mut s = Screen::new("");
    assert_eq!(says(&mut s), format!("{}. 4 Räume an", t().all_off));
    let mut s = Screen::new("wiz;loose");
    assert_eq!(says(&mut s), format!("{}. Hue und WiZ · 4 Räume, 2 Lampen und 2 WiZ an", t().all_off));
    assert_eq!(s.press(Page::Hue, t().all_off, 0), [Do::AllOff]);
    // Somebody else has just switched everything off: a press at this moment was still meant for that.
    s.view = Demo::parse("wiz;loose;dark").view();
    assert_eq!(s.press(Page::Hue, t().again, 0), []);
    s.time += 1.0;
    assert_eq!(s.press(Page::Hue, t().again, 0), [Do::Again]);
    let now = says(&mut s);
    assert!(now.starts_with(&format!("{}. 4 Räume, 2 Lampen und 2 WiZ · Stand von ", t().again)) && now.ends_with(" Uhr"), "{now}");
    // Nothing is known of before.
    s.view.before = None;
    assert_eq!(says(&mut s), format!("{}. {}", t().all_off, t().none_lit));
}

/// As long as something may be lit the key says off: before all lamps have been asked, and while the Sync Box leads some.
#[test]
fn the_key_for_all_lamps_says_off_when_in_doubt() {
    let mut s = Screen::new("wiz;dark");
    s.view.asking = true;
    let off = |below: &str| format!("{}. {below}", t().all_off);
    assert_eq!(s.press(Page::Hue, &off(t().connecting), 0), [Do::AllOff]);
    s.view.asking = false;
    assert_eq!(s.press(Page::Hue, t().again, 0), [], "the words have just changed");
    s.time += 1.0;
    assert_eq!(s.press(Page::Hue, t().again, 0), [Do::Again]);
    s.view.rooms[0].light.led = true;
    s.draw(Page::Hue, vec![]);
    s.time += 1.1;
    assert_eq!(s.press(Page::Hue, &off(t().only_sync), 0), [Do::AllOff]);
}

/// The WiZ lamps on the page with the devices: all or some of them go off during a film, and they can be taken out.
#[test]
fn wiz_lamps_among_the_devices() {
    let mut s = Screen::new("wiz");
    assert_eq!(s.press(Page::Devices, t().wiz_film, 0), [Do::WizFilm(None, false)]);
    assert_eq!(s.press(Page::Devices, "Küche oben", 0), [Do::WizFilm(Some("wiz Kitchen above".into()), true)]);
    assert_eq!(s.press(Page::Devices, "Regal", 0), [Do::WizFilm(Some("wiz Shelf".into()), false)]);
    let last = s.draw(Page::Devices, vec![]).1.iter().filter(|c| c.0 == t().remove).count() - 1;
    assert_eq!(s.press(Page::Devices, t().remove, last), []);
    assert_eq!(s.press(Page::Devices, t().remove, last + 1), [Do::RemoveWiz]);
    s.view.wiz_film.clear();
    assert_eq!(s.press(Page::Devices, t().wiz_film, 0), [Do::WizFilm(None, true)]);
    assert!(!s.draw(Page::Devices, vec![]).1.iter().any(|c| c.0 == "Regal"), "no choice while none goes off");
    // Each of them has a card like any other lamp.
    let shelf = Do::Set { bridge: "wiz".into(), target: Target::Lamp("wiz Shelf".into()), want: Want::on(false), moving: false };
    assert_eq!(s.press(Page::Hue, "Regal", 0), [shelf]);
}

#[test]
fn a_room_that_is_gone_shows_all_rooms() {
    let mut s = Screen::new("");
    s.pages.room = Some(room("Garden"));
    assert_eq!(s.press(Page::Hue, t().all_off, 0), [Do::AllOff]);
}

#[test]
fn without_a_box_nothing_asks_for_one() {
    let mut s = Screen::new("nobox");
    s.draw(Page::Devices, vec![]);
    s.draw(Page::Devices, vec![]);
    assert!(!s.texts.iter().any(|n| n.contains("Sync Box")), "{:?}", s.texts);
    // A new one is offered on the page of the lights.
    s.view.open = vec![Open { what: Found::SyncBox { host: "10.0.0.7".into() }, state: Need::New, lost: false, together: true, quiet: false }];
    assert!(has_strip(&s.view, Page::Hue, false));
    let second = s.view.open[0].clone();
    s.view.open.push(second);
    assert_eq!(speak(&s.view, Open::told).unwrap().1, "2 Sync Boxen gefunden");
}

#[test]
fn long_names_are_cut_off() {
    let mut s = Screen::new("");
    s.view.rooms[2].light.name = "Dachboden mit dem ganz langen Namen und noch mehr".into();
    s.draw(Page::Hue, vec![]);
    assert!(s.texts.iter().any(|n| n.starts_with("Dachboden mit") && n.ends_with('…')), "{:?}", s.texts);
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn key(key: egui::Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

impl Screen {
    /// A quick double click. What the first half brings about is there before the second one, as in the app.
    fn double(&mut self, page: Page, name: &str) -> Vec<Do> {
        self.time += 10.0;
        self.draw(page, vec![]);
        let (_, controls) = self.draw(page, vec![]);
        let pos = controls.iter().find(|c| c.0.starts_with(name)).unwrap().1;
        self.draw(page, vec![Event::PointerMoved(pos)]);
        let mut out = vec![];
        for _ in 0..2 {
            for pressed in [true, false] {
                self.time -= 0.17; // 0.03 s for each picture
                let new = self.draw(page, vec![button(pos, pressed)]).0;
                for d in &new {
                    if let Do::Scene { id, .. } = d
                        && let Some(at) = self.view.recent.iter().position(|r| r.id == *id)
                    {
                        let used = self.view.recent.remove(at);
                        self.view.recent.insert(0, used);
                    }
                }
                out.extend(new);
                self.time -= 0.17;
                out.extend(self.draw(page, vec![]).0);
            }
        }
        out.extend(self.draw(page, vec![]).0);
        out
    }
}

#[test]
fn a_double_click_on_a_room_only_opens_it() {
    for name in ["Arbeitszimmer", "Bad", "Dachboden", "Flur", "Küche", "Schlafzimmer", "Wohnzimmer"] {
        let mut s = Screen::new("");
        assert_eq!(s.double(Page::Hue, &format!("{name}: {}", t().more)), [Do::Fresh], "{name}");
        assert!(s.pages.room.is_some());
        // And back.
        let out = s.double(Page::Hue, t().back);
        assert_eq!(out, [], "{name}");
        assert_eq!(s.pages.room, None);
    }
}

#[test]
fn a_double_click_on_a_scene_takes_this_one() {
    let mut s = Screen::new("");
    assert_eq!(s.double(Page::Hue, "Nachtlicht, Schlafzimmer"), [Do::Scene { bridge: "a".into(), id: "Nightlight".into() }]);
}

/// A second tap a little later takes the same scene again, not the one that would have come to its place.
#[test]
fn the_scenes_used_last_keep_their_places() {
    let mut s = Screen::new("");
    s.draw(Page::Hue, vec![]);
    let night = |s: &mut Screen| s.draw(Page::Hue, vec![]).1.into_iter().find(|c| c.0 == "Nachtlicht, Schlafzimmer").unwrap().1;
    let before = night(&mut s);
    let used = s.view.recent.remove(2);
    s.view.recent.insert(0, used);
    assert_eq!(night(&mut s), before);
    // The next time the page is opened it comes first.
    s.draw(Page::Sync, vec![]);
    s.draw(Page::Sync, vec![]);
    let after = night(&mut s);
    assert!(after.y < before.y, "{before} {after}");
}

/// Space and enter have no place in the field, wherever the mouse rests; the arrow keys have.
#[test]
fn keys_on_a_colour_field() {
    let mut s = Screen::new("");
    s.pages = Demo::parse("room").pages();
    s.draw(Page::Hue, vec![Event::PointerMoved(pos2(5.0, 5.0))]);
    for _ in 0..80 {
        s.draw(Page::Hue, vec![key(egui::Key::Tab)]);
        s.draw(Page::Hue, vec![]);
        let height = s.ctx.memory(|m| m.focused()).and_then(|f| s.ctx.read_response(f)).map(|r| r.rect.height());
        if height.is_some_and(|h| (h - 92.0).abs() < 1.0) {
            assert_eq!(s.draw(Page::Hue, vec![key(egui::Key::Space)]).0, []);
            assert_eq!(s.draw(Page::Hue, vec![key(egui::Key::Enter)]).0, []);
            let out = s.draw(Page::Hue, vec![key(egui::Key::ArrowRight)]).0;
            assert!(matches!(&out[..], [Do::Set { want: Want { tone: Some(Tone::Colour(..)), .. }, moving: false, .. }]), "{out:?}");
            return;
        }
    }
    panic!("the field cannot be reached by keys");
}

#[test]
fn a_bridge_that_is_paired_again_is_shown_once() {
    let mut s = Screen::new("");
    forgotten(&mut s);
    for (state, key) in [(Need::Now(Step::Button), Some(t().cancel)), (Need::Done, None)] {
        s.view.open[0].state = state;
        if state == Need::Done {
            s.view.bridges[0] = Bridge::of("a", "Downstairs".into(), &bridge::Phase::Ready, false);
        }
        s.draw(Page::Devices, vec![]);
        let (_, controls) = s.draw(Page::Devices, vec![]);
        assert_eq!(controls.iter().filter(|c| c.0 == t().cancel).count(), usize::from(key.is_some()));
        assert_eq!(s.texts.iter().filter(|n| *n == "Hue Bridge").count(), 1, "{:?}", s.texts);
    }
}
