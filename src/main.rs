//! 8K_control: app to control the Sync Box 8K in the home network, without cloud or account.

mod androidtv;
mod api;
mod app;
mod bridge;
mod cinema;
mod colour;
mod config;
#[cfg(debug_assertions)]
mod demo;
mod devices;
mod display;
mod finger;
mod glass;
mod home;
mod look;
mod net;
mod pad;
mod rest;
mod platform;
mod setup;
mod symbol;
mod text;
mod theme;
mod worker;

use std::process::ExitCode;

use eframe::egui;

/// The pages are made for a phone held upright. This is their usual width; on a tablet or in a large window they get at most twice as wide.
pub const WIDTH: f32 = 440.0;

/// The box could not be told, so it still lists the app.
const STILL_LISTED: u8 = 3;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    text::load_language();
    let result = match args.first().map(String::as_str) {
        Some("--version") => {
            println!("{} {}", text::TITLE, text::VERSION);
            Ok(())
        }
        Some("--licenses") => {
            use std::io::Write;
            let _ = std::io::stdout().write_all(platform::NOTICE.as_bytes()); // a pager may close early
            Ok(())
        }
        Some("--status") => {
            print_status();
            Ok(())
        }
        Some("--forget") => match config::forget() {
            Ok(true) => return ExitCode::from(STILL_LISTED),
            other => other.map(drop).map_err(|e| e.to_string()),
        },
        Some("--install" | "--remove") => setup::from_terminal(&args).map_err(|e| e.to_string()),
        first if first == Some("--setup") || first.is_none() && std::env::current_exe().is_ok_and(|p| platform::is_setup(&p)) => {
            window("Setup", [WIDTH, 440.0], Box::new(|cc| Ok(Box::new(setup::Setup::new(cc)?))))
        }
        _ => window(text::VERSION, first_size(), Box::new(|cc| Ok(Box::new(app::App::new(cc))))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{} {e}", text::t().failed);
            ExitCode::FAILURE
        }
    }
}

fn first_size() -> [f32; 2] {
    #[cfg(debug_assertions)]
    if let Some(size) = demo::Demo::from_env().and_then(|d| d.window()) {
        return size.into();
    }
    [WIDTH, 760.0]
}

fn window(title: &str, size: [f32; 2], app: eframe::AppCreator<'static>) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("control_8k")
            .with_icon(egui::IconData { rgba: text::ICON.to_vec(), width: text::ICON_SIZE as u32, height: text::ICON_SIZE as u32 })
            .with_inner_size(size)
            .with_min_inner_size([360.0, 340.0]),
        ..Default::default()
    };
    eframe::run_native(&format!("{} {title}", text::TITLE), options, app).map_err(|e| e.to_string())
}

/// For checks from a terminal: finds the box and prints its state, never the token.
fn print_status() {
    let found = net::services(&["_huesync._tcp"], std::time::Duration::from_secs(4), platform::PERMISSION, true);
    println!("search: {:?}", found.first().map(|s| s.ip.to_string()));
    let Some(c) = config::load() else { return println!("not paired") };
    let client = api::Client::new(&c.host, Some(c.token), c.cert_sha256);
    for _ in 0..2 {
        let start = std::time::Instant::now();
        match client.status() {
            Ok(s) => println!(
                "{} {} sync={} mode={} intensity={} brightness={} input={} bridge={} signal={:?} ({} ms)",
                s.device.device_type, s.device.firmware_version, s.execution.sync_active, s.sync_mode(), s.intensity(),
                s.execution.brightness, s.execution.hdmi_source, s.hue.connection_state, s.signal(),
                start.elapsed().as_millis()
            ),
            Err(e) => println!("{e:?}"),
        }
    }
}
