"""Exercise the public bump command's consistency and rollback behavior."""
from pathlib import Path
import os
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[2] / 'scripts/bump-silk.py'


class BumpSilk(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.files = {}
        for name in ['host', 'gpui']:
            folder = self.root / 'native' / name
            folder.mkdir(parents=True)
            manifest = folder / 'Cargo.toml'
            manifest.write_text('[dependencies]\noverprint-backplane = "=0.1.0"\n')
            lock = folder / 'Cargo.lock'
            lock.write_text(f'original {name} lock\n')
            self.files[manifest] = manifest.read_bytes()
            self.files[lock] = lock.read_bytes()

    def call(self, *args, env=None):
        return subprocess.run(['python3', str(SCRIPT), '--root', str(self.root), *args], capture_output=True, text=True, env=env)

    def test_inconsistent_pins_are_refused_before_mutation(self):
        (self.root / 'native/gpui/Cargo.toml').write_text('[dependencies]\noverprint-backplane = "=0.2.0"\n')
        before = {path: path.read_bytes() for path in self.files}
        result = self.call('0.3.0')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('versions differ', result.stderr)
        self.assertEqual({path: path.read_bytes() for path in self.files}, before)

    def test_second_resolver_failure_restores_both_manifests_and_locks(self):
        tools = self.root / 'tools'
        tools.mkdir()
        cargo = tools / 'cargo'
        cargo.write_text('''#!/usr/bin/env python3
import sys
from pathlib import Path
manifest=Path(sys.argv[sys.argv.index('--manifest-path')+1])
manifest.with_name('Cargo.lock').write_text('resolver changed this lock')
sys.exit(1 if manifest.parent.name=='gpui' else 0)
''')
        cargo.chmod(0o755)
        env = {**os.environ, 'PATH': str(tools) + os.pathsep + os.environ['PATH']}
        result = self.call('0.1.1', env=env)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual({path: path.read_bytes() for path in self.files}, self.files)

    def test_check_reports_consistent_pins_without_running_cargo(self):
        result = self.call('--check')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('Silk 0.1.0', result.stdout)
        self.assertEqual({path: path.read_bytes() for path in self.files}, self.files)


if __name__ == '__main__':
    unittest.main()
