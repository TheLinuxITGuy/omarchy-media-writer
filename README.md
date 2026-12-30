# 💾 Omarchy Media Writer

![GitHub License](https://img.shields.io/github/license/TheLinuxITGuy/omarchy-media-writer?style=for-the-badge&labelColor=%230B0E13&color=%234285F4)
![GitHub last commit](https://img.shields.io/github/last-commit/TheLinuxITGuy/omarchy-media-writer?style=for-the-badge&labelColor=%230B0E13&color=%234285F4)

A fast desktop app, written in [Blood](https://github.com/anomalyco/blood), that writes [Omarchy](https://omarchy.org/) to a USB drive. Pick your hardware, plug in a drive and press Write. The app downloads the image, checks it, writes it and verifies the drive for you. It supports the Omarchy themes: the app uses the colors of your current theme and changes with it when you switch.

![Choose your hardware](screenshots/home.png)

| Tokyo Night | Retro 82 | Lumon |
|:---:|:---:|:---:|
| ![Tokyo Night](screenshots/themes/tokyo-night.png) | ![Retro 82](screenshots/themes/retro-82.png) | ![Lumon](screenshots/themes/lumon.png) |
| **Jade Horse** | **Hackerman** | **Catppuccin** |
| ![Jade Horse](screenshots/themes/jade-horse.png) | ![Hackerman](screenshots/themes/hackerman.png) | ![Catppuccin](screenshots/themes/catppuccin.png) |

> [!NOTE]
> #### Supported Distros
> ![Static Badge](https://img.shields.io/badge/Omarchy-%230B0E13?style=for-the-badge&logo=arch%20linux&logoColor=%234285F4)
> ![Static Badge](https://img.shields.io/badge/Arch-%230B0E13?style=for-the-badge&logo=arch%20linux&logoColor=%234285F4)
> ![Static Badge](https://img.shields.io/badge/Debian-%230B0E13?style=for-the-badge&logo=debian&logoColor=%234285F4)
> ![Static Badge](https://img.shields.io/badge/Ubuntu-%230B0E13?style=for-the-badge&logo=ubuntu&logoColor=%234285F4)
> ![Static Badge](https://img.shields.io/badge/Fedora-%230B0E13?style=for-the-badge&logo=fedora&logoColor=%234285F4)

## Features

- **Every Omarchy edition.** x86 PCs, ARM PCs, Snapdragon PCs and Apple Silicon. The list comes from omarchy.org each time the app starts, so new releases show up without an update. If the site can't be reached, the app uses the release that was current when it was built.
- **Checked and verified.** Each download is checked against the SHA-256 that omarchy.org publishes, and after writing the app reads the whole image back from the drive to make sure it matches.
- **Downloads resume** if they're interrupted, and an image already in `~/Downloads` is checked instead of downloaded again.
- **Apple Silicon.** Downloads the macOS installer (`.dmg`), which installs Omarchy right next to macOS.
- **Use an image file.** Write any `.iso` or `.img` you already have. You can also open one from your file manager or pass it on the command line.
- **Restore a drive.** Wipes a written drive and gives it one exFAT partition, so it works as plain storage on Linux, macOS and Windows again.
- **Safe by default.** Only removable drives are listed, and the disk your system runs from is never offered. The app runs as you, and writing goes through UDisks2, so you're asked for your password only when a drive is opened.
- **Matches your theme.** Follows the colors of the current Omarchy theme, and changes with it.

![Writing a drive](screenshots/writing.png)

## Install

Open a terminal, paste this with **Ctrl + Shift + V** and press Enter:

```bash
curl -fsSL https://raw.githubusercontent.com/TheLinuxITGuy/omarchy-media-writer/main/install.sh | bash
```

It installs the build tools for your distro, downloads Omarchy Media Writer into `~/omarchy-media-writer`, builds it and installs it. Your password stays hidden while you type it. The first build also downloads the Blood compiler (about 80 MB) into that folder. After that, open **Omarchy Media Writer** from your app launcher.

<details>
<summary>Manual install</summary>

### 1. Pick your distro

**Arch** (also Omarchy)

```bash
sudo pacman -S --needed git base-devel clang lld wayland libxkbcommon libxcb freetype2 harfbuzz fontconfig vulkan-icd-loader curl unzip udisks2 exfatprogs
```

The window is drawn with Vulkan. If your computer has no Vulkan driver yet, add `vulkan-swrast`, which works everywhere.

**Debian** (12 or newer, also Ubuntu 24.04 or newer)

```bash
sudo apt update && sudo apt install -y git build-essential clang-19 lld-19 libwayland-dev libxkbcommon-dev libxcb1-dev libxcb-randr0-dev libfreetype-dev libharfbuzz-dev libfontconfig-dev libvulkan1 mesa-vulkan-drivers curl unzip udisks2 exfatprogs
```

**Fedora** (41 or newer)

```bash
sudo dnf install -y git gcc make clang lld wayland-devel libxkbcommon-devel libxcb-devel freetype-devel harfbuzz-devel fontconfig-devel vulkan-loader mesa-vulkan-drivers curl unzip udisks2 exfatprogs
```

### 2. Quick Launch

Run this in the same terminal. It downloads, builds, installs and opens Omarchy Media Writer:

```bash
cd ~ && git clone https://github.com/TheLinuxITGuy/omarchy-media-writer.git && cd omarchy-media-writer && make && sudo make install && setsid -f omarchy-media-writer
```

</details>

## Use it

Pick your hardware, choose your USB drive and press **Write to Drive**. Enter your password when asked. When it says **Your Omarchy drive is ready**, plug the drive into the computer you want Omarchy on and boot from USB.

## Update or uninstall

To update, run the install command again, or:

```bash
cd ~/omarchy-media-writer && git pull && make && sudo make install
```

```bash
cd ~/omarchy-media-writer && sudo make uninstall
```

Downloaded images stay in `~/Downloads` until you delete them.

<details>
<summary>Troubleshooting and other install options</summary>

| Problem | Fix |
|---|---|
| `Clang 19 or newer is missing` | Install the packages for your distro from the manual install. If your distro has no Clang 19, it is too old |
| `a development package is missing` | Install the packages for your distro from the manual install, then run `make` again |
| The window doesn't open | Install a Vulkan driver: `vulkan-swrast` on Arch, `mesa-vulkan-drivers` on Debian, Ubuntu and Fedora |
| `destination path 'omarchy-media-writer' already exists` | Use the update command above |
| No password window when writing | Install a polkit agent, such as `hyprpolkitagent` or `polkit-gnome` |
| My USB drive isn't listed | Only removable drives are shown. Unplug it and plug it back in, and the list updates by itself |

- **Without sudo:** `make install-user` and `make uninstall-user` use `~/.local`
- **Packagers:** `make install` honours `DESTDIR=` and `PREFIX=`
- **Tests:** `make test`, and `sudo make test-drive` to write, verify and restore a stand-in USB drive

</details>

## Command line

```
omarchy-media-writer                 open the window
omarchy-media-writer IMAGE.iso       open the window ready to write IMAGE.iso
omarchy-media-writer --list-editions print the editions found on omarchy.org
omarchy-media-writer --list-drives   print the drives that can be written to
```

To try it without a USB drive, set `OMW_INCLUDE_LOOP=1` and loop devices are listed too:

```bash
truncate -s 8G ~/test.img
udisksctl loop-setup -f ~/test.img
OMW_INCLUDE_LOOP=1 omarchy-media-writer
```

>[!NOTE]
> - This is an independent project, not affiliated with Omarchy or the Fedora Project. It works like [Fedora Media Writer](https://github.com/FedoraQt/MediaWriter), but for Omarchy.
> - MIT licensed

Coming from macOS or Windows? Use [Fedora Media Writer](https://github.com/FedoraQt/MediaWriter).

## Star History

<a href="https://www.star-history.com/?type=date&repos=TheLinuxITGuy%2Fomarchy-media-writer">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=TheLinuxITGuy/omarchy-media-writer&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=TheLinuxITGuy/omarchy-media-writer&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=TheLinuxITGuy/omarchy-media-writer&type=date&legend=top-left" />
 </picture>
</a>
