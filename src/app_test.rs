//! The whole window without a screen: what is drawn, and what a click or a key does.

use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

use super::*;
use crate::bridge::Target;
use crate::demo::Demo;
use crate::{text, theme};

struct Window {
    ctx: egui::Context,
    app: App,
    time: f64,
    width: f32,
    height: f32,
    /// What the camera of a phone covers when it is held sideways.
    left: f32,
    /// When the window wants its next picture.
    next: Duration,
    /// What is written in the last picture, and where.
    written: Vec<(String, Rect)>,
    /// What the keys are at.
    focus: String,
}

thread_local! {
    /// What was asked for in a window with made-up rooms.
    pub static ASKED: std::cell::RefCell<Vec<Do>> = const { std::cell::RefCell::new(vec![]) };
}

fn asked() -> Vec<Do> {
    ASKED.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

impl Window {
    /// `demo` as in the variable CONTROL_8K_DEMO; empty for the real pages without any device.
    fn new(phase: Phase, here: bool, page: Page, demo: &str) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let worker = worker::demo(Demo::status());
        worker.shared().host = (phase != Phase::NotPaired).then(|| "127.0.0.1:9".into());
        worker.shared().phase = phase;
        let demo = (!demo.is_empty()).then(|| Demo::parse(demo));
        let app = App {
            look: Look::with(&ctx, None, 0),
            icon: text::icon(&ctx),
            worker,
            brightness: None,
            confirm_update: false,
            leaving: false,
            cinema: cinema::demo(),
            pages: demo.as_ref().map_or_else(|| Pages::new(page), |d| d.pages()),
            started: Instant::now(),
            here,
            seen: false,
            top: false,
            touched: false,
            used: -IDLE,
            shown: SystemTime::now(),
            film: None,
            switched: -IDLE,
            bar: f32::INFINITY,
            placed: false,
            halves: (Page::Sync, false),
            away: false,
            phone: demo.as_ref().is_some_and(|d| d.phone),
            finger: Finger::default(),
            display: Display::default(),
            follow_now: false,
            demo,
        };
        Self { ctx, app, time: 0.0, width: 440.0, height: 900.0, left: 0.0, next: Duration::MAX, written: vec![], focus: String::new() }
    }

    /// One picture. Gives name and place of everything in it.
    fn draw(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
        self.time += 0.1;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, self.height))), time: Some(self.time), events, ..Default::default() };
        input.safe_area_insets = Some(egui::SafeAreaInsets(egui::epaint::MarginF32 { left: self.left, ..Default::default() }));
        let (app, ctx) = (&mut self.app, self.ctx.clone());
        eframe::App::raw_input_hook(app, &ctx, &mut input);
        let mut first = true;
        let mut output = self.ctx.run_ui(input, |ui| {
            if std::mem::take(&mut first) {
                app.look_for_box(&ctx);
                app.look_for_lost();
                app.follow_film(&ctx);
            }
            eframe::App::ui(app, ui, &mut eframe::Frame::_new_kittest());
        });
        output.textures_delta.clear();
        self.written = output.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some((t.galley.text().to_owned(), t.visual_bounding_rect())) } else { None }).collect();
        self.next = output.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
        let (nodes, focus) = output.platform_output.accesskit_update.map(|u| (u.nodes, Some(u.focus))).unwrap_or_default();
        self.focus = nodes.iter().find(|n| Some(n.0) == focus).and_then(|n| n.1.label()).unwrap_or_default().to_owned();
        let place = |b: egui::accesskit::Rect| Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
        nodes.iter().filter_map(|n| Some((n.1.label().or(n.1.value())?.to_owned(), place(n.1.bounds()?)))).collect()
    }

    fn place(&mut self, name: &str) -> Rect {
        for _ in 0..4 {
            self.draw(vec![]);
        }
        let all = self.draw(vec![]);
        all.iter().rfind(|c| c.0.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {all:?}")).1
    }

    fn key_event(key: egui::Key, pressed: bool) -> Event {
        Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
    }

    /// Goes on with the Tab key until it is at this.
    fn tab_to(&mut self, name: &str) {
        for _ in 0..80 {
            self.draw(vec![Self::key_event(egui::Key::Tab, true)]);
            self.draw(vec![Self::key_event(egui::Key::Tab, false)]);
            if self.focus.starts_with(name) {
                return;
            }
        }
        panic!("{name} is not reached");
    }

    /// A room or a lamp with everything in it.
    fn card(&mut self, name: &str) -> Rect {
        self.place(&format!("{name}: "));
        let all = self.draw(vec![]);
        all.iter().find(|c| c.0.starts_with(&format!("{name}: ")) && c.1.width() > 200.0).unwrap_or_else(|| panic!("no card {name} in {all:?}")).1
    }

    /// Takes in a Bridge, so that there is light to switch.
    fn with_bridge(mut self) -> Self {
        let bridge = crate::bridge::Paired { id: "a".into(), name: "A".into(), host: "127.0.0.1:9".into(), key: "made-up".into(), cert_sha256: None };
        let mut s = self.app.cinema.shared();
        s.home.bridges.push(bridge);
        s.bridges.push(crate::bridge::demo("a"));
        drop(s);
        self.time = 100.0;
        self
    }

    fn click(&mut self, at: Pos2) {
        self.draw(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.draw(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        self.draw(vec![]);
    }

    /// Sixty pictures a second, for so long.
    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds / 0.016).round() as usize {
            self.time -= 0.084;
            self.draw(vec![]);
        }
    }

    /// A click as a hand does it. A finger leaves the screen afterwards.
    fn tap(&mut self, at: Pos2, finger: bool) {
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.time -= 0.084;
        self.draw(vec![Event::PointerMoved(at), button(true)]);
        self.run(0.064);
        self.time -= 0.084;
        self.draw(if finger { vec![button(false), Event::PointerGone] } else { vec![button(false)] });
    }

    /// The light page of a small window, scrolled down.
    fn scrolled(by: f32) -> Self {
        let mut w = Self::new(Phase::Ready, true, Page::Hue, "page=hue");
        w.height = 600.0;
        w.place(t().theme);
        w.draw(vec![Event::PointerMoved(Pos2::new(200.0, 300.0))]);
        let wheel = Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -by), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE };
        w.draw(vec![wheel]);
        w.run(1.5);
        asked();
        w
    }

    /// All words that are to be read.
    fn words(&mut self) -> Vec<String> {
        for _ in 0..3 {
            self.draw(vec![]);
        }
        self.draw(vec![]).into_iter().map(|c| c.0).collect()
    }

    fn press(&mut self, name: &str) {
        let at = self.place(name).center();
        self.click(at);
    }

    /// The key with exactly this name, and the lowest one of them: those of the bar and of the keys on the glass.
    fn key(&mut self, name: &str) -> Pos2 {
        self.place(t().theme);
        let all = self.draw(vec![]);
        let keys = all.iter().filter(|c| c.0 == name).map(|c| c.1.center());
        keys.max_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or_else(|| panic!("no {name} in {all:?}"))
    }

    fn press_key(&mut self, name: &str) {
        let at = self.key(name);
        self.click(at);
    }
}

fn silent() -> Phase {
    Phase::Failed(Error::Offline(String::new()))
}

/// The page with the devices after a search, with the keys of a phone, and the field for an address chosen.
fn typing() -> Window {
    let mut w = Window::new(silent(), true, Page::Devices, "");
    w.app.look.pad = true;
    w.app.cinema.shared().search = cinema::Search::Done;
    let words = w.place(t().nothing_new);
    w.click(Pos2::new(words.left() + 60.0, words.bottom() + 28.0));
    w
}

/// The page stays while somebody types there, also when the box counts as missing by then.
#[test]
fn no_page_goes_away_under_the_hand() {
    let mut w = typing();
    for key in ["1", "0", "."] {
        w.press_key(key);
    }
    w.app.started = Instant::now() - Duration::from_secs(6);
    w.draw(vec![]);
    w.draw(vec![]);
    assert_eq!((w.app.here, w.app.pages.page), (false, Page::Devices));
    assert_eq!(w.app.pages.typed(), "10.");
    let shown = w.draw(vec![]);
    assert!(["Sync Box", t().light, t().devices].iter().all(|key| shown.iter().any(|c| c.0.starts_with(key) && c.1.top() > 800.0)), "the bar stays: {shown:?}");
}

/// The lights come first. Whether a film is running is known a moment after the start.
#[test]
fn a_film_that_is_running_at_the_start_brings_its_page() {
    for (film, touched, first, page) in [(false, false, First::Auto, Page::Hue), (true, false, First::Auto, Page::Sync), (true, true, First::Auto, Page::Hue), (true, false, First::Light, Page::Hue)] {
        let mut w = Window::new(Phase::Ready, true, Page::Hue, "").with_bridge();
        w.app.cinema.shared().home.first = first;
        w.draw(vec![]);
        w.app.touched = touched;
        w.app.cinema.shared().film = Some(film);
        w.draw(vec![]);
        assert_eq!(w.app.pages.page, page, "{film} {touched} {first:?}");
        // A press in this moment was meant for the page before. When the page stays, it counts.
        assert_eq!(w.app.pages.came.is_some(), page != Page::Hue, "{film} {touched} {first:?}");
    }
}

fn switched(room: &str, on: bool) -> Do {
    Do::Set { bridge: "a".into(), target: Target::Room(room.into()), want: crate::bridge::Want::on(on), moving: false }
}

/// On its symbol, its name, the switch and between them. Only the key at the right end opens it.
#[test]
fn a_card_switches_wherever_it_is_pressed() {
    for x in [20.0, 50.0, 90.0, 150.0, 260.0, 340.0, 370.0] {
        for (name, room, on) in [("Arbeitszimmer", "Office", true), ("Dachboden", "Attic", false)] {
            let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
            let card = w.card(name);
            asked();
            w.click(Pos2::new(x, card.top() + 18.0));
            assert_eq!((asked(), w.app.pages.room.clone()), (vec![switched(room, on)], None), "{name} at {x}");
        }
    }
    for (x, y) in [(378.0, 2.0), (400.0, 33.0), (422.0, 60.0)] {
        let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
        let card = w.card("Arbeitszimmer");
        w.click(Pos2::new(x, card.top() + y));
        assert_eq!((asked(), w.app.pages.room.clone()), (vec![Do::Fresh], Some(Target::Room("Office".into()))), "at {x}");
    }
}

/// An impatient hand does not switch it back. A moment later a press counts again.
#[test]
fn a_double_click_on_a_card_switches_once() {
    for finger in [false, true] {
        for scroll in [0.0, 100.0, 200.0, 300.0] {
            let mut w = Window::scrolled(scroll);
            for (name, room, on) in [("Bad", "Bathroom", true), ("Flur", "Hall", true), ("Küche", "Kitchen", false)] {
                let at = w.card(name).left_top() + vec2(60.0, 18.0);
                if !(60.0..515.0).contains(&at.y) {
                    continue;
                }
                w.run(0.6);
                asked();
                w.tap(at, finger);
                w.run(0.12);
                w.tap(at, finger);
                w.run(0.1);
                assert_eq!((asked(), w.app.pages.room.clone()), (vec![switched(room, on)], None), "{name}, scrolled {scroll}, finger {finger}");
                w.run(0.6);
                w.tap(at, finger);
                w.run(0.1);
                assert_eq!(asked(), [switched(room, on)], "{name}");
            }
        }
    }
}

/// Another page shows whichever room was open; the key for the lights always shows all rooms.
#[test]
fn the_key_for_the_lights_shows_all_rooms() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;room;lang=de");
    w.press_key("Sync Box");
    w.press_key(t().light);
    assert_eq!((w.app.pages.page, w.app.pages.room.clone()), (Page::Hue, None));
    w.card("Bad");
}

