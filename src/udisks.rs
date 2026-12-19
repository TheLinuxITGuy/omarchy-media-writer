//! Removable drives through UDisks2 on the system bus.
//!
//! Writing never needs root: UDisks opens the block device for us after polkit
//! asks the user, and hands the file descriptor back over D-Bus.

use std::collections::HashMap;
use std::os::fd::OwnedFd;

use anyhow::{Context, Result, anyhow, bail};
use gtk::gio;
use gtk::glib::{self, Variant};
use gtk::prelude::*;

const BUS: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";

type Props = HashMap<String, Variant>;
type Ifaces = HashMap<String, Props>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// UDisks object path of the whole-disk block device.
    pub block: String,
    pub device: String,
    pub label: String,
    pub size: u64,
    pub is_loop: bool,
}

impl Drive {
    pub fn title(&self) -> String {
        format!("{} ({})", self.label, crate::util::human_size(self.size))
    }
}

pub fn system_bus() -> Result<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).context("connecting to the system bus")
}

fn managed_objects(bus: &gio::DBusConnection) -> Result<HashMap<String, Ifaces>> {
    let reply = bus
        .call_sync(
            Some(BUS),
            ROOT,
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            None,
            Some(glib::VariantTy::new("(a{oa{sa{sv}}})").unwrap()),
            gio::DBusCallFlags::NONE,
            10_000,
            gio::Cancellable::NONE,
        )
        .context("asking UDisks2 for drives (is udisks2 running?)")?;
    let mut out = HashMap::new();
    for entry in reply.child_value(0).iter() {
        let path = entry.child_value(0).str().unwrap_or_default().to_string();
        let ifaces: Ifaces = entry.child_value(1).get().unwrap_or_default();
        out.insert(path, ifaces);
    }
    Ok(out)
}

fn prop<T: glib::variant::FromVariant>(props: &Props, name: &str) -> Option<T> {
    props.get(name).and_then(|v| v.get())
}

