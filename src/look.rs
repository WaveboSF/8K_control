//! The look of the window: glass buttons, a groove for the brightness, a switch and the choice of theme.
//!
//! They answer like real buttons: a pressed button goes down with its text and stays down long enough
//! to be seen, without a sound. In addition light follows the pointer and runs out from a click.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Id, Key, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use crate::glass::{Glass, Kind, Pane, SAMPLE_COLUMNS, Skin};
use crate::text;
use crate::text::t;
use crate::theme::{self, Automatic, THEMES};

pub const TEXT: Color32 = Color32::from_rgb(0xec, 0xe7, 0xde);
pub const MUTED: Color32 = Color32::from_rgb(0xcd, 0xc8, 0xc0);
pub const WARNING: Color32 = Color32::from_rgb(0xe3, 0x9a, 0x86);
pub const GAP: f32 = 8.0;
/// Size of the writing.
pub const BODY: f32 = 15.0;
/// Width of the key at the right end of a card.
pub const ARROW: f32 = 48.0;

/// A press stays visible this long, also when the click was quicker (seconds).
const PRESS_LINGER: f64 = 0.09;
/// How long the light of a click runs.
const WAVE: f32 = 0.55;
/// The window opens in grey, and the colour comes in after a moment.
const COLOUR_HOLD: f64 = 0.5;
const COLOUR_IN: f64 = 2.0;
/// How long one theme takes to become another.
const CHANGE: f64 = 0.45;
/// The same when the lamps have chosen it and nobody waits for it.
const SLOW_CHANGE: f64 = 3.0;

/// What can be open below the title.
#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    Themes,
    Options,
    Info,
}

pub struct Look {
    glass: Option<Arc<Glass>>,
    skin: Skin,
    view: Rect,
    chosen: usize,
    /// The look before the running change, and from when to when it runs.
    before: Skin,
    change: (f64, f64),
    pub open: Option<Panel>,
    /// Whether the lamps choose the theme.
    pub auto: Automatic,
    /// Text is typed with keys on the glass, as on a phone.
    pub pad: bool,
}

