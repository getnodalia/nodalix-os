#!/usr/bin/env bash
# Real package transaction in a disposable container, no host services touched.
set -euo pipefail
[[ ${NODALIX_CI_CONTAINER:-} == 1 ]] || { echo 'Disposable CI container required'; exit 1; }
mkdir -p dist/migration-evidence dist/baseline-024
pacman -Syu --noconfirm
# The Arch container has public keys but may lack pacman's local signing key.
pacman-key --init
pacman -S --needed --noconfirm python libarchive curl diffutils glibc-locales git glib2-devel
python - <<'PY'
import hashlib,json,subprocess
from pathlib import Path
root=Path('/src/dist/baseline-024')
base='https://github.com/getnodalia/nodalix-os/releases/download/0.2.4/'
curl=['curl','--fail','--location','--retry','4','--retry-delay','1',
      '--retry-connrefused','--connect-timeout','20','--max-time','180',
      '--silent','--show-error','--user-agent','Nodalix-upgrade-tests']
data=json.loads(subprocess.check_output([*curl,'--url',base+'nodalix-manifest.json']))
for c in data['components']:
    name=c['asset']
    if Path(name).name != name or '\\' in name:
        raise ValueError('Unsafe asset filename')
    p=root/name
    if not p.exists():
        temporary=p.with_suffix(p.suffix+'.part')
        try:
            subprocess.run([*curl,'--output',str(temporary),'--url',base+name],check=True)
            with temporary.open('rb') as stream:
                assert hashlib.file_digest(stream,'sha256').hexdigest()==c['sha256'],p.name
            temporary.replace(p)
        finally:
            temporary.unlink(missing_ok=True)
    with p.open('rb') as stream:
        assert hashlib.file_digest(stream,'sha256').hexdigest()==c['sha256'],p.name
