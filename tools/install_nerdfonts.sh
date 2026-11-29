#!/usr/bin/env bash
# Install official Nerd Fonts (both Mono and Normal variants) for zmd's UI review kit.
set -euo pipefail

VERSION="${NERDFONTS_VERSION:-v3.5.1}"
LXGW_URL="${LXGW_FONT_URL:-https://github.com/lxgw/LxgwNeoXiZhi-Screen/releases/download/26.11.11/LXGWNeoZhiSongScreen.ttf}"
if [[ -n "${ZMD_FONT_DIR:-}" ]]; then
    DEST="${ZMD_FONT_DIR}"
elif [[ "$(uname -s)" == "Darwin" ]]; then
    DEST="${HOME}/Library/Fonts"
else
    DEST="${XDG_DATA_HOME:-$HOME/.local/share}/fonts/NerdFonts"
fi
BASE_URL="https://github.com/ryanoasis/nerd-fonts/releases/download/${VERSION}"
FORCE=0

for arg in "$@"; do
    case "$arg" in
        --force|-f) FORCE=1 ;;
        --help|-h)
            echo "Usage: $0 [--force]"
            echo "Installs JetBrainsMono Nerd Font (Mono + Normal), Symbols Nerd Font (Mono + Normal)"
            echo "(${VERSION}), and LXGW Neo ZhiSong Screen CJK fallback into ${DEST}."
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

REQUIRED=(
    "JetBrainsMonoNerdFontMono-Regular.ttf"
    "JetBrainsMonoNerdFontMono-Bold.ttf"
    "JetBrainsMonoNerdFontMono-Italic.ttf"
    "JetBrainsMonoNerdFontMono-BoldItalic.ttf"
    "JetBrainsMonoNerdFont-Regular.ttf"
    "JetBrainsMonoNerdFont-Bold.ttf"
    "JetBrainsMonoNerdFont-Italic.ttf"
    "JetBrainsMonoNerdFont-BoldItalic.ttf"
    "SymbolsNerdFontMono-Regular.ttf"
    "SymbolsNerdFont-Regular.ttf"
    "LXGWNeoZhiSongScreen.ttf"
)

all_present=1
for f in "${REQUIRED[@]}"; do
    if [[ ! -f "${DEST}/${f}" ]]; then
        all_present=0
        break
    fi
done

if [[ "$FORCE" -eq 0 && "$all_present" -eq 1 ]]; then
    echo "Nerd Fonts (Mono + Normal) and LXGW Neo ZhiSong Screen already installed in ${DEST}."
else
    mkdir -p "${DEST}"
    TMPDIR="$(mktemp -d)"
    trap 'rm -rf "${TMPDIR}"' EXIT

    echo "Downloading JetBrainsMono.tar.xz (${VERSION})..."
    curl -fsSL -o "${TMPDIR}/JetBrainsMono.tar.xz" "${BASE_URL}/JetBrainsMono.tar.xz"
    tar -xf "${TMPDIR}/JetBrainsMono.tar.xz" -C "${TMPDIR}" \
        JetBrainsMonoNerdFontMono-Regular.ttf \
        JetBrainsMonoNerdFontMono-Bold.ttf \
        JetBrainsMonoNerdFontMono-Italic.ttf \
        JetBrainsMonoNerdFontMono-BoldItalic.ttf \
        JetBrainsMonoNerdFont-Regular.ttf \
        JetBrainsMonoNerdFont-Bold.ttf \
        JetBrainsMonoNerdFont-Italic.ttf \
        JetBrainsMonoNerdFont-BoldItalic.ttf

    echo "Downloading NerdFontsSymbolsOnly.tar.xz (${VERSION})..."
    curl -fsSL -o "${TMPDIR}/NerdFontsSymbolsOnly.tar.xz" "${BASE_URL}/NerdFontsSymbolsOnly.tar.xz"
    tar -xf "${TMPDIR}/NerdFontsSymbolsOnly.tar.xz" -C "${TMPDIR}" \
        SymbolsNerdFontMono-Regular.ttf \
        SymbolsNerdFont-Regular.ttf

    echo "Downloading LXGWNeoZhiSongScreen.ttf..."
    curl -fsSL -o "${TMPDIR}/LXGWNeoZhiSongScreen.ttf" "${LXGW_URL}"

    for f in "${REQUIRED[@]}"; do
        install -m 0644 "${TMPDIR}/${f}" "${DEST}/${f}"
    done

    if command -v fc-cache >/dev/null 2>&1; then
        echo "Refreshing fontconfig cache..."
        fc-cache -f "${DEST}"
    fi
    echo "Installed ${#REQUIRED[@]} font files into ${DEST}."
fi

if command -v fc-match >/dev/null 2>&1; then
    for family in \
        "JetBrainsMono Nerd Font Mono" \
        "JetBrainsMono Nerd Font" \
        "Symbols Nerd Font Mono" \
        "Symbols Nerd Font" \
        "LXGW Neo ZhiSong Screen"; do
        printf "  %-32s -> %s\n" "${family}" "$(fc-match -f '%{family} [%{file}]' "${family}")"
    done
fi