/// The left edge of a phone is for the brightness of its display, also where cards lie.
#[test]
fn a_tap_at_the_edge_of_a_phone_switches_no_lamp() {
    for left in [0.0, 40.0] {
        for (x, switches) in [(18.0, false), (34.0, false), (38.0, true)] {
            let mut w = at_the_edge(left);
            let card = w.card("Dachboden");
            let at = Pos2::new(left + x, card.top() + 18.0);
            assert!(card.contains(at));
            w.stroke(at, at, egui::TouchPhase::End);
            w.run(0.3);
            assert_eq!(asked() == [switched("Attic", false)], switches, "{left} {x}");
        }
    }
}

/// A finger that rests on the slider of a dark room and then goes on to scroll, or is taken by the system, lights nothing.
#[test]
fn a_dark_slider_can_be_called_off() {
    for (way, end) in [(vec2(0.0, -200.0), egui::TouchPhase::End), (vec2(25.0, -200.0), egui::TouchPhase::End), (vec2(0.0, 0.0), egui::TouchPhase::Cancel), (vec2(0.0, 30.0), egui::TouchPhase::Cancel)] {
        let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
        let card = w.card("Bad");
        let at = Pos2::new(card.left() + 250.0, card.bottom() - 16.0);
        asked();
        w.touch(egui::TouchPhase::Start, at);
        w.run(0.4);
        for i in 1..=10 {
            w.touch(egui::TouchPhase::Move, at + way * (i as f32 / 10.0));
            w.run(0.02);
        }
        w.touch(end, at + way);
        w.run(0.3);
        assert_eq!(asked(), [], "{way} {end:?}");
    }
}

/// A double tap on the slider: the lamp is lit by the first tap already when the second one comes, and keeps its brightness.
#[test]
fn a_double_tap_on_a_dark_slider_lights_it_once() {
    for finger in [false, true] {
        for first in [30.0, -16.0] {
            let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
            let card = w.card("Bad");
            let at = Pos2::new(card.left() + 250.0, card.bottom() - 16.0);
            asked();
            w.tap(if first > 0.0 { Pos2::new(at.x, card.top() + 12.0) } else { at }, finger);
            w.run(0.1);
            w.app.demo = Some(Demo::parse("page=hue;lang=de;lit")); // as the window shows it at once
            w.tap(at, finger);
            w.run(0.3);
            assert_eq!(asked(), [switched("Bathroom", true)], "finger {finger}, first on the {}", if first > 0.0 { "card" } else { "slider" });
            // Later the slider does what sliders do.
            w.run(0.6);
            w.tap(at, finger);
            w.run(0.3);
            assert!(matches!(asked().last(), Some(Do::Set { want: crate::bridge::Want { brightness: Some(60..=75), .. }, .. })));
        }
    }
}

/// A key that is held down switches once, however long the system repeats it. Rooms below the window come up when the keys reach them.
#[test]
fn the_keys_of_a_computer() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
    w.height = 620.0;
    let key = Window::key_event;
    w.card("Arbeitszimmer");
    w.tab_to("Wohnzimmer: ");
    w.run(0.5);
    let card = w.card("Wohnzimmer");
    assert!(card.bottom() < 620.0 - home::BAR + 4.0, "{card:?}");
    assert!(w.words().iter().any(|c| *c == format!("Wohnzimmer: {}", t().more)));
    asked();
    for _ in 0..40 {
        w.draw(vec![key(egui::Key::Enter, true)]);
        w.run(0.03);
    }
    w.draw(vec![key(egui::Key::Enter, false)]);
    assert_eq!(asked().iter().filter(|d| matches!(d, Do::Set { .. })).count(), 1);
}

/// The slider of a dark room: a tap lights it as it was, and only a stroke sideways chooses the brightness.
#[test]
fn a_dark_room_is_lit_by_its_slider() {
    let dark = |way: f32, touch: bool| {
        let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
        let card = w.card("Bad");
        let at = Pos2::new(card.left() + 250.0, card.bottom() - 16.0);
        asked();
        if touch {
            w.stroke(at, at + vec2(way, 0.0), egui::TouchPhase::End);
        } else {
            let hand = |x: f32, pressed| vec![Event::PointerMoved(at + vec2(x, 0.0)), Event::PointerButton { pos: at + vec2(x, 0.0), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
            w.draw(hand(0.0, true));
            w.draw(vec![Event::PointerMoved(at + vec2(way / 2.0, 0.0))]);
            w.draw(vec![Event::PointerMoved(at + vec2(way, 0.0))]);
            w.draw(hand(way, false));
        }
        w.run(0.3);
        asked()
    };
    for touch in [false, true] {
        for way in [0.0, 5.0, -6.0] {
            assert_eq!(dark(way, touch), [switched("Bathroom", true)], "{way}, finger {touch}");
        }
        let bright = dark(70.0, touch);
        assert!(bright.len() >= 2 && bright.iter().all(|d| matches!(d, Do::Set { want: crate::bridge::Want { on: Some(true), brightness: Some(50..=96), tone: None }, .. })), "{bright:?}");
        assert!(matches!(bright.last(), Some(Do::Set { moving: false, .. })), "{bright:?}");
    }
}

#[test]
fn escape_closes_one_thing_after_the_other() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;room");
    w.app.look.open = Some(Panel::Options);
    w.draw(vec![]);
    let escape = || vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
    w.draw(escape());
    assert!(w.app.look.open.is_none() && w.app.pages.room.is_some());
    w.draw(escape());
    assert_eq!(w.app.pages.room, None);
}

/// The button that stops the switching is on the page with all rooms.
#[test]
fn turning_off_shows_all_rooms() {
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
    w.app.pages.room = Some(Target::Room("x".into()));
    w.press(t().sync_running);
    assert_eq!((w.app.pages.page, w.app.pages.room.clone()), (Page::Hue, None));
}

#[test]
fn the_keys_leave_room_for_the_title() {
    for width in [360.0, 440.0] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
        w.width = width;
        let (title, theme) = (w.place("8K_control"), w.place(t().theme));
        assert!(title.right() < theme.left(), "{width}: {title:?} {theme:?}");
    }
}

/// From every page and in every state one press leads to the place where everything is paired, and what does not know the app any more is listed there.
#[test]
fn the_devices_are_one_press_away() {
    use Phase::*;
    for page in [Page::Sync, Page::Hue, Page::Devices] {
        for phase in [Connecting, NotPaired, Forgotten, Ready, Updating, silent(), Failed(Error::WrongCertificate)] {
            let lost = matches!(phase, Forgotten | Failed(Error::WrongCertificate));
            let mut w = Window::new(phase.clone(), false, page, "");
            w.app.started = Instant::now() - Duration::from_secs(20);
            w.place(t().theme);
            let shown = w.draw(vec![]);
            assert!(shown.iter().all(|c| c.1.right() <= w.width), "{shown:?}");
            assert!(!shown.iter().any(|c| c.0.contains("ID clash") || c.0.contains("use of")), "{shown:?}");
            let bar = shown.iter().filter(|c| c.1.top() > 800.0).map(|c| c.0.clone()).collect::<Vec<_>>();
            let key = bar.iter().find(|c| c.starts_with(t().devices)).unwrap_or_else(|| panic!("{bar:?}"));
            assert!(["Sync Box", t().light].iter().all(|k| bar.iter().any(|c| c == k)), "{bar:?}");
            w.press(key);
            assert_eq!(w.app.pages.page, Page::Devices, "{page:?} {phase:?}");
            let shown = w.draw(vec![]);
            assert_eq!(shown.iter().any(|c| c.0 == t().forgot), lost, "{page:?} {phase:?}: {shown:?}");
        }
    }
}

/// The line above the bar leads to the devices and begins at once. The second half of a double click switches nothing there.
#[test]
fn a_double_click_on_the_line_above_the_bar_counts_once() {
    for finger in [false, true] {
        for pause in [0.1, 0.25, 0.4] {
            for height in [600.0, 760.0, 900.0] {
                let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
                w.app.cinema.lists(Need::New);
                w.height = height;
                let at = w.place(t().pair).center();
                w.run(1.2);
                w.tap(at, finger);
                w.run(pause);
                assert_eq!(w.app.pages.page, Page::Devices);
                w.tap(at, finger);
                w.run(0.3);
                let state = w.app.cinema.shared().open.first().map(|o| o.state);
                assert!(matches!(state, Some(Need::Now(_))), "{state:?} {finger} {pause} {height}");
                assert!(w.place(t().home).top() >= 0.0);
            }
        }
    }
    // Once more about these: no. They stay listed among the devices.
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=sync;new");
    asked();
    w.press(t().later);
    assert_eq!(asked(), [Do::Later(vec!["c".into(), "d".into()])]);
}

/// The page with the devices was left scrolled down. The key above the bar shows it from its top, and so does a press on the page that is there.
#[test]
fn the_devices_are_shown_from_their_top() {
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    w.app.cinema.lists(Need::New);
    w.height = 380.0;
    let down = |w: &mut Window| {
        w.place(t().theme);
        let wheel = Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -300.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE };
        w.draw(vec![Event::PointerMoved(Pos2::new(200.0, 200.0))]);
        w.draw(vec![wheel]);
        w.run(1.5);
        assert!(w.place(t().home).top() < 0.0, "scrolled down");
    };
    down(&mut w);
    w.app.pages.page = Page::Sync;
    w.press(t().pair);
    assert_eq!(w.app.pages.page, Page::Devices);
    assert!(w.place(t().home).top() >= 0.0);
    down(&mut w);
    w.press(t().devices);
    assert!(w.place(t().home).top() >= 0.0);
}

/// A press on the title: back to the page after the start, whatever is open and however far it is scrolled. It switches nothing.
#[test]
fn the_title_leads_home() {
    for (here, demo, first, home) in [(true, "page=hue;room", First::Auto, Page::Hue), (true, "page=devices", First::Sync, Page::Sync), (true, "page=sync", First::Auto, Page::Hue), (false, "page=devices;nobox", First::Auto, Page::Hue), (false, "page=hue;room;nobox", First::Light, Page::Hue)] {
        for open in ["", t().info, t().options, t().theme] {
            let mut w = Window::new(if here { Phase::Ready } else { silent() }, here, Page::Sync, demo).with_bridge();
            w.app.cinema.shared().home.first = first;
            if !open.is_empty() {
                w.press(open);
            }
            asked();
            w.press(t().home);
            assert_eq!((w.app.pages.page, w.app.pages.room.is_none(), w.app.look.open.is_none()), (home, true, true), "{demo} {open}");
            assert_eq!(asked(), []);
        }
    }
    let mut w = Window::scrolled(200.0);
    let hidden = w.place(t().home);
    w.app.go_home(&w.ctx.clone());
    w.run(0.3);
    assert!(hidden.bottom() < 60.0 && w.place(t().home).top() >= 0.0);
}

/// Every state of the box with every order of the pages: something is shown, and there is a way to the box.
#[test]
fn the_box_can_always_be_reached() {
    use Phase::*;
    for first in [First::Auto, First::Light, First::Sync] {
        for here in [true, false] {
            for phase in [Connecting, NotPaired, Forgotten, Ready, Updating, silent(), Failed(Error::WrongCertificate)] {
                let mut w = Window::new(phase.clone(), here, Page::Hue, "");
                w.app.cinema.shared().home.first = first;
                w.app.started = Instant::now() - Duration::from_secs(20);
                w.press_key("Sync Box");
                assert_eq!(w.app.pages.page, Page::Sync, "{first:?} {here} {phase:?}");
                let shown = w.draw(vec![]);
                let page = shown.iter().filter(|c| c.1.top() > 60.0 && c.1.bottom() < 780.0).count();
                assert!(page > 0, "{first:?} {here} {phase:?}: {shown:?}");
                assert!(!shown.iter().any(|c| c.0.contains("ID clash") || c.0.contains("use of")), "{shown:?}");
            }
        }
    }
}

