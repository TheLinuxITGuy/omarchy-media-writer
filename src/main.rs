//! Omarchy Media Writer: write an Omarchy edition to a USB drive.

mod editions;
mod theme;
mod udisks;
mod ui;
mod util;
mod worker;

use adw::prelude::*;
use gtk::glib;

pub const APP_ID: &str = "io.github.thelinuxitguy.OmarchyMediaWriter";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--version") => {
            println!("omarchy-media-writer {}", env!("CARGO_PKG_VERSION"));
            return glib::ExitCode::SUCCESS;
        }
        Some("--list-drives") => return list_drives(),
        Some("--list-editions") => {
            let (list, live) = editions::fetch();
            println!("source: {}", if live { "omarchy.org" } else { "built-in fallback" });
            for e in list {
                let size = e.size.map(util::human_size).unwrap_or_else(|| "?".into());
                println!("{:<11} {:<8} {:>8}  {}", e.id, e.version, size, e.url);
            }
            return glib::ExitCode::SUCCESS;
        }
        Some("--help" | "-h") => {
            println!(
                "Usage: omarchy-media-writer [IMAGE.iso | --list-drives | --list-editions | --version]\n\n\
                 With no option, opens the window. Given an image file, opens it ready to write. Set OMW_INCLUDE_LOOP=1 to also offer loop\n\
                 devices as targets (for testing without a USB drive)."
            );
            return glib::ExitCode::SUCCESS;
        }
        _ => {}
    }

    let file = args.get(1).map(std::path::PathBuf::from).filter(|p| p.is_file());
    if args.len() > 1 && file.is_none() {
        eprintln!("omarchy-media-writer: {} is not a file (try --help)", args[1]);
        return glib::ExitCode::FAILURE;
    }

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_startup(|_| {
        gtk::Window::set_default_icon_name(APP_ID);
        theme::install();
    });
    app.connect_activate(move |app| {
        if let Some(w) = app.active_window() {
            w.present();
        } else {
            ui::build(app, file.clone());
        }
    });
    app.run_with_args(&args[..1])
}

fn list_drives() -> glib::ExitCode {
    match udisks::system_bus().and_then(|b| udisks::list_drives(&b)) {
        Ok(d) if d.is_empty() => println!("No removable drives found."),
        Ok(d) => d.iter().for_each(|d| println!("{:<12} {:>9}  {}", d.device, util::human_size(d.size), d.label)),
        Err(e) => {
            eprintln!("{e:#}");
            return glib::ExitCode::FAILURE;
        }
    }
    glib::ExitCode::SUCCESS
}
