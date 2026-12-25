#!/usr/bin/env bash
# Exercise the archive without touching the developer's home directory.
set -euo pipefail
dist=$(realpath "${1:-target/dist}")
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
(cd "$dist" && sha256sum -c ./*.sha256)
tar -xzf "$dist"/zpurge-*-linux-*.tar.gz -C "$tmp"
cd "$tmp"/zpurge-*-linux-*
export HOME="$tmp/测试 User 100%"
export XDG_DATA_HOME="$HOME/my data"
export XDG_CONFIG_HOME="$HOME/.config"
bin="$HOME/.local/bin/zpurge"
entry="$XDG_DATA_HOME/applications/zpurge.desktop"
icon="$XDG_DATA_HOME/icons/hicolor/512x512/apps/zpurge.png"
app="$HOME/.local/lib/zpurge"
mkdir -p "$XDG_CONFIG_HOME/zpurge" "$HOME/.local/bin"
echo keep >"$XDG_CONFIG_HOME/zpurge/state.json"
echo existing >"$bin"
if bash install.sh; then echo "Unexpected overwrite" >&2; exit 1; fi
grep -Fxq existing "$bin"
rm "$bin"
mkdir -p "$app"
echo unrelated >"$app/install.sh"
if bash install.sh --uninstall; then echo "Unrecognized installation" >&2; exit 1; fi
grep -Fxq unrelated "$app/install.sh"
rm "$app/install.sh"
rmdir "$app"

bash install.sh
bash install.sh
[[ $("$bin" --version) == "$(./zpurge --version)" ]]
desktop-file-validate "$entry"
grep -Fxq "Exec=/usr/bin/env \"${app//%/%%}/zpurge\"" "$entry"
cmp zpurge.png "$icon"
echo keep >"$app/unrelated"
bash "$app/install.sh" --uninstall
[[ ! -e $app/zpurge && ! -L $entry && ! -L $icon && ! -L $bin ]]
grep -Fxq keep "$app/unrelated"
grep -Fxq keep "$XDG_CONFIG_HOME/zpurge/state.json"
