//! The window.

use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Ui};
use serde_json::{Value, json};

use crate::api::{Error, Status};
use crate::bridge::Eyes;
use crate::cinema::{self, Cinema, Need, Net};
use crate::config::{self, First};
use crate::home::{self, Do, Page, Pages, View};
use crate::look::{BODY, GAP, Look, MUTED, Panel, TEXT, WARNING};
use crate::devices::Role;
use crate::display::Display;
use crate::finger::Finger;
use crate::pad;
use crate::platform;
use crate::text::{self, t};
use crate::worker::{self, Cmd, Handle, Phase};

pub struct App {
    look: Look,
    icon: egui::TextureHandle,
    worker: Handle,
    /// Slider position while it is being dragged.
    brightness: Option<u32>,
    confirm_update: bool,
    /// The window goes away as soon as everything is switched.
    leaving: bool,
    cinema: Cinema,
    pages: Pages,
    started: Instant,
    /// The Sync Box is in the home network. Decided soon after the start and then only for the better, so that no page goes away under the hand.
    here: bool,
    /// The Sync Box has answered since the start.
    seen: bool,
    /// The page is to be shown from its top.
    top: bool,
    /// Somebody has used the window since the start.
    touched: bool,
    /// When it was used last, by the clock of the window.
    used: f64,
    /// When it was seen last, by the clock on the wall: a phone may have slept since.
    shown: SystemTime,
    /// Whether a film ran a moment ago, and when the app has switched the devices itself.
    film: Option<bool>,
    switched: f64,
    /// Where the bar begins.
    bar: f32,
    /// The page of the lights keeps a place for the large key although the box does not answer.
    placed: bool,
    /// The page of the last picture, and whether it had two halves.
    halves: (Page, bool),
    /// The page tells that this device is in another network.
    away: bool,
    /// The pages fill the screen, and on its side it shows both halves of a page beside each other.
    phone: bool,
    finger: Finger,
    display: Display,
    /// The lamps were just asked to choose the theme.
    follow_now: bool,
    #[cfg(debug_assertions)]
    demo: Option<crate::demo::Demo>,
}

/// Whether the Sync Box is in the home network; `None` as long as that is open. Once it has answered it stays there until the app is closed.
/// `far`: this device is somewhere else, so nobody can say.
fn is_there(phase: &Phase, seen: bool, far: bool, running: Duration) -> Option<bool> {
    match phase {
        Phase::Ready | Phase::Updating => Some(true),
        _ if seen => None,
        Phase::NotPaired | Phase::Forgotten => Some(false),
        // The network of this computer may still be coming up.
        Phase::Failed(_) if !far && running > Duration::from_secs(5) => Some(false),
        _ => None,
    }
}

/// The page to begin with. As long as nothing is paired, that is where it is done.
fn first_page(cinema: &Cinema, boxed: bool) -> Page {
    let s = cinema.shared();
    let dark = s.home.bridges.is_empty() && s.home.wiz.is_empty();
    match s.home.first {
        _ if !boxed && dark && s.home.devices.iter().all(|d| d.role == Role::SyncBox) => Page::Devices,
        First::Light => Page::Hue,
        First::Sync => Page::Sync,
        First::Auto if dark || s.film == Some(true) => Page::Sync,
        First::Auto => Page::Hue,
    }
}

/// How large everything is drawn on a phone or tablet, so that the pages fill its screen. `size` is the part that nothing covers, in the units of
/// the system, and `writing` the size of writing that its user has chosen there, 1 as it was.
#[cfg(any(test, target_os = "android"))]
pub fn fill(size: egui::Vec2, writing: f32) -> f32 {
    // Upright a page is at least as wide as on a small phone, and the page of the Sync Box is to be seen without scrolling.
    let fills = if lies(size) { size.x / (2.0 * crate::WIDTH) } else { (size.y / 740.0).min(size.x / 380.0) };
    fills.max(writing).max(1.0).min(size.x / NARROW)
}

/// The pages still fit into this width.
const NARROW: f32 = 360.0;

/// It lies on its side, so that two halves of a page have room beside each other.
fn lies(size: egui::Vec2) -> bool {
    size.x > 1.2 * size.y
}

