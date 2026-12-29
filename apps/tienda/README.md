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

## Popular apps and their icons

`data/popular.json` names the best known apps of Flathub, with what they are in English and
Spanish. They are offered from the first moment, before Flathub's catalogue has ever been read
(installing one adds Flathub first), on the Popular page and at the top of their category. Once
the catalogue is there, its name, text and screenshots are used and the list only says the group.

An app's picture is the Nodalix icon theme's drawing of it, if it has one; otherwise its own,
from the Store, the catalogue or Flathub; otherwise a letter. Theme drawings with text in them
are not used, because no fonts are loaded to render them.

Flathub is not configured on Nodalix by default: the Store offers to add it for the person's
account only. Its catalogue is the AppStream file flatpak downloads, read on a thread of its own.

## Opening things

It is `os.nodalix.Store`, the default for `appstream:` and `flatpak+https:` links and for
`.flatpakref`, `.flatpak` and AppStream files, and it can open AppImages and Debian packages. A
file or link is always asked about first, naming the host it really comes from.

The overview's search offers apps that are not installed yet: `nodalix-store --search-provider`
answers it from a small index the Store writes each time it reads its catalogues.

A Flatpak's page lists what it may reach (`flatpak info --show-permissions`, or what its metadata
asks before it is installed) and where its developer takes donations.

## The previous Store

`nodalix-store` up to 0.7.0 was a fork of Bazaar. This one replaces it under the same package
name. Not carried over: background updating of Flatpaks (it was off by default; NXPM still says
when there are updates), Flatpak add-ons, clearing the data of removed apps, favourites with a
Flathub account, parental controls and download statistics.

`cargo test -p tienda-core -p nodalix-store-app` drives the window without a display, NXPM or a
network.

| Crate | What it is |
| --- | --- |
| `tienda-core` | Apps of every source in one shape, Flathub's catalogue, search, web apps |
| `tienda` | The window, the overview's search, NXPM over D-Bus and the thread that does the slow work |

The icons in `data/icons/` are the suite's own, resized from the Nodalia website. Those of other
makers' apps are in `nxpm/share/app-icons/`, taken from each app's own package.