/// Whoever starts the app for the first time sees at once where everything is paired. As soon as anything is paired, its page comes first.
#[test]
fn the_first_start_begins_with_the_devices() {
    let cinema = cinema::demo();
    assert_eq!(first_page(&cinema, false), Page::Devices);
    assert_eq!(first_page(&cinema, true), Page::Sync, "there is no lamp");
    let bridge = crate::bridge::Paired { id: "a".into(), name: "A".into(), host: "10.0.0.8".into(), key: "made-up".into(), cert_sha256: None };
    cinema.shared().home.bridges.push(bridge);
    // The lights, and the Sync Box while a film is running. Whoever has chosen gets what is chosen.
    for (first, film, page) in [(First::Auto, None, Page::Hue), (First::Auto, Some(false), Page::Hue), (First::Auto, Some(true), Page::Sync), (First::Light, Some(true), Page::Hue), (First::Sync, Some(false), Page::Sync)] {
        (cinema.shared().home.first, cinema.shared().film) = (first, film);
        assert_eq!((first_page(&cinema, false), first_page(&cinema, true)), (page, page), "{first:?} {film:?}");
    }
    // Untouched it stays there also when it is certain that there is no box.
    let mut w = Window::new(Phase::NotPaired, false, Page::Devices, "");
    w.app.started = Instant::now() - Duration::from_secs(6);
    w.draw(vec![]);
    assert_eq!(w.app.pages.page, Page::Devices);
}

/// A film is started or ended with a remote control.
#[test]
fn a_film_brings_its_page() {
    let film = |w: &mut Window, on| {
        w.app.cinema.shared().film = Some(on);
        w.draw(vec![]);
        w.app.pages.page
    };
    let window = |page| {
        let mut w = Window::new(Phase::Ready, true, page, "").with_bridge();
        w.app.touched = true;
        w
    };
    let mut w = window(Page::Hue);
    assert_eq!(film(&mut w, true), Page::Hue, "what was so before somebody has touched it changes nothing");
    assert_eq!(film(&mut w, false), Page::Hue);
    assert_eq!(film(&mut w, true), Page::Sync);
    assert_eq!(film(&mut w, false), Page::Hue);
    // Not while somebody uses the window, nor soon after.
    w.draw(vec![Event::PointerMoved(Pos2::new(60.0, 300.0))]);
    assert_eq!(film(&mut w, true), Page::Hue);
    w.time += 11.0;
    assert_eq!(film(&mut w, true), Page::Hue, "and not later either");
    assert_eq!(film(&mut w, false), Page::Hue);
    assert_eq!(film(&mut w, true), Page::Sync);
    // Not while something is open, and never away from the devices.
    w.app.look.open = Some(Panel::Options);
    assert_eq!(film(&mut w, false), Page::Sync);
    let mut w = window(Page::Devices);
    film(&mut w, false);
    assert_eq!(film(&mut w, true), Page::Devices);
    // The app itself is switching.
    let mut w = window(Page::Hue);
    film(&mut w, false);
    w.app.cinema.shared().running = Some(true);
    w.draw(vec![]);
    w.app.cinema.shared().running = None;
    assert_eq!(film(&mut w, true), Page::Hue);
}

/// The page has just changed by itself: a press that was meant for the one before does nothing, one on the bar does.
#[test]
fn a_press_while_the_page_changes_does_nothing() {
    for (wait, counts) in [(0.2, false), (1.3, true)] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=sync");
        let at = w.place(t().sync_running).center();
        w.run(1.2);
        asked();
        w.app.pages.come(&w.ctx.clone(), Page::Hue, w.app.bar);
        w.run(wait);
        w.tap(at, true);
        w.run(0.1);
        assert_eq!(!asked().is_empty(), counts, "after {wait}");
    }
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=sync");
    let at = w.place(t().devices).center();
    w.app.pages.come(&w.ctx.clone(), Page::Hue, w.app.bar);
    w.run(0.1);
    w.tap(at, true);
    w.run(0.1);
    assert_eq!(w.app.pages.page, Page::Devices);
}

/// The page of the lights looks the same before and after the box has answered.
#[test]
fn nothing_moves_when_the_box_answers() {
    let mut w = Window::new(Phase::Connecting, true, Page::Hue, "");
    w.app.cinema.lists(Need::New); // else the page would say that nothing is paired
    let place = |w: &mut Window| w.place(t().no_bridge_yet).top();
    let before = place(&mut w);
    w.press("Sync Box. ");
    assert_eq!(w.app.pages.page, Page::Hue, "it switches nothing");
    w.app.worker.shared().phase = Phase::Ready;
    assert_eq!(place(&mut w), before);
    w.app.worker.shared().phase = silent();
    assert_eq!(place(&mut w), before);
}

/// The line above the bar appears while a slider is in the hand.
#[test]
fn a_slider_stays_in_the_hand_when_something_is_found() {
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
    let words = w.place(t().brightness);
    let at = Pos2::new(200.0, words.bottom() + 20.0);
    let button = |pressed, pos| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    w.draw(vec![Event::PointerMoved(at)]);
    w.draw(vec![button(true, at)]);
    w.draw(vec![Event::PointerMoved(at + vec2(20.0, 0.0))]);
    let before = w.app.brightness.expect("the slider is in the hand");
    w.app.cinema.lists(Need::New);
    w.draw(vec![]);
    w.draw(vec![Event::PointerMoved(at + vec2(60.0, 0.0))]);
    assert!(w.app.brightness.is_some_and(|b| b > before + 5), "{before} {:?}", w.app.brightness);
}

/// The large key has just got another meaning, for example by a remote control: a press in this moment was meant for the old one.
#[test]
fn a_press_on_words_that_have_just_changed_does_nothing() {
    for (wait, counts) in [(0.2, false), (0.8, false), (1.2, true)] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
        let asked = w.app.cinema.listen();
        let at = w.place(t().sync_running).center();
        w.run(0.5);
        w.app.worker.shared().status.as_mut().unwrap().execution.sync_active = false;
        w.run(wait);
        w.tap(at, true);
        w.run(0.1);
        assert_eq!(matches!(asked.try_recv(), Ok(cinema::Cmd::All(true))), counts, "after {wait}");
    }
}

/// The phone was in the pocket: the app begins as after the start, unless something is going on.
#[test]
fn whoever_comes_back_later_finds_the_first_page() {
    let minutes = |n: u64| SystemTime::now() - Duration::from_secs(60 * n);
    for (away, waits, page) in [(11, false, Page::Sync), (3, false, Page::Devices), (11, true, Page::Devices)] {
        let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
        w.app.look.open = Some(Panel::Info);
        w.draw(vec![]);
        if waits {
            w.app.cinema.lists(Need::Now(cinema::Step::Button));
        }
        w.app.shown = minutes(away);
        w.app.come_back(&w.ctx.clone());
        assert_eq!((w.app.pages.page, w.app.look.open.is_none()), (page, page == Page::Sync), "after {away} minutes");
        assert!(w.app.shown.elapsed().unwrap() < Duration::from_secs(5));
    }
}

#[test]
fn the_box_is_missed_only_after_a_moment_and_never_while_it_was_there() {
    let (soon, later) = (Duration::from_secs(1), Duration::from_secs(6));
    let silent = Phase::Failed(Error::Offline(String::new()));
    assert_eq!(is_there(&Phase::Ready, false, false, soon), Some(true));
    assert_eq!(is_there(&Phase::NotPaired, false, false, soon), Some(false));
    assert_eq!(is_there(&Phase::Forgotten, false, false, soon), Some(false));
    assert_eq!(is_there(&silent, false, false, soon), None);
    assert_eq!(is_there(&silent, false, false, later), Some(false));
    assert_eq!(is_there(&silent, false, true, later), None, "from another network nobody can say");
    assert!([Phase::Forgotten, Phase::NotPaired, silent, Phase::Connecting].iter().all(|p| is_there(p, true, false, later).is_none()));
    assert_eq!(is_there(&Phase::Connecting, false, false, later), None);
}

/// Whatever lies under the hand after the first click: a double click on a room opens it and does nothing else.
#[test]
fn a_double_click_on_a_room_opens_it_wherever_it_is() {
    let mut tried = 0;
    for finger in [false, true] {
        for scroll in [0.0, 60.0, 100.0, 140.0, 200.0, 300.0] {
            let mut w = Window::scrolled(scroll);
            for name in ["Arbeitszimmer", "Bad", "Dachboden", "Flur", "Küche", "Schlafzimmer", "Wohnzimmer"] {
                for place in [vec2(4.0, 6.0), vec2(24.0, 33.0), vec2(44.0, 60.0)] {
                    (w.app.pages, w.app.look.open) = (Pages::new(Page::Hue), None);
                    w.run(0.6);
                    let all = w.draw(vec![]);
                    let Some(at) = all.iter().find(|c| c.0 == format!("{name}: {}", t().more)).map(|c| c.1.left_top() + place) else { continue };
                    if !(5.0..515.0).contains(&at.y) {
                        continue;
                    }
                    asked();
                    w.tap(at, finger);
                    let first = w.app.pages.room.clone();
                    if first.is_none() {
                        continue; // the head of the page lies over it
                    }
                    w.run(0.1);
                    w.tap(at, finger);
                    w.run(0.1);
                    let colours = w.draw(vec![]).iter().filter(|c| c.0.ends_with(&format!(": {}", t().colour))).count();
                    assert_eq!((w.app.pages.room.clone(), asked(), w.app.look.open.is_none()), (first, vec![Do::Fresh], true), "{name} at {at:?}, scrolled {scroll}, finger {finger}");
                    assert!(colours <= 1, "{name} at {at:?}: the colours of a lamp have opened");
                    tried += 1;
                }
            }
        }
    }
    assert!(tried > 60, "{tried}");
}

/// Back at the scrolled list the large button may lie where the key was.
#[test]
fn back_twice_never_switches_the_cinema() {
    for finger in [false, true] {
        for scroll in [0.0, 20.0, 40.0, 60.0, 100.0, 200.0, 300.0] {
            for pause in [0.1, 0.27, 0.36] {
                let mut w = Window::scrolled(scroll);
                w.app.pages.room = Some(Target::Room("Living room".into()));
                let back = w.place(t().back).center();
                w.run(0.6);
                asked();
                w.tap(back, finger);
                w.run(pause);
                w.tap(back, finger);
                w.run(0.1);
                assert_eq!((w.app.pages.page, w.app.pages.room.clone(), asked()), (Page::Hue, None, vec![]), "scrolled {scroll}, pause {pause}, finger {finger}");
            }
        }
    }
}

/// Only the same place is a double click. Somebody who is quick loses nothing.
#[test]
fn a_quick_click_elsewhere_counts() {
    for pause in [0.15, 0.25, 0.35] {
        let mut w = Window::scrolled(0.0);
        let all_off = w.place(t().all_off).center();
        w.app.pages.room = Some(Target::Room("Living room".into()));
        let back = w.place(t().back).center();
        w.run(0.6);
        asked();
        w.tap(back, true);
        w.run(pause);
        w.tap(all_off, true);
        w.run(0.1);
        assert_eq!(asked(), [Do::AllOff], "after {pause}");
    }
}

