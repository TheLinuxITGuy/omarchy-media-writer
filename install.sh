#!/usr/bin/env bash
# Omarchy Media Writer: one line installer
#
#   curl -fsSL https://raw.githubusercontent.com/TheLinuxITGuy/omarchy-media-writer/main/install.sh | bash
#
# Installs the build tools and libraries for your distro, downloads Omarchy
# Media Writer into ~/omarchy-media-writer, builds it as you and installs it
# system wide (it asks for your password through sudo). Run it again at any
# time to update.
#
# Optional settings, put before "bash" (for example "| OMW_NO_LAUNCH=1 bash"):
#   OMW_DIR=/path      where the source lives (default ~/omarchy-media-writer)
#   OMW_BRANCH=name    branch to build (default main)
#   OMW_NO_LAUNCH=1    don't open the app when the install is done

# Everything runs from main, called on the last line, so a download that
# breaks off halfway runs nothing.

set -euo pipefail

REPO_URL="https://github.com/TheLinuxITGuy/omarchy-media-writer.git"
APP="Omarchy Media Writer"

if [[ -t 1 ]]; then
    BOLD=$'\e[1m' BLUE=$'\e[34m' RED=$'\e[31m' RESET=$'\e[0m'
else
    BOLD="" BLUE="" RED="" RESET=""
fi

step() { printf '\n%s==>%s %s%s%s\n' "$BLUE" "$RESET" "$BOLD" "$*" "$RESET"; }
die() {
    printf '\n%serror:%s %s\n' "$RED" "$RESET" "$*" >&2
    exit 1
}

# Prints arch, debian or fedora.
detect_distro() {
    if [[ -e /run/ostree-booted ]]; then
        die "Fedora Silverblue and other image-based systems aren't supported, because the app is built from source against GTK's development files."
    fi
    [[ -r /etc/os-release ]] || die "can't tell which distro this is (no /etc/os-release)."
    local id like
    # shellcheck disable=SC1091
    id=$(. /etc/os-release && echo "${ID:-}")
    # shellcheck disable=SC1091
    like=$(. /etc/os-release && echo "${ID_LIKE:-}")
    for word in $id $like; do
        case $word in
            arch) echo arch; return ;;
            debian | ubuntu) echo debian; return ;;
            fedora | rhel) echo fedora; return ;;
        esac
    done
    die "unsupported distro '$id'. $APP supports Arch (Omarchy), Debian and Ubuntu, and Fedora."
}

# Package managers get </dev/null so they can never read this script's
# own text from the pipe when it is run as "curl ... | bash".
install_packages() {
    case $1 in
        arch)
            local pkgs=(git base-devel curl gtk4 libadwaita udisks2 exfatprogs)
            # pacman's rust conflicts with rustup, so leave Rust alone if rustup is there.
            command -v rustup >/dev/null || pkgs+=(rust)
            sudo pacman -S --needed --noconfirm "${pkgs[@]}" </dev/null
            ;;
        debian)
            sudo apt-get update </dev/null
            sudo apt-get install -y git build-essential curl pkg-config \
                libgtk-4-dev libadwaita-1-dev udisks2 exfatprogs </dev/null
            ;;
        fedora)
            sudo dnf install -y git gcc make curl pkgconf-pkg-config \
                gtk4-devel libadwaita-devel udisks2 exfatprogs rust cargo </dev/null
            ;;
    esac
}

# The app is built against GTK 4.14 and libadwaita 1.5 (Ubuntu 24.04,
# Debian 13 and Fedora 40 or newer).
check_libraries() {
    pkg-config --atleast-version=4.14 gtk4 && pkg-config --atleast-version=1.5 libadwaita-1 && return
    die "$APP needs GTK 4.14 and libadwaita 1.5 or newer, and this system has GTK $(pkg-config --modversion gtk4 2>/dev/null || echo '?') and libadwaita $(pkg-config --modversion libadwaita-1 2>/dev/null || echo '?'). Ubuntu 24.04, Debian 13, Fedora 40 or newer will work."
}

# Clones the app, or updates the copy that is already there.
get_source() {
    local dir=$1 branch=$2
    if [[ -d $dir/.git ]]; then
        git -C "$dir" fetch origin "$branch" ||
            die "couldn't download updates into $dir."
        if ! git -C "$dir" checkout -q "$branch" ||
            ! git -C "$dir" merge --ff-only -q "origin/$branch"; then
            die "$dir has local changes that block the update. Move them aside (git -C $dir stash) and run this again."
        fi
    elif [[ -e $dir ]]; then
        die "$dir exists but isn't an $APP download. Move it, or set OMW_DIR to another folder."
    else
        git clone -b "$branch" "$REPO_URL" "$dir"
    fi
}

# True when cargo is at least version $1 (for example 1.92).
cargo_at_least() {
    local want=$1 have
    command -v cargo >/dev/null || return 1
    have=$(cargo --version 2>/dev/null | awk '{print $2}')
    [[ -n $have ]] || return 1
    # sort -V puts the smaller version first.
    [[ $(printf '%s\n%s\n' "$want" "$have" | sort -V | head -n1) == "$want" ]]
}

# Makes sure a new enough Rust is on PATH, using rustup when the distro's
# Rust is missing or too old.
ensure_rust() {
    local want=$1
    # shellcheck disable=SC1091
    [[ -r $HOME/.cargo/env ]] && . "$HOME/.cargo/env"
    cargo_at_least "$want" && return

    if command -v rustup >/dev/null; then
        rustup update stable </dev/null
    else
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
            sh -s -- -y --profile minimal
        # shellcheck disable=SC1091
        . "$HOME/.cargo/env"
    fi
    cargo_at_least "$want" || die "$APP needs Rust $want or newer, but cargo is still older."
}

main() {
    local dir=${OMW_DIR:-$HOME/omarchy-media-writer}
    local branch=${OMW_BRANCH:-main}

    [[ $EUID -ne 0 ]] ||
        die "run this as your normal user, not as root or with sudo. It asks for your password when it needs it."
    command -v sudo >/dev/null || die "sudo is needed to install system packages."

    local distro
    distro=$(detect_distro)

    printf '%s%s installer%s (%s)\n' "$BOLD" "$APP" "$RESET" "$distro"
    echo "Your password stays hidden while you type it."
    sudo -v || die "sudo didn't accept the password."

    step "Installing build tools and libraries"
    install_packages "$distro"
    check_libraries

    step "Downloading $APP into $dir"
    get_source "$dir" "$branch"

    local want_rust
    want_rust=$(sed -n 's/^rust-version *= *"\([0-9.]*\)".*/\1/p' "$dir/Cargo.toml")
    step "Checking for Rust ${want_rust:-}"
    ensure_rust "${want_rust:-1.0}"

    step "Building $APP (the first build takes a few minutes)"
    make -C "$dir"

    step "Installing $APP"
    sudo make -C "$dir" install

    printf '\n%sDone.%s Open %s%s%s from your app launcher.\n' "$BOLD" "$RESET" "$BOLD" "$APP" "$RESET"
    echo "To update later, run the same install command again."

    if [[ -z ${OMW_NO_LAUNCH:-} && -n ${DISPLAY:-}${WAYLAND_DISPLAY:-} ]]; then
        setsid -f /usr/local/bin/omarchy-media-writer </dev/null >/dev/null 2>&1 || true
    fi
}

main "$@"
