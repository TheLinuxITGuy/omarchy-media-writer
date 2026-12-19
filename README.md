# Omarchy Media Writer

A small GTK app that writes [Omarchy](https://omarchy.org/) to a USB drive. Pick your hardware, plug in a drive, and press Write. The app downloads the image, checks it against the SHA-256 that omarchy.org publishes, writes it, and reads it back to verify the drive.

It works like [Fedora Media Writer](https://github.com/FedoraQt/MediaWriter), but offers the Omarchy editions and is written in Rust with GTK 4 and libadwaita.

![Choose your hardware](screenshots/home.png)

## Editions

| Edition | Hardware | What the app does |
| --- | --- | --- |
| x86 PCs | Intel and AMD desktops and laptops | Downloads, checks and writes the ISO |
| ARM PCs | DGX Spark, RTX Spark, Raspberry Pi 4 | Downloads, checks and writes the ISO |
| Snapdragon PCs | Zenbook A14/A16, Yoga Slim 7x, Surface Laptop | Downloads, checks and writes the ISO |
| Apple Silicon | M-series Macs | Downloads the macOS installer (`.dmg`), which runs on the Mac itself |

The list comes from omarchy.org each time the app starts, so new releases show up without an update. If the site can't be reached, the app falls back to the release that was current when it was built.

## Features

- Downloads resume if interrupted, and an image already in `~/Downloads` is checked instead of downloaded again.
- **Use an image file** writes any `.iso` or `.img` you already have. You can also pass one on the command line or open it from a file manager.
- **Restore a drive** wipes a written drive and gives it one exFAT partition (FAT32 if exFAT tools are missing), so it works as plain storage again.
- Lists only removable drives, and never offers the disk the running system is on.
- Runs as your user. Opening a drive goes through UDisks2, so polkit asks for your password when needed.
- Follows the colors of the current Omarchy theme.

![Writing a drive](screenshots/writing.png)

## Install

Open a terminal and paste with **Ctrl + Shift + V**. Your password stays hidden while you type it.

### 1. Install what it needs

**Arch / Omarchy**

```bash
sudo pacman -S --needed git base-devel rust gtk4 libadwaita udisks2 exfatprogs
```

**Fedora** (40 or newer)

```bash
sudo dnf install -y git gcc rust cargo gtk4-devel libadwaita-devel udisks2 exfatprogs
```

**Ubuntu** (24.04 or newer)

```bash
sudo apt update && sudo apt install -y git build-essential curl libgtk-4-dev libadwaita-1-dev udisks2 exfatprogs &&
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y && . "$HOME/.cargo/env"
```

### 2. Quick Launch

Run this in the same terminal. It downloads, builds, installs and opens Omarchy Media Writer:

```bash
cd ~ && git clone https://github.com/TheLinuxITGuy/omarchy-media-writer.git && cd omarchy-media-writer && ./install.sh && setsid -f ~/.local/bin/omarchy-media-writer
```

The first build takes a few minutes. After that, open **Omarchy Media Writer** from your app launcher. It installs under `~/.local`, so no sudo is needed.

## Update or uninstall

```bash
cd ~/omarchy-media-writer && git pull && ./install.sh
```

```bash
cd ~/omarchy-media-writer && ./install.sh --uninstall
```

## Command line

```
omarchy-media-writer                 open the window
omarchy-media-writer IMAGE.iso       open the window ready to write IMAGE.iso
omarchy-media-writer --list-editions print the editions found on omarchy.org
omarchy-media-writer --list-drives   print the drives that can be written to
```

To test without a USB drive, set `OMW_INCLUDE_LOOP=1` and the app also lists loop devices:

```bash
truncate -s 8G ~/test.img
udisksctl loop-setup -f ~/test.img
OMW_INCLUDE_LOOP=1 omarchy-media-writer
```

## License

MIT. This is an independent project, not affiliated with Omarchy or the Fedora Project.