impl Look {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let glass = cc.gl.as_ref().and_then(|gl| Glass::new(gl).inspect_err(|e| eprintln!("no glass: {e}")).ok());
        let (chosen, auto) = theme::load();
        let mut look = Self::with(&cc.egui_ctx, glass, chosen);
        look.auto.on = auto;
        look
    }

    pub fn with(ctx: &egui::Context, glass: Option<Arc<Glass>>, chosen: usize) -> Self {
        let mut before = skin_of(chosen);
        before.colours = before.colours.grey();
        before.vivid = 0.0;
        ctx.set_theme(egui::Theme::Dark);
        ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = vec2(GAP, GAP);
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(BODY));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(BODY));
            s.visuals.override_text_color = Some(TEXT);
            s.interaction.selectable_labels = false; // else the writing takes the click that is meant for its tile
        });
        let now = ctx.input(|i| i.time);
        Self { glass, skin: before, view: Rect::ZERO, chosen, before, change: (now + COLOUR_HOLD, now + COLOUR_IN), open: None, auto: Automatic::default(), pad: cfg!(target_os = "android") }
    }

    pub fn destroy(&self, gl: Option<&eframe::glow::Context>) {
        if let (Some(glass), Some(gl)) = (&self.glass, gl) {
            glass.destroy(gl);
        }
    }

    /// Once per frame, before everything else: the colours of this moment and the wallpaper.
    pub fn begin(&mut self, ui: &Ui) {
        let now = ui.input(|i| i.time);
        let (start, end) = self.change;
        let t = ((now - start) / (end - start)).clamp(0.0, 1.0) as f32;
        let t = t * t * (3.0 - 2.0 * t);
        let target = skin_of(self.chosen);
        self.skin = Skin {
            colours: self.before.colours.mix(&target.colours, t),
            from: self.before.to,
            to: target.to,
            fade: t,
            vivid: egui::lerp(self.before.vivid..=1.0, t),
        };
        if now < end {
            ui.ctx().request_repaint();
        }
        self.view = ui.max_rect();
        let ground = match &self.glass {
            Some(glass) => glass.shape(Pane { kind: Kind::Wallpaper, ..self.pane(self.view, 0.0) }),
            None => Shape::rect_filled(self.view, 0, colour(self.skin.colours.main, 0.13)),
        };
        ui.painter().add(ground);
    }

    fn choose(&mut self, index: usize, now: f64, seconds: f64) {
        if index != self.chosen {
            // From the picture of which more is to be seen.
            self.before = Skin { from: self.skin.to, to: if self.skin.fade < 0.5 { self.skin.from } else { self.skin.to }, ..self.skin };
            self.change = (now, now + seconds);
            self.chosen = index;
        }
    }

    /// For the test aid: this theme at once, without keeping it.
    #[cfg(debug_assertions)]
    pub fn show(&mut self, index: usize) {
        self.chosen = index;
        self.before = skin_of(index);
        self.change = (f64::MIN, f64::MIN + 1.0);
    }

    #[cfg(test)]
    pub fn chosen(&self) -> usize {
        self.chosen
    }

    pub fn theme_name(&self) -> &'static str {
        if self.auto.on { t().auto_theme } else { THEMES[self.chosen].name() }
    }

    fn pane(&self, rect: Rect, round: f32) -> Pane {
        Pane {
            skin: self.skin,
            kind: Kind::Raised,
            rect,
            view: self.view,
            round,
            chosen: 0.0,
            near: 0.0,
            press: 0.0,
            enabled: true,
            light: Pos2::ZERO,
            wave: (Pos2::ZERO, 1.0),
            sample: None,
        }
    }

    fn draw(&self, pane: Pane) -> Shape {
        if let Some(glass) = &self.glass {
            return glass.shape(pane);
        }
        let main = pane.skin.colours.main;
        let (ground, lit) = (colour(main, 0.45), colour(main, 1.0));
        let round = CornerRadius::same(pane.round as u8);
        match pane.kind {
            Kind::Groove(x) => {
                let left = Rect::from_min_max(pane.rect.min, pos2(x.clamp(pane.rect.left(), pane.rect.right()), pane.rect.bottom()));
                Shape::Vec(vec![Shape::rect_filled(pane.rect, round, Color32::from_black_alpha(150)), Shape::rect_filled(left, round, lit)])
            }
            _ => Shape::rect_filled(pane.rect.translate(vec2(0.0, pane.press)), round, ground.lerp_to_gamma(lit, pane.chosen)),
        }
    }

    /// Glass that answers the hand: light under the pointer, going down, and the light of a click.
    fn touched(&self, ui: &Ui, response: &Response, mut pane: Pane) -> Pane {
        let (ctx, id) = (ui.ctx(), response.id);
        let now = ui.input(|i| i.time);
        let memory = id.with("touch");
        let (mut until, mut last, mut click) =
            ctx.data(|d| d.get_temp::<(f64, Pos2, (Pos2, f64))>(memory)).unwrap_or((0.0, response.rect.center(), (Pos2::ZERO, f64::MIN)));
        if let Some(at) = response.hover_pos() {
            last = at;
        }
        if response.is_pointer_button_down_on() || response.clicked() {
            until = now + PRESS_LINGER;
        }
        if response.clicked() {
            // A click from the keyboard has no place: its light starts in the middle.
            click = (response.interact_pointer_pos().unwrap_or(response.rect.center()), now);
        }
        ctx.data_mut(|d| d.insert_temp(memory, (until, last, click)));
        if now < until {
            ctx.request_repaint();
        }
        let wave = ((now - click.1) as f32 / WAVE).clamp(0.0, 1.0);
        if wave < 1.0 {
            ctx.request_repaint();
        }
        pane.enabled = ui.is_enabled();
        pane.near = ctx.animate_bool_with_time(id.with("near"), response.hovered() && pane.enabled, 0.16);
        pane.press = ctx.animate_bool_with_time(id.with("press"), now < until, 0.06);
        pane.light = last;
        pane.wave = (click.0, 1.0 - (1.0 - wave) * (1.0 - wave));
        pane
    }

    /// A large glass button that shines in the colour of the theme when it is chosen. Returns whether it was clicked.
    pub fn button(&self, ui: &mut Ui, text: &str, chosen: bool, width: f32, height: f32) -> bool {
        self.key(ui, text, text, chosen, vec2(width, height), None)
    }

    /// A small round button with one sign on it; `name` is what a screen reader says.
    pub fn sign(&self, ui: &mut Ui, sign: &str, name: &str, chosen: bool, size: f32) -> bool {
        self.key(ui, sign, name, chosen, vec2(size, size), None)
    }

    /// A square one becomes round.
    fn key(&self, ui: &mut Ui, text: &str, name: &str, chosen: bool, size: Vec2, theme: Option<usize>) -> bool {
        let Vec2 { x: width, y: height } = size;
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), chosen, name));
        if ui.is_rect_visible(rect) {
            let round = if width == height { height / 2.0 } else { (height * 0.30).min(14.0) };
            let mut pane = self.touched(ui, &response, self.pane(rect, round));
            let mut size = if height >= 56.0 { 18.0 } else { 15.0 };
            if let Some(index) = theme {
                pane.skin = skin_of(index);
                pane.view = rect;
                pane.sample = Some(index);
                size = 12.5;
            } else {
                pane.chosen = ui.ctx().animate_bool_with_time(response.id.with("chosen"), chosen, 0.22);
            }
            ui.painter().add(self.draw(pane));
            let down = vec2(0.0, pane.press);
            if theme.is_some() && chosen {
                ui.painter().rect_stroke(rect.translate(down), pane.round, Stroke::new(1.5, TEXT), StrokeKind::Inside);
            }
            self.focus(ui, &response, rect.translate(down), pane.round);
            let ink = if pane.enabled { TEXT } else { TEXT.gamma_multiply(0.45) };
            let mut job = egui::text::LayoutJob::simple(text.to_owned(), FontId::proportional(size), ink, width - 10.0);
            job.halign = egui::Align::Center;
            job.wrap.max_rows = 2;
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let at = pos2(rect.center().x, rect.center().y - galley.size().y / 2.0) + down;
            ui.painter().galley_with_override_text_color(at + vec2(0.0, 1.0), galley.clone(), Color32::from_black_alpha(130));
            ui.painter().galley(at, galley, ink);
        }
        response.clicked()
    }

    /// Writing on the wallpaper, with a shadow so that it can be read on every picture.
    pub fn label(&self, ui: &mut Ui, text: impl Into<String>, size: f32, ink: Color32) -> Response {
        let text = egui::RichText::new(text).size(size).color(ink);
        let (at, galley, response) = egui::Label::new(text).layout_in_ui(ui);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text())); // for screen readers
        for (offset, alpha) in [(vec2(0.0, 0.0), 90), (vec2(0.0, 1.0), 170), (vec2(1.0, 1.0), 110), (vec2(-1.0, 1.0), 110), (vec2(0.0, 2.0), 90)] {
            ui.painter().galley_with_override_text_color(at + offset, galley.clone(), Color32::from_black_alpha(alpha));
        }
        ui.painter().galley(at, galley, ink);
        response
    }

    /// Something is going on. The text wraps, which it does not do by itself beside something else.
    pub fn wait(&self, ui: &mut Ui, text: &str) {
        ui.horizontal_top(|ui| {
            ui.spinner();
            ui.vertical(|ui| self.label(ui, text, BODY, TEXT));
        });
    }

    pub fn name(&self, ui: &mut Ui, size: f32) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.label(ui, text::TITLE, size, TEXT);
            self.label(ui, format!("Version {}", text::VERSION), 12.0, MUTED);
        });
    }

    /// The name at the top of every page: a press leads home.
    pub fn home(&self, ui: &mut Ui, size: f32) -> bool {
        let id = Id::unique("home");
        let touched = ui.ctx().read_response(id).is_some_and(|r| r.hovered() || r.is_pointer_button_down_on());
        let lit = ui.ctx().animate_bool_with_time(id.with("lit"), touched, 0.15);
        let ink = TEXT.lerp_to_gamma(self.shine(), lit);
        let rect = ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.label(ui, text::TITLE, size, ink);
                self.label(ui, format!("Version {}", text::VERSION), 12.0, MUTED);
            })
            .response
            .rect;
        let response = ui.interact(rect.expand2(vec2(0.0, 4.0)), id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text::t().home));
        self.focus(ui, &response, rect, 6.0);
        response.clicked()
    }

    /// The same with the icon in front.
    pub fn title(&self, ui: &mut Ui, icon: &egui::TextureHandle) {
        ui.horizontal(|ui| {
            ui.image((icon.id(), egui::Vec2::splat(56.0)));
            self.name(ui, 20.0);
        });
    }

    /// Where the keyboard is.
    pub fn focus(&self, ui: &Ui, response: &Response, rect: Rect, round: f32) {
        if response.has_focus() {
            ui.painter().rect_stroke(rect.expand(2.0), round + 2.0, Stroke::new(1.5, TEXT.gamma_multiply(0.7)), StrokeKind::Outside);
        }
    }

    /// The same look in the colour of a lamp.
    pub fn tinted(&self, colour: theme::Rgb) -> Look {
        let mut skin = self.skin;
        skin.colours = theme::Colours { main: colour, glint: colour };
        Look { glass: self.glass.clone(), skin, view: self.view, chosen: self.chosen, before: self.before, change: self.change, open: None, auto: Automatic::default(), pad: self.pad }
    }

    /// The bright colour of the theme, for small signs.
    pub fn shine(&self) -> Color32 {
        colour(self.skin.colours.main, 1.0).lerp_to_gamma(TEXT, 0.45)
    }

    /// A flat piece of glass as wide as the page, for things that lie on it. `lit` from 0 to 1.
    pub fn plate(&self, ui: &mut Ui, height: f32, lit: f32) -> Rect {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let mut pane = self.pane(rect, 14.0);
        pane.chosen = ui.ctx().animate_value_with_time(response.id.with("lit"), lit, 0.25);
        ui.painter().add(self.draw(pane));
        rect
    }

    /// Glass that can be pressed, for the keys with a symbol. Returns where it lies now and whether it was clicked.
    pub fn press(&self, ui: &mut Ui, name: &str, lit: f32, size: Vec2) -> (Rect, bool) {
        let (rect, response) = self.card(ui, name, lit > 0.5, lit, size);
        (rect, response.clicked())
    }

    /// The same for something that is `on` however little it glows.
    pub fn card(&self, ui: &mut Ui, name: &str, on: bool, lit: f32, size: Vec2) -> (Rect, Response) {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, name));
        let mut pane = self.touched(ui, &response, self.pane(rect, 14.0_f32.min(size.y / 2.0)));
        pane.chosen = ui.ctx().animate_value_with_time(response.id.with("lit"), lit, 0.25);
        ui.painter().add(self.draw(pane));
        let rect = rect.translate(vec2(0.0, pane.press));
        self.focus(ui, &response, rect, pane.round);
        (rect, response)
    }

    /// The right end of a card as a key of its own, behind a thin line: it leads to more. `works` is false when there is nothing at the moment.
    pub fn arrow(&self, ui: &Ui, card: Rect, id: Id, name: &str, open: bool, works: bool) -> bool {
        let place = Rect::from_min_max(pos2(card.right() - ARROW, card.top()), card.max);
        let response = ui.interact(place, id, Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled() && works, open, name));
        if works && (response.hovered() || response.is_pointer_button_down_on()) {
            let light = if response.is_pointer_button_down_on() { 0.16 } else { 0.07 };
            ui.painter().rect_filled(place.shrink(1.0), CornerRadius { nw: 0, sw: 0, ne: 13, se: 13 }, TEXT.gamma_multiply(light));
        }
        ui.painter().vline(place.left(), card.top() + 12.0..=card.bottom() - 12.0, Stroke::new(1.0, TEXT.gamma_multiply(0.22)));
        crate::symbol::draw(ui.painter(), "more", Rect::from_center_size(place.center(), vec2(22.0, 22.0)), if works { TEXT } else { MUTED.gamma_multiply(0.6) });
        self.focus(ui, &response, place.shrink(3.0), 10.0);
        response.clicked() && works
    }

    /// Writing at a place, with a shadow.
    fn write(&self, ui: &Ui, at: Pos2, align: egui::Align2, text: &str, size: f32, ink: Color32) {
        let font = FontId::proportional(size);
        ui.painter().text(at + vec2(0.0, 1.0), align, text, font.clone(), Color32::from_black_alpha(150));
        ui.painter().text(at, align, text, font, ink);
    }

    /// A small round key with a symbol on it.
    pub fn small(&self, ui: &mut Ui, symbol: &str, name: &str, chosen: bool, size: f32) -> bool {
        let (rect, clicked) = self.press(ui, name, chosen as u8 as f32, Vec2::splat(size));
        crate::symbol::draw(ui.painter(), symbol, rect.shrink(size * 0.22), TEXT);
        clicked
    }

    /// The large button with a symbol and two lines.
    pub fn big(&self, ui: &mut Ui, symbol: &str, title: &str, below: &str, chosen: bool) -> bool {
        let size = vec2(ui.available_width(), 74.0);
        let (rect, clicked) = self.press(ui, &format!("{title}. {below}"), chosen as u8 as f32, size);
        crate::symbol::draw(ui.painter(), symbol, Rect::from_center_size(pos2(rect.left() + 46.0, rect.center().y), Vec2::splat(44.0)), TEXT);
        // On a narrow phone long words become smaller, or go on in a second row.
        let width = size.x - 84.0 - 12.0;
        let lay = |text: &str, size: f32, rows: usize| {
            let mut job = egui::text::LayoutJob::simple(text.to_owned(), FontId::proportional(size), TEXT, width);
            job.wrap.max_rows = rows;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let wide = ui.painter().layout_no_wrap(title.to_owned(), FontId::proportional(20.0), TEXT).size().x;
        let below = lay(below, 14.0, 2);
        let two = below.rows.len() > 1;
        for (line, y, ink) in [(lay(title, 20.0 * (width / wide).min(1.0), 1), if two { -19.0 } else { -11.0 }, TEXT), (below, if two { 11.0 } else { 14.0 }, TEXT.gamma_multiply(0.85))] {
            let at = pos2(rect.left() + 84.0, rect.center().y + y - line.size().y / 2.0);
            ui.painter().galley_with_override_text_color(at + vec2(0.0, 1.0), line.clone(), Color32::from_black_alpha(150));
            ui.painter().galley_with_override_text_color(at, line, ink);
        }
        clicked
    }

    /// A device: symbol, name and state below each other.
    pub fn device(&self, ui: &mut Ui, symbol: &str, name: &str, state: &str, lit: f32, size: Vec2) -> bool {
        let (rect, clicked) = self.press(ui, &format!("{name}: {state}"), lit, size);
        let ink = if lit > 0.0 { TEXT } else { MUTED };
        crate::symbol::draw(ui.painter(), symbol, Rect::from_center_size(pos2(rect.center().x, rect.top() + 24.0), Vec2::splat(32.0)), ink);
        self.write(ui, pos2(rect.center().x, rect.top() + 50.0), egui::Align2::CENTER_CENTER, name, 13.5, ink);
        self.write(ui, pos2(rect.center().x, rect.top() + 66.0), egui::Align2::CENTER_CENTER, state, 12.0, MUTED);
        clicked
    }

    /// A kept mood, in the colour of its lamps. `below` is the room, where that is not clear.
    pub fn scene(&self, ui: &mut Ui, name: &str, below: &str, shown: bool, size: Vec2) -> bool {
        let spoken = if below.is_empty() { name.to_owned() } else { format!("{name}, {below}") };
        let (rect, clicked) = self.press(ui, &spoken, if shown { 1.0 } else { 0.34 }, size);
        let fit = |text: &str, size: f32| {
            let mut job = egui::text::LayoutJob::simple(text.to_owned(), FontId::proportional(size), TEXT, rect.width() - 14.0);
            job.halign = egui::Align::Center;
            job.wrap.max_rows = if below.is_empty() { 2 } else { 1 };
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let lines = [fit(name, 14.5), fit(below, 12.0)];
        let mut y = rect.center().y - (lines[0].size().y + if below.is_empty() { 0.0 } else { lines[1].size().y }) / 2.0;
        for (line, ink) in lines.into_iter().zip([TEXT, TEXT.gamma_multiply(0.8)]).take(if below.is_empty() { 1 } else { 2 }) {
            let at = pos2(rect.center().x, y);
            y += line.size().y;
            ui.painter().galley_with_override_text_color(at + vec2(0.0, 1.0), line.clone(), Color32::from_black_alpha(150));
            ui.painter().galley_with_override_text_color(at, line, ink);
        }
        clicked
    }

    /// A field to choose a colour from, with a knob where the lamp is now. Places go from 0 to 1 each. Gives the new place, and whether the
    /// hand is still on it. The arrow keys move the knob too.
    pub fn field_of_colours(&self, ui: &mut Ui, name: &str, height: f32, colour_at: impl Fn(f32, f32) -> theme::Rgb, knob: Option<Vec2>) -> Option<(Vec2, bool)> {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Slider, ui.is_enabled(), name));
        ui.painter().add(self.draw(Pane { kind: Kind::Groove(f32::MIN), ..self.pane(rect, 12.0) }));
        let inside = rect.shrink(3.0);
        let round = 9.0_f32.min(inside.height() / 2.0);
        let mut mesh = egui::Mesh::default();
        let steps = (inside.width() / 3.0).ceil().max(2.0) as u32;
        for i in 0..=steps {
            let part = i as f32 / steps as f32;
            let x = part * inside.width();
            let edge = (round - x.min(inside.width() - x)).max(0.0);
            let cut = round - (round * round - edge * edge).max(0.0).sqrt(); // the corners are round
            for y in [cut, inside.height() - cut] {
                mesh.colored_vertex(inside.min + vec2(x, y), colour(colour_at(part, y / inside.height()), 0.86));
            }
            if i > 0 {
                let n = 2 * i;
                mesh.add_triangle(n - 2, n - 1, n);
                mesh.add_triangle(n - 1, n + 1, n);
            }
        }
        ui.painter().add(mesh);
        self.focus(ui, &response, rect, 12.0);
        let reach = inside.shrink(10.0_f32.min(inside.height() / 2.0 - 1.0));
        let place = |at: Pos2| ((at - reach.min) / reach.size()).clamp(Vec2::ZERO, Vec2::splat(1.0));
        let mut new = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on()).map(|at| (place(at), true));
        if response.drag_stopped() || response.clicked_by(egui::PointerButton::Primary) {
            new = ui.input(|i| i.pointer.interact_pos()).map(|at| (place(at), false)); // a finger is gone at once
        }
        if response.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
            let step = ui.input(|i| {
                let pressed = |k| i.num_presses(k) as f32;
                vec2(pressed(Key::ArrowRight) - pressed(Key::ArrowLeft), pressed(Key::ArrowDown) - pressed(Key::ArrowUp)) / vec2(24.0, 8.0)
            });
            if step != Vec2::ZERO {
                new = Some(((knob.unwrap_or(Vec2::splat(0.5)) + step).clamp(Vec2::ZERO, Vec2::splat(1.0)), false));
            }
        }
        if let Some(at) = new.map(|n| n.0).or(knob) {
            let at = reach.min + at * reach.size();
            ui.painter().circle_stroke(at + vec2(0.0, 1.0), 9.0, Stroke::new(3.5, Color32::from_black_alpha(120)));
            ui.painter().circle_stroke(at, 9.0, Stroke::new(2.5, TEXT));
        }
        new
    }

    /// One of the keys that lead to the pages. `open`: so many things wait there.
    pub fn tab(&self, ui: &mut Ui, symbol: &str, name: &str, chosen: bool, size: Vec2, open: usize) -> bool {
        let (rect, clicked) = self.press(ui, name, chosen as u8 as f32, size);
        let ink = if chosen { TEXT } else { MUTED };
        let at = pos2(rect.center().x, rect.top() + 21.0);
        crate::symbol::draw(ui.painter(), symbol, Rect::from_center_size(at, Vec2::splat(26.0)), ink);
        self.write(ui, pos2(rect.center().x, rect.top() + 44.0), egui::Align2::CENTER_CENTER, name, 12.5, ink);
        if open > 0 {
            let at = at + vec2(22.0, -6.0);
            ui.painter().circle_filled(at, 9.5, self.shine());
            ui.painter().text(at, egui::Align2::CENTER_CENTER, open.to_string(), FontId::proportional(13.0), Color32::from_black_alpha(230));
        }
        clicked
    }

    /// Shows where on the device the button is that has to be pressed.
    pub fn pulse(&self, ui: &Ui, symbol: &str, square: Rect) {
        let k = square.width() / 24.0;
        let (at, size) = match symbol {
            "bridge" => (vec2(12.0, 12.0), 4.0),
            _ => (vec2(17.6, 12.5), 1.6),
        };
        let time = ui.input(|i| i.time) as f32;
        let beat = 0.5 + 0.5 * (time * 3.6).sin();
        let at = square.min + at * k;
        ui.painter().circle_filled(at, size * k * (0.9 + 0.25 * beat), self.shine().gamma_multiply(0.35 + 0.5 * beat));
        ui.painter().circle_stroke(at, size * k * (1.35 + 0.5 * beat), Stroke::new(1.6, self.shine().gamma_multiply(0.9 - 0.6 * beat)));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }

    /// Buttons of the same width side by side.
    pub fn row(&self, ui: &mut Ui, items: &[(&'static str, &str)], current: &str) -> Option<&'static str> {
        let n = items.len() as f32;
        let width = (ui.available_width() - GAP * (n - 1.0)) / n;
        ui.horizontal(|ui| {
            items.iter().fold(None, |hit, (id, label)| if self.button(ui, label, *id == current, width, 42.0) { Some(*id) } else { hit })
        })
        .inner
    }

    /// A slider: a lit groove with a glass knob. Keyboard and screen reader get what egui's own slider offers.
    pub fn slider(&self, ui: &mut Ui, value: &mut u32, max: u32, step: f64) -> Response {
        self.slide(ui, value, max, step, None)
    }

    /// The slider of a lamp that is off: grey, and its knob stays at `kept` whatever the hand does.
    pub fn dark_slider(&self, ui: &mut Ui, value: &mut u32, kept: u32) -> Response {
        self.slide(ui, value, 100, 1.0, Some(kept))
    }

    /// Both are the same control, so it stays in the hand when the lamp goes on under it.
    fn slide(&self, ui: &mut Ui, value: &mut u32, max: u32, step: f64, dark: Option<u32>) -> Response {
        let (groove, knob) = (ui.painter().add(Shape::Noop), ui.painter().add(Shape::Noop));
        let response = ui
            .scope(|ui| {
                ui.spacing_mut().slider_width = ui.available_width();
                ui.spacing_mut().interact_size.y = 30.0;
                let widgets = &mut ui.visuals_mut().widgets;
                for w in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active] {
                    (w.bg_fill, w.bg_stroke, w.fg_stroke) = (Color32::TRANSPARENT, Stroke::NONE, Stroke::NONE);
                }
                ui.add(egui::Slider::new(value, 0..=max).step_by(step).show_value(false))
            })
            .inner;
        let rect = response.rect;
        // egui keeps this much room at the ends for its knob.
        let end = rect.height() / 2.5;
        let x = egui::lerp(rect.left() + end..=rect.right() - end, dark.unwrap_or(*value) as f32 / max as f32);
        let line = Rect::from_center_size(rect.center(), vec2(rect.width(), 12.0));
        if dark.is_some() {
            let place = Rect::from_center_size(pos2(x, rect.center().y), vec2(30.0, 18.0));
            ui.painter().set(groove, self.draw(Pane { kind: Kind::Groove(f32::MIN), ..self.pane(line, 6.0) }));
            ui.painter().set(knob, egui::epaint::RectShape::new(place, 9.0, Color32::from_rgba_unmultiplied(30, 26, 24, 235), Stroke::new(1.0, TEXT.gamma_multiply(0.38)), StrokeKind::Inside));
            self.focus(ui, &response, place, 9.0);
            return response;
        }
        ui.painter().set(groove, self.draw(Pane { kind: Kind::Groove(x), ..self.pane(line, 6.0) }));
        let mut pane = self.touched(ui, &response, self.pane(Rect::from_center_size(pos2(x, rect.center().y), vec2(36.0, 24.0)), 12.0));
        pane.chosen = 0.35 + 0.65 * pane.press;
        ui.painter().set(knob, self.draw(pane));
        self.focus(ui, &response, pane.rect, 12.0);
        response
    }

    /// The groove of a slider that has nothing to set at the moment.
    pub fn groove(&self, ui: &Ui) {
        let line = Rect::from_center_size(ui.max_rect().center(), vec2(ui.max_rect().width(), 12.0));
        ui.painter().add(self.draw(Pane { kind: Kind::Groove(f32::MIN), ..self.pane(line, 6.0) }));
    }

    /// A switch with its text. Returns whether it was changed.
    pub fn switch(&self, ui: &mut Ui, on: &mut bool, text: &str) -> bool {
        self.named_switch(ui, on, text, text)
    }

    /// The name is for screen readers, where the text stands somewhere else.
    pub fn named_switch(&self, ui: &mut Ui, on: &mut bool, text: &str, name: &str) -> bool {
        let font = FontId::proportional(BODY);
        let galley = ui.painter().layout(text.to_owned(), font, TEXT, ui.available_width() - 60.0);
        let size = vec2(56.0 + galley.size().x, galley.size().y.max(28.0));
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            *on = !*on;
            response.mark_changed();
        }
        response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, name));
        let track = Rect::from_center_size(pos2(rect.left() + 23.0, rect.center().y), vec2(46.0, 24.0));
        self.draw_switch(ui, track, response.id, *on, |knob| self.touched(ui, &response, knob));
        self.focus(ui, &response, track, 12.0);
        let at = pos2(rect.left() + 56.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley_with_override_text_color(at + vec2(0.0, 1.0), galley.clone(), Color32::from_black_alpha(220));
        ui.painter().galley(at, galley, TEXT);
        response.changed()
    }

    /// Only the picture of a switch: what is around it is the key.
    pub fn shown_switch(&self, ui: &Ui, middle: Pos2, id: Id, on: bool) {
        self.draw_switch(ui, Rect::from_center_size(middle, vec2(46.0, 24.0)), id, on, |knob| knob);
    }

    fn draw_switch(&self, ui: &Ui, track: Rect, id: Id, on: bool, knob: impl FnOnce(Pane) -> Pane) {
        let t = ui.ctx().animate_bool_with_time(id.with("on"), on, 0.16);
        let x = egui::lerp(track.left() + 13.0..=track.right() - 13.0, t);
        let lit = if on || t > 0.0 { x } else { track.left() - 9.0 };
        ui.painter().add(self.draw(Pane { kind: Kind::Groove(lit), ..self.pane(track, 12.0) }));
        let mut pane = knob(self.pane(Rect::from_center_size(pos2(x, track.center().y), vec2(20.0, 20.0)), 10.0));
        pane.chosen = 0.35 * t;
        ui.painter().add(self.draw(pane));
    }

    /// An empty groove.
    pub fn trough(&self, rect: Rect, round: f32) -> Shape {
        self.draw(Pane { kind: Kind::Groove(f32::MIN), ..self.pane(rect, round) })
    }

    /// One line of text to fill in, in a groove.
    pub fn field(&self, ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
        if self.pad {
            return self.pad_field(ui, text, hint, width);
        }
        let groove = ui.painter().add(Shape::Noop);
        let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 9));
        let response = ui.add(egui::TextEdit::singleline(text).desired_width(width).hint_text(hint).frame(frame));
        ui.painter().set(groove, self.trough(response.rect, 10.0));
        self.focus(ui, &response, response.rect, 10.0);
        response
    }

    /// Lets the theme follow the lamps: their colours, and how much each counts. Without any it stays.
    pub fn follow(&mut self, ctx: &egui::Context, lamps: Option<&[(theme::Rgb, f32)]>, at_once: bool) {
        let now = ctx.input(|i| i.time);
        if now < self.change.1 && !at_once {
            return; // one change after the other
        }
        if let Some(index) = self.auto.follow(lamps, self.chosen, now, at_once) {
            self.choose(index, now, if at_once { CHANGE } else { SLOW_CHANGE });
            theme::save(index, true);
            ctx.request_repaint();
        } else if self.auto.waits() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    /// The automatic choice, where there are lamps to follow, and the 16 themes, each as a piece of its own glass. Gives whether one was pressed.
    pub fn themes(&mut self, ui: &mut Ui, lamps: bool) -> bool {
        let mut pressed = false;
        if lamps && self.button(ui, t().follow_lamps, self.auto.on, ui.available_width(), 42.0) {
            self.auto.on = !self.auto.on;
            pressed = true;
        }
        const ACROSS: usize = SAMPLE_COLUMNS;
        let width = (ui.available_width() - GAP * (ACROSS as f32 - 1.0)) / ACROSS as f32;
        for row in 0..THEMES.len().div_ceil(ACROSS) {
            ui.horizontal(|ui| {
                for index in (row * ACROSS..THEMES.len()).take(ACROSS) {
                    let name = THEMES[index].name();
                    if self.key(ui, name, name, index == self.chosen, vec2(width, 52.0), Some(index)) {
                        self.choose(index, ui.input(|i| i.time), CHANGE);
                        self.auto.on = false;
                        pressed = true;
                    }
                }
            });
        }
        if pressed {
            theme::save(self.chosen, self.auto.on);
        }
        pressed
    }

    /// A piece of glass with something on it.
    pub fn sheet(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        let glass = ui.painter().add(Shape::Noop);
        let inside = egui::Frame::NONE.inner_margin(14).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
        ui.painter().set(glass, self.draw(self.pane(inside.response.rect, 14.0)));
    }

    pub fn toggle(&mut self, panel: Panel) {
        self.open = if self.open == Some(panel) { None } else { Some(panel) };
    }

    /// Opens and closes softly: which panel is to be seen and how much of it, from 0 to 1. Escape closes it.
    pub fn panel(&mut self, ui: &Ui) -> Option<(Panel, f32)> {
        if self.open.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.open = None;
        }
        // One takes the place of the other at once: never both below each other.
        [Panel::Themes, Panel::Options, Panel::Info]
            .map(|p| (p, ui.ctx().animate_bool_with_time(Id::unique(("panel", p as u8)), self.open == Some(p), 0.18)))
            .into_iter()
            .find(|(p, shown)| *shown > 0.0 && self.open.is_none_or(|o| o == *p))
    }
}

