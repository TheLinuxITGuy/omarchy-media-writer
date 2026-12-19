//! Background jobs: download, check, write and read back. Each job runs on its
//! own thread and reports to the UI through a channel.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::editions::{self, Edition};
use crate::udisks::{self, Drive};

const CHUNK: usize = 4 * 1024 * 1024;
/// Flush to the drive this often, so progress shows what is really on it.
const SYNC_EVERY: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Download,
    CheckDownload,
    Prepare,
    Write,
    Verify,
    Restore,
}

impl Stage {
    pub fn title(self) -> &'static str {
        match self {
            Stage::Download => "Downloading",
            Stage::CheckDownload => "Checking the download",
            Stage::Prepare => "Preparing the drive",
            Stage::Write => "Writing",
            Stage::Verify => "Verifying the drive",
            Stage::Restore => "Restoring the drive",
        }
    }
}

#[derive(Debug)]
pub enum Msg {
    Stage(Stage),
    Progress { done: u64, total: u64, rate: f64 },
    Note(String),
    Finished(Result<Outcome, String>),
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Written { drive: String },
    Downloaded { path: PathBuf },
    Restored { drive: String },
    Cancelled,
}

#[derive(Clone)]
pub enum Source {
    Edition(Edition),
    Local(PathBuf),
}

#[derive(Clone)]
pub struct Job {
    pub source: Source,
    /// None for a download-only job (the Mac installer).
    pub target: Option<Drive>,
    pub delete_after: bool,
}

#[derive(Clone)]
pub struct Reporter {
    tx: async_channel::Sender<Msg>,
    pub cancel: Arc<AtomicBool>,
    last: Instant,
    started: Instant,
}

struct Cancelled;

impl std::fmt::Debug for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}
impl std::error::Error for Cancelled {}

impl Reporter {
    fn send(&self, m: Msg) {
        let _ = self.tx.send_blocking(m);
    }
    fn stage(&mut self, s: Stage) {
        self.started = Instant::now();
        self.last = Instant::now() - Duration::from_secs(1);
        self.send(Msg::Stage(s));
    }
    fn note(&self, s: impl Into<String>) {
        self.send(Msg::Note(s.into()));
    }
    /// `base` is the part of `done` that was already there when the stage began.
    fn progress(&mut self, done: u64, total: u64, base: u64) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        if self.last.elapsed() >= Duration::from_millis(150) || done == total {
            self.last = Instant::now();
            let secs = self.started.elapsed().as_secs_f64().max(0.001);
            let rate = done.saturating_sub(base) as f64 / secs;
            self.send(Msg::Progress { done, total, rate });
        }
        Ok(())
    }
}

pub fn spawn(job: Job) -> (async_channel::Receiver<Msg>, Arc<AtomicBool>) {
    let (tx, rx) = async_channel::unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut rep = Reporter { tx, cancel: cancel.clone(), last: Instant::now(), started: Instant::now() };
    std::thread::spawn(move || {
        let result = run(job, &mut rep);
        let msg = match result {
            Ok(o) => Ok(o),
            Err(e) if e.is::<Cancelled>() => Ok(Outcome::Cancelled),
            Err(e) => Err(format!("{e:#}")),
        };
        rep.send(Msg::Finished(msg));
    });
    (rx, cancel)
}

pub fn spawn_restore(drive: Drive) -> async_channel::Receiver<Msg> {
    let (tx, rx) = async_channel::unbounded();
    let mut rep = Reporter { tx, cancel: Arc::default(), last: Instant::now(), started: Instant::now() };
    std::thread::spawn(move || {
        rep.stage(Stage::Restore);
        let r = udisks::system_bus()
            .and_then(|bus| udisks::restore(&bus, &drive.block, "OMARCHY"))
            .map(|_| Outcome::Restored { drive: drive.title() })
            .map_err(|e| format!("{e:#}"));
        rep.send(Msg::Finished(r));
    });
    rx
}

pub fn download_dir() -> PathBuf {
    dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))).unwrap_or_else(std::env::temp_dir)
}

fn run(job: Job, rep: &mut Reporter) -> Result<Outcome> {
    let (image, downloaded) = match &job.source {
        Source::Local(p) => (p.clone(), false),
        Source::Edition(e) => (fetch_edition(e, rep)?, true),
    };
    let Some(drive) = job.target else {
        return Ok(Outcome::Downloaded { path: image });
    };
    write_image(&image, &drive, rep)?;
    if downloaded && job.delete_after {
        let _ = fs::remove_file(&image);
    }
    Ok(Outcome::Written { drive: drive.title() })
}

/// Download an edition into ~/Downloads (resuming a partial download) and check
/// it against the published SHA-256. Returns the path of the finished file.
fn fetch_edition(e: &Edition, rep: &mut Reporter) -> Result<PathBuf> {
    let agent = editions::agent();
    let dir = download_dir();
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let dest = dir.join(e.file_name());
    let part = dir.join(format!("{}.part", e.file_name()));

    let expected = match e.checksum_url() {
        Some(url) => Some(fetch_checksum(&agent, &url)?),
        None => None,
    };

    if dest.exists() {
        match &expected {
            Some(sum) => {
                rep.stage(Stage::CheckDownload);
                rep.note(format!("Found {} in {}", e.file_name(), dir.display()));
                if hash_file(&dest, rep)? == *sum {
                    return Ok(dest);
                }
                rep.note("The file on disk doesn't match; downloading it again.");
                fs::remove_file(&dest)?;
            }
            None if e.size.is_none_or(|s| fs::metadata(&dest).map(|m| m.len() == s).unwrap_or(false)) => {
                return Ok(dest);
            }
            None => fs::remove_file(&dest)?,
        }
    }

    rep.stage(Stage::Download);
    download(&agent, &e.url, &part, rep)?;

    if let Some(sum) = expected {
        rep.stage(Stage::CheckDownload);
        let got = hash_file(&part, rep)?;
        if got != sum {
            let _ = fs::remove_file(&part);
            bail!("The download is damaged: its SHA-256 doesn't match the one omarchy.org publishes. Try again.");
        }
    }
    fs::rename(&part, &dest)?;
    Ok(dest)
}

