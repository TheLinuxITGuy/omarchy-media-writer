//! The window: pick an edition (or a file), pick a drive, write, verify.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::{gio, glib};

use crate::editions::{self, Edition, Kind};
use crate::udisks::{self, Drive};
use crate::util::{human_duration, human_size};
use crate::worker::{self, Job, Msg, Outcome, Source, Stage};

#[derive(Clone)]
enum Task {
    Write(Job),
    Restore(Drive),
}

struct WritePage {
    page: adw::NavigationPage,
    image_group: adw::PreferencesGroup,
    version: adw::ActionRow,
    arch: adw::ActionRow,
    size: adw::ActionRow,
    source: adw::ActionRow,
    drive_row: adw::ComboRow,
    no_drive: adw::ActionRow,
    delete_row: adw::SwitchRow,
    write_btn: gtk::Button,
}

struct MacPage {
    page: adw::NavigationPage,
    version: adw::ActionRow,
    size: adw::ActionRow,
    button: gtk::Button,
}

struct RestorePage {
    page: adw::NavigationPage,
    drive_row: adw::ComboRow,
    no_drive: adw::ActionRow,
    button: gtk::Button,
}

struct ProgressPage {
    page: adw::NavigationPage,
    stack: gtk::Stack,
    stage: gtk::Label,
    percent: gtk::Label,
    bar: gtk::ProgressBar,
    detail: gtk::Label,
    note: gtk::Label,
    steps: gtk::Box,
    step_rows: RefCell<Vec<(Vec<Stage>, gtk::Box, gtk::Image)>>,
    cancel: gtk::Button,
    result: adw::StatusPage,
    result_buttons: gtk::Box,
}

pub struct Ui {
    app: adw::Application,
    window: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    bus: Option<gio::DBusConnection>,

    editions: RefCell<Vec<Edition>>,
    edition_group: adw::PreferencesGroup,
    edition_rows: RefCell<Vec<adw::ActionRow>>,
    list_status: gtk::Label,

    drives: RefCell<Vec<Drive>>,
    drive_model: gtk::StringList,
    refresh_pending: Cell<bool>,
    drives_loaded: Cell<bool>,

    write: WritePage,
    mac: MacPage,
    restore: RestorePage,
    progress: ProgressPage,

    source: RefCell<Option<Source>>,
    mac_edition: RefCell<Option<Edition>>,
    last_task: RefCell<Option<Task>>,
    cancel: RefCell<Option<Arc<AtomicBool>>>,
    running: Cell<bool>,
    inhibit: Cell<u32>,
}

// ---------------------------------------------------------------- helpers

fn page(title: &str, tag: Option<&str>, content: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(content));
    let p = adw::NavigationPage::builder().title(title).child(&toolbar).build();
    if let Some(t) = tag {
        p.set_tag(Some(t));
    }
    p
}

fn property(title: &str) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(title).build();
    r.add_css_class("property");
    r.set_focusable(false);
    r.set_activatable(false);
    r
}

fn badge(icon: &str) -> gtk::Image {
    let img = gtk::Image::from_icon_name(icon);
    img.add_css_class("edition-badge");
    img.set_size_request(44, 44);
    img.set_valign(gtk::Align::Center);
    img
}

fn pill(label: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::builder().label(label).halign(gtk::Align::Center).build();
    b.add_css_class("pill-button");
    b.add_css_class(class);
    b
}

fn button_box(buttons: &[&gtk::Button]) -> gtk::Box {
    let b = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Center)
        .margin_top(12)
        .build();
    for x in buttons {
        b.append(*x);
    }
    b
}

fn no_drive_row() -> adw::ActionRow {
    let r = adw::ActionRow::builder()
        .title("No USB drive found")
        .subtitle("Plug one in; it shows up here on its own.")
        .build();
    r.add_prefix(&gtk::Image::from_icon_name("drive-removable-media-symbolic"));
    r
}

fn drive_combo() -> adw::ComboRow {
    adw::ComboRow::builder().title("Drive").use_subtitle(true).build()
}

// ---------------------------------------------------------------- build

