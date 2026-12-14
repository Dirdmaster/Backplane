#!/usr/bin/env python3
"""Update the shared Silk pin and both native Cargo lockfiles as one operation."""
import argparse
from pathlib import Path
import re
import subprocess
import sys

PIN = re.compile(r'^overprint-backplane\s*=\s*"=([^"\n]+)"\s*$', re.MULTILINE)
SEMVER = re.compile(r'(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?(?:\+[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?')


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version', nargs='?')
    parser.add_argument('--check', action='store_true', help='Check that hub and desktop use one Silk version')
    parser.add_argument('--offline', action='store_true')
    parser.add_argument('--config', type=Path, help='Optional Cargo configuration for local qualification')
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parent.parent)
    args = parser.parse_args(argv)
    root = args.root.resolve()
    manifests = [root / 'native/host/Cargo.toml', root / 'native/gpui/Cargo.toml']
    lockfiles = [path.with_name('Cargo.lock') for path in manifests]
    snapshots = {path: path.read_bytes() for path in manifests + lockfiles}
    versions = []
    for path in manifests:
        matches = PIN.findall(snapshots[path].decode())
        if len(matches) != 1:
            raise ValueError(f'{path.relative_to(root)} must declare exactly one shared Silk version pin')
        versions.append(matches[0])
    if len(set(versions)) != 1:
        raise ValueError('Hub and desktop Silk versions differ; resolve that conflict before bumping')
    if args.check:
        print(f'Silk {versions[0]}: hub and desktop pins agree')
        return
    if not args.version or not SEMVER.fullmatch(args.version):
        raise ValueError('Supply an exact semantic version, for example: scripts/bump-silk.py 0.1.1')
    try:
        for path in manifests:
            text = snapshots[path].decode()
            path.write_text(PIN.sub(lambda _: f'overprint-backplane = "={args.version}"', text))
        for path in manifests:
            command = ['cargo', 'update', '--manifest-path', str(path), '-p', 'overprint-backplane', '--precise', args.version]
            if args.offline:
                command.append('--offline')
            if args.config:
                command.extend(['--config', str(args.config.resolve())])
            subprocess.run(command, cwd=root, check=True)
    except BaseException:
        for path, payload in snapshots.items():
            path.write_bytes(payload)
        raise
    print(f'Updated Silk {versions[0]} to {args.version}; review the dependency pins and both Cargo.lock files.')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        print(f'Silk bump failed: {error}', file=sys.stderr)
        sys.exit(1)
