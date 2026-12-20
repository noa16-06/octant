#!/usr/bin/env bash
# Builds Octant and installs it for the current user.
#   ./install.sh               install or update
#   ./install.sh --uninstall   remove the programs (profiles are kept)
set -euo pipefail
cd "$(dirname "$0")"

bin="$HOME/.local/bin"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
rule=/etc/udev/rules.d/70-octant.rules

if [[ "${1:-}" == "--uninstall" ]]; then
    "$bin/octantd" stop 2>/dev/null || true
    rm -f "$bin/octant" "$bin/octantd" "$share/applications/octant.desktop" \
        "$share/icons/hicolor/scalable/apps/octant.svg"
    if [[ -e "$rule" ]]; then
        echo "Removing the udev rule needs your password:"
        sudo rm "$rule"
        sudo udevadm control --reload
    fi
    echo "Octant is removed. Your profiles are still in ${XDG_CONFIG_HOME:-$HOME/.config}/octant."
    exit 0
fi

if [[ $EUID -eq 0 ]]; then
    echo "Run this as your normal user. It asks for your password where needed." >&2
    exit 1
fi

cargo build --release --locked
install -Dm755 -t "$bin" target/release/octant target/release/octantd
install -Dm644 -t "$share/applications" packaging/octant.desktop
install -Dm644 -t "$share/icons/hicolor/scalable/apps" packaging/octant.svg

if ! cmp -s packaging/70-octant.rules "$rule"; then
    echo "Allowing your user to read mice and create a virtual one needs your password:"
    sudo install -Dm644 packaging/70-octant.rules "$rule"
    sudo modprobe uinput
    sudo udevadm control --reload
    sudo udevadm trigger --subsystem-match=input --subsystem-match=misc
fi

echo "Done. Start Octant from your menu or with: octant"
case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Note: $bin is not in your PATH, so use $bin/octant instead." ;;
esac