pub fn build(app: &adw::Application, file: Option<PathBuf>) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Omarchy Media Writer")
        .default_width(620)
        .default_height(740)
        .width_request(360)
        .height_request(480)
        .build();

    let nav = adw::NavigationView::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&nav));
    window.set_content(Some(&toasts));

    let drive_model = gtk::StringList::new(&[]);

    // Home
    let home = adw::PreferencesPage::new();
    let hero = adw::PreferencesGroup::new();
    let hero_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(12).build();
    let hero_icon = gtk::Image::from_icon_name("drive-removable-media-symbolic");
    hero_icon.set_pixel_size(72);
    hero_icon.add_css_class("accent");
    let hero_title = gtk::Label::new(Some("Make an Omarchy USB drive"));
    hero_title.add_css_class("hero-title");
    let hero_sub = gtk::Label::new(Some(
        "Pick your hardware, plug in a USB drive and write. The image is downloaded, checked and verified for you.",
    ));
    hero_sub.add_css_class("hero-sub");
    hero_sub.set_wrap(true);
    hero_sub.set_justify(gtk::Justification::Center);
    hero_box.append(&hero_icon);
    hero_box.append(&hero_title);
    hero_box.append(&hero_sub);
    hero.add(&hero_box);
    home.add(&hero);

    let edition_group = adw::PreferencesGroup::builder().title("Choose your hardware").build();
    home.add(&edition_group);

    let other = adw::PreferencesGroup::builder().title("Other options").build();
    let file_row = adw::ActionRow::builder()
        .title("Use an image file")
        .subtitle("Write an .iso or .img you already have")
        .activatable(true)
        .build();
    file_row.add_prefix(&badge("document-open-symbolic"));
    file_row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let restore_row = adw::ActionRow::builder()
        .title("Restore a drive")
        .subtitle("Turn a written drive back into plain storage")
        .activatable(true)
        .build();
    restore_row.add_prefix(&badge("edit-clear-all-symbolic"));
    restore_row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    other.add(&file_row);
    other.add(&restore_row);
    let list_status = gtk::Label::new(Some("Checking omarchy.org for the latest release…"));
    list_status.add_css_class("dim-label");
    list_status.add_css_class("caption");
    list_status.set_margin_top(18);
    other.add(&list_status);
    home.add(&other);

    let about_btn = gtk::Button::from_icon_name("help-about-symbolic");
    about_btn.set_tooltip_text(Some("About"));
    let home_toolbar = adw::ToolbarView::new();
    let home_header = adw::HeaderBar::new();
    home_header.pack_end(&about_btn);
    home_toolbar.add_top_bar(&home_header);
    home_toolbar.set_content(Some(&home));
    let home_page = adw::NavigationPage::builder().title("Omarchy Media Writer").tag("home").child(&home_toolbar).build();
    nav.add(&home_page);

    // Write
    let wp = adw::PreferencesPage::new();
    let image_group = adw::PreferencesGroup::builder().title("Image").build();
    let version = property("Version");
    let arch = property("Architecture");
    let size = property("Size");
    let source = property("Source");
    for r in [&version, &arch, &size, &source] {
        image_group.add(r);
    }
    wp.add(&image_group);
    let drive_group = adw::PreferencesGroup::builder()
        .title("Target")
        .description("Everything on the drive will be erased.")
        .build();
    let drive_row = drive_combo();
    drive_row.set_model(Some(&drive_model));
    let no_drive = no_drive_row();
    let delete_row = adw::SwitchRow::builder()
        .title("Delete the download afterwards")
        .subtitle(format!("It is kept in {} otherwise", worker::download_dir().display()))
        .build();
    drive_group.add(&drive_row);
    drive_group.add(&no_drive);
    drive_group.add(&delete_row);
    wp.add(&drive_group);
    let action_group = adw::PreferencesGroup::new();
    let write_btn = pill("Write to Drive", "suggested-action");
    action_group.add(&button_box(&[&write_btn]));
    wp.add(&action_group);
    let write = WritePage {
        page: page("Write", None, &wp),
        image_group,
        version,
        arch,
        size,
        source,
        drive_row,
        no_drive,
        delete_row,
        write_btn,
    };

    // Mac
    let mac_button = pill("Download Installer", "suggested-action");
    let mac_site = gtk::LinkButton::with_label(editions::INSTALL_PAGE, "Read more on omarchy.org");
    let mac_list = gtk::ListBox::new();
    mac_list.add_css_class("boxed-list");
    mac_list.set_selection_mode(gtk::SelectionMode::None);
    let mac_version = property("Installer version");
    let mac_size = property("Size");
    mac_list.append(&mac_version);
    mac_list.append(&mac_size);
    let mac_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    mac_box.append(&mac_list);
    mac_box.append(&button_box(&[&mac_button]));
    mac_box.append(&mac_site);
    let mac_status = adw::StatusPage::builder()
        .icon_name("folder-download-symbolic")
        .title("Omarchy on Apple Silicon")
        .description(
            "Apple Silicon Macs don't boot from a USB drive. Instead, the native installer runs on macOS \
             and puts Omarchy right next to it.\n\nWorks on M1, M2, M3 and Neo Macs. Download it here, \
             copy it to your Mac and open it.",
        )
        .child(&adw::Clamp::builder().maximum_size(420).child(&mac_box).build())
        .build();
    let mac = MacPage { page: page("Apple Silicon", None, &mac_status), version: mac_version, size: mac_size, button: mac_button };

    // Restore
    let rbox = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    let rlist = gtk::ListBox::new();
    rlist.add_css_class("boxed-list");
    rlist.set_selection_mode(gtk::SelectionMode::None);
    let r_drive = drive_combo();
    r_drive.set_model(Some(&drive_model));
    let r_none = no_drive_row();
    rlist.append(&r_drive);
    rlist.append(&r_none);
    let r_button = pill("Restore Drive", "destructive-action");
    rbox.append(&rlist);
    rbox.append(&button_box(&[&r_button]));
    let rstatus = adw::StatusPage::builder()
        .icon_name("edit-clear-all-symbolic")
        .title("Restore a Drive")
        .description(
            "A drive with an Omarchy image on it looks small and odd to other computers. Restoring wipes it \
             and gives it one exFAT partition that Linux, macOS and Windows can all use.",
        )
        .child(&adw::Clamp::builder().maximum_size(420).child(&rbox).build())
        .build();
    let restore = RestorePage { page: page("Restore", None, &rstatus), drive_row: r_drive, no_drive: r_none, button: r_button };

    // Progress
    let stage = gtk::Label::new(Some("Starting…"));
    stage.add_css_class("stage-title");
    let percent = gtk::Label::new(Some("0%"));
    percent.add_css_class("big-percent");
    let bar = gtk::ProgressBar::new();
    bar.add_css_class("thick");
    let detail = gtk::Label::new(None);
    detail.add_css_class("dim-label");
    detail.add_css_class("numeric");
    let note = gtk::Label::new(None);
    note.add_css_class("caption");
    note.set_wrap(true);
    note.set_justify(gtk::Justification::Center);
    let steps = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .halign(gtk::Align::Center)
        .margin_top(18)
        .build();
    let cancel = pill("Cancel", "flat");
    let running_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .valign(gtk::Align::Center)
        .margin_start(24)
        .margin_end(24)
        .margin_top(24)
        .margin_bottom(24)
        .build();
    for w in [stage.upcast_ref::<gtk::Widget>(), percent.upcast_ref(), bar.upcast_ref(), detail.upcast_ref(), note.upcast_ref(), steps.upcast_ref()] {
        running_box.append(w);
    }
    running_box.append(&button_box(&[&cancel]));
    let result_buttons = gtk::Box::builder().orientation(gtk::Orientation::Horizontal).spacing(12).halign(gtk::Align::Center).build();
    let result = adw::StatusPage::builder().child(&result_buttons).build();
    let pstack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    pstack.add_named(&adw::Clamp::builder().maximum_size(480).child(&running_box).build(), Some("running"));
    pstack.add_named(&result, Some("result"));
    let progress = ProgressPage {
        page: page("Writing", Some("progress"), &pstack),
        stack: pstack,
        stage,
        percent,
        bar,
        detail,
        note,
        steps,
        step_rows: RefCell::default(),
        cancel,
        result,
        result_buttons,
    };

    let bus = match udisks::system_bus() {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("{e:#}");
            None
        }
    };

    let ui = Rc::new(Ui {
        app: app.clone(),
        window: window.clone(),
        nav,
        toasts,
        bus,
        editions: RefCell::new(editions::fallback()),
        edition_group,
        edition_rows: RefCell::default(),
        list_status,
        drives: RefCell::default(),
        drive_model,
        refresh_pending: Cell::new(false),
        drives_loaded: Cell::new(false),
        write,
        mac,
        restore,
        progress,
        source: RefCell::default(),
        mac_edition: RefCell::default(),
        last_task: RefCell::default(),
        cancel: RefCell::default(),
        running: Cell::new(false),
        inhibit: Cell::new(0),
    });

    // ------------------------------------------------------------ signals
    ui.fill_editions();

    file_row.connect_activated(glib::clone!(#[strong] ui, move |_| ui.pick_file()));
    restore_row.connect_activated(glib::clone!(#[strong] ui, move |_| {
        ui.nav.push(&ui.restore.page);
    }));
    about_btn.connect_clicked(glib::clone!(#[strong] ui, move |_| ui.about()));

    ui.write.drive_row.connect_selected_notify(glib::clone!(#[strong] ui, move |_| ui.update_sensitivity()));
    ui.restore.drive_row.connect_selected_notify(glib::clone!(#[strong] ui, move |_| ui.update_sensitivity()));
    ui.write.write_btn.connect_clicked(glib::clone!(#[strong] ui, move |_| ui.confirm_write()));
    ui.restore.button.connect_clicked(glib::clone!(#[strong] ui, move |_| ui.confirm_restore()));
    ui.mac.button.connect_clicked(glib::clone!(#[strong] ui, move |_| {
        let Some(e) = ui.mac_edition.borrow().clone() else { return };
        ui.start(Task::Write(Job { source: Source::Edition(e), target: None, delete_after: false }));
    }));
    ui.progress.cancel.connect_clicked(glib::clone!(#[strong] ui, move |b| {
        if let Some(c) = ui.cancel.borrow().as_ref() {
            c.store(true, Ordering::Relaxed);
            b.set_sensitive(false);
            b.set_label("Cancelling…");
        }
    }));

    window.connect_close_request(glib::clone!(#[strong] ui, move |w| {
        if !ui.running.get() {
            return glib::Propagation::Proceed;
        }
        let d = adw::AlertDialog::new(
            Some("Stop and quit?"),
            Some("A drive is being written. Quitting now leaves it unusable until it is written again or restored."),
        );
        d.add_responses(&[("keep", "Keep Going"), ("quit", "Stop and Quit")]);
        d.set_response_appearance("quit", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("keep"));
        d.set_close_response("keep");
        let w = w.clone();
        let ui = ui.clone();
        d.choose(Some(&w.clone()), gio::Cancellable::NONE, move |r| {
            if r == "quit" {
                if let Some(c) = ui.cancel.borrow().as_ref() {
                    c.store(true, Ordering::Relaxed);
                }
                ui.running.set(false);
                w.close();
            }
        });
        glib::Propagation::Stop
    }));

    if let Some(bus) = &ui.bus {
        udisks::watch(bus, glib::clone!(#[strong] ui, move || ui.schedule_refresh()));
    }
    ui.refresh_drives();

    // Live release list
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(editions::fetch());
    });
    glib::spawn_future_local(glib::clone!(#[strong] ui, async move {
        if let Ok((list, live)) = rx.recv().await {
            ui.editions.replace(list);
            ui.fill_editions();
            ui.list_status.set_label(if live {
                "Release list from omarchy.org"
            } else {
                "Couldn't reach omarchy.org; showing the release this app shipped with"
            });
        }
    }));

    window.present();
    if let Some(f) = file {
        ui.open_file(f);
    }
}

impl Ui {
    fn fill_editions(self: &Rc<Self>) {
        for r in self.edition_rows.borrow_mut().drain(..) {
            self.edition_group.remove(&r);
        }
        for e in self.editions.borrow().iter() {
            let row = adw::ActionRow::builder().title(e.name).subtitle(e.summary).activatable(true).build();
            row.add_prefix(&badge(e.icon));
            let meta = match e.size {
                Some(s) => format!("{} · {}", e.version, human_size(s)),
                None => e.version.clone(),
            };
            let meta = gtk::Label::new(Some(&meta));
            meta.add_css_class("dim-label");
            meta.add_css_class("numeric");
            row.add_suffix(&meta);
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let edition = e.clone();
            let ui = self.clone();
            row.connect_activated(move |_| ui.open_edition(edition.clone()));
            self.edition_group.add(&row);
            self.edition_rows.borrow_mut().push(row);
        }
    }

    fn open_edition(self: &Rc<Self>, e: Edition) {
        if e.kind == Kind::MacInstaller {
            self.mac.version.set_subtitle(&e.version);
            self.mac.size.set_subtitle(&e.size.map(human_size).unwrap_or_else(|| "Unknown".into()));
            self.mac_edition.replace(Some(e));
            self.nav.push(&self.mac.page);
            return;
        }
        let w = &self.write;
        w.page.set_title(&format!("Omarchy for {}", e.name));
        w.image_group.set_title(&format!("Omarchy {}", e.version));
        w.image_group.set_description(Some(e.hardware));
        w.version.set_title("Version");
        w.version.set_subtitle(&e.version);
        w.arch.set_visible(true);
        w.arch.set_subtitle(e.arch);
        w.size.set_subtitle(&e.size.map(human_size).unwrap_or_else(|| "Unknown".into()));
        let cached = worker::download_dir().join(e.file_name());
        w.source.set_title(if cached.exists() { "Already downloaded" } else { "Downloads from" });
        w.source.set_subtitle(&if cached.exists() { cached.display().to_string() } else { e.url.clone() });
        w.delete_row.set_visible(true);
        self.source.replace(Some(Source::Edition(e)));
        self.update_sensitivity();
        self.nav.push(&w.page);
    }

    fn open_file(self: &Rc<Self>, path: PathBuf) {
        let w = &self.write;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        w.page.set_title("Write an Image File");
        w.image_group.set_title("Image");
        w.image_group.set_description(None);
        w.version.set_title("File");
        w.version.set_subtitle(&name);
        w.arch.set_visible(false);
        let size = std::fs::metadata(&path).map(|m| m.len()).ok();
        w.size.set_subtitle(&size.map(human_size).unwrap_or_else(|| "Unknown".into()));
        w.source.set_title("Location");
        w.source.set_subtitle(&path.parent().map(|p| p.display().to_string()).unwrap_or_default());
        w.delete_row.set_visible(false);
        self.source.replace(Some(Source::Local(path)));
        self.update_sensitivity();
        self.nav.push(&w.page);
    }

    fn pick_file(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Disk images (.iso, .img, .raw)"));
        for p in ["*.iso", "*.ISO", "*.img", "*.IMG", "*.raw"] {
            filter.add_pattern(p);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Choose an Image")
            .filters(&filters)
            .default_filter(&filter)
            .initial_folder(&gio::File::for_path(worker::download_dir()))
            .build();
        let ui = self.clone();
        glib::spawn_future_local(async move {
            if let Ok(f) = dialog.open_future(Some(&ui.window)).await {
                if let Some(p) = f.path() {
                    ui.open_file(p);
                }
            }
        });
    }

    // ------------------------------------------------------------ drives

    fn schedule_refresh(self: &Rc<Self>) {
        if self.refresh_pending.replace(true) {
            return;
        }
        let ui = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            ui.refresh_pending.set(false);
            ui.refresh_drives();
        });
    }

    fn selected_drive(&self, row: &adw::ComboRow) -> Option<Drive> {
        let i = row.selected();
        if i == gtk::INVALID_LIST_POSITION {
            return None;
        }
        self.drives.borrow().get(i as usize).cloned()
    }

    fn refresh_drives(self: &Rc<Self>) {
        let list = match &self.bus {
            Some(bus) => udisks::list_drives(bus).unwrap_or_else(|e| {
                eprintln!("{e:#}");
                vec![]
            }),
            None => vec![],
        };
        if *self.drives.borrow() == list {
            self.drives_loaded.set(true);
            self.update_sensitivity();
            return;
        }
        let keep_w = self.selected_drive(&self.write.drive_row).map(|d| d.block);
        let keep_r = self.selected_drive(&self.restore.drive_row).map(|d| d.block);
        let added = list.iter().find(|d| !self.drives.borrow().iter().any(|o| o.block == d.block)).cloned();
        let titles: Vec<String> = list.iter().map(|d| format!("{}  ·  {}", d.title(), d.device)).collect();
        let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        self.drives.replace(list);
        self.drive_model.splice(0, self.drive_model.n_items(), &refs);
        let pos = |keep: Option<String>| {
            keep.and_then(|b| self.drives.borrow().iter().position(|d| d.block == b))
                .map(|p| p as u32)
                .unwrap_or(0)
        };
        self.write.drive_row.set_selected(pos(keep_w));
        self.restore.drive_row.set_selected(pos(keep_r));
        if let Some(d) = added.filter(|_| self.drives_loaded.get()) {
            if !self.running.get() {
                self.toasts.add_toast(adw::Toast::new(&format!("{} plugged in", d.title())));
            }
        }
        self.drives_loaded.set(true);
        self.update_sensitivity();
    }

    fn update_sensitivity(&self) {
        let any = !self.drives.borrow().is_empty();
        for (row, none) in [(&self.write.drive_row, &self.write.no_drive), (&self.restore.drive_row, &self.restore.no_drive)] {
            row.set_visible(any);
            none.set_visible(!any);
        }
        let fits = match (self.selected_drive(&self.write.drive_row), self.source.borrow().as_ref()) {
            (Some(d), Some(Source::Edition(e))) => e.size.is_none_or(|s| s <= d.size),
            (Some(d), Some(Source::Local(p))) => std::fs::metadata(p).map(|m| m.len() <= d.size).unwrap_or(true),
            _ => false,
        };
        self.write.write_btn.set_sensitive(fits);
        self.write.write_btn.set_tooltip_text(match (any, fits) {
            (false, _) => Some("Plug in a USB drive first"),
            (true, false) => Some("The image doesn't fit on this drive"),
            _ => None,
        });
        self.restore.button.set_sensitive(self.selected_drive(&self.restore.drive_row).is_some());
    }

    // ------------------------------------------------------------ actions

    fn confirm(self: &Rc<Self>, heading: &str, body: &str, verb: &str, then: impl Fn(&Rc<Self>) + 'static) {
        let d = adw::AlertDialog::new(Some(heading), Some(body));
        d.add_responses(&[("cancel", "Cancel"), ("go", verb)]);
        d.set_response_appearance("go", adw::ResponseAppearance::Destructive);
        d.set_default_response(Some("cancel"));
        d.set_close_response("cancel");
        let ui = self.clone();
        d.choose(Some(&self.window), gio::Cancellable::NONE, move |r| {
            if r == "go" {
                then(&ui);
            }
        });
    }

    fn confirm_write(self: &Rc<Self>) {
        let (Some(drive), Some(source)) = (self.selected_drive(&self.write.drive_row), self.source.borrow().clone()) else {
            return;
        };
        let delete_after = self.write.delete_row.is_visible() && self.write.delete_row.is_active();
        let body = format!(
            "Everything on {} ({}) will be erased and replaced with the image. This can't be undone.",
            drive.title(),
            drive.device
        );
        self.confirm("Erase this drive?", &body, "Erase and Write", move |ui| {
            ui.start(Task::Write(Job { source: source.clone(), target: Some(drive.clone()), delete_after }));
        });
    }

    fn confirm_restore(self: &Rc<Self>) {
        let Some(drive) = self.selected_drive(&self.restore.drive_row) else { return };
        let body = format!("Everything on {} ({}) will be erased. This can't be undone.", drive.title(), drive.device);
        self.confirm("Restore this drive?", &body, "Erase and Restore", move |ui| {
            ui.start(Task::Restore(drive.clone()));
        });
    }

    fn set_steps(&self, task: &Task) {
        let steps: Vec<(&str, Vec<Stage>)> = match task {
            Task::Restore(_) => vec![("Restore the drive", vec![Stage::Restore])],
            Task::Write(Job { source: Source::Edition(_), target: None, .. }) => {
                vec![("Download", vec![Stage::Download])]
            }
            Task::Write(Job { source: Source::Edition(_), .. }) => vec![
                ("Download", vec![Stage::Download]),
                ("Check the download", vec![Stage::CheckDownload]),
                ("Write to the drive", vec![Stage::Prepare, Stage::Write]),
                ("Verify the drive", vec![Stage::Verify]),
            ],
            Task::Write(Job { source: Source::Local(_), .. }) => vec![
                ("Write to the drive", vec![Stage::Prepare, Stage::Write]),
                ("Verify the drive", vec![Stage::Verify]),
            ],
        };
        while let Some(c) = self.progress.steps.first_child() {
            self.progress.steps.remove(&c);
        }
        let mut rows = self.progress.step_rows.borrow_mut();
        rows.clear();
        for (label, stages) in steps {
            let b = gtk::Box::builder().spacing(10).build();
            b.add_css_class("step-row");
            b.add_css_class("pending");
            let img = gtk::Image::from_icon_name("radio-symbolic");
            b.append(&img);
            b.append(&gtk::Label::new(Some(label)));
            self.progress.steps.append(&b);
            rows.push((stages, b, img));
        }
    }

    fn mark_stage(&self, stage: Stage) {
        let rows = self.progress.step_rows.borrow();
        let Some(active) = rows.iter().position(|(s, _, _)| s.contains(&stage)) else { return };
        for (i, (_, b, img)) in rows.iter().enumerate() {
            for c in ["pending", "active", "done"] {
                b.remove_css_class(c);
            }
            let (class, icon) = match i.cmp(&active) {
                std::cmp::Ordering::Less => ("done", "object-select-symbolic"),
                std::cmp::Ordering::Equal => ("active", "go-next-symbolic"),
                std::cmp::Ordering::Greater => ("pending", "radio-symbolic"),
            };
            b.add_css_class(class);
            img.set_icon_name(Some(icon));
        }
    }

    fn start(self: &Rc<Self>, task: Task) {
        let p = &self.progress;
        self.set_steps(&task);
        p.stack.set_visible_child_name("running");
        p.stage.set_label("Starting…");
        p.percent.set_label("0%");
        p.bar.set_fraction(0.0);
        p.detail.set_label("");
        p.note.set_label("");
        p.cancel.set_label("Cancel");
        p.cancel.set_sensitive(true);
        p.cancel.set_visible(!matches!(task, Task::Restore(_)));
        p.page.set_title(match &task {
            Task::Restore(_) => "Restoring",
            Task::Write(Job { target: None, .. }) => "Downloading",
            _ => "Writing",
        });
        p.page.set_can_pop(false);
        if self.nav.visible_page().as_ref() != Some(&p.page) {
            self.nav.push(&p.page);
        }

        let rx = match &task {
            Task::Write(job) => {
                let (rx, cancel) = worker::spawn(job.clone());
                self.cancel.replace(Some(cancel));
                rx
            }
            Task::Restore(drive) => {
                self.cancel.replace(None);
                worker::spawn_restore(drive.clone())
            }
        };
        self.last_task.replace(Some(task));
        self.running.set(true);
        self.inhibit.set(self.app.inhibit(
            Some(&self.window),
            gtk::ApplicationInhibitFlags::SUSPEND | gtk::ApplicationInhibitFlags::LOGOUT,
            Some("Writing a USB drive"),
        ));
        let ui = self.clone();
        glib::spawn_future_local(async move {
            while let Ok(msg) = rx.recv().await {
                ui.handle(msg);
            }
        });
    }

    fn handle(self: &Rc<Self>, msg: Msg) {
        let p = &self.progress;
        match msg {
            Msg::Stage(s) => {
                p.stage.set_label(s.title());
                p.bar.set_fraction(0.0);
                p.percent.set_label(if s == Stage::Prepare || s == Stage::Restore { "…" } else { "0%" });
                p.detail.set_label("");
                p.note.set_label("");
                if s == Stage::Prepare || s == Stage::Restore {
                    p.bar.pulse();
                }
                self.mark_stage(s);
            }
            Msg::Progress { done, total, rate } => {
                if total > 0 {
                    let f = done as f64 / total as f64;
                    p.bar.set_fraction(f);
                    p.percent.set_label(&format!("{:.0}%", (f * 100.0).floor()));
                    let mut d = format!("{} of {}", human_size(done), human_size(total));
                    if rate > 1.0 {
                        d.push_str(&format!("  ·  {}/s", human_size(rate as u64)));
                        if done < total {
                            d.push_str(&format!("  ·  {} left", human_duration((total - done) as f64 / rate)));
                        }
                    }
                    p.detail.set_label(&d);
                } else {
                    p.bar.pulse();
                    p.detail.set_label(&human_size(done));
                }
            }
            Msg::Note(n) => p.note.set_label(&n),
            Msg::Finished(r) => self.finish(r),
        }
    }

    fn finish(self: &Rc<Self>, r: Result<Outcome, String>) {
        self.running.set(false);
        self.cancel.replace(None);
        if self.inhibit.get() != 0 {
            self.app.uninhibit(self.inhibit.replace(0));
        }
        let p = &self.progress;
        p.page.set_can_pop(true);
        while let Some(c) = p.result_buttons.first_child() {
            p.result_buttons.remove(&c);
        }
        let home = pill("Done", "suggested-action");
        home.connect_clicked(glib::clone!(#[strong(rename_to = ui)] self, move |_| {
            ui.nav.pop_to_tag("home");
        }));

        let (icon, title, body) = match r {
            Ok(Outcome::Cancelled) => {
                self.nav.pop();
                let msg = match self.last_task.borrow().as_ref() {
                    Some(Task::Write(Job { target: Some(_), .. })) => {
                        "Cancelled. If writing had started, the drive is incomplete; write or restore it again."
                    }
                    _ => "Cancelled. Start again to resume the download.",
                };
                self.toasts.add_toast(adw::Toast::builder().title(msg).timeout(6).build());
                return;
            }
            Ok(Outcome::Written { drive }) => {
                let another = pill("Write Another", "flat");
                another.connect_clicked(glib::clone!(#[strong(rename_to = ui)] self, move |_| {
                    ui.nav.pop_to_tag("home");
                }));
                let quit = pill("Quit", "suggested-action");
                quit.connect_clicked(glib::clone!(#[strong(rename_to = ui)] self, move |_| ui.window.close()));
                p.result_buttons.append(&another);
                p.result_buttons.append(&quit);
                (
                    "object-select-symbolic",
                    "Your Omarchy drive is ready".to_string(),
                    format!(
                        "{drive} was written and verified. Remove it, plug it into the computer you want \
                         Omarchy on and boot from USB."
                    ),
                )
            }
            Ok(Outcome::Downloaded { path }) => {
                let show = pill("Show in Folder", "flat");
                let file = gio::File::for_path(&path);
                show.connect_clicked(glib::clone!(#[strong(rename_to = ui)] self, move |_| {
                    gtk::FileLauncher::new(Some(&file)).open_containing_folder(
                        Some(&ui.window),
                        gio::Cancellable::NONE,
                        |_| {},
                    );
                }));
                p.result_buttons.append(&show);
                p.result_buttons.append(&home);
                (
                    "folder-download-symbolic",
                    "Installer downloaded".to_string(),
                    format!(
                        "Saved to {}.\nCopy it to your Mac, open it and follow the steps.",
                        path.display()
                    ),
                )
            }
            Ok(Outcome::Restored { drive }) => {
                p.result_buttons.append(&home);
                (
                    "object-select-symbolic",
                    "Drive restored".to_string(),
                    format!("{drive} is empty again, with one partition named OMARCHY."),
                )
            }
            Err(e) => {
                let back = pill("Back", "flat");
                back.connect_clicked(glib::clone!(#[strong(rename_to = ui)] self, move |_| {
                    ui.nav.pop();
                }));
                let again = pill("Try Again", "suggested-action");
                again.connect_clicked(glib::clone!(#[strong(rename_to = ui)] self, move |_| {
                    if let Some(t) = ui.last_task.borrow().clone() {
                        ui.start(t);
                    }
                }));
                p.result_buttons.append(&back);
                p.result_buttons.append(&again);
                ("dialog-warning-symbolic", "That didn't work".to_string(), e)
            }
        };
        let good = icon != "dialog-warning-symbolic";
        p.result.remove_css_class("good");
        p.result.remove_css_class("bad");
        p.result.add_css_class(if good { "good" } else { "bad" });
        p.page.set_title(if good { "Done" } else { "Error" });
        p.result.set_icon_name(Some(icon));
        p.result.set_title(&title);
        p.result.set_description(Some(&glib::markup_escape_text(&body)));
        p.stack.set_visible_child_name("result");
        self.refresh_drives();
    }

    fn about(&self) {
        let d = adw::AboutDialog::builder()
            .application_name("Omarchy Media Writer")
            .application_icon(crate::APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .comments(
                "Write Omarchy to a USB drive.\n\nAn unofficial community tool, written in Rust. \
                 Inspired by Fedora Media Writer.",
            )
            .website(env!("CARGO_PKG_REPOSITORY"))
            .license_type(gtk::License::MitX11)
            .build();
        d.add_link("Omarchy", editions::SITE);
        d.present(Some(&self.window));
    }
}
