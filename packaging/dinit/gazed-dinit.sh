#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later

set -eu

# dinit has no RestartPreventExitStatus: 78 (gaze_core::cpu::EXIT_UNSUPPORTED_CPU) and 77
# (config, TPM key or templates need repair) would only repeat, so end them as a clean stop instead.
# dinit signals the whole process group; outlive gazed so its exit status still gets mapped.
trap : HUP INT TERM
status=0
XDG_CACHE_HOME=/var/cache/gaze /usr/bin/gazed "$@" || status=$?
case $status in
77 | 78)
	echo "gazed 退出状态为 $status；修正原因前 dinit 不会重新启动它" >&2
	exit 0
	;;
esac
exit "$status"
