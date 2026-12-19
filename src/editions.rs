//! The Omarchy editions offered for download.
//!
//! The live list is scraped from <https://omarchy.org/>, so new releases show up
//! without an app update. If the site can't be reached the built-in fallback is
//! used, which is the release current when this build was made.

use std::time::Duration;

use regex::Regex;

pub const SITE: &str = "https://omarchy.org/";
pub const INSTALL_PAGE: &str = "https://omarchy.org/#install";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A hybrid ISO image that is written to a USB drive.
    UsbImage,
    /// A macOS installer that is only downloaded, never written to a drive.
    MacInstaller,
}

#[derive(Clone, Debug)]
pub struct Edition {
    /// Stable id: x86, aarch64, snapdragon, apple.
    pub id: &'static str,
    pub name: &'static str,
    pub arch: &'static str,
    pub summary: &'static str,
    pub hardware: &'static str,
    pub icon: &'static str,
    pub kind: Kind,
    pub version: String,
    pub url: String,
    /// Size in bytes, if a HEAD request told us.
    pub size: Option<u64>,
}

impl Edition {
    pub fn file_name(&self) -> String {
        self.url.rsplit('/').next().unwrap_or("omarchy.iso").to_string()
    }

    pub fn checksum_url(&self) -> Option<String> {
        match self.kind {
            Kind::UsbImage => Some(format!("{}.sha256", self.url)),
            Kind::MacInstaller => None,
        }
    }
}

struct Meta {
    id: &'static str,
    name: &'static str,
    arch: &'static str,
    summary: &'static str,
    hardware: &'static str,
    icon: &'static str,
    kind: Kind,
}

const META: [Meta; 4] = [
    Meta {
        id: "x86",
        name: "x86 PCs",
        arch: "x86_64",
        summary: "Intel and AMD desktops and laptops",
        hardware: "Full-disk or dual-boot install on any 64-bit Intel or AMD PC.",
        icon: "computer-symbolic",
        kind: Kind::UsbImage,
    },
    Meta {
        id: "aarch64",
        name: "ARM PCs",
        arch: "aarch64",
        summary: "DGX Spark, RTX Spark and Raspberry Pi 4",
        hardware: "NVIDIA DGX Spark, RTX Spark (ASUS and Dell) and Raspberry Pi 4.",
        icon: "drive-multidisk-symbolic",
        kind: Kind::UsbImage,
    },
    Meta {
        id: "snapdragon",
        name: "Snapdragon PCs",
        arch: "aarch64 (Snapdragon X)",
        summary: "Zenbook A14/A16, Yoga Slim 7x, Surface Laptop",
        hardware: "ASUS Zenbook A14 and A16, Lenovo Yoga Slim 7x, Surface Laptop and more. \
                   Check your model at arewearmyet.com.",
        icon: "phone-symbolic",
        kind: Kind::UsbImage,
    },
    Meta {
        id: "apple",
        name: "Apple Silicon",
        arch: "arm64 (M1, M2, M3)",
        summary: "Installs from macOS, right next to it",
        hardware: "M1, M2, M3 and Neo Macs. The native installer runs on macOS and puts \
                   Omarchy next to it. No USB drive is needed.",
        icon: "folder-download-symbolic",
        kind: Kind::MacInstaller,
    },
];

fn fallback_url(id: &str) -> String {
    match id {
        "apple" => "https://mac.omarchy.org/v1/installer/2.4.2/Omarchy-Mac-Installer-2.4.2.dmg".into(),
        other => format!("https://iso.omarchy.org/omarchy-4.6.1-{other}.iso"),
    }
}

fn fallback_version(id: &str) -> String {
    if id == "apple" { "2.4.2".into() } else { "4.6.1".into() }
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(concat!("omarchy-media-writer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Built-in list, used before the site answers or if it can't be reached.
pub fn fallback() -> Vec<Edition> {
    META.iter()
        .map(|m| Edition {
            id: m.id,
            name: m.name,
            arch: m.arch,
            summary: m.summary,
            hardware: m.hardware,
            icon: m.icon,
            kind: m.kind,
            version: fallback_version(m.id),
            url: fallback_url(m.id),
            size: None,
        })
        .collect()
}

/// Pull the current download links out of the omarchy.org page.
pub fn parse_site(html: &str, editions: &mut [Edition]) -> usize {
    let iso = Regex::new(r#"https://iso\.omarchy\.org/omarchy-([0-9][0-9A-Za-z.\-]*?)-(x86|aarch64|snapdragon)\.iso""#).unwrap();
    let dmg = Regex::new(r#"(https://mac\.omarchy\.org/[^"]*?Omarchy-Mac-Installer-([0-9][0-9A-Za-z.\-]*)\.dmg)""#).unwrap();
    let mut found = 0;
    for c in iso.captures_iter(html) {
        let (version, id) = (&c[1], &c[2]);
        if let Some(e) = editions.iter_mut().find(|e| e.id == id) {
            e.version = version.to_string();
            e.url = format!("https://iso.omarchy.org/omarchy-{version}-{id}.iso");
            found += 1;
        }
    }
    if let Some(c) = dmg.captures(html) {
        if let Some(e) = editions.iter_mut().find(|e| e.id == "apple") {
            e.url = c[1].to_string();
            e.version = c[2].to_string();
            found += 1;
        }
    }
    found
}

/// Fetch the live list and the size of each download. Blocking; run off the UI thread.
pub fn fetch() -> (Vec<Edition>, bool) {
    let agent = agent();
    let mut editions = fallback();
    let live = match agent.get(SITE).call() {
        Ok(mut resp) => match resp.body_mut().read_to_string() {
            Ok(html) => parse_site(&html, &mut editions) > 0,
            Err(_) => false,
        },
        Err(_) => false,
    };
    let sizes: Vec<_> = editions
        .iter()
        .map(|e| {
            let (agent, url) = (agent.clone(), e.url.clone());
            std::thread::spawn(move || content_length(&agent, &url))
        })
        .collect();
    for (e, h) in editions.iter_mut().zip(sizes) {
        e.size = h.join().ok().flatten();
    }
    (editions, live)
}

pub fn content_length(agent: &ureq::Agent, url: &str) -> Option<u64> {
    let resp = agent.head(url).call().ok()?;
    resp.headers().get("content-length")?.to_str().ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_links() {
        let html = r#"<a href="https://iso.omarchy.org/omarchy-4.7.0-x86.iso">x</a>
            <a href="https://iso.omarchy.org/omarchy-4.7.0-x86.iso.sig">sig</a>
            <a href="https://iso.omarchy.org/omarchy-4.7.0-aarch64.iso">a</a>
            <a href="https://iso.omarchy.org/omarchy-4.7.0-snapdragon.iso">s</a>
            <a href="https://mac.omarchy.org/v1/installer/2.5.0/Omarchy-Mac-Installer-2.5.0.dmg">m</a>"#;
        let mut e = fallback();
        assert_eq!(parse_site(html, &mut e), 4);
        assert_eq!(e[0].url, "https://iso.omarchy.org/omarchy-4.7.0-x86.iso");
        assert_eq!(e[0].version, "4.7.0");
        assert_eq!(e[2].file_name(), "omarchy-4.7.0-snapdragon.iso");
        assert_eq!(e[3].version, "2.5.0");
        assert_eq!(e[0].checksum_url().unwrap(), "https://iso.omarchy.org/omarchy-4.7.0-x86.iso.sha256");
        assert!(e[3].checksum_url().is_none());
    }
}
