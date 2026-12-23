#!/usr/bin/python3
"""Remove, once, the apps that a Nodalix app has taken over: the GNOME ones and Ghostty.

It runs at boot and not inside the update: the updater that installs this version is the previous
one, and a package scriptlet cannot call pacman while pacman is running.
"""
import os
from pathlib import Path
import subprocess
import sys

# Old package: the Nodalix package that replaces it.
# Removed in this order: the previewer (Space in the old file manager) goes before the viewer it uses.
# gnome-weather stays: GNOME Shell only shows the forecast in the clock menu when it is installed.
REPLACED = {
    'sushi': 'nodalix-vista',
    'gnome-calculator': 'nodalix-calculator',
    'gnome-calendar': 'nodalix-calendar',
    'gnome-console': 'nodalix-terminal',
    'gnome-maps': 'nodalix-maps',
    'gnome-text-editor': 'nodalix-editor',
    'ghostty': 'nodalix-terminal',
    'loupe': 'nodalix-vista',
    'papers': 'nodalix-vista',
    'showtime': 'nodalix-vista',
}
MARKER = 'var/lib/nodalix-updater/migrations/gnome-0.8.0/replaced-apps.done'


def retire(root=Path('/'), runner=subprocess.run):
    """Returns False when it could not look yet and should be tried at the next boot."""
    marker = root / MARKER
    if marker.exists():
        return True
    if (root / 'var/lib/pacman/db.lck').exists():
        return False
    installed = set(runner(['pacman', '-Qq'], capture_output=True, text=True, check=True).stdout.split())
    notes = []
    for old, new in REPLACED.items():
        if old not in installed or new not in installed:
            continue
        # Plain -R never cascades, and pacman refuses while something still needs the package.
        result = runner(['pacman', '-R', '--noconfirm', old], capture_output=True, text=True, check=False)
        reason = (result.stderr or result.stdout or '').strip().splitlines()
        notes.append(f'{old}: removed' if result.returncode == 0
                     else f'{old}: kept ({reason[-1] if reason else result.returncode})')
    marker.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    marker.write_text(''.join(note + '\n' for note in notes))
    for note in notes:
        print(note)
    return True


if __name__ == '__main__':
    if os.geteuid() != 0:
        sys.exit('Run as root')
    retire()
