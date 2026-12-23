# Weather

The forecast for Nodalix OS (`os.nodalix.Weather`, "Tiempo"), in Rust on GTK 4 with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design).

- Forecasts and sunrise times from [MET Norway](https://api.met.no) (CC BY 4.0, credited in the
  window). Coordinates are sent with four decimals.
- Place search from [Nominatim](https://nominatim.openstreetmap.org) (OpenStreetMap), only when
  you press Enter.
- "My location" asks GeoClue, and only once you use it.

## What it does today

Several places, the current weather, the next 24 hours, about ten days (press a day to see its
hours), when rain or snow starts or stops, how warm it feels, wind, humidity, pressure, UV,
sunrise and sunset, in each place's local time; °C or °F. Without a connection it shows the
last forecast and says so.

Not done yet: weather warnings, rain maps, notifications, the icon of its own.

## Where the services are

`~/.config/nodalix/services.ini` (or `/etc/nodalix/services.ini` for everyone) moves or switches
off any service, here and in Maps; see `crates/nodalix-online/src/services.rs`.

| Crate | What it is |
| --- | --- |
| `../crates/nodalix-online` | Cached, spaced requests, place search, location. Shared with Maps. |
| `crates/tiempo-core` | Reading forecasts, days in a time zone, units. |
| `crates/tiempo` | The GTK application. |

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
