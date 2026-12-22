//! Installs and removes the app for the current user: in a window with the look of the app, or from a terminal.

use std::io::Result;
use std::thread::JoinHandle;

use eframe::egui::{self, Ui, ViewportCommand};

use crate::look::{BODY, GAP, Look, MUTED, TEXT, WARNING};
use crate::platform::Installation;
use crate::text::{self, t};
use crate::config;

/// `--install [--desktop]` and `--remove [--forget]`, for scripts.
pub fn from_terminal(args: &[String]) -> Result<()> {
    let has = |name: &str| args.iter().any(|a| a == name);
    let place = Installation::new()?;
    if has("--remove") {
        let still_listed = has("--forget") && config::forget()?;
        place.remove()?;
        println!("removed: {}", place.program.display());
        if still_listed {
            println!("{}", t().still_listed);
        }
    } else {
        place.install(has("--desktop") || place.on_desktop() == Some(true))?;
        println!("installed: {}", place.program.display());
    }
    Ok(())
}

enum Page {
    Start,
    /// Asks before removing.
    Remove,
    /// The box may take some seconds to answer.
    Removing(JoinHandle<Result<bool>>),
    Done(&'static str),
}

pub struct Setup {
    look: Look,
    icon: egui::TextureHandle,
    place: Installation,
    page: Page,
    on_desktop: bool,
    open: bool,
    forget: bool,
    note: Option<String>,
}

impl Setup {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let place = Installation::new()?;
        Ok(Self {
            look: Look::new(cc),
            icon: text::icon(&cc.egui_ctx),
            page: Page::Start,
            on_desktop: place.on_desktop() == Some(true),
            open: true,
            forget: false,
            note: None,
            place,
        })
    }

    fn start(&mut self, ui: &mut Ui) {
        let there = self.place.exists();
        self.look.label(ui, t().setup, BODY, TEXT);
        ui.add_space(GAP);
        if self.place.on_desktop().is_some() {
            self.look.switch(ui, &mut self.on_desktop, t().on_desktop);
        }
        self.look.switch(ui, &mut self.open, t().open_after);
        ui.add_space(GAP);
        if self.look.button(ui, if there { t().renew } else { t().set_up }, true, ui.available_width(), 56.0) {
            match self.place.install(self.on_desktop).and_then(|()| if self.open { self.place.open() } else { Ok(()) }) {
                Ok(()) if self.open => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                Ok(()) => self.done(t().installed),
                Err(e) => self.note = Some(format!("{} {e}", t().failed)),
            }
        }
        if there && self.look.button(ui, t().remove_ask, false, ui.available_width(), 42.0) {
            (self.page, self.note) = (Page::Remove, None);
        }
    }

    fn ask(&mut self, ui: &mut Ui) {
        self.look.switch(ui, &mut self.forget, t().forget);
        self.look.label(ui, if self.forget { t().forget_yes } else { t().forget_no }, 13.0, MUTED);
        ui.add_space(GAP);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - GAP) / 2.0;
            if self.look.button(ui, t().remove, true, width, 42.0) {
                let forget = self.forget;
                let ctx = ui.ctx().clone();
                self.page = Page::Removing(std::thread::spawn(move || {
                    let still_listed = forget && config::forget()?;
                    Installation::new()?.remove()?;
                    ctx.request_repaint();
                    Ok(still_listed)
                }));
            }
            if self.look.button(ui, t().cancel, false, width, 42.0) {
                self.page = Page::Start;
            }
        });
    }

    fn done(&mut self, text: &'static str) {
        (self.page, self.note) = (Page::Done(text), None);
    }
}

impl eframe::App for Setup {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.look.destroy(gl);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            self.look.begin(ui);
            egui::Frame::NONE.inner_margin(20).show(ui, |ui| {
                self.look.title(ui, &self.icon);
                ui.add_space(GAP);
                match std::mem::replace(&mut self.page, Page::Start) {
                    Page::Start => self.start(ui),
                    Page::Remove => {
                        self.page = Page::Remove;
                        self.ask(ui);
                    }
                    Page::Removing(work) if work.is_finished() => match work.join() {
                        Ok(Ok(still_listed)) => {
                            self.done(t().removed);
                            self.note = still_listed.then(|| t().still_listed.to_owned());
                        }
                        Ok(Err(e)) => self.note = Some(format!("{} {e}", t().failed)),
                        Err(_) => self.note = Some(t().failed.to_owned()),
                    },
                    Page::Removing(work) => {
                        self.page = Page::Removing(work);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            self.look.label(ui, t().working, BODY, TEXT);
                        });
                        ui.ctx().request_repaint_after_secs(0.1);
                    }
                    Page::Done(text) => {
                        self.page = Page::Done(text);
                        self.look.label(ui, text, BODY, TEXT);
                        ui.add_space(GAP);
                        if self.look.button(ui, t().close, false, 140.0, 42.0) {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                }
                if let Some(note) = &self.note {
                    ui.add_space(GAP);
                    self.look.label(ui, note, BODY, WARNING);
                }
            });
        });
    }
}