/// How long nobody must have used the window before a film brings its page.
const IDLE: f64 = 10.0;
/// Who comes back after so long begins as after the start.
const AWAY: Duration = Duration::from_secs(600);
/// After so long it may be day, and what the display was set to in the dark would be too little.
const LONG_AWAY: Duration = Duration::from_secs(2 * 3600);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let again = ctx.clone();
        #[cfg(debug_assertions)]
        let demo = crate::demo::Demo::from_env();
        let start = move || {
            let worker = worker::start(move || ctx.request_repaint());
            (cinema::start(worker.clone(), move || again.request_repaint()), worker)
        };
        #[cfg(debug_assertions)]
        let (cinema, worker) = if demo.is_some() { (cinema::demo(), worker::demo(crate::demo::Demo::status())) } else { start() };
        #[cfg(not(debug_assertions))]
        let (cinema, worker) = start();
        let here = cinema.shared().home.here && config::has_box();
        #[cfg(debug_assertions)]
        let here = demo.as_ref().map_or(here, |d| !d.no_box);
        let page = first_page(&cinema, config::has_box());
        #[allow(unused_mut)]
        let mut look = Look::new(cc);
        #[cfg(debug_assertions)]
        {
            look.pad |= demo.as_ref().is_some_and(|d| d.pad);
            look.auto.on |= demo.as_ref().is_some_and(|d| d.auto);
        }
        Self {
            look,
            icon: text::icon(&cc.egui_ctx),
            cinema,
            worker,
            #[cfg(debug_assertions)]
            pages: demo.as_ref().map_or_else(|| Pages::new(page), |d| d.pages()),
            #[cfg(not(debug_assertions))]
            pages: Pages::new(page),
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
            #[cfg(debug_assertions)]
            phone: platform::PHONE || demo.as_ref().is_some_and(|d| d.phone),
            #[cfg(not(debug_assertions))]
            phone: platform::PHONE,
            finger: Finger::default(),
            display: Display::default(),
            follow_now: false,
            brightness: None,
            confirm_update: false,
            leaving: false,
            #[cfg(debug_assertions)]
            demo,
        }
    }

    /// Finds out whether the Sync Box is there.
    fn look_for_box(&mut self, ctx: &egui::Context) {
        self.touched |= ctx.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Touch { .. })));
        let far = self.cinema.shared().far;
        let Some(here) = is_there(&self.phase(), self.seen, far, self.started.elapsed()) else { return };
        self.seen |= here;
        if self.cinema.shared().home.here != here {
            self.cinema.edit(|h| h.here = here);
        }
        self.here = here;
    }

    /// How it stands with the Sync Box. In another network somebody else may have its address, and that says nothing about it.
    fn phase(&self) -> Phase {
        let far = self.cinema.shared().far;
        let phase = self.worker.shared().phase.clone();
        if far && phase == Phase::Failed(Error::WrongCertificate) { Phase::Failed(Error::Offline(String::new())) } else { phase }
    }

    fn first(&self) -> Page {
        let boxed = self.worker.shared().host.is_some();
        first_page(&self.cinema, boxed)
    }

    /// Everything that was paired and does not know the app any more is listed among the devices.
    fn look_for_lost(&self) {
        let forgotten = matches!(self.phase(), Phase::Forgotten | Phase::Failed(Error::WrongCertificate));
        let host = self.worker.shared().host.clone();
        self.cinema.notice(host.filter(|_| forgotten));
    }

    /// To the page that comes first, as it is after the start. Switches nothing.
    fn go_home(&mut self, ctx: &egui::Context) {
        self.look.open = None;
        self.pages.turn(ctx);
        let page = self.first();
        self.pages.home(page);
        self.top = true;
        ctx.memory_mut(|m| m.stop_text_input());
        pad::close(ctx);
    }

    /// Whoever comes back after a longer time finds the page that comes first, as after the start.
    fn come_back(&mut self, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_secs(60)); // it is looked at, also when nothing happens
        let away = std::mem::replace(&mut self.shown, SystemTime::now()).elapsed().unwrap_or_default();
        if away > LONG_AWAY {
            self.display.release(&mut self.finger);
        }
        let busy = { let s = self.cinema.shared(); s.running.is_some() || s.open.iter().any(|o| matches!(o.state, Need::Now(_))) };
        if away > AWAY && !busy {
            self.look.open = None;
            let page = self.first();
            self.pages.home(page);
            (self.top, self.touched, self.used, self.film, self.placed, self.started) = (true, false, -IDLE, None, false, Instant::now());
        }
    }

    /// A film that starts or ends elsewhere, for example with a remote control, brings its page. Never while somebody uses the window.
    fn follow_film(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let (film, running, lights) = { let s = self.cinema.shared(); (s.film, s.running.is_some(), !s.bridges.is_empty()) };
        if running {
            self.switched = now;
        }
        let Some(film) = film else { return };
        let before = self.film.replace(film);
        if before.is_none() && !self.touched && self.started.elapsed() < Duration::from_secs(15) {
            // Only now it is known whether a film is running.
            let page = self.first();
            if page != self.pages.page {
                self.pages.come(ctx, page, self.bar);
            }
        }
        if before.is_none_or(|b| b == film) || now - self.used < IDLE || now - self.switched < IDLE || self.look.open.is_some() {
            return;
        }
        match self.pages.page {
            Page::Hue if film => self.pages.come(ctx, Page::Sync, self.bar),
            Page::Sync if !film && lights => {
                self.pages.room = None;
                self.pages.come(ctx, Page::Hue, self.bar);
            }
            _ => {}
        }
    }

    /// Tells the Bridges what their lamps are looked at for.
    fn watch(&mut self, eyes: Eyes) {
        self.cinema.watch(eyes);
    }

    /// Closing the window waits until everything is switched and the lamps are back. A second click closes at once.
    fn leave(&mut self, ctx: &egui::Context) {
        let busy = self.cinema.busy();
        if ctx.input(|i| i.viewport().close_requested()) {
            if busy && !self.leaving {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.leaving = true;
            }
        } else if self.leaving && !busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.leaving {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Whether there is something that the Back of a phone closes before it leaves the app.
    #[cfg(any(test, target_os = "android"))]
    pub fn opened(&self, ctx: &egui::Context) -> bool {
        // The hint of another network covers an open room.
        pad::is_open(ctx) || self.look.open.is_some() || !self.away && self.pages.page == Page::Hue && self.pages.room.is_some()
    }

    fn heading(&self, ui: &mut Ui, text: &str) {
        ui.add_space(6.0);
        self.look.label(ui, text, 13.0, MUTED);
    }

    fn set(&self, body: Value) {
        self.worker.send(Cmd::Set(body));
    }

    /// The title, and below it the themes or the info when they are open.
    fn head(&mut self, ui: &mut Ui, view: &View) {
        ui.horizontal(|ui| {
            if self.look.home(ui, 23.0) {
                self.go_home(ui.ctx());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.look.sign(ui, "i", t().info, self.look.open == Some(Panel::Info), 32.0) {
                    self.look.toggle(Panel::Info);
                }
                if self.look.small(ui, "options", t().options, self.look.open == Some(Panel::Options), 32.0) {
                    self.look.toggle(Panel::Options);
                }
                let theme = format!("{}: {}", t().theme, self.look.theme_name());
                if self.look.button(ui, &theme, self.look.open == Some(Panel::Themes), ui.available_width().clamp(100.0, 152.0), 32.0) {
                    self.look.toggle(Panel::Themes);
                }
            });
        });
        if let Some((panel, shown)) = self.look.panel(ui) {
            ui.scope(|ui| {
                ui.multiply_opacity(shown);
                match panel {
                    Panel::Themes => {
                        self.follow_now = self.look.themes(ui, !view.bridges.is_empty()) && self.look.auto.on;
                    }
                    Panel::Options => self.options(ui),
                    Panel::Info => self.info(ui),
                }
            });
            ui.add_space(GAP);
        }
    }

    /// What this app is.
    fn info(&self, ui: &mut Ui) {
        self.look.sheet(ui, |ui| {
            self.look.title(ui, &self.icon);
            self.look.label(ui, t().about, 14.0, TEXT);
            self.look.label(ui, t().copyright, 14.0, TEXT);
        });
    }

    /// Which page comes first, and the language.
    fn options(&mut self, ui: &mut Ui) {
        let first = self.cinema.shared().home.first;
        let (mut chosen, mut language) = (None, None);
        self.look.sheet(ui, |ui| {
            self.look.label(ui, t().first_page, 13.0, MUTED);
            let (now, words) = match first {
                First::Auto => ("auto", t().first_auto),
                First::Light => ("light", t().first_light),
                First::Sync => ("sync", t().first_sync),
            };
            chosen = self.look.row(ui, &[("auto", t().automatic), ("light", t().light), ("sync", "Sync Box")], now);
            self.look.label(ui, words, 14.0, TEXT);
            ui.add_space(6.0);
            self.look.label(ui, t().language, 13.0, MUTED);
            language = self.look.row(ui, &text::LANGUAGES, text::language());
        });
        if let Some(chosen) = chosen {
            let first = match chosen {
                "light" => First::Light,
                "sync" => First::Sync,
                _ => First::Auto,
            };
            self.cinema.edit(|h| h.first = first);
        }
        if let Some(code) = language {
            text::set_language(code);
            text::save_language(code);
        }
    }

    fn controls(&mut self, ui: &mut Ui, s: &Status, refused: bool, view: &View, out: &mut Vec<Do>) {
        let bridge = match s.area() {
            Some(a) if s.bridge_ok() => format!("{} · {} {}", a.name, a.num_lights, t().lights),
            _ => t().no_bridge.to_owned(),
        };
        self.look.label(ui, format!("{bridge} · {}", s.signal().unwrap_or_else(|| t().no_signal.into())), BODY, MUTED);
        home::main_button(&self.look, ui, s.execution.sync_active, view.running, true, out);
        home::note(&self.look, ui, view, out);
        if s.hue.connection_state == "disconnected" && s.hue.operating_mode != "standalone" && view.running.is_none() {
            if self.look.button(ui, t().relink, false, ui.available_width(), 38.0) {
                self.cinema.send(cinema::Cmd::Relink);
            }
            self.look.label(ui, t().relink_below, 13.0, MUTED);
        }
        home::cinema(&self.look, ui, view, out);
        self.pages.deep = home::beside(ui, self.pages.right, |ui| self.settings(ui, s));
        if refused {
            self.look.label(ui, t().refused, BODY, WARNING);
        }
    }

    /// Everything the box can be set to.
    fn settings(&mut self, ui: &mut Ui, s: &Status) {
        self.heading(ui, t().mode);
        if let Some(m) = self.look.row(ui, &[("video", t().video), ("game", t().game), ("music", t().music)], s.sync_mode()) {
            self.set(json!({"mode": m}));
        }

        self.heading(ui, t().intensity);
        if let Some(i) = self.look.row(ui, &[("subtle", t().subtle), ("moderate", t().moderate), ("high", t().high), ("intense", t().intense)], s.intensity()) {
            self.set(json!({s.sync_mode(): {"intensity": i}}));
        }

        let mut value = self.brightness.unwrap_or(s.execution.brightness);
        self.heading(ui, &format!("{} {}{}", t().brightness, value / 2, t().percent));
        let place = egui::UiBuilder::new().scope_id(egui::Id::unique("brightness")); // stays in the hand when a line appears above it
        let slider = ui.scope_builder(place, |ui| self.look.slider(ui, &mut value, 200, 2.0)).inner;
        if slider.dragged() {
            self.brightness = Some(value);
        } else if slider.drag_stopped() || slider.changed() {
            self.set(json!({"brightness": value}));
            self.brightness = None;
        } else if !ui.input(|i| i.pointer.any_down()) {
            self.brightness = None; // the slider has gone away under the hand
        }

        self.heading(ui, t().input);
        let width = (ui.available_width() - GAP) / 2.0;
        for pair in s.inputs().chunks(2) {
            ui.horizontal(|ui| {
                for (id, port) in pair {
                    let state = if port.status == "unplugged" { t().idle } else { t().ready };
                    let label = format!("{} · {state}", port.name);
                    if self.look.button(ui, &label, s.execution.hdmi_source == *id, width, 42.0) {
                        self.set(json!({"hdmiSource": id}));
                    }
                }
            });
        }
    }

    fn software(&mut self, ui: &mut Ui, s: &Status, checked: bool) {
        self.look.label(ui, format!("{}: {}", t().software, s.device.firmware_version), BODY, TEXT);
        let mut auto = s.device.update.auto_update_enabled;
        if self.look.switch(ui, &mut auto, t().auto_update) {
            self.worker.send(Cmd::AutoUpdate(auto));
        }
        match &s.device.updatable_firmware_version {
            Some(_) if self.confirm_update => {
                self.look.label(ui, t().confirm, BODY, TEXT);
                ui.horizontal(|ui| {
                    if self.look.button(ui, t().yes, true, 150.0, 38.0) {
                        self.worker.send(Cmd::StartUpdate);
                        self.confirm_update = false;
                    }
                    if self.look.button(ui, t().cancel, false, 110.0, 38.0) {
                        self.confirm_update = false;
                    }
                });
            }
            Some(v) => {
                if self.look.button(ui, &format!("{v} {}", t().install), false, 190.0, 38.0) {
                    self.confirm_update = true;
                }
            }
            None => {
                if self.look.button(ui, t().check, false, 190.0, 38.0) {
                    self.worker.send(Cmd::CheckUpdate);
                }
                if checked {
                    self.look.label(ui, t().up_to_date, BODY, TEXT);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.look.destroy(gl);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        use egui::Event::{Key, MouseWheel, PointerButton, PointerMoved, Touch};
        if input.events.iter().any(|e| matches!(e, Key { .. } | MouseWheel { .. } | PointerButton { .. } | PointerMoved(_) | Touch { .. })) {
            self.used = input.time.unwrap_or_default();
        }
        // Whoever holds a key down has pressed it once.
        input.events.retain(|e| !matches!(e, Key { key: key @ (egui::Key::Enter | egui::Key::Space), pressed: true, .. } if ctx.input(|i| i.key_down(*key))));
        self.finger.read(ctx, input, self.phone);
        self.pages.only_once(input);
        #[cfg(debug_assertions)]
        if let Some(demo) = &mut self.demo {
            demo.input(input);
        }
    }

    /// Also called while the window is minimized or covered, unlike `ui`.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.cinema.front(ctx.input(|i| i.raw.focused));
        #[cfg(debug_assertions)]
        if self.demo.is_some() {
            return;
        }
        if ctx.input(|i| i.viewport().minimized == Some(true) || i.viewport().occluded == Some(true)) {
            self.watch(Eyes::Away);
        } else {
            self.come_back(ctx);
        }
        let note = self.worker.shared().note.take();
        if let Some(note) = note {
            self.cinema.tell(note);
        }
        self.look_for_box(ctx);
        self.look_for_lost();
        self.follow_film(ctx);
        self.leave(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        if let Some(demo) = &mut self.demo {
            self.look.open = self.look.open.or(demo.open);
            if let Some(index) = demo.step(ui.ctx()) {
                self.look.show(index);
            }
        }
        let phase = self.phase();
        let (status, refused, checked, boxed) = {
            let s = self.worker.shared();
            (s.status.clone(), s.refused, s.update_checked, s.host.is_some())
        };
        #[cfg(debug_assertions)]
        let phase = match &self.demo {
            Some(d) if d.lost => Phase::Forgotten,
            Some(d) if d.no_box || d.net != Net::Home => Phase::Failed(Error::Offline(String::new())),
            _ => phase,
        };
        let ready = phase == Phase::Ready;
        let area = status.as_ref().map(Status::area_name).unwrap_or_default();
        let lost = matches!(phase, Phase::Forgotten | Phase::Failed(Error::WrongCertificate));
        let paired = !lost && phase != Phase::NotPaired;
        let box_name = match phase {
            Phase::Ready => status.as_ref().map_or("", |s| &s.device.device_type),
            Phase::Connecting => t().connecting,
            Phase::Updating => t().updates,
            _ => t().not_reached,
        };
        let view = View::of(&self.cinema, &area, paired.then_some(box_name), self.pages.room.as_ref());
        #[cfg(debug_assertions)]
        let view = self.demo.as_ref().map(|d| d.view()).unwrap_or(view);
        // While the lamps follow the film nobody knows their colours.
        let film = view.film || ready && status.as_ref().is_some_and(|s| s.execution.sync_active);
        self.look.follow(ui.ctx(), (!film).then_some(&view.colours[..]), std::mem::take(&mut self.follow_now));
        // A room that is gone, or whose Bridge is, cannot be open: Back would close it for ever.
        if self.pages.room.as_ref().is_some_and(|open| !view.rooms.iter().any(|r| r.light.target == *open)) && (!view.rooms.is_empty() || !view.loose.is_empty() || view.bridges.is_empty()) {
            self.pages.room = None;
        }
        if !view.open.iter().any(|o| matches!(o.state, Need::Now(cinema::Step::Code { .. }))) {
            self.pages.forget_code();
        }
        self.finger.wait(ui.ctx());
        let away = view.net != Net::Home;
        if std::mem::replace(&mut self.away, away) != away {
            self.pages.come(ui.ctx(), self.pages.page, self.bar);
        }
        let has_cinema = view.devices.iter().any(|d| d.role != Role::SyncBox);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            self.look.begin(ui);
            let mut place = ui.max_rect().intersect(ui.ctx().content_rect()); // without what the bars and the camera of a phone cover
            let wide = self.phone && lies(place.size()) && place.width() >= 2.0 * NARROW;
            let column = |all: egui::Rect| egui::Rect::from_center_size(all.center(), egui::vec2(all.width().min(2.0 * crate::WIDTH), all.height()));
            let bar = column(place);
            let bar = egui::Rect::from_min_max(egui::pos2(bar.left() + 16.0, bar.bottom() - home::BAR + 8.0), bar.max - egui::vec2(16.0, 0.0));
            let found_box = view.open.iter().any(home::is_box);
            // Somebody who has never paired one and has none needs no page for it.
            let with_box = boxed || paired || found_box || !has_cinema || self.cinema.shared().home.first == First::Sync;
            let mut go = None;
            let typing = pad::is_open(ui.ctx());
            // The keys for typing lie above the bar, or take its place where there is none for both.
            if !typing || bar.bottom() - place.top() > 500.0 {
                go = home::bar(&self.look, &mut ui.new_child(egui::UiBuilder::new().max_rect(bar)), self.pages.page, with_box, view.still_open());
                place.max.y -= home::BAR;
            }
            if typing {
                self.look.pad(&mut ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(egui::pos2(bar.left(), place.bottom() - pad::PAD), egui::pos2(bar.right(), place.bottom())))));
                place.max.y -= pad::PAD;
            }
            self.bar = place.bottom();
            self.top |= go == Some(self.pages.page);
            if go == Some(Page::Hue) {
                self.pages.room = None; // always all rooms
            }
            self.pages.edge = self.finger.strip;
            let mut out = vec![];
            let empty = if self.pages.page == Page::Hue { home::no_lights(&view) } else { !paired && with_box };
            if !typing && !away && home::has_strip(&view, self.pages.page, empty) {
                let high = home::strip_height(ui, &view, bar.width());
                let strip = egui::Rect::from_min_max(egui::pos2(bar.left(), place.bottom() - high), egui::pos2(bar.right(), place.bottom()));
                home::strip(&self.look, &mut ui.new_child(egui::UiBuilder::new().max_rect(strip)), &view, &mut out);
                place.max.y -= high + 4.0;
            }
            // Its controls keep their numbers whatever appears above the bar, so nothing slips out of the hand.
            let ui = &mut ui.new_child(egui::UiBuilder::new().scope_id(egui::Id::unique("page")).max_rect(place));
            // The margin is inside the scrolled part, so that shadows and light at the edge are not cut off.
            let mut scroll = egui::ScrollArea::vertical();
            if std::mem::take(&mut self.top) {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            scroll.id_salt((self.pages.page as u8, self.pages.room.as_ref().map(|r| format!("{r:?}")))).auto_shrink(false).show(ui, |ui| ui.scope_builder(egui::UiBuilder::new().max_rect(column(ui.max_rect())), |ui| egui::Frame::NONE.inner_margin(16).show(ui, |ui| {
                self.head(ui, &view);
                if self.leaving {
                    self.look.label(ui, t().leaving, BODY, WARNING);
                }
                if away {
                    home::away(&self.look, ui, &view, self.phone, &mut out);
                    if self.pages.page != Page::Devices {
                        return; // nothing else could be done there
                    }
                }
                let all = ui.available_rect_before_wrap();
                // Once it is there it stays until the page is left: else the rooms would jump up when the box is given up.
                let place = !ready && paired && boxed && (self.here || self.placed);
                // Not while something is held: a slider would get another width under the finger, and with it another value.
                let held = ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) && self.halves.0 == self.pages.page;
                let halves = wide && if held { self.halves.1 } else { home::has_halves(&view, &self.pages, empty, ready) };
                self.halves = (self.pages.page, halves);
                self.pages.right = halves.then(|| egui::Rect::from_min_max(egui::pos2(all.center().x + 8.0, all.top()), all.max));
                self.pages.deep = all.top();
                let left = if halves { egui::Rect::from_min_max(all.min, egui::pos2(all.center().x - 8.0, all.bottom())) } else { all };
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
                    match self.pages.page {
                        Page::Sync => {}
                        Page::Hue => {
                            let sync = ready && status.as_ref().is_some_and(|s| s.execution.sync_active);
                            if self.pages.room.is_none() {
                                self.placed = place;
                                if ready || place {
                                    self.look.label(ui, if sync { t().hue_status_sync } else { t().hue_status }, BODY, MUTED);
                                }
                                if ready || view.running.is_some() {
                                    home::main_button(&self.look, ui, sync, view.running, self.here, &mut out);
                                } else if place {
                                    home::main_place(&self.look, ui, if phase == Phase::Connecting { t().connecting } else if phase == Phase::Updating { t().updates } else { t().silent });
                                }
                            }
                            home::note(&self.look, ui, &view, &mut out);
                            if empty {
                                home::nothing_yet(&self.look, ui, &view, "bridge", [t().no_bridge_yet, t().bridge_forgot], home::is_bridge, &mut out);
                            } else {
                                home::lights(&self.look, ui, &view, &mut self.pages, &mut out);
                            }
                            return;
                        }
                        Page::Devices => {
                            if !away {
                                home::note(&self.look, ui, &view, &mut out);
                            }
                            home::devices(&self.look, ui, &view, &mut self.pages, &mut out);
                            if let Some(s) = status.as_ref().filter(|_| ready) {
                                ui.add_space(GAP);
                                self.software(ui, s, checked);
                            }
                            return;
                        }
                    }
                    match phase {
                        _ if !with_box => {}
                        Phase::Connecting => self.look.wait(ui, t().connecting),
                        Phase::Updating => self.look.wait(ui, t().updating),
                        Phase::NotPaired | Phase::Forgotten | Phase::Failed(Error::WrongCertificate) => {
                            let texts = [t().not_paired, if phase == Phase::Forgotten { t().forgotten } else { t().wrong_cert }];
                            home::nothing_yet(&self.look, ui, &view, "sync", texts, home::is_box, &mut out);
                        }
                        Phase::Ready => {
                            if let Some(s) = &status {
                                self.controls(ui, s, refused, &view, &mut out);
                            }
                        }
                        Phase::Failed(e) => {
                            let message = match e {
                                Error::Offline(_) => t().offline.to_owned(),
                                Error::WrongCertificate | Error::NotPaired => t().forgotten.to_owned(),
                                Error::Refused(m) => format!("{} {m}", t().error),
                                Error::Busy => t().refused.to_owned(),
                            };
                            self.look.label(ui, message, BODY, TEXT);
                        }
                    }
                    if !ready {
                        if view.running.is_some() || !self.here && has_cinema {
                            home::main_button(&self.look, ui, !self.here && view.cinema_on, view.running, self.here, &mut out);
                        }
                        home::note(&self.look, ui, &view, &mut out);
                        home::cinema(&self.look, ui, &view, &mut out);
                    }
                });
                ui.expand_to_include_y(self.pages.deep);
            })));
            #[cfg(debug_assertions)]
            if self.demo.is_some() {
                #[cfg(test)]
                tests::ASKED.with(|a| a.borrow_mut().append(&mut out));
                out.clear();
            }
            for what in out {
                // Something else lies under the hand now.
                if matches!(what, Do::PairAll | Do::Pair(_) | Do::Add(_) | Do::StopPairing(_) | Do::Show | Do::Later(_) | Do::Hide(_) | Do::Search(_) | Do::Close) {
                    self.pages.turn(ui.ctx());
                }
                match what {
                    Do::Cinema(false) => self.pages.room = None, // the button that stops it is on the page with all rooms
                    Do::PairAll | Do::Pair(_) | Do::Show => self.top = true,
                    Do::Finish => {
                        self.go_home(ui.ctx());
                        self.pages.page = self.first();
                    }
                    _ => {}
                }
                go = home::carry_out(what, &self.cinema).or(go);
            }
            if let Some(page) = go {
                self.pages.page = page;
                self.cinema.fresh();
            }
            self.placed &= self.pages.page == Page::Hue;
            self.cinema.devices_shown(self.pages.page == Page::Devices);
            if self.pages.page != Page::Devices {
                self.pages.ask_nothing();
            }
            self.watch(if self.pages.page != Page::Sync { Eyes::Lights } else if self.look.auto.on { Eyes::Theme } else { Eyes::Away });
            if view.running.is_some() || view.open.iter().any(home::Open::waits) || view.search == cinema::Search::Running {
                ui.ctx().request_repaint_after(Duration::from_millis(250)); // for the seconds that are left
            }
        });
        self.display.follow(ui.ctx(), &self.look, &mut self.finger);
    }
}

#[cfg(test)]
#[path = "app_test.rs"]
mod tests;