/// Made for a phone held upright: on a tablet or in a very wide window the pages stay in the middle, at most twice as wide.
#[test]
fn the_pages_are_never_wider_than_two_phones() {
    for (width, wanted) in [(360.0, 360.0), (440.0, 440.0), (820.0, 820.0), (1180.0, 880.0), (3840.0, 880.0)] {
        for (page, options) in [(Page::Sync, "page=sync"), (Page::Hue, "page=hue"), (Page::Hue, "page=hue;room"), (Page::Devices, "page=devices;all;now"), (Page::Sync, "page=sync;new"), (Page::Hue, "page=hue;new")] {
            let mut w = Window::new(Phase::Ready, true, page, options);
            w.width = width;
            w.run(0.3);
            let all = w.draw(vec![]);
            let left = all.iter().map(|c| c.1.left()).fold(f32::MAX, f32::min);
            let right = all.iter().map(|c| c.1.right()).fold(0.0, f32::max);
            assert!((right - left - (wanted - 32.0)).abs() < 2.0 && (left + right - width).abs() < 2.0, "{options} at {width}: {left} to {right}");
        }
    }
}

/// The wheel also turns the page when the mouse is beside it.
#[test]
fn a_wide_window_scrolls_everywhere() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue");
    (w.width, w.height) = (1900.0, 600.0);
    let before = w.place("Arbeitszimmer").top();
    w.draw(vec![Event::PointerMoved(Pos2::new(60.0, 300.0))]);
    w.draw(vec![Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -100.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
    w.run(1.0);
    let after = w.draw(vec![]).iter().find(|c| c.0.starts_with("Arbeitszimmer")).unwrap().1.top();
    assert!(after < before - 50.0, "{before} to {after}");
}

/// A finger on the glass, as egui hands it to the app: the touch, and the mouse it makes of it.
fn finger(phase: egui::TouchPhase, pos: Pos2) -> Vec<Event> {
    let touch = Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos, force: None };
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    match phase {
        egui::TouchPhase::Start => vec![touch, Event::PointerMoved(pos), button(true)],
        egui::TouchPhase::Move => vec![touch, Event::PointerMoved(pos)],
        egui::TouchPhase::End => vec![touch, button(false), Event::PointerGone],
        egui::TouchPhase::Cancel => vec![touch, Event::PointerGone],
    }
}

/// The light page of a phone, and the middle of the slider of a room that is on.
fn phone() -> (Window, Pos2) {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de");
    w.height = 760.0;
    let room = w.card("Dachboden");
    asked();
    (w, Pos2::new(room.center().x, room.bottom() - 16.0))
}

impl Window {
    /// The finger touches, goes there within a fifth of a second and leaves the glass.
    fn stroke(&mut self, from: Pos2, to: Pos2, end: egui::TouchPhase) {
        self.touch(egui::TouchPhase::Start, from);
        for i in 1..=12 {
            self.touch(egui::TouchPhase::Move, from + (to - from) * i as f32 / 12.0);
        }
        self.touch(end, to);
    }

    fn touch(&mut self, phase: egui::TouchPhase, at: Pos2) {
        self.time -= 0.084;
        self.draw(finger(phase, at));
    }
}

#[test]
fn a_finger_that_strokes_over_a_slider_moves_the_page_and_no_lamp() {
    let (mut w, slider) = phone();
    let before = w.place("Dachboden: ").top();
    w.stroke(slider, slider - vec2(6.0, 150.0), egui::TouchPhase::End);
    let there = w.draw(vec![]).iter().rfind(|c| c.0.starts_with("Dachboden: ")).unwrap().1.top();
    assert!((100.0..=220.0).contains(&(before - there)), "{before} {there}");
    w.run(1.5);
    let later = w.place("Dachboden: ").top();
    assert!(later < there - 10.0, "it glides on: {there} {later}");
    assert!(asked().is_empty());
    assert!(w.app.pages.room.is_none());
    // A finger that only stops the page presses nothing.
    w.stroke(Pos2::new(200.0, 200.0), Pos2::new(200.0, 260.0), egui::TouchPhase::End);
    w.stroke(Pos2::new(200.0, 300.0), Pos2::new(200.0, 300.0), egui::TouchPhase::End);
    w.run(0.5);
    assert!(asked().is_empty() && w.app.pages.room.is_none());
}

#[test]
fn a_finger_sets_presses_and_can_be_called_off() {
    let (mut w, slider) = phone();
    w.stroke(slider, slider + vec2(80.0, 3.0), egui::TouchPhase::End);
    w.run(0.1);
    let sent = asked();
    assert!(matches!(sent.last(), Some(Do::Set { moving: false, .. })), "{sent:?}");
    // A tap, slightly slipped.
    let (mut w, slider) = phone();
    let name = slider - vec2(60.0, 34.0);
    w.stroke(name, name + vec2(3.0, 4.0), egui::TouchPhase::End);
    w.run(0.2);
    assert_eq!((asked(), w.app.pages.room.clone()), (vec![switched("Attic", false)], None));
    // One that rests before it goes up sets the slider. The system takes another one away: nothing is left pressed.
    let (mut w, slider) = phone();
    w.touch(egui::TouchPhase::Start, slider);
    w.run(0.4);
    assert!(w.ctx.input(|i| i.pointer.any_down()));
    w.touch(egui::TouchPhase::Cancel, slider);
    w.run(0.1);
    assert!(!w.ctx.input(|i| i.pointer.any_down()));
    w.stroke(slider, slider, egui::TouchPhase::Cancel);
    w.run(0.4);
    assert!(!w.ctx.input(|i| i.pointer.any_down()) && w.app.pages.room.is_none());
}

#[test]
fn an_address_is_typed_with_the_keys_on_the_glass() {
    let mut w = typing();
    for key in ["1", "0", ".", "7", t().delete, "2"] {
        w.press_key(key);
    }
    assert_eq!(w.app.pages.typed(), "10.2");
    assert!(pad::is_open(&w.ctx));
    let bar = |w: &mut Window| w.draw(vec![]).iter().any(|c| c.0 == t().light);
    assert!(bar(&mut w), "the bar stays below the keys");
    // Held sideways there is no place for both.
    w.height = 400.0;
    assert!(!bar(&mut w));
    w.height = 900.0;
    w.press(t().close);
    w.draw(vec![]);
    assert!(!pad::is_open(&w.ctx));
}

#[test]
fn the_theme_follows_the_lamps_until_one_is_chosen() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de;nobox");
    w.press("Thema: ");
    w.run(0.5);
    w.press(t().follow_lamps);
    w.run(0.6);
    assert!(w.app.look.auto.on);
    let shown = w.app.look.theme_name();
    assert_eq!(shown, t().auto_theme);
    assert_eq!(theme::THEMES[w.app.look.chosen()].key, "gold_nebula", "the kitchen shines white and is the brightest");
    w.press("Rosé");
    assert!(!w.app.look.auto.on);
    w.run(3.0);
    assert_eq!(w.app.look.theme_name(), "Rosé");
}

/// Held sideways, the camera is beside the pages.
#[test]
fn a_finger_moves_the_page_beside_the_camera_too() {
    for left in [0.0, 40.0] {
        let (mut w, _) = phone();
        (w.width, w.height, w.left) = (800.0, 360.0, left);
        let before = w.place("Bad: ").top();
        w.stroke(Pos2::new(420.0, 250.0), Pos2::new(420.0, 60.0), egui::TouchPhase::End);
        w.run(1.0);
        let after = w.place("Bad: ").top();
        assert!(after < before - 150.0, "{left}: {before} {after}");
    }
}

/// How far the display was set on the way from dark to bright, by what the phone was told last. `None`: the phone decides.
fn given() -> Option<f32> {
    crate::display::tests::GIVEN.with(|g| g.get()).map(crate::display::level)
}

/// The page of a phone with the rooms. The phone itself has a quarter of its light, which is half of the way.
fn at_the_edge(left: f32) -> Window {
    crate::display::tests::GIVEN.with(|g| g.set(None));
    crate::display::tests::PHONE.with(|p| p.set(0.25));
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;lang=de;phone");
    (w.height, w.left) = (760.0, left);
    w.place("Dachboden: ");
    asked();
    w
}

#[test]
fn a_stroke_at_the_left_edge_is_for_the_display() {
    for left in [0.0, 40.0] {
        let mut w = at_the_edge(left);
        let (x, before) = (left + 12.0, w.place("Dachboden: "));
        w.stroke(Pos2::new(x, 500.0), Pos2::new(x + 30.0, 400.0), egui::TouchPhase::End);
        let bright = given().unwrap();
        assert!((bright - 0.75).abs() < 0.01, "a hundred points are a quarter of the way: {bright}");
        // Beyond the end nothing is counted that would have to be stroked back.
        w.stroke(Pos2::new(x, 700.0), Pos2::new(x, 100.0), egui::TouchPhase::End);
        assert_eq!(given(), Some(1.0));
        w.stroke(Pos2::new(x, 100.0), Pos2::new(x, 300.0), egui::TouchPhase::End);
        assert!((given().unwrap() - 0.5).abs() < 0.01);
        w.stroke(Pos2::new(x, 100.0), Pos2::new(x, 700.0), egui::TouchPhase::End);
        assert_eq!(given(), Some(0.0));
        w.run(1.5);
        assert_eq!(w.place("Dachboden: "), before, "the page stays where it is");
        assert!(asked().is_empty() && w.app.pages.room.is_none());
        // Beside the edge the page moves as ever.
        w.stroke(Pos2::new(left + 37.0, 500.0), Pos2::new(left + 37.0, 400.0), egui::TouchPhase::End);
        assert!(w.place("Dachboden: ").top() < before.top() - 90.0);
        assert_eq!(given(), Some(0.0));
    }
    // It begins with what the phone has, and the phone is told its light, not the way.
    let mut w = at_the_edge(0.0);
    crate::display::tests::PHONE.with(|p| p.set(0.01));
    w.stroke(Pos2::new(12.0, 500.0), Pos2::new(12.0, 440.0), egui::TouchPhase::End);
    let light = crate::display::tests::GIVEN.with(|g| g.get()).unwrap();
    assert!((0.05..0.07).contains(&light), "{light}");
}

#[test]
fn a_computer_has_no_edge_for_the_display() {
    let (mut w, _) = phone();
    let before = w.place("Dachboden: ").top();
    w.stroke(Pos2::new(12.0, 500.0), Pos2::new(12.0, 400.0), egui::TouchPhase::End);
    assert!(w.place("Dachboden: ").top() < before - 90.0);
    assert_eq!(given(), None);
}

#[test]
fn a_finger_may_rest_at_the_edge_before_it_strokes() {
    use egui::TouchPhase::{End, Move, Start};
    let below = || {
        let mut w = at_the_edge(0.0);
        w.app.pages.page = Page::Sync;
        w
    };
    let mut w = below();
    let at = w.key(t().light) - vec2(w.place(t().devices).width() / 2.0 - 8.0, 0.0);
    assert!(at.x < 36.0);
    w.touch(Start, at);
    w.run(1.0);
    assert!(!w.ctx.input(|i| i.pointer.any_down()), "the key below does not go down");
    w.touch(Move, at - vec2(0.0, 40.0));
    w.run(3.0);
    w.touch(Move, at - vec2(0.0, 80.0));
    w.touch(End, at - vec2(0.0, 80.0));
    w.run(0.5);
    assert!((given().unwrap() - 0.7).abs() < 0.01, "{:?}", given());
    assert_eq!(w.app.pages.page, Page::Sync);
    // One that does not stroke presses, but not when it has only held the phone.
    for (rest, page) in [(0.05, Page::Hue), (0.9, Page::Hue), (1.5, Page::Sync), (20.0, Page::Sync)] {
        let mut w = below();
        w.touch(Start, at);
        w.run(rest);
        w.touch(End, at);
        w.run(0.2);
        assert_eq!((w.app.pages.page, given()), (page, None), "{rest}");
        assert!(!w.ctx.input(|i| i.pointer.any_down()));
    }
}

