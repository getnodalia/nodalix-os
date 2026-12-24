# Maps

Maps for Nodalix OS (`os.nodalix.Maps`, "Mapas"), in Rust on
[Nodalia UI](https://github.com/getnodalia/nodalia-ui) with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design). The map is drawn by the
app itself (`map.rs`): it is dragged, zoomed around the pointer and flies to places.

- Map tiles from `tile.openstreetmap.org`, search from Nominatim and routes from the OSRM servers
  [FOSSGIS](https://routing.openstreetmap.de) runs. All are free services with usage policies: the
  app identifies itself, credits them, searches only on Enter and spaces its requests. They suit
  personal use; an OS with many users should arrange its own tile server.
- `services.ini` moves or switches off any of them (see `tiempo/README.md`).

## What it does today

Search, a right click (or long press) to see what is at a point, saved and recent places,
directions by car, bike or on foot with step by step instructions that can be copied or printed
(Ctrl+P), "my location" through GeoClue, and `geo:` links.

Not done yet: offline maps, turn by turn navigation, public transport, the icon of its own.

| Crate | What it is |
| --- | --- |
| `crates/mapas-core` | Routes, `geo:` links, distances, instructions and tile maths. No UI. |
| `crates/mapas` | The application. |

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