fn fetch_checksum(agent: &ureq::Agent, url: &str) -> Result<String> {
    let text = agent
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .with_context(|| format!("fetching the checksum from {url}"))?;
    parse_checksum(&text).ok_or_else(|| anyhow!("{url} doesn't hold a SHA-256 checksum"))
}

pub fn parse_checksum(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?.to_ascii_lowercase();
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
}

fn download(agent: &ureq::Agent, url: &str, part: &Path, rep: &mut Reporter) -> Result<()> {
    let mut have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    let mut req = agent.get(url);
    if have > 0 {
        req = req.header("Range", format!("bytes={have}-"));
    }
    let mut resp = req.call().with_context(|| format!("downloading {url}"))?;
    let status = resp.status().as_u16();
    let len: Option<u64> =
        resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let mut file = if status == 206 && have > 0 {
        rep.note(format!("Resuming at {}", crate::util::human_size(have)));
        OpenOptions::new().append(true).open(part)?
    } else {
        have = 0;
        File::create(part)?
    };
    let total = len.map(|l| l + have).unwrap_or(0);
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = have;
    loop {
        let n = reader.read(&mut buf).context("the download was interrupted; start again to resume")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).with_context(|| format!("writing {}", part.display()))?;
        done += n as u64;
        rep.progress(done, total, have)?;
    }
    file.sync_all()?;
    if total > 0 && done < total {
        bail!("The download stopped early; start again to resume.");
    }
    rep.progress(done, done, have)?;
    Ok(())
}

fn hash_file(path: &Path, rep: &mut Reporter) -> Result<String> {
    let mut f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let total = f.metadata()?.len();
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        rep.progress(done, total, 0)?;
    }
    Ok(hex::encode(h.finalize()))
}

fn write_image(image: &Path, drive: &Drive, rep: &mut Reporter) -> Result<()> {
    let mut src = File::open(image).with_context(|| format!("opening {}", image.display()))?;
    let total = src.metadata()?.len();
    if total == 0 {
        bail!("{} is empty.", image.display());
    }
    if total > drive.size {
        bail!(
            "The image is {} but {} only holds {}.",
            crate::util::human_size(total),
            drive.label,
            crate::util::human_size(drive.size)
        );
    }

    rep.stage(Stage::Prepare);
    rep.note("Waiting for permission to write to the drive…");
    let bus = udisks::system_bus()?;
    udisks::unmount_all(&bus, &drive.block)?;
    let fd = udisks::open_device(&bus, &drive.block)?;
    let mut dev = File::from(fd);

    rep.stage(Stage::Write);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut since_sync = 0u64;
    loop {
        let n = read_full(&mut src, &mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        dev.write_all(&buf[..n]).context("writing to the drive (was it removed?)")?;
        done += n as u64;
        since_sync += n as u64;
        if since_sync >= SYNC_EVERY {
            dev.sync_data().context("flushing to the drive")?;
            since_sync = 0;
        }
        rep.progress(done, total, 0)?;
    }
    rep.note("Flushing the last writes…");
    dev.sync_all().context("flushing to the drive")?;
    let want = hex::encode(h.finalize());

    rep.stage(Stage::Verify);
    drop_cache(&dev);
    dev.seek(SeekFrom::Start(0))?;
    let mut h = Sha256::new();
    let mut done = 0u64;
    while done < total {
        let take = (total - done).min(CHUNK as u64) as usize;
        let n = read_full(&mut dev, &mut buf[..take])?;
        if n == 0 {
            bail!("The drive ended before the image did.");
        }
        h.update(&buf[..n]);
        done += n as u64;
        rep.progress(done, total, 0)?;
    }
    if hex::encode(h.finalize()) != want {
        bail!("What was read back from the drive doesn't match the image. The drive may be failing.");
    }
    drop(dev);
    if let Err(e) = udisks::rescan(&bus, &drive.block) {
        rep.note(format!("The drive was written, but asking the system to look at it again failed: {e:#}"));
    }
    Ok(())
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(n)
}

/// Ask the kernel to forget cached pages so the read-back comes from the drive.
fn drop_cache(dev: &File) {
    unsafe {
        libc::posix_fadvise(dev.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_formats() {
        let s = "9421056d1963885737e2748ccd8e4c64776a04c335588c8dd70c97b621d4a594  omarchy-4.6.1-x86.iso\n";
        assert_eq!(parse_checksum(s).unwrap(), "9421056d1963885737e2748ccd8e4c64776a04c335588c8dd70c97b621d4a594");
        assert!(parse_checksum("<html>").is_none());
        assert!(parse_checksum("").is_none());
    }
}
