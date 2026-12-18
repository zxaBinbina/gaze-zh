#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
rpm -q gaze-gnome-extension >/dev/null 2>&1 || exit 0
umask 077
migration=/run/gaze-zh-gnome-migration
mkdir -p "$migration"
rm -f "$migration"/99-gaze*
for override in /etc/dconf/db/gdm.d/99-gaze*; do
    [ -f "$override" ] || continue
    cp -p "$override" "$migration/"
done
: > "$migration/pending"