/// Whoever has missed the edge tries again at once, and the page may still move, or would if it could.
#[test]
fn the_edge_counts_while_the_page_still_moves() {
    for (height, wait) in [(760.0, 0.05), (760.0, 0.5), (1600.0, 0.3)] {
        let mut w = at_the_edge(0.0);
        w.height = height;
        w.draw(vec![]);
        let top = |w: &mut Window| w.draw(vec![]).iter().find(|c| c.0.starts_with("Dachboden: ")).expect("the room").1.top();
        w.stroke(Pos2::new(50.0, 500.0), Pos2::new(50.0, 440.0), egui::TouchPhase::End);
        w.run(wait);
        // A tap only stops the page.
        w.stroke(Pos2::new(12.0, 400.0), Pos2::new(12.0, 400.0), egui::TouchPhase::End);
        let stopped = top(&mut w);
        w.run(0.5);
        assert!(!w.ctx.input(|i| i.pointer.has_pointer()));
        assert_eq!(top(&mut w), stopped);
        assert!(asked().is_empty() && w.app.pages.room.is_none() && given().is_none());
        w.stroke(Pos2::new(50.0, 440.0), Pos2::new(50.0, 500.0), egui::TouchPhase::End);
        w.run(wait);
        for _ in 0..3 {
            w.stroke(Pos2::new(12.0, 440.0), Pos2::new(12.0, 400.0), egui::TouchPhase::End);
            w.run(0.1);
        }
        // Three times 40 points without what a finger may slip.
        assert!((0.71..=0.8).contains(&given().expect("a stroke at the edge")), "{height} {wait}: {:?}", given());
        assert!(!w.ctx.input(|i| i.pointer.has_pointer()));
    }
}

/// Holding the phone means nothing, whatever the finger does afterwards but stroke. Elsewhere a tap counts, however slow the window is.
#[test]
fn a_finger_that_holds_the_phone_does_nothing() {
    use egui::TouchPhase::{End, Move, Start};
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;room;lang=de;phone");
    let at = Pos2::new(30.0, w.place("Wohnzimmer: Farbe").center().y);
    for (rest, sets) in [(0.1, true), (20.0, false)] {
        asked();
        w.touch(Start, at);
        w.run(rest);
        w.touch(Move, at + vec2(12.0, 0.0));
        w.touch(End, at + vec2(12.0, 0.0));
        w.run(0.5);
        assert_eq!(!asked().is_empty(), sets, "{rest}");
    }
    let touch = |id, phase, pos| vec![Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(id), phase, pos, force: None }];
    for (rest, first, second) in [(0.5, "19", "91"), (2.0, "9", "9")] {
        // The thumb at the edge comes first, or second.
        for (ids, typed) in [([1, 2], first), ([2, 1], second)] {
            let mut w = typing();
            w.app.phone = true;
            let places = [Pos2::new(24.0, w.key("1").y), w.key("9")];
            for id in ids {
                w.draw(touch(id, Start, places[id as usize - 1]));
                w.run(if id == 1 { rest } else { 0.5 });
            }
            for id in ids {
                w.draw(touch(id, End, places[id as usize - 1]));
            }
            w.run(1.0);
            assert_eq!(w.app.pages.typed(), typed, "{ids:?} {rest}");
            assert!(!w.ctx.input(|i| i.pointer.has_pointer()), "{ids:?} {rest}: no key stays lit");
        }
    }
    let (mut w, _) = phone();
    let at = w.place(t().all_off).center();
    asked();
    w.touch(Start, at);
    w.time += 2.0;
    w.touch(End, at);
    w.run(0.2);
    assert_eq!(asked(), [Do::AllOff]);
}

/// A slider that reaches to the edge is not set by the finger that only stops the page.
#[test]
fn a_finger_that_stops_the_page_sets_no_slider() {
    use egui::TouchPhase::{End, Move, Start};
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=sync;lang=de;phone");
    let at = Pos2::new(30.0, w.place("Helligkeit").bottom() + 20.0);
    for glides in [false, true] {
        if glides {
            w.stroke(Pos2::new(50.0, 500.0), Pos2::new(50.0, 440.0), End);
        }
        w.touch(Start, at);
        for n in 1..=6 {
            w.touch(Move, at + vec2(25.0 * n as f32, 0.0));
        }
        assert_eq!(w.app.brightness.is_none(), glides);
        w.touch(End, at + vec2(150.0, 0.0));
        w.run(1.0);
    }
}

/// On a slow phone the end of one stroke and the beginning of the next come together. The system may take one of them.
#[test]
fn strokes_that_meet_in_one_picture_count_each_for_itself() {
    use egui::TouchPhase::{Cancel, End, Move, Start};
    let at = |up: f32| Pos2::new(12.0, 500.0 - up);
    let one = |phase, up| [finger(Start, at(0.0)), finger(Move, at(up)), finger(phase, at(up))].concat();
    for (phases, level) in [([End, Cancel], 0.6), ([Cancel, End], 0.55), ([End, End], 0.65)] {
        let all = [one(phases[0], 40.0), one(phases[1], 20.0)].concat();
        for cut in 0..all.len() {
            let mut w = at_the_edge(0.0);
            w.draw(all[..cut].to_vec());
            w.draw(all[cut..].to_vec());
            w.run(1.0);
            assert!((given().unwrap() - level).abs() < 0.01, "{phases:?} {cut}: {:?}", given());
        }
    }
}

#[test]
fn the_gauge_is_whole_and_goes_again() {
    // Held sideways with very large writing there is little place.
    for (width, height, left) in [(440.0, 900.0, 0.0), (420.0, 180.0, 40.0)] {
        let mut w = at_the_edge(left);
        (w.width, w.height) = (width, height);
        w.draw(vec![]);
        w.touch(egui::TouchPhase::Start, Pos2::new(left + 12.0, 150.0));
        w.touch(egui::TouchPhase::Move, Pos2::new(left + 12.0, 50.0));
        let gauge = |w: &Window| w.written.iter().find(|t| t.0 == "75 %").map(|t| t.1);
        let there = gauge(&w).expect("the gauge is there");
        assert!(there.left() > left && there.top() > 0.0 && there.bottom() < height, "{there:?}");
        w.run(3.0);
        assert!(gauge(&w).is_some(), "as long as the finger rests");
        w.touch(egui::TouchPhase::End, Pos2::new(left + 12.0, 50.0));
        w.run(0.5);
        assert!(gauge(&w).is_some());
        w.run(0.5);
        assert!(gauge(&w).is_none());
    }
    // Nothing but the gauge itself wakes the window up here.
    let mut w = Window::new(Phase::Ready, false, Page::Devices, "");
    w.app.phone = true;
    w.run(3.0);
    w.stroke(Pos2::new(12.0, 500.0), Pos2::new(12.0, 400.0), egui::TouchPhase::End);
    let (start, mut pictures) = (w.time, 0);
    while w.next < Duration::from_secs(5) {
        w.time += w.next.as_secs_f64().max(0.016) - 0.1;
        w.draw(vec![]);
        pictures += 1;
        assert!(pictures < 40, "{:?}", w.next);
    }
    assert!((0.7..1.0).contains(&(w.time - start)), "{}", w.time - start);
    assert!(!w.written.iter().any(|t| t.0 == "75 %"));
}

/// For example for the way home, which begins at the lower edge.
#[test]
fn a_stroke_that_the_system_takes_leaves_the_display_as_it_was() {
    let (from, to) = (Pos2::new(12.0, 500.0), Pos2::new(12.0, 400.0));
    let mut w = at_the_edge(0.0);
    w.stroke(from, to, egui::TouchPhase::Cancel);
    assert_eq!(given(), None, "the phone decides as before");
    w.stroke(from, to, egui::TouchPhase::End);
    let set = given();
    w.stroke(to, from, egui::TouchPhase::Cancel);
    assert_eq!(given(), set);
    // All within one picture.
    w.draw([finger(egui::TouchPhase::Start, to), finger(egui::TouchPhase::Move, from), finger(egui::TouchPhase::Cancel, from)].concat());
    w.draw(vec![]);
    assert_eq!(given(), set);
    // After a long time away the phone decides again, after a short one the display stays dark.
    for (hours, level) in [(1, set), (3, None)] {
        w.app.shown = SystemTime::now() - Duration::from_secs(hours * 3600);
        w.app.come_back(&w.ctx.clone());
        assert_eq!(given(), level, "after {hours} hours");
    }
    // The phone was switched off under the finger, and that it is gone was told only the next morning.
    for (phase, at) in [(egui::TouchPhase::Cancel, from), (egui::TouchPhase::End, from), (egui::TouchPhase::Move, to)] {
        w.stroke(from, to, egui::TouchPhase::End);
        w.touch(egui::TouchPhase::Start, to);
        w.touch(egui::TouchPhase::Move, from);
        let mut late = RawInput { time: Some(w.time), events: finger(phase, at), ..Default::default() };
        eframe::App::raw_input_hook(&mut w.app, &w.ctx.clone(), &mut late);
        w.app.shown = SystemTime::now() - Duration::from_secs(9 * 3600);
        w.app.come_back(&w.ctx.clone());
        w.draw(vec![]);
        assert_eq!(given(), None, "{phase:?}");
        w.touch(egui::TouchPhase::End, at);
        w.app.display.release(&mut w.app.finger);
    }
    // Or the finger is still there and strokes on.
    for (last, stays) in [(egui::TouchPhase::Cancel, false), (egui::TouchPhase::End, true)] {
        w.stroke(from, to, egui::TouchPhase::End);
        w.touch(egui::TouchPhase::Start, to);
        w.touch(egui::TouchPhase::Move, from);
        w.app.shown = SystemTime::now() - Duration::from_secs(9 * 3600);
        w.app.come_back(&w.ctx.clone());
        w.touch(egui::TouchPhase::Move, to);
        w.touch(last, to);
        w.draw(vec![]);
        assert_eq!(given().is_some(), stays, "{last:?}");
        w.app.display.release(&mut w.app.finger);
    }
}

#[test]
fn a_finger_on_the_colours_leaves_the_last_one() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;room;lang=de");
    let field = w.place("Wohnzimmer: Farbe");
    asked();
    w.stroke(field.left_center() + vec2(60.0, 0.0), field.right_center() - vec2(40.0, 0.0), egui::TouchPhase::End);
    w.run(0.1);
    let sent = asked();
    let Some(Do::Set { want, moving: false, .. }) = sent.last() else { panic!("{sent:?}") };
    assert!(matches!(want.tone, Some(crate::bridge::Tone::Colour(hue, _)) if hue > 0.8), "{sent:?}");
}

#[test]
fn a_finger_that_is_taken_away_presses_nothing_and_a_slow_one_does() {
    for (rest, slip, end, pressed) in [(0.4, 0.0, egui::TouchPhase::Cancel, false), (0.4, 7.5, egui::TouchPhase::End, true), (0.1, 7.5, egui::TouchPhase::End, true)] {
        let (mut w, _) = phone();
        let at = w.place(t().all_off).center();
        w.touch(egui::TouchPhase::Start, at);
        w.touch(egui::TouchPhase::Move, at + vec2(slip, 0.0));
        w.run(rest);
        w.touch(egui::TouchPhase::Move, at + vec2(slip, 0.4));
        w.touch(end, at + vec2(slip, 0.4));
        w.run(0.2);
        assert_eq!(asked() == [Do::AllOff], pressed, "{rest} {slip} {end:?}");
        assert!(!w.ctx.input(|i| i.pointer.any_down()));
    }
}

