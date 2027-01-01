#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
migration=/run/gaze-zh-gnome-migration
[ -f "$migration/pending" ] || exit 0
mkdir -p /etc/dconf/db/gdm.d
for override in "$migration"/99-gaze*; do
    [ -f "$override" ] || continue
    cp -p "$override" /etc/dconf/db/gdm.d/
    rm -f "$override"
done
if command -v dconf >/dev/null 2>&1; then
    dconf compile /etc/dconf/db/gdm /etc/dconf/db/gdm.d
fi
rm -f "$migration/pending"
rmdir "$migration"
