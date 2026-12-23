# Store

The app store of Nodalix OS ("Tienda"), in Rust with
[Nodalia UI](https://github.com/getnodalia/nodalia-ui). It talks to NXPM, which does every
install, removal and update.

## What is in it

| Source | What | How it is installed |
| --- | --- | --- |
| Nodalia | The whole suite | AppImage from each app's releases, checked against its SHA-256 (NXPM) |
| Makers' packages | Official packages that are not on Flathub: Claude, ChatGPT, VS Code | The maker's signed apt repository, into the user's home (NXPM `vendor`) |
| AppImage and binaries | Obsidian, Telegram, Zed, Godot, Heroic and more, from their makers' releases | AppImage or archive into `~/Applications`, with the app's own icon (NXPM `release`); no root |
| Your own file | An AppImage or Debian package you downloaded | Added from the Store with its icon (NXPM `Import`) |
| Terminal | What is usually installed by typing: Claude Code, Codex, Git, Node, Docker, Ollama… | Claude Code as above; the rest from the official repositories with a full upgrade (NXPM `tool`) |
| Flathub | Everything on it | Flatpak, in the user's installation (NXPM) |
| Web | Sites as apps: WhatsApp, Notion, any address | Brújula's web apps |

Discover opens on one app of the suite, in that app's own Nodalia accent, with the whole suite on a
shelf under it; choosing an icon puts that app up front. Lists are plain rows, not cards, and a
terminal program shows its command where an icon would be.

One search covers all of them. One Updates page applies app updates one after another, updates
official packages together (`UpgradeSystem`) and runs Brújula's own updater.

Flathub is not configured on Nodalix by default: the Store offers to add it for the person's
account only. Its catalogue is the AppStream file flatpak downloads, read on a thread of its own.

## Not yet

It runs next to the current Store (`os.nodalix.Store`, a Bazaar fork) under the id
`os.nodalix.Tienda`, and is not packaged: it takes the current Store's place once it does all
that one does. Missing for that: reviews and ratings, donation links, permissions of a Flatpak,
its own icon, and packaging.

`cargo test -p tienda-core -p nodalix-store-app` drives the window without a display, NXPM or a
network.

| Crate | What it is |
| --- | --- |
| `tienda-core` | Apps of every source in one shape, Flathub's catalogue, search, web apps |
| `tienda` | The window, NXPM over D-Bus and the thread that does the slow work |

The icons in `data/icons/` are the suite's own, resized from the Nodalia website. Those of other
makers' apps are in `nxpm/share/app-icons/`, taken from each app's own package.