/// Without this picture the button under a finger that keeps quite still would never go down.
#[test]
fn the_window_wakes_up_for_a_resting_finger() {
    let mut w = Window::new(Phase::Ready, false, Page::Devices, "");
    w.run(3.0);
    w.touch(egui::TouchPhase::Start, Pos2::new(300.0, 500.0));
    let start = w.time;
    for _ in 0..40 {
        let rest = w.time - start;
        if w.ctx.input(|i| i.pointer.any_down()) {
            assert!((0.29..0.4).contains(&rest), "{rest}");
            return;
        }
        assert!(w.next.as_secs_f64() <= 0.31, "nothing more after {rest}");
        w.time += w.next.as_secs_f64().max(0.016) - 0.1;
        w.draw(vec![]);
    }
    panic!("never pressed");
}

#[test]
fn two_thumbs_type_every_key() {
    let mut w = typing();
    let (one, nine) = (w.key("1"), w.key("9"));
    use egui::TouchPhase::{End, Start};
    let touch = |id, phase, pos| vec![Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(id), phase, pos, force: None }];
    for (id, phase, at) in [(1, egui::TouchPhase::Start, one), (2, egui::TouchPhase::Start, nine), (1, egui::TouchPhase::End, one), (2, egui::TouchPhase::End, nine)] {
        w.time -= 0.05;
        w.draw(touch(id, phase, at));
    }
    w.run(0.2);
    assert_eq!(w.app.pages.typed(), "19");
    // The first one already rests on its key.
    w.draw(touch(3, Start, one));
    w.run(0.4);
    w.draw(touch(4, Start, nine));
    w.draw(touch(4, End, nine));
    w.draw(touch(3, End, one));
    w.run(0.2);
    assert_eq!(w.app.pages.typed(), "1919");
    // The second one comes and goes within one picture.
    w.draw(touch(5, Start, one));
    w.time -= 0.05;
    w.draw([touch(6, Start, nine), touch(6, End, nine)].concat());
    w.draw(touch(5, End, one));
    w.run(0.2);
    assert_eq!(w.app.pages.typed(), "191919");
    // A whole tap in one picture, twice.
    w.draw([touch(7, Start, one), touch(7, End, one), touch(8, Start, nine), touch(8, End, nine)].concat());
    w.run(0.2);
    assert_eq!(w.app.pages.typed(), "19191919");
}

#[test]
fn a_page_stays_under_a_finger_that_only_strokes() {
    let mut w = Window::new(silent(), false, Page::Hue, "");
    w.stroke(Pos2::new(200.0, 500.0), Pos2::new(200.0, 400.0), egui::TouchPhase::End);
    w.app.worker.shared().phase = Phase::Ready;
    w.draw(vec![]);
    assert_eq!((w.app.here, w.app.pages.page), (true, Page::Hue));
}

/// Else the Back of a phone would try to close it for ever.
#[test]
fn a_room_that_is_gone_is_not_open() {
    for demo in ["page=hue;lang=de", ""] {
        let mut w = Window::new(Phase::Ready, true, Page::Hue, demo);
        w.app.pages.room = Some(Target::Room("gone".into()));
        w.draw(vec![]);
        assert_eq!(w.app.pages.room, None);
    }
}

#[test]
fn the_theme_waits_until_the_film_is_over() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "");
    w.app.look.auto.on = true;
    w.app.worker.shared().status.as_mut().unwrap().execution.sync_active = false;
    w.app.cinema.shared().film = Some(true);
    w.draw(vec![]);
    let view = View::of(&w.app.cinema, &Default::default(), None, None);
    assert!(view.film);
    w.app.cinema.shared().film = Some(false);
    assert!(!View::of(&w.app.cinema, &Default::default(), None, None).film);
}

fn bridge(id: &str) -> crate::devices::Found {
    crate::devices::Found::Bridge { about: crate::bridge::About { name: format!("Bridge {id}"), id: id.into() }, host: format!("{id}.invalid") }
}

fn tv(host: &str) -> crate::devices::Found {
    crate::devices::Found::Device(crate::devices::Device::new(Role::Tv, crate::devices::Kind::AndroidTv, host, "TV"))
}

/// Something else lies where one of the keys for pairing was: the second half of a double click must not reach it, wherever it is.
#[test]
fn a_double_click_on_a_key_for_pairing_reaches_nothing_behind_it() {
    let waits = Need::Now(cinema::Step::Button);
    let keys = [
        (Page::Sync, t().later, Some(Need::New)),
        (Page::Sync, t().pair, Some(Need::New)),
        (Page::Hue, t().to_devices, None),
        (Page::Devices, t().not_wanted, Some(Need::New)),
        (Page::Devices, "Hue Bridge koppeln", Some(Need::New)),
        (Page::Devices, t().pair, Some(Need::New)),
        (Page::Devices, t().cancel, Some(waits)),
    ];
    for (page, key, state) in keys {
        for height in [500.0, 760.0, 900.0] {
            for (pause, reaches) in [(0.08, false), (0.35, false), (0.7, true)] {
                let mut w = Window::new(Phase::Ready, true, page, "");
                w.height = height;
                state.into_iter().for_each(|s| w.app.cinema.lists(s));
                let at = w.place(key).center();
                w.run(1.2);
                w.tap(at, true);
                w.run(pause);
                w.time -= 0.084;
                w.draw(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
                assert_eq!(w.ctx.input(|i| i.pointer.primary_pressed()), reaches, "{key}, {height} high, after {pause} s");
            }
        }
    }
}

/// A double click on × sends only this one away, not the next one, which has moved to its place.
#[test]
fn a_double_click_on_a_cross_sends_only_one_away() {
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    ["a", "b", "c"].into_iter().for_each(|id| w.app.cinema.shows(bridge(id), Need::New));
    w.place(t().not_wanted);
    let top = w.draw(vec![]).iter().filter(|c| c.0 == t().not_wanted).map(|c| c.1.center()).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    w.tap(top, true);
    w.run(0.12);
    w.tap(top, true);
    w.run(0.2);
    let left: Vec<String> = w.app.cinema.shared().open.iter().map(|o| o.what.id().to_owned()).collect();
    assert_eq!(left, ["b", "c"]);
}

/// Of two televisions somebody has to choose one, so the large key does not speak of them. It never does nothing.
#[test]
fn the_large_key_offers_only_what_it_does() {
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    ["tv1.invalid", "tv2.invalid"].into_iter().for_each(|h| w.app.cinema.shows(tv(h), Need::New));
    let keys = |w: &mut Window| { w.place(t().theme); w.draw(vec![]).into_iter().map(|c| c.0).collect::<Vec<_>>() };
    let shown = keys(&mut w);
    assert!(shown.iter().any(|k| k.starts_with(t().look_for)) && !shown.iter().any(|k| k.starts_with(t().pair_all)), "{shown:?}");
    w.app.cinema.lists(Need::New);
    assert!(keys(&mut w).iter().any(|k| k.starts_with("Hue Bridge koppeln")));
    w.app.cinema.shared().open.last_mut().unwrap().state = Need::Done;
    let shown = keys(&mut w);
    assert!(shown.iter().any(|k| k.starts_with(&format!("{}. {}", t().done, t().done_but_tvs))), "{shown:?}");
    assert!(shown.iter().any(|k| k == t().look_on), "the search stays within reach: {shown:?}");
}

/// The code of a television is worth nothing any more when it shows a new one.
#[test]
fn an_old_code_does_not_stay_in_its_field() {
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    w.app.cinema.shows(tv("tv.invalid"), Need::Now(cinema::Step::Code { wrong: false }));
    *w.app.pages.code() = "1A2B3C".into();
    w.draw(vec![]);
    assert_eq!(w.app.pages.code(), "1A2B3C");
    w.app.cinema.shared().open[0].state = Need::Now(cinema::Step::Code { wrong: true });
    w.draw(vec![]);
    assert_eq!(w.app.pages.code(), "1A2B3C", "it may be corrected");
    w.app.cinema.shared().open[0].state = Need::Now(cinema::Step::Preparing);
    w.draw(vec![]);
    assert_eq!(w.app.pages.code(), "");
}

/// The box has no power: after five seconds it counts as missing, and the rooms stay where they are until the page is left.
#[test]
fn the_rooms_do_not_jump_when_the_box_is_given_up() {
    let mut w = Window::new(silent(), true, Page::Hue, "");
    w.app.cinema.lists(Need::New);
    let before = w.place(t().no_bridge_yet).top();
    w.app.started = Instant::now() - Duration::from_secs(6);
    w.draw(vec![]);
    assert!(!w.app.here);
    w.app.cinema.shared().note = None; // it may say that another test was writing the same file at that moment
    assert_eq!(w.place(t().no_bridge_yet).top(), before);
    w.press_key(t().devices);
    w.press_key(t().light);
    assert!(w.place(t().no_bridge_yet).top() < before, "nothing is kept free for a box that is not there");
}

/// What the window tells about the page with the devices, and what its keys do.
#[test]
fn what_is_done_goes_when_the_page_is_left() {
    // Somewhere else.
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    w.app.cinema.lists(Need::Done);
    w.press_key(t().light);
    assert!(w.app.cinema.shared().open.is_empty());
    // With the large key, to the first page.
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    w.app.cinema.lists(Need::Done);
    w.place(t().done);
    w.run(1.2);
    w.press(t().done);
    assert_eq!((w.app.pages.page, w.app.cinema.shared().open.is_empty()), (Page::Sync, true));
    // That is the page that somebody has chosen, not always the one of the box.
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    w.app.cinema.shared().home.first = First::Light;
    w.app.cinema.lists(Need::Done);
    w.place(t().done);
    w.run(1.2);
    w.press(t().done);
    assert_eq!(w.app.pages.page, Page::Hue);
    // The line above the bar is sent away: it stays listed among the devices.
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
    w.app.cinema.lists(Need::New);
    w.press(t().later);
    w.place(t().theme);
    assert!(!w.draw(vec![]).iter().any(|c| c.0 == t().pair));
    let s = w.app.cinema.shared();
    assert_eq!((s.open.len(), &s.home.quiet[..]), (1, &["a".to_owned()][..]));
}

/// The bar: always the same three keys in the same order, whatever is found or chosen. The round number tells what is open.
#[test]
fn the_bar_stays_as_it_is() {
    let mut w = Window::new(Phase::NotPaired, false, Page::Hue, "");
    w.app.cinema.lists(Need::New);
    w.app.cinema.shows(bridge("b"), Need::Done);
    let in_order = |w: &mut Window| w.key(t().light).x < w.key("Sync Box").x && w.key("Sync Box").x < w.key(t().devices).x;
    let number = |w: &Window| View::of(&w.app.cinema, &Default::default(), None, None).still_open();
    assert_eq!((in_order(&mut w), number(&w)), (true, 1));
    w.app.cinema.shows(crate::devices::Found::SyncBox { host: "127.0.0.1:9".into() }, Need::New);
    assert_eq!((in_order(&mut w), number(&w)), (true, 2));
    for (first, here) in [(First::Sync, true), (First::Light, true), (First::Auto, true), (First::Sync, false)] {
        (w.app.cinema.shared().home.first, w.app.here) = (first, here);
        assert!(in_order(&mut w), "{first:?} {here}");
    }
}

/// On a narrow phone: the line above the bar stays above it, and no words lie under a key.
#[test]
fn nothing_overlaps_on_a_narrow_phone() {
    for width in [360.0, 380.0, 440.0] {
        for (state, more) in [(Need::New, true), (Need::New, false), (Need::Now(cinema::Step::Button), true)] {
            let mut w = Window::new(Phase::Ready, true, Page::Sync, "");
            (w.width, w.height) = (width, 2000.0);
            w.app.cinema.lists(state);
            if more {
                w.app.cinema.shows(bridge("b"), state);
            }
            let bar = w.key(t().light).y - 28.0 - 14.0; // the key is 56 high, and the glass goes on 14 below the words
            let shown = w.draw(vec![]);
            let words = shown.iter().filter(|c| c.1.top() > 1700.0 && c.1.center().y < bar);
            assert!(words.clone().count() >= 2 && words.clone().all(|c| c.1.bottom() <= bar), "{width} {state:?}: {shown:?}");
        }
        let mut w = Window::new(Phase::Forgotten, true, Page::Devices, "");
        (w.width, w.height) = (width, 2000.0);
        w.app.cinema.lists(Need::Missed);
        w.app.cinema.shows(tv("tv.invalid"), Need::Now(cinema::Step::Code { wrong: false }));
        w.place(t().theme);
        let shown = w.draw(vec![]);
        assert!(shown.iter().all(|c| c.1.right() <= width - 16.0), "{width}: {shown:?}");
        // The switch and the pause of a device have room beside each other.
        let mut w = Window::new(Phase::Ready, true, Page::Devices, "page=devices");
        (w.width, w.height) = (width, 2000.0);
        let (switch, key) = (w.place(t().takes_part), w.place(t().shorter));
        assert!(switch.right() + 4.0 <= key.left() && (switch.center().y - key.center().y).abs() < 20.0, "{width}: {switch:?} {key:?}");
    }
}

/// In another network every page says so at the same place, and nothing there speaks of pairing. The devices stay in the list.
#[test]
fn another_network_is_said_on_every_page() {
    for page in [Page::Sync, Page::Hue, Page::Devices] {
        for (net, title) in [(Net::Elsewhere, t().elsewhere), (Net::Nowhere, t().nowhere)] {
            let mut w = Window::new(silent(), true, page, "");
            w.app.cinema.lists(Need::New);
            assert!(w.words().iter().all(|c| c != title));
            {
                let mut s = w.app.cinema.shared();
                (s.net, s.far) = (net, true);
                let id = "001788FFFE00000A";
                s.home.bridges.push(crate::bridge::Paired { id: id.into(), name: "Upstairs".into(), host: "127.0.0.1:9".into(), key: "k".into(), cert_sha256: None });
                s.bridges.push(crate::bridge::demo(id));
            }
            let words = w.words();
            assert!(words.iter().any(|c| c == title), "{page:?}: {words:?}");
            let lines = words.iter().filter(|c| *c == t().not_reached).count();
            assert_eq!(lines, if page == Page::Devices { 2 } else { 0 }, "{page:?}: {words:?}");
            let speaks = [t().silent, t().offline, t().no_bridge_yet, t().connecting];
            assert!(!words.iter().any(|c| speaks.iter().any(|s| c.contains(s))), "{page:?}: {words:?}");
            assert_eq!(words.iter().any(|c| c.contains(t().was_found)), page == Page::Devices, "{words:?}");
            // The way to the Wi-Fi is there only on a phone.
            assert!(!words.iter().any(|c| c == t().choose_wifi));
            w.app.phone = true;
            w.press(t().choose_wifi);
            // While devices are being switched the page with the key to stop it comes first.
            w.app.cinema.shared().running = Some(true);
            assert!(w.words().iter().all(|c| c != title));
        }
    }
}

/// Somebody else at the address of a paired device in another network: nobody is asked to pair again, no page changes, nothing is written down.
#[test]
fn a_stranger_elsewhere_changes_nothing() {
    let mut w = Window::new(Phase::Failed(Error::WrongCertificate), true, Page::Sync, "");
    w.app.started -= Duration::from_secs(60);
    w.app.cinema.shared().far = true;
    let words = w.words();
    assert!(w.app.here && w.app.cinema.shared().home.here && w.app.pages.page == Page::Sync);
    assert!(w.app.cinema.shared().open.is_empty() && !words.iter().any(|c| c == t().wrong_cert), "{words:?}");
    // At home it is the box that was changed.
    w.app.cinema.shared().far = false;
    w.words();
    assert!(!w.app.here && w.app.cinema.shared().open.len() == 1);
}

/// The hint comes and goes by itself. A press in this moment was meant for what lay there before.
#[test]
fn a_press_while_the_hint_comes_or_goes_does_nothing() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;phone");
    let room = w.place("Küche: ").center();
    asked();
    w.app.demo.as_mut().unwrap().net = Net::Elsewhere;
    w.draw(vec![]);
    w.click(room);
    assert_eq!(asked(), []);
    w.app.demo.as_mut().unwrap().net = Net::Home;
    w.draw(vec![]);
    w.click(room);
    assert!(asked().is_empty() && w.app.pages.room.is_none());
    w.time += 1.0;
    w.click(room);
    assert!(w.app.pages.room.is_some());
}

