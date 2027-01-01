# Brújula: independent, signed browser updates

Brújula is included by default in Nodalix OS, but its version **does not follow
the Nodalix OS VERSION**. The upstream browser can publish security releases
between OS releases.

## Distribution policy

- The installed application is the native `nodalix-brujula` pacman package.
  The signed OS manifest and the ISO explicitly include it as a required
  component. The release identity package lists it as an optional dependency
  so older updaters can retain an independently upgraded browser instead of
  trying to fetch it from the Arch sync repositories. Never remove it to
  install a second copy, and never use `pacman -Rdd` to bypass dependencies.
- The package compiles the exact **Git commit** of a stable
  `getnodalia/brujula` release. The Git object id secures the VCS checkout;
  a moving tag or branch must not be used. The resulting binary package and
  pacman repository are signed with the Nodalix repository key.
- The browser uses the **system WebKitGTK package** and system GTK libraries;
  critical WebKit patches must arrive through normal package updates. An
  AppImage may be appropriate on other distros but is not how Nodalix's
  system-managed browser should be upgraded.
- An in-browser update notice for a managed installation must lead to the
  package manager, **not** download and overwrite a root-owned binary.
- NXPM's Nodalia AppImage catalogue hides Brújula if the native package is
  installed, and refuses a duplicate install/update. It still permits removing
  a pre-existing NXPM AppImage.

## Version flow — browser-only CI

No Nodalix pull request, release or ISO is involved:

1. A version bump merged in `getnodalia/brujula` publishes its GitHub release.
2. `sync-brujula.yml` (every 3 hours, and after a full repository publication)
   compares that release with the version in the signed `[nodalix]` database.
   If the repository is behind, it starts `brujula-package.yml` on `main`.
3. `brujula-package.yml` pins the exact commit of the release tag in its
   workspace, compiles **only** `nodalix-brujula` in an unprivileged `makepkg`
   process in a disposable Arch container (no signing key), and requires the
   glibc it was built with.
4. The signing job, on `main` and in the protected `nodalix-repo-signing`
   environment, downloads the **currently published** repository, verifies the
   signed database and every package's signature and SHA-256, replaces only
   `nodalix-brujula`, refuses downgrades, and deploys to Pages.

The review of what goes into Brújula happens in its own repository. A pull
request here that changes the PKGBUILD still builds exactly what it pins.
The committed pin is the version that a Nodalix release and its ISO carry; bump
it when preparing a release (`python3 tools/sync-brujula-release.py`).

## How installed systems get it

`nodalix-update-independent.timer` (on by default: 10 minutes after boot, then
every 6 hours) runs `independent_apps.py` as root. It reads the signed database
directly, so `pacman.conf` needs no `[nodalix]` entry and an outage of the site
never blocks `pacman -Syu`. It installs `nodalix-brujula` with `pacman -U` only
when:

- the database and the package carry a valid signature of the Nodalix key
  (`/usr/share/pacman/keyrings/nodalix.gpg`), and the SHA-256 matches;
- the version is newer than the installed one;
- no already installed dependency would have to be upgraded (that would be a
  partial upgrade): it waits for the next system update instead.

A later Nodalix release never downgrades a newer Brújula. To turn it off:
`sudo systemctl mask --now nodalix-update-independent.timer`.

**Tradeoff:** GitHub Pages replaces the complete site on each deployment. The
independent pipeline therefore downloads and verifies the existing package set
(about 700 MB currently) and re-uploads it intact alongside the new browser.
It avoids building the OS, but not the network bandwidth of Pages publication.
If the published repository is unavailable, unsigned, incomplete or over the
size budget, the deployment fails closed without touching the live site.

To publish by hand: **Actions → Build and publish Brújula independently → Run
workflow → main**.

## Check or recover a Nodalix computer (fish)

```fish
pacman -Q nodalix-brujula
python /usr/lib/nodalix-updater/independent_apps.py check
sudo systemctl start nodalix-update-independent.service
journalctl -u nodalix-update-independent.service -n 30
```

Errors such as `unknown CachyOS key` / `invalid database (PGP signature)`
must be diagnosed and resolved first; **do not** set `SigLevel = Never`,
delete keyrings or use `--overwrite '*'` as a workaround.

If you have a *separate, older* NXPM AppImage, remove that duplicate from the
Applications library after checking which launcher it uses. Do not delete
Brújula's user profile, history or passwords.

## Release checklist

- [ ] Upstream stable tag points to the reviewed commit
- [ ] Unit tests and `cargo build --locked --release -p brujula` pass
- [ ] Pacman dependency resolution and `nodalix-release` remain intact
- [ ] Signed repository was published with the correct key fingerprint
- [ ] `nodalix-update-independent.service` upgrades from the previous package
      and the default browser desktop file still opens the new binary
- [ ] WebKitGTK receives security fixes from the system repositories
