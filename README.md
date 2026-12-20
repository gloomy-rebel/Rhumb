<p align="center">
  <img src="assets/logo/rhumb.svg" width="128" alt="Rhumb logo">
</p>

<h1 align="center">Rhumb</h1>

<p align="center">
  A fast, private, modern maps app for Windows, Linux and macOS.<br>
  Written in Rust, drawn on the GPU, made from open data.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.1.0-6a4bc4" alt="Version 0.1.0">
  <img src="https://img.shields.io/badge/license-MIT-ff7a5c" alt="MIT licence">
  <img src="https://img.shields.io/badge/rust-1.100%2B-2b2a78" alt="Rust 1.100 or newer">
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-5b5f6b" alt="Windows, Linux and macOS">
</p>

<p align="center">
  <img src="docs/images/daylight.jpg" width="860" alt="Lower Manhattan in the Daylight style">
</p>

A *rhumb line* is a course that keeps a constant compass bearing. On the kind of map
Rhumb draws, it is simply a straight line.

## Highlights

- **The map is the window.** It fills every edge, and the few controls float above it on
  frosted glass.
- **Smooth.** Rhumb has its own renderer. Streets, names and icons stay sharp at every
  zoom level and angle.
- **Private.** No account and no tracking. Rhumb only contacts the map service, and you
  can choose a different one.
- **The same everywhere.** One design on Windows, Linux and macOS.
- **Remembers where you have been.** Places you have looked at are kept on disk and open
  without a connection.

<p align="center">
  <img src="docs/images/midnight.jpg" width="425" alt="Paris in the Midnight style">
  <img src="docs/images/quiet.jpg" width="425" alt="Tokyo in the Quiet style">
</p>

## Status

Rhumb is young. Version 0.1 is a map to explore. Search, directions and saved places are
next:

| Version | Brings |
|---|---|
| **0.1** | The map, three styles, tiles kept on disk |
| 0.2 | Search and place cards |
| 0.3 | Directions for driving, walking and cycling |
| 0.4 | Public transport |
| 0.5 | Favourites and collections |
| 0.6 to 0.9 | Satellite view, 3D and globe, offline areas, current location, installers |

The [project plan](PLAN.md) has the details.

## Getting started

There are no installers yet, so build Rhumb from source. You need
[Rust](https://rustup.rs) and a C compiler.

On Debian or Ubuntu, install these libraries first:

```bash
sudo apt-get install build-essential libxkbcommon-dev libwayland-dev
```

Then, in the project folder:

```bash
cargo run --release
```

## Controls

| Action | Mouse | Keyboard |
|---|---|---|
| Move | Drag | Arrow keys |
| Zoom | Scroll or double-click | `+` and `-` |
| Turn | Drag with the right button, or with `Ctrl` (`⌘` on macOS) | `Shift` with `←` or `→` |
| Face north | Click the compass | `N` |
| Close a panel | Click the map | `Esc` |

## Settings

Rhumb keeps its settings in `settings.toml`:

| System | Folder |
|---|---|
| Linux | `~/.config/rhumb` |
| macOS | `~/Library/Application Support/io.github.gloomyrebel.Rhumb` |
| Windows | `%APPDATA%\gloomyrebel\Rhumb\config` |

```toml
style = "automatic"     # or "daylight", "midnight", "quiet"
reduce_motion = false   # true turns animations off
map_service = "https://tiles.openfreemap.org/planet"
```

`map_service` accepts the TileJSON address of any service that offers vector tiles in the
[OpenMapTiles schema](https://openmaptiles.org/schema/), including your own.

## How it is built

| Crate | Purpose |
|---|---|
| [`rhumb-geo`](crates/rhumb-geo) | Projections, camera, movement and tile maths |
| [`rhumb-tiles`](crates/rhumb-tiles) | Downloads, keeps and decodes vector tiles |
| [`rhumb-render`](crates/rhumb-render) | Turns tiles into triangles and labels, and draws them with `wgpu` |
| [`rhumb-ui`](crates/rhumb-ui) | Colours, glass panels and controls for `iced` |
| [`rhumb-app`](crates/rhumb-app) | The app itself |

To run the same checks as CI:

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

To draw any view to a picture without opening a window:

```bash
cargo run --release -p rhumb-render --example snapshot -- berlin.png 13.39 52.517 14.3
```

Commits follow [Conventional Commits](https://www.conventionalcommits.org), and versions
follow [Semantic Versioning](https://semver.org). Changes are listed in the
[changelog](CHANGELOG.md).

## Credits

- Map data © [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors,
  available under the Open Database Licence
- Tiles by [OpenFreeMap](https://openfreemap.org), in the schema of
  [OpenMapTiles](https://www.openmaptiles.org)
- [Inter](https://rsms.me/inter/) by The Inter Project Authors, under the
  [SIL Open Font Licence](assets/fonts/Inter-LICENSE.txt)

## Licence

Rhumb is available under the [MIT licence](LICENSE).
