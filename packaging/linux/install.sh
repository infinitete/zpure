#!/usr/bin/env bash
# Install only for the current user, including on desktops without ~/.local/bin in PATH.
set -euo pipefail

die() { echo "Zpurge: $*" >&2; exit 1; }
app="$HOME/.local/lib/zpurge"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin/zpurge"
desktop="$data/applications/zpurge.desktop"
icon="$data/icons/hicolor/512x512/apps/zpurge.png"
[[ $HOME == /* && $data == /* && $HOME != *$'\n'* && $HOME != *$'\r'* ]] ||
    die "请使用有效的 HOME 和 XDG_DATA_HOME 绝对路径"
[[ ! -L $app && ( ! -e $app || -f "$app/.zpurge-install" ) ]] ||
    die "安装目录已被占用：$app"

owned_link() {
    [[ -L $1 && $(readlink -- "$1") == "$app/${1##*/}" ]]
}

case "${1:-}" in
    --uninstall)
        for path in "$bin" "$desktop" "$icon"; do
            if owned_link "$path"; then rm -- "$path"; fi
        done
        if [[ -d $app ]]; then
            rm -f -- "$app"/{zpurge,zpurge.desktop,zpurge.png,LICENSE-LUCIDE,install.sh,.zpurge-install}
            rmdir --ignore-fail-on-non-empty -- "$app"
        fi
        echo "已卸载 Zpurge，用户配置已保留。"
        exit 0 ;;
    "") ;;
    *) die "用法：bash install.sh [--uninstall]" ;;
esac

cd -- "$(dirname -- "$0")"
./zpurge --version || die "无法运行，请检查处理器架构、glibc 和桌面依赖"
for path in "$bin" "$desktop" "$icon"; do
    if [[ -e $path || -L $path ]]; then
        owned_link "$path" || die "拒绝覆盖已有文件：$path"
    fi
done

mkdir -p -- "$app" "${bin%/*}" "${desktop%/*}" "${icon%/*}"
touch "$app/.zpurge-install"
install -m755 zpurge install.sh "$app/"
install -m644 zpurge.png zpurge.desktop LICENSE-LUCIDE "$app/"
# GIO checks the first token before expanding %% in paths. Put env first.
# Escape Exec field codes, double-quoted arguments, then desktop-string escapes.
exe=$(printf '%s' "$app/zpurge" | sed 's/%/%%/g; s/["\\$\x60]/\\&/g; s/\\/\\\\/g')
while IFS= read -r line; do
    if [[ $line == Exec=* ]]; then line="Exec=/usr/bin/env \"$exe\""; fi
    printf '%s\n' "$line"
done <zpurge.desktop >"$app/zpurge.desktop"
for path in "$bin" "$desktop" "$icon"; do
    if ! owned_link "$path"; then ln -s -- "$app/${path##*/}" "$path"; fi
done
echo "已安装，可在应用菜单中打开 Zpurge，或运行 $bin"
