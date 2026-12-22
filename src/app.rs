//! The window.

use eframe::egui::{self, Ui};
use serde_json::{Value, json};

use crate::api::{Error, Status};
use crate::look::{BODY, GAP, Look, MUTED, Panel, TEXT, WARNING};
use crate::text::{self, t};
use crate::theme;
use crate::worker::{self, Cmd, Handle, Phase};

pub struct App {
    look: Look,
    icon: egui::TextureHandle,
    worker: Handle,
    address: String,
    /// Slider position while it is being dragged.
    brightness: Option<u32>,
    confirm_update: bool,
    #[cfg(debug_assertions)]
    demo: Option<crate::demo::Demo>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = cc.egui_ctx.clone();
        let start = move || worker::start(move || ctx.request_repaint());
        #[cfg(debug_assertions)]
        let demo = crate::demo::Demo::from_env();
        Self {
            look: Look::new(cc),
            icon: text::icon(&cc.egui_ctx),
            #[cfg(debug_assertions)]
            worker: if demo.is_some() { worker::demo(crate::demo::Demo::status()) } else { start() },
            #[cfg(not(debug_assertions))]
            worker: start(),
            address: String::new(),
            brightness: None,
            confirm_update: false,
            #[cfg(debug_assertions)]
            demo,
        }
    }

    fn wait(&self, ui: &mut Ui, text: &str) {
        ui.horizontal_top(|ui| {
            ui.spinner();
            self.look.label(ui, text, BODY, TEXT);
        });
    }

    fn heading(&self, ui: &mut Ui, text: &str) {
        ui.add_space(6.0);
        self.look.label(ui, text, 13.0, MUTED);
    }

    fn set(&self, body: Value) {
        self.worker.send(Cmd::Set(body));
    }

    /// The title, and below it the themes or the info when they are open.
    fn head(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            self.look.name(ui, 23.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.look.sign(ui, "i", t().info, self.look.open == Some(Panel::Info), 32.0) {
                    self.look.toggle(Panel::Info);
                }
                let theme = format!("{}: {}", t().theme, self.look.theme_name());
                if self.look.button(ui, &theme, self.look.open == Some(Panel::Themes), 152.0, 32.0) {
                    self.look.toggle(Panel::Themes);
                }
            });
        });
        if let Some((panel, shown)) = self.look.panel(ui) {
            ui.scope(|ui| {
                ui.multiply_opacity(shown);
                match panel {
                    Panel::Themes => {
                        if let Some(index) = self.look.themes(ui) {
                            theme::save(index);
                        }
                    }
                    Panel::Info => self.info(ui),
                }
            });
            ui.add_space(GAP);
        }
    }

    fn info(&self, ui: &mut Ui) {
        self.look.sheet(ui, |ui| {
            self.look.title(ui, &self.icon);
            self.look.label(ui, t().about, 14.0, TEXT);
            self.look.label(ui, t().copyright, 14.0, TEXT);
            if let Some(code) = self.look.row(ui, &text::LANGUAGES, text::language()) {
                text::set_language(code);
                text::save_language(code);
            }
        });
    }

    fn pairing(&mut self, ui: &mut Ui) {
        if self.look.button(ui, t().find, false, ui.available_width(), 44.0) {
            self.worker.send(Cmd::Pair(String::new()));
        }
        ui.add_space(GAP);
        let label = self.look.label(ui, t().address, BODY, TEXT);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 150.0).clamp(120.0, 200.0);
            self.look.field(ui, &mut self.address, "192.168.…", width).labelled_by(label.id);
            let ok = self.address.trim().parse::<std::net::Ipv4Addr>().is_ok();
            if ui.add_enabled_ui(ok, |ui| self.look.button(ui, t().pair, false, 110.0, 36.0)).inner {
                self.worker.send(Cmd::Pair(self.address.trim().to_owned()));
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui, s: &Status, refused: bool, checked: bool) {
        let bridge = match s.area() {
            Some(a) if s.bridge_ok() => format!("{} · {} {}", a.name, a.num_lights, t().lights),
            _ => t().no_bridge.to_owned(),
        };
        self.look.label(ui, format!("{bridge} · {}", s.signal().unwrap_or_else(|| t().no_signal.into())), BODY, MUTED);

        let on = s.execution.sync_active;
        if self.look.button(ui, if on { t().sync_on } else { t().sync_off }, on, ui.available_width(), 60.0) {
            self.set(json!({"syncActive": !on}));
        }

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
        let slider = self.look.slider(ui, &mut value, 200, 2.0);
        if slider.dragged() {
            self.brightness = Some(value);
        } else if slider.drag_stopped() || slider.changed() {
            self.set(json!({"brightness": value}));
            self.brightness = None;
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
        if refused {
            self.look.label(ui, t().refused, BODY, WARNING);
        }

        ui.add_space(GAP + 4.0);
        self.software(ui, s, checked);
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

    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if let Some(demo) = &mut self.demo {
            demo.input(input);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        #[cfg(debug_assertions)]
        if let Some(demo) = &mut self.demo {
            self.look.open = self.look.open.or(demo.open);
            if let Some(index) = demo.step(ui.ctx()) {
                self.look.show(index);
            }
        }
        let (phase, status, refused, checked) = {
            let s = self.worker.shared();
            (s.phase.clone(), s.status.clone(), s.refused, s.update_checked)
        };
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            self.look.begin(ui);
            // The margin is inside the scrolled part, so that shadows and light at the edge are not cut off.
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| egui::Frame::NONE.inner_margin(16).show(ui, |ui| {
                self.head(ui);
                match phase {
                    Phase::Connecting => self.wait(ui, t().connecting),
                    Phase::Searching => self.wait(ui, t().searching),
                    Phase::Updating => self.wait(ui, t().updating),
                    Phase::PressButton => {
                        self.wait(ui, t().press);
                        if self.look.button(ui, t().cancel, false, 130.0, 42.0) {
                            self.worker.send(Cmd::Cancel);
                        }
                    }
                    Phase::NotPaired => {
                        self.look.label(ui, t().not_paired, BODY, TEXT);
                        self.pairing(ui);
                    }
                    Phase::NotFound => {
                        self.look.label(ui, t().not_found, BODY, TEXT);
                        self.pairing(ui);
                    }
                    Phase::Ready => {
                        if let Some(s) = &status {
                            self.controls(ui, s, refused, checked);
                        }
                    }
                    Phase::Failed(e) => {
                        let message = match e {
                            Error::Offline(_) => t().offline.to_owned(),
                            Error::WrongCertificate => t().wrong_cert.to_owned(),
                            Error::NotPaired => t().not_paired.to_owned(),
                            Error::Refused(m) => format!("{} {m}", t().error),
                        };
                        self.look.label(ui, message, BODY, TEXT);
                        ui.collapsing(t().repair, |ui| self.pairing(ui));
                    }
                }
            }));
        });
    }
}
