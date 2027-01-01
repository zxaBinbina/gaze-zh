# SPDX-FileCopyrightText: 2026 Gundu Labs
# SPDX-License-Identifier: GPL-3.0-or-later
"""Exercise migration hooks around the legacy RPM erase hooks without system changes."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


class PackageMigration(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='gaze-migration-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.state = self.root / 'etc/gaze'
        self.state.mkdir(parents=True)
        self.bin = self.root / 'bin'
        self.bin.mkdir()
        self.calls = self.root / 'calls'
        for name, body in {
            'rpm': 'exit "${LEGACY_INSTALLED:-0}"',
            'dconf': 'printf "%s\\n" "$*" >> "$MIGRATION_CALLS"',
            'gaze-kde-pam': 'printf "%s:%s:%s\\n" "$*" "$(test -f "$MIGRATION_STATE/lock-disabled" && echo off || echo on)" "$(test -f "$MIGRATION_STATE/login-enabled" && echo login || echo no-login)" >> "$MIGRATION_CALLS"',
        }.items():
            script = self.bin / name
            script.write_text('#!/bin/sh\n' + body + '\n')
            script.chmod(0o755)

    def run_hook(self, name, **extra):
        source = (ROOT / 'packaging/scriptlets' / name).read_text()
        for original, replacement in {
            '/run/gaze-zh-': str(self.root / 'gaze-zh-'),
            '/etc/gaze': str(self.state),
            '/etc/dconf': str(self.root / 'etc/dconf'),
            '/usr/bin/gaze-kde-pam': str(self.bin / 'gaze-kde-pam'),
        }.items():
            source = source.replace(original, replacement)
        result = subprocess.run(['sh', '-c', source], capture_output=True, text=True,
                                env={**os.environ, 'PATH': str(self.bin) + ':/usr/bin:/bin',
                                     'MIGRATION_CALLS': str(self.calls),
                                     'MIGRATION_STATE': str(self.state), **extra})
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_kde_preserves_all_lock_and_login_choices_after_legacy_erase(self):
        for lock_off in [False, True]:
            for login in [False, True]:
                with self.subTest(lock_off=lock_off, login=login):
                    for name, present in [('lock-disabled', lock_off), ('login-enabled', login)]:
                        path = self.state / name
                        path.unlink(missing_ok=True)
                        if present:
                            path.touch()
                    self.calls.unlink(missing_ok=True)
                    self.run_hook('pretrans-zh-kde.sh')
                    # Legacy prerm disables lock/login, then postrm deletes both flags.
                    for name in ['lock-disabled', 'login-enabled']:
                        (self.state / name).unlink(missing_ok=True)
                    self.run_hook('posttrans-zh-kde.sh')
                    self.assertEqual((self.state / 'lock-disabled').exists(), lock_off)
                    self.assertEqual((self.state / 'login-enabled').exists(), login)
                    suffix = f'{"off" if lock_off else "on"}:{"login" if login else "no-login"}'
                    expected = ['enable:' + suffix]
                    if login:
                        expected.append('enable-login:' + suffix)
                    self.assertEqual(self.calls.read_text().splitlines(), expected)
                    self.assertFalse((self.root / 'gaze-zh-kde-migration').exists())

    def test_fresh_kde_install_does_not_restore_stale_preferences(self):
        self.run_hook('pretrans-zh-kde.sh', LEGACY_INSTALLED='1')
        self.run_hook('posttrans-zh-kde.sh')
        self.assertFalse(self.calls.exists())

    def test_gnome_restores_only_legacy_overrides_after_erase(self):
        overrides = self.root / 'etc/dconf/db/gdm.d'
        overrides.mkdir(parents=True)
        original = overrides / '99-gaze-login'
        original.write_text('enable-face-authentication=false\n')
        original.chmod(0o640)
        self.run_hook('pretrans-zh-gnome.sh')
        original.unlink()
        (overrides / '00-gaze-defaults').write_text('new package defaults\n')
        self.run_hook('posttrans-zh-gnome.sh')
        self.assertEqual(original.read_text(), 'enable-face-authentication=false\n')
        self.assertEqual(original.stat().st_mode & 0o777, 0o640)
        self.assertEqual((overrides / '00-gaze-defaults').read_text(), 'new package defaults\n')
        self.assertEqual(self.calls.read_text().splitlines(), [f'compile {overrides.with_name("gdm")} {overrides}'])
        self.assertFalse((self.root / 'gaze-zh-gnome-migration').exists())


if __name__ == '__main__':
    unittest.main()
