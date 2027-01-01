#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
# Add only the Chinese repository. Leave package selection and PAM to the user.
set -eu
base=https://zxabinbina.github.io/gaze-zh
key=42EBFFF86B0D0E51E3B8F1D1703B1A76B7B92FD5
# shellcheck disable=SC1091
. /etc/os-release
case "$ID:${VERSION_ID:-}:$(uname -m)" in
    ubuntu:24.04:x86_64|ubuntu:24.04:aarch64|linuxmint:22*:x86_64)
        keydir=/etc/apt/keyrings
        conf=/etc/apt/sources.list.d/gaze-zh.sources
        ;;
    fedora:4[45]:x86_64|fedora:4[45]:aarch64)
        keydir=/etc/pki/rpm-gpg
        conf=/etc/yum.repos.d/gaze-zh.repo
        ;;
    *)
        echo '此软件源仅支持 Ubuntu 24.04、Linux Mint 22 和 Fedora 44/45 的对应架构。' >&2
        exit 1
        ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL "$base/gaze-zh.asc" -o "$tmp/key.asc"
curl -fsSL "$base/${conf##*/}" -o "$tmp/source"
curl -fsSL "$base/${conf##*/}.asc" -o "$tmp/source.asc"
# Export only the pinned key, even if the downloaded file contains other keys.
GNUPGHOME="$tmp" gpg --batch --import "$tmp/key.asc"
GNUPGHOME="$tmp" gpg --batch --armor --export "$key" >"$tmp/verified.asc"
if [ ! -s "$tmp/verified.asc" ]; then
    echo '软件源签名密钥指纹不匹配，已停止配置。' >&2
    exit 1
fi
gpg --batch --dearmor -o "$tmp/key.gpg" "$tmp/verified.asc"
gpgv --keyring "$tmp/key.gpg" "$tmp/source.asc" "$tmp/source"
as_root() {
    if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi
}
as_root install -D -m 0644 "$tmp/verified.asc" "$keydir/gaze-zh.asc"
as_root install -D -m 0644 "$tmp/source" "$conf"
printf '已添加 Gaze 中文版软件源：%s\n' "$conf"
