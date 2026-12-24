# Nodalix cursor sources

The maintained artwork and cursor builder are centralized in
[Nodalix icon theme](https://github.com/getnodalia/nodalix-icon-theme/tree/main/cursors/nodalix).
Both Nodalix icon and cursor packages pin the same repository revision and
verify the source archive SHA-256.

The default Nodalix cursor theme is original artwork of Nodalia, under the
icon theme repository's licence (GPL-3.0). It replaces Capitaine Cursors, which
earlier versions of the package shipped.

The package builds from the SVGs, hotspots and animation timings written by
`draw.py`. The scalable format is used by GNOME Shell 51 and the Xcursor format
includes an exact 30 px rendition for applications using raster cursors. The
stable Nodalix theme identifier preserves the existing default selection on
upgrades.

## Layout in Nodalix OS

The package keeps a signed payload in `/usr/share/nodalix/cursor-theme/Nodalix`.
Its installation script materializes a regular `/usr/share/icons/Nodalix`
directory, using hard links when the filesystem allows them. An unowned legacy
directory is backed up and directories owned by other packages are preserved.

Arch owns `/usr/share/icons/default/index.theme`. Nodalix supplies its own
default index through the Xcursor search path. At login, a user with Nodalix
selected receives a local named theme and a raster default in the XDG icon
directory. Byte-identical copies are adopted. Subsequent updates replace copies
only if they still match the recorded packaged files. Other per-user themes
and choices remain available.
