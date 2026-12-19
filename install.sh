#!/bin/bash
# Build and install Omarchy Media Writer for the current user (~/.local).
# Pass --uninstall to remove it again.
set -euo pipefail
cd "$(dirname "$0")"

PREFIX="${PREFIX:-$HOME/.local}"
ID=io.github.thelinuxitguy.OmarchyMediaWriter

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "$PREFIX/bin/omarchy-media-writer" \
        "$PREFIX/share/applications/$ID.desktop" \
        "$PREFIX/share/icons/hicolor/scalable/apps/$ID.svg"
  echo "Removed Omarchy Media Writer from $PREFIX"
  exit 0
fi

cargo build --release
install -Dm755 target/release/omarchy-media-writer "$PREFIX/bin/omarchy-media-writer"
# Point the launcher entry at the installed binary, so it starts even when
# $PREFIX/bin isn't on the launcher's PATH.
install -d "$PREFIX/share/applications"
sed "s|^Exec=omarchy-media-writer|Exec=$PREFIX/bin/omarchy-media-writer|" "data/$ID.desktop" \
  > "$PREFIX/share/applications/$ID.desktop"
chmod 644 "$PREFIX/share/applications/$ID.desktop"
install -Dm644 "data/$ID.svg" "$PREFIX/share/icons/hicolor/scalable/apps/$ID.svg"
update-desktop-database "$PREFIX/share/applications" 2>/dev/null || true
gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" 2>/dev/null || true
echo "Installed to $PREFIX/bin/omarchy-media-writer"
