//! Keys on the glass for the little that has to be typed on a phone: an address, or the code a television shows. The keyboard of the system
//! would cover half of the page, and an app that draws itself does not get letters from every one of them.

use eframe::egui::{self, Align2, FontId, Id, Key, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};

use crate::look::{BODY, GAP, Look, MUTED, TEXT};
use crate::text::t;

const KEY: f32 = 46.0;
/// Height of all keys, with the room around them.
pub const PAD: f32 = 3.0 * KEY + 4.0 * GAP;

/// `<` takes the last one away, `>` is for done.
const CODE: [&str; 3] = ["123456", "7890<>", "ABCDEF"];
const ADDRESS: [&str; 3] = ["12345", "67890", ".<>"];

/// The field that is being filled in.
#[derive(Clone)]
struct Typing {
    field: Id,
    code: bool,
    /// Pressed, and not yet in the field.
    typed: String,
    since: u64,
    /// When the field was there last: with it the keys go away.
    seen: u64,
}

fn memory() -> Id {
    Id::unique("typing")
}

fn typing(ctx: &egui::Context) -> Option<Typing> {
    ctx.data(|d| d.get_temp::<Typing>(memory())).filter(|t| t.seen + 2 >= ctx.cumulative_pass_nr())
}

pub fn is_open(ctx: &egui::Context) -> bool {
    typing(ctx).is_some()
}

pub fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Typing>(memory()));
}

impl Look {
    /// A field that is filled in with the keys on the glass. A hint with dots in it asks for an address, one without for a code.
    pub fn pad_field(&self, ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
        let (rect, mut response) = ui.allocate_exact_size(vec2(width + 24.0, 36.0), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, ui.is_enabled(), text.as_str()));
        let (ctx, now) = (ui.ctx().clone(), ui.ctx().cumulative_pass_nr());
        let mut mine = typing(&ctx).filter(|t| t.field == response.id);
        if response.clicked() && mine.is_none() {
            mine = Some(Typing { field: response.id, code: !hint.contains('.'), typed: String::new(), since: now, seen: now });
            ctx.request_repaint();
        }
        let open = mine.is_some();
        if let Some(mut t) = mine {
            let typed = std::mem::take(&mut t.typed);
            for c in typed.chars() {
                if c == '<' {
                    text.pop();
                } else if text.len() < if t.code { 6 } else { 15 } {
                    text.push(c);
                }
                response.mark_changed();
            }
            if now < t.since + 4 || !typed.is_empty() {
                response.scroll_to_me(Some(egui::Align::Center)); // the keys have just taken some of the page, or something has come above it
                ctx.request_repaint();
            }
            t.seen = now;
            ctx.data_mut(|d| d.insert_temp(memory(), t));
        }
        ui.painter().add(self.trough(rect, 10.0));
        let (shown, ink) = if text.is_empty() { (hint, MUTED.gamma_multiply(0.6)) } else { (text.as_str(), TEXT) };
        let end = ui.painter().text(pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, shown, FontId::proportional(BODY), ink);
        if open {
            let x = if text.is_empty() { rect.left() + 11.0 } else { end.right() + 1.5 };
            ui.painter().vline(x, rect.center().y - 9.0..=rect.center().y + 9.0, (1.5, self.shine()));
            ui.painter().rect_stroke(rect, 10.0, (1.5, self.shine()), egui::StrokeKind::Inside);
        }
        response
    }

    /// The keys, while something is being typed.
    pub fn pad(&self, ui: &mut Ui) {
        let Some(mut open) = typing(ui.ctx()) else { return };
        let mut done = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let place = ui.max_rect();
        let rows = if open.code { CODE } else { ADDRESS };
        for (y, row) in rows.iter().enumerate() {
            let n = row.len() as f32;
            let size = vec2((place.width() - (n - 1.0) * GAP) / n, KEY);
            for (x, key) in row.char_indices() {
                let at = place.min + vec2(x as f32 * (size.x + GAP), GAP + y as f32 * (KEY + GAP));
                let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt(("key", key)).max_rect(Rect::from_min_size(at, size)));
                let sign = match key { '<' => Some(("delete", t().delete)), '>' => Some(("check", t().close)), _ => None };
                let pressed = match sign {
                    Some((symbol, name)) => {
                        let (rect, pressed) = self.press(ui, name, 0.0, size);
                        crate::symbol::draw(ui.painter(), symbol, Rect::from_center_size(rect.center(), Vec2::splat(24.0)), TEXT);
                        pressed
                    }
                    None => self.button(ui, key.encode_utf8(&mut [0; 4]), false, size.x, KEY),
                };
                if pressed && key == '>' {
                    done = true;
                } else if pressed {
                    open.typed.push(key);
                }
            }
        }
        if done {
            close(ui.ctx());
        } else {
            ui.ctx().data_mut(|d| d.insert_temp(memory(), open));
        }
    }
}
