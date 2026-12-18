#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
# The old package's erase hooks run after the new package's postinstall hook.
set -eu
migration=/run/gaze-zh-kde-migration
[ -f "$migration/pending" ] || exit 0
mkdir -p /etc/gaze
for flag in lock-disabled login-enabled; do
    if [ -f "$migration/$flag" ]; then
        cp -p "$migration/$flag" "/etc/gaze/$flag"
    else
        rm -f "/etc/gaze/$flag"
    fi
done
/usr/bin/gaze-kde-pam enable
if [ -f "$migration/login-enabled" ]; then
    /usr/bin/gaze-kde-pam enable-login
fi
rm -f "$migration/lock-disabled" "$migration/login-enabled" "$migration/pending"
rmdir "$migration"
