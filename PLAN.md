# Rhumb — Project Plan

> A fast, private, modern desktop maps app written in Rust for Windows, Linux and
> macOS. It recreates the workflow of the macOS Maps app on open map data.

| | |
|---|---|
| **Status** | Approved 2026-12-20; 0.1.0 to 0.9.1 built, waiting for CI on all systems |
| **Name** | Rhumb (a *rhumb line* is a course of constant compass bearing) |
| **License** | MIT |
| **Versioning** | Semantic Versioning 2.0.0, starting at 0.1.0 |
| **Commits** | Conventional Commits 1.0.0 |
| **Author** | Gloomy Rebel &lt;gloomy.rebel@protonmail.com&gt; |
| **Toolchain** | Stable Rust, edition 2024, pinned in `rust-toolchain.toml` (1.100.1 today) |

Crate versions, licences and service terms were checked on 2026-12-20.

## 1. Goals and non-goals

**Goals**

1. Cover the everyday Maps workflow: browse, search, open a place, get directions,
   save favourites.
2. One modern interface that is the same on all three systems.
3. Application code entirely in Rust, with no web view.
4. Smooth: 60 fps pan and zoom on integrated graphics.
5. Private: no account, no telemetry. The app contacts only the map services listed
   in section 4, and each can be replaced or turned off.

**Non-goals**

| Excluded | Reason |
|---|---|
| Apple map data, Look Around, Flyover, icons, SF fonts | Proprietary. "Public sources" here means open data and documented public behaviour |
| Live traffic and incidents | No open worldwide source exists |
| Business reviews, reservations, ride booking | Depend on commercial partners |
| iCloud and Apple Account sync | No public API |
| Mobile | Desktop only for 1.0 |

## 2. Features

| macOS Maps | Rhumb | Version |
|---|---|---|
| Pan, zoom, rotate, scale bar, compass | Yes, with inertia and trackpad gestures | 0.1 |
| Explore map, light and dark | Own map styles | 0.1 |
| Search, recent searches | Yes; see the search limits in section 4 | 0.2 |
| Place card | Address, coordinates, opening hours, website, Wikipedia summary and photo | 0.2 |
| Dropped pins, share | Copy link, `geo:` URI, Plus Code | 0.2 |
| Directions: drive, walk, cycle | Alternatives, waypoints, avoid tolls/ferries/highways, step list, elevation profile | 0.3 |
| Directions: transit | Departures, transfers, line colours | 0.4 |
| Favourites, collections ("Guides") | Local library with notes, colours, GPX and GeoJSON import/export | 0.5 |
| Satellite and hybrid | Open imagery; less detailed than Apple's (section 4) | 0.6 |
| 3D view, globe | Tilt, extruded buildings, shaded terrain, globe at low zoom | 0.7 |
| Offline maps | Download an area; local search inside it | 0.8 |
| Current location | Core Location, Windows Geolocation, XDG portal on Linux | 0.9 |
| Print / export route | PNG and GPX export | 0.9 |
| Look Around | Open street-level photos from Panoramax where they exist | After 1.0 |
| Offline routing | Own router over OpenStreetMap extracts | After 1.0 |

## 3. Look and feel

The structure is familiar from Maps; the visual design is Rhumb's own.

- **The map is the window.** It fills edge to edge; everything else floats above it.
- **One command bar** at top left for places, addresses, coordinates and actions
  (`Ctrl/Cmd+K`). It expands into results, a place card or directions, so there is no
  permanent sidebar.
- **Floating rounded panels**, translucent, with soft shadows and spring motion. The
  same drawing code runs everywhere, so there are no per-system variants.
- **Custom title bar** with window controls on each system's usual side.
- **Map styles:** Daylight, Midnight, and a low-contrast Quiet style for routes.
- **Type and icons:** Inter (OFL-1.1) and an original icon set.
- **Accessibility:** full keyboard control, WCAG AA contrast, reduced motion, scalable
  text. Screen-reader support depends on iced, which has none in 0.14; it is tracked as
  a known gap rather than promised.

