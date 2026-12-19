//! Follow the current Omarchy theme: its colors.toml is mapped onto libadwaita's
//! named colors, and re-read when the theme changes.

use std::collections::HashMap;
use std::path::PathBuf;

use gtk::gdk;
use gtk::glib;

const BASE_CSS: &str = r#"
.edition-badge {
  border-radius: 12px;
  -gtk-icon-size: 22px;
  background: alpha(@accent_bg_color, 0.16);
  color: @accent_color;
}
.hero-title { font-size: 26px; font-weight: 800; letter-spacing: -0.5px; }
.hero-sub { opacity: 0.75; }
.stage-title { font-size: 20px; font-weight: 700; }
.big-percent { font-size: 54px; font-weight: 800; font-feature-settings: "tnum"; color: @accent_color; }
.mono { font-family: monospace; font-size: 11px; opacity: 0.7; }
progressbar.thick trough, progressbar.thick progress { min-height: 10px; border-radius: 6px; }
.step-row { padding: 4px 0; }
.step-row.pending { opacity: 0.45; }
.step-row.active label { font-weight: 700; }
.step-row.done image { color: @success_color; }
statuspage.good image.icon { color: @success_color; opacity: 1; }
statuspage.bad image.icon { color: @error_color; opacity: 1; }
.pill-button { padding: 10px 28px; border-radius: 999px; font-weight: 700; }
"#;

pub fn colors_path() -> Option<PathBuf> {
    let candidates = [
        dirs::state_dir().map(|d| d.join("omarchy/current/theme/colors.toml")),
        dirs::config_dir().map(|d| d.join("omarchy/current/theme/colors.toml")),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

fn read_colors() -> Option<(String, HashMap<String, String>)> {
    let path = colors_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let map = table
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
        .collect();
    Some((text, map))
}

fn valid(c: &str) -> bool {
    c.starts_with('#') && matches!(c.len(), 4 | 7 | 9) && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn theme_css(c: &HashMap<String, String>) -> String {
    let get = |k: &str| c.get(k).filter(|v| valid(v)).cloned();
    let mut css = String::new();
    let mut define = |name: &str, value: Option<String>| {
        if let Some(v) = value {
            css.push_str(&format!("@define-color {name} {v};\n"));
        }
    };
    let accent = get("accent").or_else(|| get("blue"));
    define("accent_bg_color", accent.clone());
    define("accent_color", accent.clone());
    define("accent_fg_color", get("background"));
    define("window_bg_color", get("background"));
    define("window_fg_color", get("foreground"));
    define("view_bg_color", get("dark_background").or_else(|| get("background")));
    define("view_fg_color", get("foreground"));
    define("headerbar_bg_color", get("background"));
    define("headerbar_fg_color", get("foreground"));
    define("card_bg_color", get("lighter_background"));
    define("card_fg_color", get("foreground"));
    define("dialog_bg_color", get("lighter_background"));
    define("dialog_fg_color", get("foreground"));
    define("popover_bg_color", get("lighter_background"));
    define("popover_fg_color", get("foreground"));
    define("destructive_bg_color", get("red"));
    define("destructive_color", get("red"));
    define("error_color", get("red"));
    css
}

pub fn install() {
    let display = gdk::Display::default().expect("no display");
    let base = gtk::CssProvider::new();
    base.load_from_string(BASE_CSS);
    gtk::style_context_add_provider_for_display(&display, &base, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let themed = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(&display, &themed, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);

    let last = std::cell::RefCell::new(String::new());
    let apply = move || {
        let (text, colors) = read_colors().unwrap_or_default();
        if *last.borrow() == text {
            return;
        }
        *last.borrow_mut() = text;
        let scheme = match colors.get("mode").map(String::as_str) {
            Some("light") => adw::ColorScheme::ForceLight,
            Some("dark") => adw::ColorScheme::ForceDark,
            _ => adw::ColorScheme::Default,
        };
        adw::StyleManager::default().set_color_scheme(scheme);
        themed.load_from_string(&theme_css(&colors));
    };
    apply();
    // Theme switches replace a symlink, which file monitors miss; a cheap poll is reliable.
    glib::timeout_add_seconds_local(2, move || {
        apply();
        glib::ControlFlow::Continue
    });
}
