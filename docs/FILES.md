# Files

Rhumb keeps three files of yours and a cache. Their formats are fixed from version 1.0.0 on:
every 1.x version reads the files of every earlier version, and changes that older versions
cannot read wait for 2.0.0 or raise the number of the format, as described below.

| File | Linux | macOS | Windows |
|---|---|---|---|
| `settings.toml` | `~/.config/rhumb` | `~/Library/Application Support/io.github.gloomyrebel.Rhumb` | `%APPDATA%\gloomyrebel\Rhumb\config` |
| `library.sqlite3`, `offline.sqlite3` | `~/.local/share/rhumb` | the same folder | `%APPDATA%\gloomyrebel\Rhumb\data` |
| Cache | `~/.cache/rhumb` | `~/Library/Caches/io.github.gloomyrebel.Rhumb` | `%LOCALAPPDATA%\gloomyrebel\Rhumb\cache` |

To make a backup, close Rhumb and copy the first three files.

## When something is wrong

Rhumb never replaces a file of yours that it cannot read. It says so in the window, and:

- **Settings:** entries that make no sense are left out and the others still apply. A
  service whose address cannot be read stays off, and places are not remembered if
  `keep_recent` cannot be read. Nothing is saved until the file is corrected.
- **Library:** favourites and collections start empty, and what you save is kept only until
  Rhumb closes.
- **Offline maps:** areas can be neither used nor downloaded.
- **Cache:** a damaged file is deleted and started afresh, because everything in it can be
  downloaded again.

## `settings.toml`

A [TOML](https://toml.io) file. Every entry is optional. Entries that Rhumb does not know,
such as those of a newer version, are kept when it saves the file. Comments are not.

| Entry | Type | Default |
|---|---|---|
| `style` | `"automatic"`, `"daylight"`, `"midnight"`, `"quiet"`, `"satellite"` or `"hybrid"` | `"automatic"` |
| `map_service` | address of a TileJSON file | OpenFreeMap |
| `imagery_service` | address with `{z}`, `{x}` and `{y}`, or `""` | EOX |
| `terrain_service` | address with `{z}`, `{x}` and `{y}`, or `""` | Mapterhorn |
| `search_service` | address of a Photon server, or `""` | komoot |
| `details_service` | address of an Overpass server, or `""` | overpass-api.de |
| `route_service` | address of a Valhalla server, or `""` | openstreetmap.de |
| `transit_service` | address of a MOTIS server, or `""` | Transitous |
| `wikipedia` | address, in which `{language}` is replaced, or `""` | Wikipedia |
| `search_while_typing` | true or false | `false` |
| `keep_recent` | true or false | `true` |
| `reduce_motion` | true or false | `false` |
| `interface_size` | number from 0.8 to 1.6 | `1.0` |
| `language` | language code, or `""` for that of the system | `""` |
| `directions.travel` | `"drive"`, `"walk"`, `"cycle"` or `"transit"` | `"drive"` |
| `directions.avoid.tolls`, `.highways`, `.ferries` | true or false | `false` |
| `view.longitude`, `view.latitude` | degrees | `10.0`, `34.0` |
| `view.zoom` | number from 0 to 20 | `2.2` |
| `view.bearing` | degrees clockwise from north | `0.0` |
| `view.tilt` | degrees away from looking straight down | `0.0` |

## `library.sqlite3`

An [SQLite](https://sqlite.org) database. `PRAGMA user_version` holds the number of the
format, which is 2. Files with a lower number are upgraded in one step, and files with a
higher one are left alone.

| Table | Columns |
|---|---|
| `recent` | `id` (highest is latest), `key`, `place` |
| `saved` | `id` (a UUID), `key`, `place`, `note`, `favourite` (empty, or a number that gives the order) |
| `collection` | `id` (a UUID), `name`, `tint` (`red`, `orange`, `yellow`, `green`, `teal`, `blue`, `purple`, `pink` or `brown`) |
| `member` | `collection` and `saved`, the `id`s of a collection and of a place in it |

`key` is `name@latitude,longitude` with three decimals. Two places with the same key are the
same place. `place` is JSON:

```json
{
  "name": "Brandenburg Gate",
  "kind": "Gate",
  "position": { "lon": 13.3777034, "lat": 52.5162699 },
  "address": {
    "house_number": "1", "street": "Pariser Platz", "postcode": "10117",
    "district": "Mitte", "city": "Berlin", "state": "",
    "country": "Germany", "country_code": "DE"
  },
  "extent": [
    { "lon": 13.3775798, "lat": 52.5164328 },
    { "lon": 13.3778251, "lat": 52.516117 }
  ],
  "osm": { "kind": "way", "id": 518071791 }
}
```

`address`, `extent` and `osm` can be missing. `osm.kind` is `node`, `way` or `relation`.

To use your places elsewhere, export them as GPX or GeoJSON instead of reading this file.

## `offline.sqlite3`

An SQLite database whose `user_version` is 1. Files from before 0.9.1 say 0 and are the same.

| Table | Columns |
|---|---|
| `areas` | `id`, `name`, `west`, `south`, `east`, `north`, `created` (seconds since 1970), `state` (0 downloading, 1 ready, 2 incomplete) |
| `tiles` | `key`, `data`, `stored_at` (seconds since 1970) |
| `area_tiles` | `area` and `key`, the tiles that belong to an area |
| `names` | `name`, `kind`, `area`, `lon`, `lat`, for searching (FTS5) |

## Cache

`tiles.sqlite3`, `imagery.sqlite3` and `terrain.sqlite3` can be deleted at any time while
Rhumb is closed. Their format is not fixed.
