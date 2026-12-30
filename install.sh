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
        die "Fedora Silverblue and other image-based systems aren't supported, because the app is built from source against development files."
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
            local pkgs=(git base-devel clang lld wayland libxkbcommon libxcb freetype2 harfbuzz fontconfig
                vulkan-icd-loader curl unzip udisks2 exfatprogs)
            # Without any Vulkan driver the window can't be drawn; this one works on every computer.
            compgen -G '/usr/share/vulkan/icd.d/*.json' >/dev/null || pkgs+=(vulkan-swrast)
            sudo pacman -S --needed --noconfirm "${pkgs[@]}" </dev/null
            ;;
        debian)
            sudo apt-get update </dev/null
            local clang_version="" version
            for version in 19 20 21 22; do
                if apt-cache show "clang-$version" >/dev/null 2>&1; then
                    clang_version=$version
                    break
                fi
            done
            [[ -n $clang_version ]] ||
                die "$APP needs Clang 19 or newer, which this release doesn't have. Debian 12, Ubuntu 24.04 or newer will work."
            sudo apt-get install -y git build-essential "clang-$clang_version" "lld-$clang_version" \
                libwayland-dev libxkbcommon-dev libxcb1-dev libxcb-randr0-dev \
                libfreetype-dev libharfbuzz-dev libfontconfig-dev \
                libvulkan1 mesa-vulkan-drivers curl unzip udisks2 exfatprogs </dev/null
            ;;
        fedora)
            sudo dnf install -y git gcc make clang lld wayland-devel libxkbcommon-devel libxcb-devel \
                freetype-devel harfbuzz-devel fontconfig-devel vulkan-loader mesa-vulkan-drivers \
                curl unzip udisks2 exfatprogs </dev/null
            ;;
    esac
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

    step "Downloading $APP into $dir"
    get_source "$dir" "$branch"

    step "Building $APP (the first build also downloads the Blood compiler, about 80 MB)"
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