(root/'manifest.json').write_text(json.dumps(data,indent=2))
PY
# Resolve the original package dependencies in the clean Arch root, then install
# the unmodified official 0.2.4 packages with dependency checks and scriptlets.
python - <<'DEPS'
import subprocess,re
from pathlib import Path
rows=[subprocess.check_output(['bsdtar','-xOf',str(p),'.PKGINFO'],text=True) for p in Path('dist/baseline-024').glob('*.pkg.tar.zst')]
provided={line.split(' = ',1)[1].split('=')[0] for row in rows for line in row.splitlines() if line.startswith(('pkgname = ','provides = '))}
deps=sorted({line.split(' = ',1)[1] for row in rows for line in row.splitlines() if line.startswith('depend = ') and re.split('[<>=]',line.split(' = ',1)[1])[0] not in provided})
subprocess.run(['pacman','-S','--needed','--noconfirm',*deps,'xdg-desktop-portal-hyprland'],check=True)
DEPS
pacman -U --noconfirm dist/baseline-024/*.pkg.tar.zst
grep -qx 'VERSION_ID="0.2.4"' /etc/nodalix-release
# Include the unowned files copied by the actual 0.2.4 installer.
git config --global --add safe.directory /src
git archive 0.2.4 iso/overlay | tar -x --strip-components=2 -C /
id migration-test >/dev/null 2>&1 || useradd -m migration-test
mkdir -p /var/lib/AccountsService/users /home/migration-test/.config/hypr /home/migration-test/.config/localsend
# The minimal Arch container excludes locale sources. glibc-locales supplies
# compiled locales; validate the real locale instead of compiling absent sources.
python -c 'import locale; locale.setlocale(locale.LC_ALL, "es_ES.UTF-8")'
printf '[User]\nSession=hyprland\nLanguage=es_ES.UTF-8\n' > /var/lib/AccountsService/users/migration-test
printf 'personal Hyprland configuration\n' > /home/migration-test/.config/hypr/hyprland.conf
printf 'personal identity fixture\n' > /home/migration-test/.config/localsend/identity.pem
mkdir -p /home/migration-test/.local/state/nodalix
printf '{"wallpaper":{"path":"/usr/share/backgrounds/nodalix/animated/nodalix-aurora-forest-4k.mp4","type":"video"},"bar":{"clock":{"use24h":true}}}\n' > /home/migration-test/.local/state/nodalix/settings.json
printf '{"pinned":["org.gnome.Nautilus"]}\n' > /home/migration-test/.local/state/nodalix/pinned.json
chown -R migration-test:migration-test /home/migration-test
systemctl disable gdm.service >/dev/null 2>&1 || true
systemctl enable greetd.service
cp /etc/greetd/config.toml dist/migration-evidence/greetd.before
sha256sum /home/migration-test/.config/{hypr/hyprland.conf,localsend/identity.pem} > dist/migration-evidence/personal.before
python /src/updater/nodalix-migrate-gnome --assets /src/dist/packages 2>&1 | tee dist/migration-evidence/upgrade.log
version=$(tr -d '[:space:]' < /src/VERSION)
grep -qx "VERSION_ID=\"$version\"" /etc/nodalix-release
[[ $(cat /run/nodalix-updater/reboot-required) == "$version" ]]
[[ $(readlink /etc/systemd/system/display-manager.service) == /usr/lib/systemd/system/gdm.service ]]
pacman -Q nodalix-gnome nodalix-settings nodalix-ajustes nodalix-archivador nodalix-brujula nodalix-integrations nodalix-video-wallpapers nodalix-ofono
python /src/tools/ci-verify-install.py migrated
[[ $(readlink /usr/local/bin/nodalix-session) == /usr/lib/nodalix/nodalix-gnome-session ]]
cmp /var/lib/nodalix-updater/migrations/gnome-0.3.0/files/usr/share/wayland-sessions/nodalix.desktop <(git show 0.2.4:iso/overlay/usr/share/wayland-sessions/nodalix.desktop)
pacman -Qo /usr/lib/systemd/user/nodalix-icloud-drive.service | grep nodalix-integrations
cmp dist/migration-evidence/greetd.before /var/lib/nodalix-updater/migrations/gnome-0.3.0/files/etc/greetd/config.toml
sha256sum /var/lib/nodalix-updater/migrations/gnome-0.3.0/files/home/migration-test/.config/hypr/hyprland.conf > dist/migration-evidence/hyprland.backup
[[ $(cut -d' ' -f1 dist/migration-evidence/hyprland.backup) == $(head -1 dist/migration-evidence/personal.before | cut -d' ' -f1) ]]
tail -1 dist/migration-evidence/personal.before | sha256sum -c
nodalix-updater status --json > dist/migration-evidence/status.json
python - <<'PY'
import json
from pathlib import Path
state=json.loads(Path('/src/dist/migration-evidence/status.json').read_text())
assert state['state']=='completed' and state['reboot_mandatory']
assert 'Session = nodalix' in Path('/var/lib/AccountsService/users/migration-test').read_text()
assert Path('/etc/systemd/system/sockets.target.wants/cups.socket').exists()
assert len(list(Path('/usr/share/backgrounds/nodalix/Animados').glob('*.mp4')))==16
profile=json.loads(Path('/usr/share/nodalix/gnome-extensions.json').read_text())
for uuid in profile:assert Path('/usr/share/gnome-shell/extensions',uuid,'extension.js').is_file(),uuid
print('Migration from 0.2.4 verified; user files preserved; GDM and mandatory restart ready')
PY
if nodalix-updater update --assets /src/dist/packages --json > dist/migration-evidence/reboot-block.json; then
  echo 'Expected pending mandatory restart to block updates'; exit 1
fi
# Model next boot by removing only the /run marker; the persistent status must
# now report that the mandatory restart was fulfilled.
rm /run/nodalix-updater/reboot-required
nodalix-updater status --json | python -c 'import json,sys;assert not json.load(sys.stdin)["reboot_mandatory"]'

# A repeated system migration cannot add backups or alter completed state.
find /var/lib/nodalix-updater/migrations -type f -printf '%P\n' | sort > dist/migration-evidence/backups.before-repeat
nodalix-gnome-migrate --system
nodalix-gnome-migrate --system
find /var/lib/nodalix-updater/migrations -type f -printf '%P\n' | sort > dist/migration-evidence/backups.after-repeat
cmp dist/migration-evidence/backups.before-repeat dist/migration-evidence/backups.after-repeat
