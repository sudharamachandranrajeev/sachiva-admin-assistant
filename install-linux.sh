#!/usr/bin/env bash
# Installs or updates Sachiva on Arch Linux and Omarchy from the newest release's pacman package:
#   curl -fsSL https://raw.githubusercontent.com/sudharamachandranrajeev/sachiva-admin-assistant/main/install-linux.sh | bash
#
# Downloads sachiva-<version>-1-x86_64.pkg.tar.zst, checks it against the release's
# SHA256SUMS.txt, then runs `sudo pacman -U` (asks for your password).
# Run it again to update. Your data is never touched.
# Option: --uninstall (runs `sudo pacman -R sachiva`; your data stays).
set -euo pipefail

repo=sudharamachandranrajeev/sachiva-admin-assistant
say() { printf '\033[1m==>\033[0m %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

sudo=; ((EUID == 0)) || sudo=sudo
if [[ ${1:-} == --uninstall ]]; then
  $sudo pacman -R sachiva
  exit 0
fi
[[ -z ${1:-} ]] || die "unknown option $1 (use --uninstall)"
command -v pacman >/dev/null || die "this installer is for Arch Linux and Omarchy; use the AppImage from the releases page"
[[ $(uname -m) == x86_64 ]] || die "only x86_64 builds are published"
for tool in curl sha256sum; do
  command -v "$tool" >/dev/null || die "$tool is needed; install it and run this again"
done

say "Finding the newest Sachiva"
api=$(curl -fsSL "https://api.github.com/repos/$repo/releases?per_page=20")
pkg=$(grep -o "https://[^\"]*/releases/download/v[^\"]*/sachiva-[^\"/]*-x86_64\.pkg\.tar\.zst" <<<"$api" | head -n1)
[[ -n $pkg ]] || die "no Arch package found on the releases page"
file=${pkg##*/}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
say "Downloading $file"
curl -fL --progress-bar -o "$tmp/$file" "$pkg"
curl -fsSL -o "$tmp/SHA256SUMS.txt" "${pkg%/*}/SHA256SUMS.txt"
(cd "$tmp" && grep " \*\?$file\$" SHA256SUMS.txt | sha256sum -c --quiet -) ||
  die "the download is damaged (checksum does not match); run this again"

say "Installing with pacman"
$sudo pacman -U --noconfirm "$tmp/$file"
say "Done. Open Sachiva from your app menu (on Omarchy: Super + Space, then type its name)."