fn skin_of(index: usize) -> Skin {
    Skin { colours: THEMES[index].colours, from: index, to: index, fade: 1.0, vivid: 1.0 }
}

fn colour(c: theme::Rgb, bright: f32) -> Color32 {
    let [r, g, b] = c.map(|v| (v * bright * 255.0).round().min(255.0) as u8);
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput};

    use super::*;

    /// The controls in a window without graphics card, driven by hand.
    struct Window {
        ctx: egui::Context,
        look: Look,
        time: f64,
    }

    impl Window {
        fn new() -> Self {
            let ctx = egui::Context::default();
            let look = Look::with(&ctx, None, 0);
            Self { ctx, look, time: 0.0 }
        }

        fn frame<T>(&mut self, events: Vec<Event>, mut add: impl FnMut(&mut Look, &mut Ui) -> T) -> T {
            self.time += 0.02;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut out = None;
            let mut output = self.ctx.run_ui(input, |ui| {
                self.look.begin(ui);
                out = Some(add(&mut self.look, ui));
            });
            output.textures_delta.clear();
            out.unwrap()
        }

        /// Moves there, presses and lets go; true if `add` said so in one of the frames.
        fn click(&mut self, at: Pos2, mut add: impl FnMut(&mut Look, &mut Ui) -> bool) -> bool {
            let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let mut hit = false;
            for events in [vec![], vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)], vec![]] {
                hit |= self.frame(events, &mut add);
            }
            hit
        }
    }

    #[test]
    fn a_button_is_clicked_only_where_it_is() {
        let mut w = Window::new();
        let add = |look: &mut Look, ui: &mut Ui| look.button(ui, "Film", false, 100.0, 42.0);
        assert!(w.click(pos2(50.0, 20.0), add));
        assert!(!w.click(pos2(300.0, 300.0), add));
        assert!(!w.click(pos2(50.0, 20.0), |look, ui| ui.add_enabled_ui(false, |ui| look.button(ui, "Film", false, 100.0, 42.0)).inner));
    }

    #[test]
    fn one_panel_takes_the_place_of_the_other() {
        let mut w = Window::new();
        let settle = |w: &mut Window| (0..15).fold(None, |_, _| w.frame(vec![], |look, ui| look.panel(ui)));
        assert!(settle(&mut w).is_none());
        w.look.toggle(Panel::Themes);
        assert!(settle(&mut w) == Some((Panel::Themes, 1.0)));
        w.look.toggle(Panel::Info);
        assert!(w.frame(vec![], |look, ui| look.panel(ui)).is_none_or(|(p, _)| p == Panel::Info));
        assert!(settle(&mut w) == Some((Panel::Info, 1.0)));
        let escape = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        w.frame(vec![escape], |look, ui| look.panel(ui));
        assert!(settle(&mut w).is_none());
    }

    #[test]
    fn a_quick_press_stays_visible_and_then_ends() {
        let mut w = Window::new();
        let mut depth = 0.0;
        let mut add = |look: &mut Look, ui: &mut Ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(100.0, 40.0), Sense::click());
            let pane = look.pane(rect, 8.0);
            depth = look.touched(ui, &response, pane).press;
            false
        };
        w.click(pos2(50.0, 20.0), &mut add);
        w.frame(vec![], &mut add);
        w.frame(vec![], &mut add);
        let held = depth;
        let mut add = |look: &mut Look, ui: &mut Ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(100.0, 40.0), Sense::click());
            let pane = look.pane(rect, 8.0);
            depth = look.touched(ui, &response, pane).press;
        };
        for _ in 0..12 {
            w.frame(vec![], &mut add);
        }
        assert!(held > 0.9, "{held}");
        assert_eq!(depth, 0.0);
    }

    #[test]
    fn slider_and_switch_change_their_value() {
        let mut w = Window::new();
        let mut value = 20;
        w.click(pos2(300.0, 15.0), |look, ui| look.slider(ui, &mut value, 200, 2.0).changed());
        assert!((145..=158).contains(&value) && value % 2 == 0, "{value}");
        let mut on = false;
        assert!(w.click(pos2(20.0, 14.0), |look, ui| look.switch(ui, &mut on, "Updates")));
        assert!(on);
    }

    #[test]
    fn a_click_on_a_theme_changes_to_it_smoothly() {
        let mut w = Window::new();
        for _ in 0..150 {
            w.frame(vec![], |look, ui| look.themes(ui, false)); // the colour of the start has come in
        }
        let mut news = Vec::new();
        w.click(pos2(150.0, 20.0), |look, ui| {
            news.push(look.themes(ui, false));
            false
        });
        assert_eq!((news.iter().filter(|n| **n).count(), w.look.chosen), (1, 1));
        let (old, new) = (THEMES[0].colours.main, THEMES[1].colours.main);
        let between = w.look.skin.colours.main;
        assert!(between != old && between != new, "{between:?}");
        for _ in 0..40 {
            w.frame(vec![], |look, ui| look.themes(ui, false));
        }
        assert_eq!(w.look.skin.colours.main, new);
    }
}