/// The hint covers an open room, so Back leaves the app instead of closing something that nobody sees.
#[test]
fn back_leaves_the_app_while_the_hint_covers_a_room() {
    let mut w = Window::new(Phase::Ready, true, Page::Hue, "page=hue;room;phone");
    w.place(t().back);
    assert!(w.app.opened(&w.ctx));
    for net in [Net::Elsewhere, Net::Nowhere] {
        w.app.demo.as_mut().unwrap().net = net;
        w.run(1.0);
        assert!(!w.app.opened(&w.ctx));
        w.app.demo.as_mut().unwrap().net = Net::Home;
        w.place(t().back);
        assert!(w.app.opened(&w.ctx), "at home the room is still open");
    }
}

/// The hint comes or goes while somebody types an address: the keys stay, and what is typed gets into the field.
#[test]
fn typing_goes_on_when_the_hint_comes_or_goes() {
    for (width, height) in [(462.0, 740.0), (360.0, 699.0), (880.0, 500.0)] {
        for (before, then) in [(Net::Home, Net::Elsewhere), (Net::Elsewhere, Net::Home)] {
            let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=devices;searched;phone");
            (w.width, w.height) = (width, height);
            w.app.look.pad = true;
            w.app.demo.as_mut().unwrap().net = before;
            let label = w.place(t().nothing_new);
            let down = (label.bottom() + 60.0 - w.app.bar).max(0.0);
            w.draw(vec![Event::PointerMoved(Pos2::new(200.0, 300.0))]);
            w.draw(vec![Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -down), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
            w.run(1.5);
            let label = w.place(t().nothing_new);
            w.click(Pos2::new(label.left() + 60.0, label.bottom() + 28.0));
            w.run(0.3);
            assert!(pad::is_open(&w.ctx), "{width} {before:?}");
            let key = w.draw(vec![]).iter().rfind(|c| c.0 == "7").unwrap().1.center();
            asked();
            w.app.demo.as_mut().unwrap().net = then;
            w.run(0.2);
            w.tap(key, true);
            w.run(0.2);
            assert!(pad::is_open(&w.ctx) && w.app.pages.address == "7", "{width} {before:?}: {:?}", w.app.pages.address);
            assert_eq!(asked(), []);
            w.run(0.5);
            let field = w.place(t().nothing_new).bottom() + 28.0;
            assert!(field > 18.0 && field + 18.0 < w.app.bar, "{width} {before:?}: the field is at {field}, seen is all up to {}", w.app.bar);
        }
    }
}

/// The line of a Bridge says how many rooms it has, or on a narrow phone only its name, but never half a word.
#[test]
fn the_line_of_a_bridge_is_not_cut() {
    for (width, line) in [(360.0, "Wohnzimmer"), (380.0, "Wohnzimmer · 7 "), (462.0, "Wohnzimmer · 7 ")] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=devices;phone");
        (w.width, w.height) = (width, 2000.0);
        let words = w.words();
        assert!(words.iter().any(|c| if width == 360.0 { c == line } else { c.starts_with(line) && c.ends_with(t().rooms) }), "{width}: {words:?}");
        assert!(!words.iter().any(|c| c.ends_with('…')), "{width}: {words:?}");
    }
}

/// A Bridge whose lamps are in no room: they stand below the rooms, or alone, and its line does not say "0 rooms".
#[test]
fn lamps_without_a_room_are_shown() {
    let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=hue;loose");
    w.height = 2000.0;
    let heading = |w: &mut Window| { w.words(); w.draw(vec![]).into_iter().filter(|c| c.0.starts_with(t().no_room)).map(|c| c.1).collect::<Vec<_>>() };
    let [below] = heading(&mut w)[..] else { panic!("one heading") };
    assert!(w.place("Wohnzimmer").bottom() < below.top() && below.bottom() < w.place("Flur oben").top());
    // A press on the key at its end opens its colours, and one more closes them.
    let words = w.words().len();
    let lamp = w.place(&format!("Flur oben: {}", t().more_colour)).center();
    w.click(lamp);
    assert!(w.words().len() > words);
    w.run(1.0);
    w.click(lamp);
    assert_eq!(w.words().len(), words);

    let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=hue;loose;roomless");
    assert_eq!(heading(&mut w).len(), 1);
    assert!(w.words().iter().any(|c| c.starts_with(t().all_off)) && !w.words().iter().any(|c| c.starts_with(t().rooms)));
    assert!(w.words().iter().any(|c| c.starts_with("Treppe")));

    let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=hue;loose;zones");
    w.height = 2000.0;
    let headings: Vec<_> = w.words().into_iter().filter(|c| [t().rooms, t().zones, t().no_room].iter().any(|h| c.starts_with(h))).collect();
    assert!(headings.len() == 2 && headings.contains(&"Zonen · 4 an".into()) && headings.contains(&"Ohne Raum · 2 an".into()), "{headings:?}");

    for (demo, width, line) in [("loose", 440.0, "Hue Bridge Haus · 3 Lampen"), ("loose", 380.0, "Haus · 3 Lampen"), ("roomless", 440.0, "Wohnzimmer · keine Lampen")] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, &format!("page=devices;{demo}"));
        (w.width, w.height) = (width, 2000.0);
        assert!(w.words().contains(&line.to_owned()), "{width}: {:?}", w.words());
    }
}

/// The last room goes away while it is open, there or on another page: the page with the lamps is whole, and Back leaves the app.
#[test]
fn no_room_stays_open_that_is_gone() {
    for over in [false, true] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=hue;loose;room");
        w.words();
        assert!(w.app.pages.room.is_some() && w.app.opened(&w.ctx));
        if over {
            w.press_key(t().devices);
        }
        w.app.demo.as_mut().unwrap().roomless = true;
        w.words();
        if over {
            w.press_key(t().light);
        }
        assert!(w.words().iter().any(|c| c.starts_with(t().no_room)));
        assert!(w.words().iter().any(|c| c.starts_with(t().sync_running)) && !w.app.opened(&w.ctx), "{over}: {:?}", w.words());
    }
}

