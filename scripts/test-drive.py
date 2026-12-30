#!/usr/bin/env python3
"""Writes, cancels and restores a loop device through the real UDisks2.

Run as root on a computer (or in CI) with udisks2, exfatprogs and curl:

    make && sudo scripts/test-drive.py

It only touches a file of its own in a temporary folder. Downloads are tested
against a local HTTPS server that stands in for omarchy.org.
"""

import hashlib, http.server, json, os, re, ssl, subprocess, sys, tempfile, threading, time
from pathlib import Path

APP = Path(__file__).resolve().parent.parent / "build/omarchy-media-writer"
MIB = 1024 * 1024
ENV = {**os.environ, "OMW_INCLUDE_LOOP": "1"}


def job(request, stop_at=None):
    """Runs one job. Closes its input once `stop_at` says so for an event."""
    p = subprocess.Popen([APP, "--job"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=ENV, text=True)
    p.stdin.write(json.dumps(request) + "\n")
    p.stdin.flush()
    events = []
    for line in p.stdout:
        events.append(json.loads(line))
        if stop_at and stop_at(events[-1]) and not p.stdin.closed:
            p.stdin.close()
    if not p.stdin.closed:
        p.stdin.close()
    assert p.wait(10) == 0
    return events, events[-1]["Finished"]["outcome"]


def stages(events):
    return [e["Stage"]["stage"] for e in events if "Stage" in e]


def progress(events):
    return [e["Progress"] for e in events if "Progress" in e]


def notes(events):
    return " ".join(e["Note"]["text"] for e in events if "Note" in e)


def loop_device(path):
    out = subprocess.run(["udisksctl", "loop-setup", "-f", path, "--no-user-interaction"], check=True, capture_output=True, text=True).stdout
    return re.search(r"/dev/loop\d+", out).group()


def drive(device, name, size):
    """The drive as the window describes it."""
    listed = subprocess.run([APP, "--list-drives"], env=ENV, capture_output=True, text=True, check=True).stdout
    assert re.search(rf"^{device} .* Loop: {name}$", listed, re.M), listed
    block = "/org/freedesktop/UDisks2/block_devices/" + device.removeprefix("/dev/")
    return {"block": block, "device": device, "label": "Loop: " + name, "size": size}


def same_start(device, image):
    want = image.read_bytes()
    with open(device, "rb") as f:
        return f.read(len(want)) == want


def test_drive(tmp):
    stick = tmp / "stick.img"
    with open(stick, "wb") as f:
        f.truncate(128 * MIB)
    image = tmp / "image.iso"
    image.write_bytes(os.urandom(90 * MIB + 12345))
    device = loop_device(stick)
    try:
        target = drive(device, "stick.img", 128 * MIB)
        source = {"File": {"path": str(image)}}

        events, outcome = job({"Restore": {"drive": target}})
        assert "Restored" in outcome, outcome
        probe = subprocess.run(["lsblk", "-nro", "FSTYPE,LABEL", device], capture_output=True, text=True).stdout
        assert "OMARCHY" in probe, probe
        print("ok   restore:", probe.split())

        # Like a desktop, mount what is on the drive. Not every kernel knows exFAT.
        part = device + "p1"
        subprocess.run(["mkfs.ext4", "-q", "-F", part], check=True)
        subprocess.run(["udevadm", "settle"])
        time.sleep(1)
        subprocess.run(["udisksctl", "mount", "-b", part, "--no-user-interaction"], check=True, capture_output=True)
        assert part in Path("/proc/mounts").read_text()

        write = {"Write": {"source": source, "drive": target, "delete_after": False}}
        events, outcome = job(write)
        assert "Written" in outcome, outcome
        assert stages(events) == ["Prepare", "Write", "Verify"], stages(events)
        assert progress(events)[-1]["done"] == image.stat().st_size
        assert part not in Path("/proc/mounts").read_text(), "still mounted"
        assert same_start(device, image)
        assert image.exists()
        print("ok   write and verify")

        events, outcome = job(write, lambda e: "Progress" in e)
        assert outcome == "Cancelled", outcome
        print("ok   cancel after", progress(events)[-1]["done"], "bytes")

        big = tmp / "big.iso"
        with open(big, "wb") as f:
            f.truncate(129 * MIB)
        events, outcome = job({"Write": {"source": {"File": {"path": str(big)}}, "drive": target, "delete_after": False}})
        assert "only holds" in outcome["Failed"]["why"], outcome
        print("ok   too big:", outcome["Failed"]["why"])

        other = {**target, "label": "Another drive"}
        events, outcome = job({"Write": {"source": source, "drive": other, "delete_after": False}})
        assert "isn't there any more" in outcome["Failed"]["why"], outcome
        events, outcome = job({"Restore": {"drive": other}})
        assert "isn't there any more" in outcome["Failed"]["why"], outcome
        print("ok   a drive that was swapped is left alone")

        test_download(tmp, target)
    finally:
        subprocess.run(["udisksctl", "loop-delete", "-b", device, "--no-user-interaction"])


class Site(http.server.BaseHTTPRequestHandler):
    """Stands in for omarchy.org: links, images, checksums and ranges."""

    files = {}
    cut_at = None
    ranges = True
    asked = []

    def log_message(self, *_):
        pass

    def do_HEAD(self):
        self.answer(False)

    def do_GET(self):
        self.answer(True)

    def answer(self, body):
        Site.asked.append((self.command, self.path, self.headers.get("Range")))
        if self.path == "/old":
            self.send_response(302)
            self.send_header("Location", "/omarchy-9.0-x86.iso")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        data = Site.files.get(self.path)
        if data is None:
            self.send_response(404)
            self.send_header("Content-Length", "5")
            self.end_headers()
            self.wfile.write(b"gone\n" if body else b"")
            return
        start = 0
        wanted = self.headers.get("Range")
        if wanted and Site.ranges:
            start = int(wanted[len("bytes="):].split("-")[0])
            if start >= len(data):
                self.send_response(416)
                self.send_header("Content-Range", f"bytes */{len(data)}")
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {start}-{len(data) - 1}/{len(data)}")
        else:
            self.send_response(200)
        self.send_header("Content-Length", str(len(data) - start))
        self.end_headers()
        if body:
            end = Site.cut_at if Site.cut_at and self.path.endswith(".iso") else len(data)
            self.wfile.write(data[start:end])
            self.close_connection = end < len(data)


def serve(tmp):
    """Starts the site and makes curl find it for every host."""
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=omarchy.org",
                    "-addext", "subjectAltName=DNS:omarchy.org,DNS:iso.omarchy.org,DNS:mac.omarchy.org",
                    "-keyout", tmp / "key.pem", "-out", tmp / "cert.pem"], check=True, capture_output=True)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(tmp / "cert.pem", tmp / "key.pem")
    server.socket = context.wrap_socket(server.socket, server_side=True)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    home = tmp / "home"
    home.mkdir()
    # Both the program and the desktop's folders are found through these.
    (home / ".curlrc").write_text(f'connect-to = "::127.0.0.1:{server.server_port}"\ncacert = "{tmp / "cert.pem"}"\nnoproxy = "*"\n')
    ENV.update(HOME=str(home), CURL_HOME=str(home), XDG_CONFIG_HOME=str(home / ".config"))


