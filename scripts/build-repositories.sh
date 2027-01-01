#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
# Run after bundle-release.py has verified the complete release matrix.
set -euo pipefail
export LC_ALL=C
packages=$(realpath "${1:?package artifact directory required}")
site=${2:?new output directory required}
key=42EBFFF86B0D0E51E3B8F1D1703B1A76B7B92FD5
mkdir "$site"
site=$(realpath "$site")
gpg --batch --armor --export "$key" >"$site/gaze-zh.asc"
test -s "$site/gaze-zh.asc"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gpg --batch --export "$key" >"$work/key.gpg"
rpmkeys --dbpath "$work/rpmdb" --import "$site/gaze-zh.asc"

# Keep distributions separate even when the package filenames are identical.
jq -r '.[] | select(.distro == "fedora" or .distro == "ubuntu") |
    [.id, .distro, (.deb_suite | if . == "" then "-" else . end), .arch, .label] | @tsv' \
    packaging/release-targets.json >"$work/targets"
while read -r id distro suite arch label; do
    src="$packages/gaze-$id-packages"
    if [[ $distro == ubuntu ]]; then
        case $arch in
            x86_64) debarch=amd64 ;;
            aarch64) debarch=arm64 ;;
            *) exit 1 ;;
        esac
        (
            mkdir -p "$site/apt"
            cd "$site/apt"
            pool=pool/$suite/main/$debarch
            index=dists/$suite/main/binary-$debarch
            mkdir -p "$pool" "$index"
            cp "$src"/*_"$debarch".deb "$pool/"
            apt-ftparchive packages "$pool" >"$index/Packages"
            [[ $(grep -c "^Architecture: $debarch$" "$index/Packages") == 7 ]]
            gzip -nk "$index/Packages"
        )
    elif [[ $distro == fedora ]]; then
        release=${label#fedora-}
        release=${release%%-*}
        dir="$site/rpm/fedora/$release/$arch"
        mkdir -p "$dir"
        cp "$src"/*."$arch".rpm "$dir/"
        rpms=("$dir"/*.rpm)
        [[ ${#rpms[@]} == 7 ]]
        rpmsign --define "_gpg_name $key" --define "__gpg /usr/bin/gpg" --addsign "${rpms[@]}"
        for package in "${rpms[@]}"; do
            rpmkeys --dbpath "$work/rpmdb" --checksig "$package" | grep -q 'signatures OK'
        done
        createrepo_c "$dir"
        metadata="$dir/repodata/repomd.xml"
        gpg --batch -u "$key" --armor --detach-sign "$metadata"
        gpgv --keyring "$work/key.gpg" "$metadata.asc" "$metadata"
    fi
done <"$work/targets"

for dist in "$site"/apt/dists/*; do
    suite=$(basename "$dist")
    for arch in amd64 arm64; do test -s "$dist/main/binary-$arch/Packages.gz"; done
    apt-ftparchive -o APT::FTPArchive::Release::Origin=gaze-zh \
        -o APT::FTPArchive::Release::Suite="$suite" -o APT::FTPArchive::Release::Codename="$suite" \
        -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
        -o APT::FTPArchive::Release::Components=main release "$dist" >"$work/Release"
    mv "$work/Release" "$dist/Release"
    gpg --batch -u "$key" --clearsign -o "$dist/InRelease" "$dist/Release"
    gpg --batch -u "$key" --armor --detach-sign -o "$dist/Release.gpg" "$dist/Release"
    gpgv --keyring "$work/key.gpg" "$dist/InRelease"
done
for version in 44 45; do
    for arch in x86_64 aarch64; do
        test -s "$site/rpm/fedora/$version/$arch/repodata/repomd.xml.asc"
    done
done
cp packaging/repositories/* "$site/"
for source in "$site"/gaze-zh.{sources,repo}; do
    gpg --batch -u "$key" --armor --detach-sign "$source"
done