/// What was just paired stays above, and there too its type can be corrected.
#[test]
fn the_type_can_be_corrected_right_after_pairing() {
    use crate::devices::{Device, Found, Kind, Role};
    for width in [360.0, 440.0] {
        let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
        (w.width, w.height) = (width, 2000.0);
        let d = Device::new(Role::Tv, Kind::AndroidTv, "x", "Alpha");
        w.app.cinema.shared().home.devices.insert(0, d.clone());
        w.app.cinema.shows(Found::Device(d), Need::Done);
        let title = w.place(t().change_kind);
        assert!(title.height() >= 44.0 && title.right() < w.place(t().paired).left(), "{width}: {title:?}");
        w.click(title.center());
        assert!(w.words().contains(&t().what_is_it.to_owned()));
        assert!(w.place(t().tv).left() > 16.0 && w.place(t().player).right() < width - 16.0);
        w.run(1.0);
        w.press_key(t().player);
        let d = w.app.cinema.shared().home.devices.iter().find(|d| d.host == "x").cloned().unwrap();
        assert_eq!((d.role, d.pause), (Role::Player, 8));
        let words = w.words();
        assert!(words.contains(&t().player.to_owned()) && !words.contains(&t().tv.to_owned()) && !words.contains(&t().what_is_it.to_owned()), "{words:?}");
    }
}

/// A second tap must not choose, also when a question above has gone with the first and everything has moved.
#[test]
fn a_double_tap_on_a_name_chooses_nothing() {
    use crate::devices::{Device, Kind, Role::{Amplifier, Player, SyncBox, Tv}};
    for x in [90.0, 150.0, 180.0] {
        let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
        (w.width, w.height) = (380.0, 1400.0);
        let all = [(Tv, Kind::AndroidTv, "a", "One"), (Tv, Kind::AndroidTv, "b", "Two"), (Amplifier, Kind::Lyngdorf, "c", "Sound"), (Player, Kind::Dune, "e", "Player"), (SyncBox, Kind::SyncBox, "", "")];
        w.app.cinema.shared().home.devices = all.map(|(role, kind, host, name)| Device::new(role, kind, host, name)).to_vec();
        w.app.cinema.shared().states.insert("a".into(), cinema::State::Forgot);
        w.place(t().devices);
        let first = |w: &mut Window, name: &str| w.draw(vec![]).into_iter().filter(|c| c.0 == name).map(|c| c.1).min_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
        let cross = first(&mut w, t().remove);
        w.click(cross.center());
        w.run(1.0);
        w.place(t().cancel);
        let before = w.app.cinema.shared().home.devices.clone();
        let title = first(&mut w, t().change_kind);
        for _ in 0..2 {
            w.tap(Pos2::new(x, title.top() + 25.0), true);
            w.run(0.1);
        }
        w.run(0.5);
        assert!(first(&mut w, t().change_kind).top() < title.top() - 30.0, "the question above has gone");
        assert_eq!(w.app.cinema.shared().home.devices, before, "{x}");
    }
}

/// Not every device says truly what it is: a press on its name lets somebody choose, also on a narrow phone.
#[test]
fn the_type_of_a_device_can_be_corrected() {
    use crate::devices::{Device, Kind, Role::{Amplifier, Player, SyncBox, Tv}};
    let mut w = Window::new(Phase::Ready, true, Page::Devices, "");
    (w.width, w.height) = (360.0, 2000.0);
    let all = [(Tv, Kind::AndroidTv, "a", "Alpha"), (Tv, Kind::AndroidTv, "b", "Bravo"), (Amplifier, Kind::Lyngdorf, "c", "Sound"), (SyncBox, Kind::SyncBox, "d", "HSB2")];
    w.app.cinema.shared().home.devices = all.map(|(role, kind, host, name)| Device::new(role, kind, host, name)).to_vec();
    let is = |w: &Window| w.app.cinema.shared().home.devices.iter().map(|d| (d.name.clone(), d.role, d.pause)).collect::<Vec<_>>();
    let before = is(&w);
    // From top to bottom.
    let keys = |w: &mut Window, name: &str| {
        w.place(t().devices);
        let mut all: Vec<Rect> = w.draw(vec![]).into_iter().filter(|c| c.0 == name).map(|c| c.1).collect();
        all.sort_by(|a, b| a.top().total_cmp(&b.top()));
        all
    };
    let titles = keys(&mut w, t().change_kind);
    assert_eq!(titles.len(), 3, "the Sync Box is what it is");
    let crosses = keys(&mut w, t().remove);
    assert!(titles.iter().zip(&crosses).all(|(a, b)| a.right() < b.left() && a.height() >= 44.0), "{titles:?} {crosses:?}");

    // It opens, and goes again without a choice: with the same key, with the cross of another device, and with the page.
    w.click(titles[0].center());
    let choice = [t().tv, t().amplifier, t().player].map(|name| keys(&mut w, name).first().copied().unwrap_or_else(|| panic!("no {name}")));
    assert!(choice[0].left() > 16.0 && choice[2].right() < 360.0 - 16.0 && choice[0].right() < choice[1].left() && choice[1].right() < choice[2].left(), "{choice:?}");
    assert_eq!(keys(&mut w, t().change_kind).len(), 3);
    w.run(1.0);
    w.click(titles[0].center());
    assert!(keys(&mut w, t().player).is_empty());
    w.run(1.0);
    w.click(titles[1].center());
    w.run(1.0);
    w.click(crosses[0].center());
    assert!(keys(&mut w, t().player).is_empty());
    w.run(1.0);
    w.click(titles[1].center());
    assert_eq!((keys(&mut w, t().player).len(), keys(&mut w, t().cancel).len()), (1, 0), "one question at a time");
    w.press_key(t().light);
    w.press_key(t().devices);
    assert!(keys(&mut w, t().player).is_empty());
    w.run(1.0);
    w.click(crosses[0].center());
    assert_eq!(keys(&mut w, t().cancel).len(), 1);
    w.press_key(t().light);
    w.press_key(t().devices);
    assert!(keys(&mut w, t().cancel).is_empty());
    assert_eq!(is(&w), before);

    // The player goes behind the amplifier, and gets the pause of a player.
    w.run(1.0);
    w.click(titles[0].center());
    w.run(1.0);
    w.press_key(t().player);
    let player = |pause| ("Alpha".to_owned(), Player, pause);
    assert_eq!(is(&w), [before[1].clone(), before[2].clone(), player(8), before[3].clone()]);
    assert!(keys(&mut w, t().player).is_empty());
    // A pause that somebody has chosen stays.
    w.app.cinema.shared().home.devices[2].pause = 20;
    w.app.cinema.is_a("a", Tv);
    assert_eq!(is(&w)[1], ("Alpha".to_owned(), Tv, 20));
    w.app.cinema.is_a("d", Tv);
    w.app.cinema.is_a("nobody", Tv);
    assert_eq!(is(&w).len(), 4);
    assert_eq!(is(&w)[3], before[3]);
}

/// After a search on a phone 360 points wide the glass keeps the margin of the page.
#[test]
fn the_field_for_an_address_fits_on_a_narrow_phone() {
    for width in [360.0, 380.0, 462.0] {
        let mut w = Window::new(Phase::Ready, true, Page::Sync, "page=devices;searched;phone");
        (w.width, w.height) = (width, 2000.0);
        w.app.look.pad = true;
        let search = w.place(t().search);
        assert!(search.right() <= width - 16.0 - 14.0 + 0.5, "{width}: {search:?}");
        let last = w.draw(vec![]).iter().map(|c| c.1.right()).fold(0.0, f32::max);
        assert!(last <= width - 16.0 + 0.5, "{width}: {last}");
    }
}

/// The pages fill the screen of a phone and of a tablet, upright and on its side.
#[test]
fn the_pages_fill_a_phone_and_a_tablet() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(near(fill(vec2(448.0, 998.0), 1.0), 1.18), "a large phone");
    assert!(near(fill(vec2(360.0, 640.0), 1.0), 1.0) && near(fill(vec2(384.0, 700.0), 1.0), 1.0), "a small one stays as it was");
    assert!(near(fill(vec2(800.0, 1280.0), 1.0), 1.73) && near(fill(vec2(1280.0, 800.0), 1.0), 1.455), "a tablet");
    assert!(near(fill(vec2(998.0, 448.0), 1.0), 1.134), "a phone on its side");
    assert!(near(fill(vec2(448.0, 998.0), 1.3), 448.0 / 360.0), "larger writing, as long as the pages fit");
    assert!(near(fill(vec2(800.0, 1280.0), 1.3), 1.73) && near(fill(vec2(320.0, 600.0), 1.0), 320.0 / 360.0));
}

/// Without a box, and before a scene was used, the key for all lamps is what stands in the left half.
#[test]
fn no_half_is_empty() {
    let mut w = Window::new(Phase::NotPaired, false, Page::Hue, "page=hue;nobox;unused;phone");
    (w.width, w.height) = (880.0, 550.0);
    assert!(w.card("Arbeitszimmer").left() > 440.0 && w.place(t().all_off).right() < 440.0);
    let mut w = Window::new(Phase::NotPaired, false, Page::Hue, "page=hue;room;nobox;unused;phone");
    (w.width, w.height) = (880.0, 550.0);
    assert!(w.place(t().lamps).left() > 440.0);
}

/// A finger rests on the slider of a room while the box comes or goes: the light stays as it is.
#[test]
fn a_held_slider_keeps_its_value_when_the_box_comes_or_goes() {
    let last = |asked: Vec<Do>| asked.into_iter().filter_map(|d| if let Do::Set { want, .. } = d { want.brightness } else { None }).next_back();
    // The cinema without a box has ended; the box was switched on.
    let ended = ("page=hue;nobox;unused;running;phone", "page=hue;nobox;unused;phone", Phase::NotPaired, 600.0);
    let came = ("page=hue;nobox;unused;phone", "page=hue;unused;phone", Phase::Ready, 640.0);
    for (before, then, phase, x) in [ended, came] {
        let mut w = Window::new(if phase == Phase::Ready { silent() } else { Phase::NotPaired }, false, Page::Hue, before);
        (w.width, w.height, w.app.touched) = (880.0, 550.0, true);
        let card = w.card("Dachboden");
        let at = Pos2::new(x, card.top() + 48.0);
        let hand = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        asked();
        w.draw(hand(true));
        w.run(0.5);
        let set = last(asked()).expect("it is held");
        w.app.demo = Some(Demo::parse(then));
        w.app.worker.shared().phase = phase;
        w.run(1.0);
        w.draw(hand(false));
        assert_eq!(last(asked()), Some(set), "{before}: the finger has not moved");
        assert_eq!(w.card("Dachboden"), card, "{before}");
    }
}

/// On its side a phone or a tablet shows both halves of a page beside each other, a computer one below the other.
#[test]
fn two_halves_lie_beside_each_other_on_a_tablet() {
    let pages = [("page=sync", t().sync_running, t().input), ("page=hue", t().recent, t().rooms), ("page=hue;room", t().scenes, t().lamps), ("page=devices", t().look_for, t().dim_others)];
    for (demo, first, second) in pages {
        for phone in [true, false] {
            let mut w = Window::new(Phase::Ready, true, Page::Sync, &format!("{demo}{}", if phone { ";phone" } else { "" }));
            (w.width, w.height) = (880.0, 550.0);
            let (first, second) = (w.place(first), w.place(second));
            if phone {
                assert!(first.right() < 440.0 && second.left() > 440.0 && second.right() <= 864.0, "{demo}: {first:?} {second:?}");
            } else {
                assert!(second.top() > first.bottom(), "{demo}: {first:?} {second:?}");
            }
            // Upright there is only one column.
            (w.width, w.height) = (462.0, 740.0);
            let shown = w.draw(vec![]);
            assert!(shown.iter().all(|c| c.1.right() <= 462.0 - 16.0 + 0.5), "{demo}: {shown:?}");
        }
    }
}