fn bytestring(props: &Props, name: &str) -> String {
    let raw: Vec<u8> = prop(props, name).unwrap_or_default();
    String::from_utf8_lossy(raw.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

fn object_path(props: &Props, name: &str) -> String {
    props.get(name).and_then(|v| v.str().map(str::to_string)).unwrap_or_else(|| "/".into())
}

/// Whether loop devices should be offered. Only for testing without a USB drive.
pub fn include_loop() -> bool {
    std::env::var_os("OMW_INCLUDE_LOOP").is_some_and(|v| v != "0")
}

/// Removable whole-disk devices that are safe to offer as targets.
pub fn list_drives(bus: &gio::DBusConnection) -> Result<Vec<Drive>> {
    let objects = managed_objects(bus)?;
    let with_loop = include_loop();
    let mut drives = Vec::new();
    for (path, ifaces) in &objects {
        let Some(block) = ifaces.get("org.freedesktop.UDisks2.Block") else { continue };
        if ifaces.contains_key("org.freedesktop.UDisks2.Partition") {
            continue;
        }
        let size: u64 = prop(block, "Size").unwrap_or(0);
        if size == 0 || prop::<bool>(block, "HintIgnore").unwrap_or(false) {
            continue;
        }
        let device = bytestring(block, "PreferredDevice");
        if let Some(lp) = ifaces.get("org.freedesktop.UDisks2.Loop") {
            if !with_loop {
                continue;
            }
            let file = bytestring(lp, "BackingFile");
            let name = file.rsplit('/').next().unwrap_or("loop").to_string();
            drives.push(Drive { block: path.clone(), device, label: format!("Loop: {name}"), size, is_loop: true });
            continue;
        }
        let drive_path = object_path(block, "Drive");
        let Some(drive) = objects.get(&drive_path).and_then(|i| i.get("org.freedesktop.UDisks2.Drive")) else {
            continue;
        };
        let bus_type: String = prop(drive, "ConnectionBus").unwrap_or_default();
        let removable = prop::<bool>(drive, "Removable").unwrap_or(false)
            || prop::<bool>(drive, "MediaRemovable").unwrap_or(false);
        let optical = prop::<bool>(drive, "Optical").unwrap_or(false);
        let system = prop::<bool>(block, "HintSystem").unwrap_or(true);
        if optical || !(bus_type == "usb" || removable) || (system && bus_type != "usb") {
            continue;
        }
        if holds_root(&objects, path) {
            continue;
        }
        let vendor: String = prop(drive, "Vendor").unwrap_or_default();
        let model: String = prop(drive, "Model").unwrap_or_default();
        let mut label = format!("{} {}", vendor.trim(), model.trim()).trim().to_string();
        if label.is_empty() {
            label = "USB drive".into();
        }
        drives.push(Drive { block: path.clone(), device, label, size, is_loop: false });
    }
    drives.sort_by(|a, b| a.device.cmp(&b.device));
    Ok(drives)
}

/// The block itself and every partition on it.
fn family<'a>(objects: &'a HashMap<String, Ifaces>, block: &str) -> Vec<(&'a String, &'a Ifaces)> {
    objects
        .iter()
        .filter(|(path, ifaces)| {
            path.as_str() == block
                || ifaces
                    .get("org.freedesktop.UDisks2.Partition")
                    .is_some_and(|p| object_path(p, "Table") == block)
        })
        .collect()
}

fn mount_points(ifaces: &Ifaces) -> Vec<String> {
    let Some(fs) = ifaces.get("org.freedesktop.UDisks2.Filesystem") else { return vec![] };
    let raw: Vec<Vec<u8>> = prop(fs, "MountPoints").unwrap_or_default();
    raw.iter()
        .map(|m| String::from_utf8_lossy(m.split(|b| *b == 0).next().unwrap_or_default()).into_owned())
        .collect()
}

/// Never offer the disk the running system lives on, whatever UDisks says.
fn holds_root(objects: &HashMap<String, Ifaces>, block: &str) -> bool {
    family(objects, block).iter().any(|(_, ifaces)| {
        mount_points(ifaces).iter().any(|m| m == "/" || m == "/boot" || m == "/home" || m == "/boot/efi")
            || ifaces.contains_key("org.freedesktop.UDisks2.Swapspace")
    })
}

fn auth_options() -> HashMap<String, Variant> {
    let mut opts: HashMap<String, Variant> = HashMap::new();
    opts.insert("auth.no_user_interaction".into(), false.to_variant());
    opts
}

fn call(bus: &gio::DBusConnection, path: &str, iface: &str, method: &str, params: &Variant) -> Result<Variant> {
    bus.call_sync(
        Some(BUS),
        path,
        iface,
        method,
        Some(params),
        None,
        gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
        i32::MAX,
        gio::Cancellable::NONE,
    )
    .map_err(|e| anyhow!(clean_error(&e)))
}

pub fn clean_error(e: &glib::Error) -> String {
    let msg = e.message();
    let msg = gio::DBusError::remote_error(e)
        .map(|name| msg.trim_start_matches(&format!("GDBus.Error:{name}: ")).to_string())
        .unwrap_or_else(|| msg.to_string());
    if msg.contains("NotAuthorized") || msg.contains("not authorized") || msg.contains("Dismissed") {
        "Authorization was refused or cancelled.".into()
    } else {
        msg
    }
}

/// Unmount everything on the drive so it can be opened exclusively.
pub fn unmount_all(bus: &gio::DBusConnection, block: &str) -> Result<()> {
    let objects = managed_objects(bus)?;
    for (path, ifaces) in family(&objects, block) {
        if !mount_points(ifaces).is_empty() {
            call(bus, path, "org.freedesktop.UDisks2.Filesystem", "Unmount", &(auth_options(),).to_variant())
                .with_context(|| format!("unmounting {path}"))?;
        }
    }
    Ok(())
}

/// Open the whole device for reading and writing. Polkit may ask for a password.
pub fn open_device(bus: &gio::DBusConnection, block: &str) -> Result<OwnedFd> {
    let mut opts: HashMap<String, Variant> = HashMap::new();
    opts.insert("auth.no_user_interaction".into(), false.to_variant());
    opts.insert("flags".into(), (libc::O_EXCL | libc::O_CLOEXEC).to_variant());
    let params = ("rw", opts).to_variant();
    let (reply, fds) = bus
        .call_with_unix_fd_list_sync(
            Some(BUS),
            block,
            "org.freedesktop.UDisks2.Block",
            "OpenDevice",
            Some(&params),
            Some(glib::VariantTy::new("(h)").unwrap()),
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            i32::MAX,
            gio::UnixFDList::NONE,
            gio::Cancellable::NONE,
        )
        .map_err(|e| anyhow!(clean_error(&e)))?;
    let handle: glib::variant::Handle = reply.child_value(0).get().ok_or_else(|| anyhow!("UDisks2 sent no handle"))?;
    let fds = fds.ok_or_else(|| anyhow!("UDisks2 sent no file descriptor"))?;
    fds.get(handle.0).map_err(|e| anyhow!("receiving the device: {e}"))
}

/// Ask UDisks to probe the drive again, so the new partitions and labels show up
/// in file managers instead of what was on the drive before.
pub fn rescan(bus: &gio::DBusConnection, block: &str) -> Result<()> {
    call(bus, block, "org.freedesktop.UDisks2.Block", "Rescan", &(auth_options(),).to_variant())?;
    Ok(())
}

/// Wipe the drive and give it one exFAT (or FAT32) partition spanning the disk.
pub fn restore(bus: &gio::DBusConnection, block: &str, label: &str) -> Result<()> {
    unmount_all(bus, block)?;
    let mut fmt: HashMap<String, Variant> = HashMap::new();
    fmt.insert("auth.no_user_interaction".into(), false.to_variant());
    call(bus, block, "org.freedesktop.UDisks2.Block", "Format", &("dos", fmt).to_variant())
        .context("writing a new partition table")?;

    let exfat = which("mkfs.exfat");
    if !exfat && !which("mkfs.fat") {
        bail!("Neither mkfs.exfat nor mkfs.fat is installed.");
    }
    let (fs, mbr_type) = if exfat { ("exfat", "0x07") } else { ("vfat", "0x0c") };
    let mut fs_opts: HashMap<String, Variant> = HashMap::new();
    fs_opts.insert("label".into(), label.to_variant());
    fs_opts.insert("auth.no_user_interaction".into(), false.to_variant());
    let params = (1024u64 * 1024, 0u64, mbr_type, "", auth_options(), fs, fs_opts).to_variant();
    call(bus, block, "org.freedesktop.UDisks2.PartitionTable", "CreatePartitionAndFormat", &params)
        .context("creating the partition")?;
    Ok(())
}

fn which(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).chain(["/usr/sbin".into(), "/sbin".into()]).any(|d| d.join(cmd).is_file()))
        .unwrap_or(false)
}

/// Call `f` on the main loop whenever drives come or go.
#[allow(deprecated)]
pub fn watch(bus: &gio::DBusConnection, f: impl Fn() + 'static) -> gio::SignalSubscriptionId {
    bus.signal_subscribe(
        Some(BUS),
        Some("org.freedesktop.DBus.ObjectManager"),
        None,
        Some(ROOT),
        None,
        gio::DBusSignalFlags::NONE,
        move |_, _, _, _, _, _| f(),
    )
}
