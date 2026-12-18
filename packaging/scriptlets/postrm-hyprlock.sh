#!/bin/sh
# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later

set -e

case "${1:-}" in
1 | 2 | upgrade | failed-upgrade | abort-upgrade | abort-install) exit 0 ;;
esac

cat <<'EOF'

Gaze 的 hyprlock PAM 服务已移除。
如果 hyprlock.conf 仍引用 module = hyprlock-gaze，hyprlock 将回退到默认 PAM 服务。
请更新 hyprlock.conf，移除此引用。
EOF