**Logo:** an original SVG: a compass rose whose needle is a curved rhumb line crossing
a rounded tile, from deep indigo to coral, legible at 16 px. Variants: app icon,
monochrome, README banner.

## 4. Public data sources

| Purpose | Default | Terms that shape the design |
|---|---|---|
| Vector map | [OpenFreeMap](https://openfreemap.org/) | No key, no request limit, commercial use allowed; attribution required |
| Search, reverse lookup | [Photon](https://github.com/komoot/photon) | Public server is for "very occasional searches" |
| Drive, walk, cycle | [Valhalla by FOSSGIS](https://github.com/valhalla/valhalla) | Fair use; published apps send `X-Client-Id` and announce themselves on GitHub Discussions |
| Transit | [Transitous](https://transitous.org/api/) | Open-source, non-commercial apps only; contact in the User-Agent; link to its sources; contact them above about 720 plan requests a day |
| Terrain | [Mapterhorn](https://mapterhorn.com/data-access) | No key; attribution per source |
| Satellite | [EOX Sentinel-2 cloudless 2016](https://cloudless.eox.at/) | CC BY 4.0; 2018 and later are non-commercial, so not used by default. The 2017 layer was planned, but it has no imagery in many places (checked 2026-12-20) |
| Place facts | OpenStreetMap through Overpass, Wikidata, Wikipedia | One cached lookup when a card is opened |

**Design consequences**

- **Every endpoint is a setting**, so users can point Rhumb at their own server.
- **Online search runs on Enter.** Suggestions while typing come from history, saved
  places and labels in loaded tiles. With a self-hosted Photon, full autocomplete can
  be turned on.
- **Nominatim is not used.** Its policy forbids autocomplete and building it into apps
  as a generic search service.
- Responses are cached, requests are rate-limited in the client, and failures back off.
- Attribution is always visible on the map, with a full credits panel.
- Satellite imagery is about 10 m per pixel: good for landscapes, not for houses.

**Known weak point:** both Overpass servers I tried returned server errors during
checking. Place cards must therefore work without them, showing hours and website
only when the lookup succeeds.

## 5. Architecture

```
rhumb/
├── crates/
│   ├── rhumb-geo/        projections, camera, tile maths, units, Plus Codes
│   ├── rhumb-tiles/      fetch, cache, PMTiles, vector tile decoding
│   ├── rhumb-render/     wgpu map renderer: fills, lines, labels, terrain, globe
│   ├── rhumb-services/   search, routing, transit and place clients behind traits
│   ├── rhumb-store/      SQLite library, settings, GPX and GeoJSON
│   ├── rhumb-ui/         design tokens and floating-panel widgets for iced
│   └── rhumb-app/        the binary: state, screens, platform integration
├── assets/               logo, icons, map styles, fonts
├── docs/                 architecture notes, service terms
└── xtask/                bundling and release tasks
```

`geo`, `tiles`, `services` and `store` have no GUI dependency and are tested headless.

**Key decisions**

- **Interface: iced 0.14.** It gives full control of drawing and can host our own GPU
  map in the same window. Slint's licensing does not suit a plain MIT app, and egui's
  immediate-mode look is harder to polish.
- **Own map renderer.** The alternatives do not fit: `maplibre` (Rust) is at 0.0.3,
  `maplibre_native` wraps a C++ engine, `galileo` needs wgpu 24 and `walkers` is tied
  to egui, while iced 0.14 uses wgpu 27. This is the largest piece of work and the main
  risk, so it comes first.
- **Geometry is prepared on worker threads**; the UI thread only uploads and draws.
- **Labels** use a glyph atlas with collision detection, and support right-to-left and
  CJK text.
- **Storage** is SQLite: one file for the library, one disposable file for the cache.

## 6. Third-party libraries

Anything outside this list needs your approval first. `cargo-deny` enforces licences
in CI.

### Runtime

| Crate | Version | Purpose | Licence |
|---|---|---|---|
| `iced` | 0.14 | Window, widgets, GPU surface | MIT |
| `cosmic-text` | 0.15 | Map label shaping; version matched to iced | MIT OR Apache-2.0 |
| `wgpu` | 27 | GPU access; version matched to iced | MIT OR Apache-2.0 |
| `lyon` | 1.0 | Turn roads and areas into triangles | MIT OR Apache-2.0 |
| `bytemuck` | 1.25 | Safe casts for GPU buffers | Zlib OR Apache-2.0 OR MIT |
| `glam` | 0.34 | Vector and matrix maths | MIT OR Apache-2.0 |
| `etagere` | 0.3 | Pack glyphs and icons into atlases | MIT OR Apache-2.0 |
| `resvg` | 0.51 | Render SVG map icons | Apache-2.0 OR MIT |
| `image` | 0.25 | Decode imagery, terrain, photos; PNG export | MIT OR Apache-2.0 |
| `geo` | 0.34 | Distance, simplification, clipping | MIT OR Apache-2.0 |
| `rstar` | 0.14 | Spatial index for hit-testing and local search | MIT OR Apache-2.0 |
| `pmtiles` | 0.28 | Read offline map archives | MIT OR Apache-2.0 |
| `flate2` | 1.1 | Decompress gzip tiles | MIT OR Apache-2.0 |
| `tokio` | 1.54 | Async runtime | MIT |
| `futures` | 0.3 | Stream helpers | MIT OR Apache-2.0 |
| `reqwest` | 0.13 | HTTPS client using rustls | MIT OR Apache-2.0 |
| `url` | 2.5 | Build and validate service URLs | MIT OR Apache-2.0 |
| `serde`, `serde_json` | 1.0 | Serialization | MIT OR Apache-2.0 |
| `toml` | 1.2 | Settings and map style files | MIT OR Apache-2.0 |
| `rusqlite` (bundled) | 0.44 | Library, cache, local search (compiles SQLite's C source) | MIT |
| `lru` | 0.19 | In-memory tile cache | MIT |
| `gpx` | 0.10 | GPX import/export | MIT |
| `geojson` | 1.0 | GeoJSON import/export | MIT OR Apache-2.0 |
| `opening-hours` | 2.1 | Interpret OpenStreetMap opening hours | MIT OR Apache-2.0 |
| `jiff` | 1.1 | Dates and time zones for transit | Unlicense OR MIT |
| `uuid` | 1.29 | Ids for saved places | Apache-2.0 OR MIT |
| `directories` | 6.0 | Per-system data and cache folders | MIT OR Apache-2.0 |
| `rfd` | 0.18 | Native file dialogs | MIT |
| `open` | 5.4 | Open links in the browser | MIT |
| `sys-locale` | 0.3 | Language and default units | MIT OR Apache-2.0 |
| `fluent-bundle` | 0.16 | Translations | Apache-2.0 OR MIT |
| `thiserror` | 2.0 | Library error types | MIT OR Apache-2.0 |
| `anyhow` | 1.0 | Application error handling | MIT OR Apache-2.0 |
| `tracing`, `tracing-subscriber` | 0.1, 0.3 | Local logging | MIT |

### Per system

| Crate | Version | System | Purpose | Licence |
|---|---|---|---|---|
| `muda` | 0.22 | macOS | Native menu bar | Apache-2.0 OR MIT |
| `objc2`, `objc2-core-location` | 0.6, 0.3 | macOS | Current location | MIT; Zlib OR Apache-2.0 OR MIT |
| `windows` | 0.101 | Windows | Current location | MIT OR Apache-2.0 |
| `ashpd` | 0.14 | Linux | Current location through the XDG portal | MIT |

### Development only

| Tool | Version | Purpose | Licence |
|---|---|---|---|
| `insta` | 1.49 | Snapshot tests | Apache-2.0 |
| `proptest` | 1.12 | Property tests for projections and parsers | MIT OR Apache-2.0 |
| `wiremock` | 0.6 | Fake map services, so tests never hit public servers | MIT OR Apache-2.0 |
| `criterion` | 0.8 | Benchmarks | Apache-2.0 OR MIT |
| `tempfile` | 3.27 | Temporary test folders | MIT OR Apache-2.0 |
| `cargo-deny` | 0.22 | Licence and advisory checks | MIT OR Apache-2.0 |
| `cargo-packager` | 0.11 | Windows and Linux installers | Apache-2.0 OR MIT |

Bundled asset: Inter font, OFL-1.1. Written in-house: vector tile decoding (to save
memory), Plus Codes, polyline decoding and
the Photon, Valhalla and MOTIS clients, which are too small to justify a dependency.

## 7. Milestones

Each milestone is a tagged release that runs on all three systems. A feature is a minor
version, a fix is a patch.

| Version | Delivers | Done when |
|---|---|---|
| **0.1.0** Map | Workspace, CI, logo, README, renderer, labels, light/dark styles, tile cache | A city can be panned, zoomed and rotated at 60 fps on this Mac; CI is green on all systems |
| **0.2.0** Places | Command bar, search, place cards, pins, sharing | A place can be found and opened by name, address, coordinates or map click |
| **0.3.0** Directions | Drive, walk, cycle, waypoints, elevation | Routes and alternatives draw on the map with steps |
| **0.4.0** Transit | Journeys, departures | A journey with a transfer shows correct local times |
| **0.5.0** Library | Favourites, collections, GPX, GeoJSON | Data survives restart and an export/import round trip |
| **0.6.0** Satellite | Imagery, hybrid labels | Both views work with correct credits |
| **0.7.0** 3D | Tilt, buildings, terrain, globe | Globe-to-street zoom has no visible jump |
| **0.8.0** Offline | Area downloads, offline search | A saved area works with the network off |
| **0.9.0** Polish | Location, installers, translations, accessibility pass | Installers run on clean systems |
| **1.0.0** Stable | Fixes only; frozen settings and file formats | No known data-loss or crash bugs |

## 8. Quality and process

- **CI** (GitHub Actions) on Windows, Linux and macOS: format, Clippy with warnings
  denied, tests, `cargo-deny`.
- **Tests:** unit and property tests for maths and parsing, recorded responses for
  services, off-screen image comparison for the renderer.
- **Local limits:** I can run and look at the app on this Mac. Windows and Linux are
  covered by CI builds and tests, and need a manual look by you before 1.0.
- **Commits:** small, Conventional, authored only by Gloomy Rebel, with no co-author
  trailers and no tool attribution anywhere in the project.
- **README:** banner logo, screenshots from the real app, features, installation,
  build steps, shortcuts, data credits and licence.
- `CHANGELOG.md` follows Keep a Changelog. Nothing is pushed or published by me.

## 9. Risks

| Risk | Response |
|---|---|
| Own renderer takes longer than planned | Built first; 0.1.0 proves it before other features depend on it |
| A public service changes terms or goes down | Replaceable endpoints, caching, clear error states |
| Too many users for the free servers | Conservative limits now; a hosted or self-run backend is needed if Rhumb becomes popular |
| iced upgrade changes the wgpu version | GPU code stays inside `rhumb-render` |
| Unsigned installers trigger system warnings | Documented; signing needs your own certificates |

## 10. What I need from you

1. **Before 0.2.0 ships publicly:** the repository URL, used as the contact address the
   services ask for in the User-Agent.
2. **Before 0.3.0 ships publicly:** a short post by you on Valhalla's GitHub Discussions
   announcing the app, as they request.
3. **If you ever want to sell Rhumb:** transit needs another provider, because
   Transitous does not allow commercial use.
