#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
# Snapshot preferences before RPM removes the differently named legacy package.
set -eu
rpm -q gaze-kde >/dev/null 2>&1 || exit 0
umask 077
migration=/run/gaze-zh-kde-migration
mkdir -p "$migration"
for flag in lock-disabled login-enabled; do
    rm -f "$migration/$flag"
    if [ -f "/etc/gaze/$flag" ]; then
        cp -p "/etc/gaze/$flag" "$migration/$flag"
    fi
done
: > "$migration/pending"