def test_download(tmp, target):
    serve(tmp)
    data = os.urandom(20 * MIB + 77)
    name = "omarchy-9.0-x86.iso"
    Site.files = {
        "/": f'<a href="https://iso.omarchy.org/{name}">x86</a>'.encode(),
        "/" + name: data,
        f"/{name}.sha256": f"{hashlib.sha256(data).hexdigest()}  {name}\n".encode(),
        "/v1/Omarchy-Mac-Installer-3.0.dmg": b"a mac installer",
    }
    listed = subprocess.run([APP, "--list-editions"], env=ENV, capture_output=True, text=True, check=True).stdout
    assert "source: omarchy.org" in listed and "9.0" in listed and "21.0 MB" in listed, listed
    print("ok   list:", listed.splitlines()[1])

    edition = {"hardware": "X86", "version": "9.0", "url": f"https://iso.omarchy.org/{name}", "size": len(data)}
    write = {"Write": {"source": {"Edition": {"edition": edition}}, "drive": target, "delete_after": True}}
    downloads = Path(ENV["HOME"]) / "Downloads"

    Site.cut_at = 5 * MIB
    _, outcome = job(write)
    assert "start again to resume" in outcome["Failed"]["why"], outcome
    assert (downloads / f"{name}.part").stat().st_size == 5 * MIB
    print("ok   interrupted:", outcome["Failed"]["why"])
    Site.cut_at = None

    download = {"Write": {**write["Write"], "delete_after": False}}
    events, outcome = job(download)
    assert "Written" in outcome, outcome
    assert "Resuming at 5.2 MB" in notes(events), notes(events)
    assert stages(events) == ["Download", "CheckDownload", "Prepare", "Write", "Verify"], stages(events)
    assert (downloads / name).read_bytes() == data
    assert same_start(target["device"], downloads / name)
    print("ok   resume, check, write and verify")

    Site.asked.clear()
    events, outcome = job(write)
    assert "Written" in outcome and "Found" in notes(events), (outcome, notes(events))
    assert ("GET", "/" + name, None) not in Site.asked
    assert not (downloads / name).exists()
    print("ok   a finished download is used again, then deleted")

    # The whole file is there, but was never renamed.
    (downloads / f"{name}.part").write_bytes(data)
    _, outcome = job(download)
    assert "Written" in outcome, outcome
    print("ok   a complete partial download")

    # Something else is there, and it is longer than the real file.
    (downloads / name).unlink()
    (downloads / f"{name}.part").write_bytes(data + b"more")
    _, outcome = job(download)
    assert "Written" in outcome, outcome
    print("ok   a partial download that is too long")

    # The server ignores the range.
    (downloads / name).unlink()
    (downloads / f"{name}.part").write_bytes(b"x" * 1000)
    Site.ranges = False
    _, outcome = job(download)
    assert "Written" in outcome, outcome
    Site.ranges = True
    print("ok   a server that can't resume")

    (downloads / name).write_bytes(b"damaged")
    events, outcome = job(download)
    assert "doesn't match; downloading it again" in notes(events) and "Written" in outcome, outcome
    print("ok   a damaged file is downloaded again")

    (downloads / name).unlink()
    (downloads / f"{name}.part").write_bytes(b"x" * 1000)
    _, outcome = job(download)
    assert "damaged" in outcome["Failed"]["why"], outcome
    assert not (downloads / f"{name}.part").exists()
    print("ok   a damaged download is refused")

    mac = {"hardware": "Apple", "version": "3.0", "url": "https://mac.omarchy.org/v1/Omarchy-Mac-Installer-3.0.dmg", "size": None}
    events, outcome = job({"Download": {"edition": mac}})
    assert outcome == {"Downloaded": {"path": str(downloads / "Omarchy-Mac-Installer-3.0.dmg")}}, outcome
    print("ok   mac installer")

    _, outcome = job({"Download": {"edition": {**mac, "url": "https://mac.omarchy.org/old"}}})
    assert "Downloaded" in outcome and (downloads / "old").read_bytes() == data, outcome
    print("ok   redirect")

    _, outcome = job({"Download": {"edition": {**mac, "url": "https://mac.omarchy.org/nope.dmg"}}})
    assert "error 404" in outcome["Failed"]["why"], outcome
    _, outcome = job({"Download": {"edition": {**mac, "url": "https://example.org/nope.dmg"}}})
    assert "Failed" in outcome, outcome
    print("ok   failures:", outcome["Failed"]["why"])


if __name__ == "__main__":
    if os.geteuid() != 0:
        sys.exit("Run this as root: it needs a loop device.")
    with tempfile.TemporaryDirectory() as folder:
        test_drive(Path(folder))
    print("All good.")
