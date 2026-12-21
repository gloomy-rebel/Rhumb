<p align="center">
  <img src="assets/logo/rhumb.svg" width="128" alt="Rhumb logo">
</p>

<h1 align="center">Rhumb</h1>

<p align="center">
  A fast, private, modern maps app for Windows, Linux and macOS.<br>
  Written in Rust, drawn on the GPU, made from open data.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.8.0-6a4bc4" alt="Version 0.8.0">
  <img src="https://img.shields.io/badge/license-MIT-ff7a5c" alt="MIT licence">
  <img src="https://img.shields.io/badge/rust-1.100%2B-2b2a78" alt="Rust 1.100 or newer">
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-5b5f6b" alt="Windows, Linux and macOS">
</p>

<p align="center">
  <img src="docs/images/daylight.png" width="860" alt="Lower Manhattan in the Daylight style">
</p>

A *rhumb line* is a course that keeps a constant compass bearing. On the kind of map
Rhumb draws, it is simply a straight line.

## Highlights

- **The map is the window.** It fills every edge, and the few controls float above it on
  frosted glass.
- **Smooth.** Rhumb has its own renderer. Streets, names and icons stay sharp at every
  zoom level and angle.
- **Finds places.** Search by name, address, coordinates or Plus Code, or click the map.
  Cards show opening hours, contact details and a summary from Wikipedia.
- **Shows the way.** Routes for driving, walking and cycling, with alternatives, stops on
  the way, an elevation profile and every turn. Save a route as a GPX file for a
  navigation device, or as a picture of the map.
- **Public transport.** Journeys with changes, line colours and platforms, and the next
  departures from any station. Times are shown as the clocks there show them.
- **Satellite view.** Imagery of the whole Earth, alone or with roads and names on top.
- **3D.** Tilt the map to see buildings rise and mountains cast shade. Zoom out and the
  map becomes a globe, without a jump on the way.
- **Keeps your places.** Favourites with notes, and collections in colours of your choice,
  shared with other apps as GPX and GeoJSON files.
- **Private.** No account and no tracking. Searches are only sent when you press Enter, and
  every service can be replaced or turned off. See [Privacy](#privacy).
- **The same everywhere.** One design on Windows, Linux and macOS.
- **Works offline.** Download an area to see its map and search it without a network.
  Places you have looked at are kept on disk as well.
- **Knows where you are.** One click shows your position, found by the system's own
  location service.
- **Speaks your language.** English, German and French, with map names in your language
  where OpenStreetMap has them.
- **Easy to read.** Text meets the WCAG AA contrast level on every style, the whole
  interface can be made larger, and most things can be reached from the keyboard.

<p align="center">
  <img src="docs/images/midnight.png" width="425" alt="Paris in the Midnight style">
  <img src="docs/images/quiet.png" width="425" alt="Tokyo in the Quiet style">
</p>

<p align="center">
  <img src="docs/images/directions.png" width="860" alt="Three routes from Berlin to Potsdam">
</p>

<p align="center">
  <img src="docs/images/transit.png" width="860" alt="Journeys by train and bus from Berlin to Potsdam">
</p>

<p align="center">
  <img src="docs/images/search.png" width="860" alt="Search results in Berlin">
</p>

<p align="center">
  <img src="docs/images/library.png" width="860" alt="A favourite with a note, in the dark style">
</p>

<p align="center">
  <img src="docs/images/satellite.png" width="860" alt="San Francisco in the Hybrid style">
</p>

<p align="center">
  <img src="docs/images/3d.png" width="860" alt="Midtown Manhattan tilted, with buildings in 3D">
</p>

<p align="center">
  <img src="docs/images/terrain.png" width="425" alt="Shaded mountains around Zermatt">
  <img src="docs/images/globe.png" width="425" alt="Europe and Africa on the globe">
</p>

## Status

Rhumb is young. Version 0.9 is a map to explore and search, from above, in 3D or as a globe,
also without a network, that finds the way, also by public transport, knows where you are
and keeps the places you save. It comes with installers and speaks English, German and
French. Version 1.0 follows once it has been tried on Windows and Linux.

| Version | Brings |
|---|---|
| 0.1 | The map, three styles, tiles kept on disk |
| 0.2 | Search, place cards, pins and sharing |
| 0.3 | Directions for driving, walking and cycling |
| 0.4 | Public transport |
| 0.5 | Favourites and collections |
| 0.6 | Satellite and hybrid views |
| 0.7 | Tilt, buildings in 3D, shaded hills and a globe |
| 0.8 | Offline maps and offline search |
| **0.9** | Current location, route export, installers, translations, larger text |

Screen readers can't read Rhumb yet, because its interface toolkit, iced, doesn't support
them. The [project plan](PLAN.md) has the details.

## Getting started

### Installers

Each version comes with a disk image for macOS, an installer for Windows, and `.deb` and
AppImage packages for Linux. The Linux packages need `xdg-desktop-portal`, which most
desktops run already.

The installers are not signed yet, so the system warns before the first start:

- **macOS:** open *System Settings* › *Privacy & Security* and choose *Open Anyway* next to
  the message about Rhumb.
- **Windows:** choose *More info*, then *Run anyway*.

To make the installers yourself, build Rhumb as described below, then run this in the
`crates/rhumb-app` folder. They end up in `target/packages`.

```bash
cargo install cargo-packager --locked
```

```bash
cargo packager --release
```

### From source

You need
[Rust](https://rustup.rs) and a C compiler. The project folder names the Rust version to
use, and `rustup` installs it on the first build. Rhumb draws with DirectX 12 or Vulkan on
Windows, Vulkan on Linux and Metal on macOS.

#### Windows

1. Install the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
   with the *Desktop development with C++* workload. The Rust installer offers to do this
   for you.
2. Install Rust with [`rustup-init.exe`](https://rustup.rs).

#### macOS

Install the Command Line Tools, then Rust:

```bash
xcode-select --install
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

#### Linux

On Debian or Ubuntu, install a C compiler and these libraries, then Rust:

```bash
sudo apt-get install build-essential libxkbcommon-dev libwayland-dev
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

On Fedora, the packages are `gcc`, `libxkbcommon-devel` and `wayland-devel`. File dialogs
for importing and exporting places use the desktop's portal, so `xdg-desktop-portal` must
be running, as it is on most desktops.

#### Build and run

In the project folder, on any system:

```bash
cargo run --release
```

The first build takes a few minutes. The app ends up in `target/release`.

## Controls

| Action | Mouse | Keyboard |
|---|---|---|
| Search | Click the search bar | `Ctrl` `K` (`⌘` `K` on macOS) or `/` |
| Open a place | Click its name or icon | `↑` and `↓`, then `Enter` |
| Drop a pin | Right-click | |
| Get directions | Click the arrow in the search bar, or *Directions* on a place | `D` |
| See departures | Open a station or a stop | |
| Save a place | *Save* or *Add to* on its card | |
| See saved places | Click the search bar, or a coloured dot on the map | |
| Import or export places | *Import* in the search bar's list, or *Export as* in a collection | |
| Download an area | *Download* under *Offline maps* in the search bar's list, then frame the area | `Esc` to cancel |
| Set a start, destination or stop | Click the map while the field is active, or right-click | |
| Choose another route | Click it on the map or in the list | |
| Move | Drag | Arrow keys |
| Zoom | Scroll or double-click | `+` and `-` |
| Turn | Drag sideways with the right button, or with `Ctrl` (`⌘` on macOS) | `Shift` with `←` or `→` |
| Tilt | Drag up or down with the right button, or with `Ctrl` (`⌘` on macOS) | `Shift` with `↑` or `↓` |
| Switch between 3D and looking down | Click *3D* or *2D* | |
| Face north | Click the compass | `N` |
| Show my location | Click the arrow above the compass | `L` |
| Save a route | *GPX file* or *Picture* under the routes | |
| Move between text fields | | `Tab` and `Shift` `Tab` |
| Make everything larger or smaller | | `Ctrl` with `+`, `-` or `0` (`⌘` on macOS) |
| Close a panel | Click the map | `Esc` |

## Settings

Rhumb keeps its settings in `settings.toml`:

| System | Folder |
|---|---|
| Linux | `~/.config/rhumb` |
| macOS | `~/Library/Application Support/io.github.gloomyrebel.Rhumb` |
| Windows | `%APPDATA%\gloomyrebel\Rhumb\config` |

```toml
style = "automatic"     # or "daylight", "midnight", "quiet", "satellite", "hybrid"
reduce_motion = false   # true turns animations off
interface_size = 1.0    # from 0.8 to 1.6; Ctrl or Cmd with + and - change it too
language = ""           # "en", "de" or "fr"; empty follows the system
keep_recent = true      # false stops remembering places you open
search_while_typing = false

map_service = "https://tiles.openfreemap.org/planet"
imagery_service = "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless_3857/default/g/{z}/{y}/{x}.jpg"
terrain_service = "https://tiles.mapterhorn.com/{z}/{x}/{y}.webp"
search_service = "https://photon.komoot.io"
details_service = "https://overpass-api.de/api/interpreter"
wikipedia = "https://{language}.wikipedia.org"
route_service = "https://valhalla1.openstreetmap.de"
transit_service = "https://api.transitous.org"

[directions]
travel = "drive"        # or "walk", "cycle", "transit"

[directions.avoid]
tolls = false
highways = false
ferries = false
```

`map_service` accepts the TileJSON address of any service that offers vector tiles in the
[OpenMapTiles schema](https://openmaptiles.org/schema/), including your own.
`imagery_service` is the address of JPEG or PNG tiles, with `{z}`, `{x}` and `{y}` where the
zoom level, column and row go. Without it, the Satellite and Hybrid styles are not offered.
`terrain_service` is the address of elevation tiles in the Terrarium encoding, in the same
form, for shading hills.
`search_service` is a [Photon](https://github.com/komoot/photon) server and
`details_service` an [Overpass](https://wiki.openstreetmap.org/wiki/Overpass_API) server.
`route_service` is a [Valhalla](https://github.com/valhalla/valhalla) server, and
`transit_service` a [MOTIS](https://github.com/motis-project/motis) server.
An empty address (`""`) turns a service off.
Entries that cannot be understood are named in the window, and the others still apply.
`language` sets the language of the interface, search, directions and map names. Place
types, such as *Café*, come from OpenStreetMap and stay in English.

Only turn on `search_while_typing` with a Photon server of your own, because it sends many
more requests. The public Transitous server is meant for open-source apps that are light on
it; for many journeys a day, use a MOTIS server of your own.

## Privacy

Rhumb has no server of its own. Your favourites, collections and notes stay in
`library.sqlite3` on your computer, and leave it only in files you export. Downloaded areas
are kept in `offline.sqlite3` beside it. [Files](docs/FILES.md) describes what they contain and
how to back them up. These services receive a request when they are
needed:

| Service | When | What it is sent |
|---|---|---|
| OpenFreeMap | The map moves to a new area, or you download one | The tiles in view, or those of the area |
| EOX | The map moves in the Satellite or Hybrid style | The tiles in view |
| Mapterhorn | The map moves in the other styles | The tiles in view |
| Photon | You search, click a place, drop a pin or enter coordinates | The text and the area, or the position |
| Overpass | You open a place | Its number in OpenStreetMap |
| Valhalla | You ask for directions | The positions of the stops, how you travel, what to avoid and your language |
| Transitous | You plan a journey by public transport, or open a station | The positions of the start and destination and the time, or the position of the station |
| Wikipedia, Wikidata and Wikimedia Commons | You open a place other than an address | Its name, or its number in Wikidata |

Places you open are remembered on your computer only. *Clear* in the search list removes
them.

Your position is only looked up when you click the location button, and Rhumb sends it
nowhere. The system finds it with its own location service, which may ask its provider
(Apple, Microsoft, or GeoClue on Linux) using nearby Wi-Fi networks. Location can be
turned off in the system's privacy settings.

## How it is built

| Crate | Purpose |
|---|---|
| [`rhumb-geo`](crates/rhumb-geo) | Projections, camera, movement and tile maths |
| [`rhumb-tiles`](crates/rhumb-tiles) | Downloads, keeps and decodes vector tiles |
| [`rhumb-render`](crates/rhumb-render) | Turns tiles into triangles and labels, and draws them with `wgpu` |
| [`rhumb-services`](crates/rhumb-services) | Search, place details, opening hours, articles and routes |
| [`rhumb-store`](crates/rhumb-store) | Remembers places on disk |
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
- Satellite imagery: [EOxCloudless 2016](https://cloudless.eox.at) by EOX IT Services GmbH
  (contains modified Copernicus Sentinel data 2016 & 2017), under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)
- Elevation from [Mapterhorn](https://mapterhorn.com), made from the Copernicus DEM GLO-30
  and the other [sources it lists](https://mapterhorn.com/attribution), under their
  licences
- Search by [Photon](https://photon.komoot.io), made by komoot
- Place details from the [Overpass API](https://overpass-api.de)
- Routes by [Valhalla](https://github.com/valhalla/valhalla), on a server run by
  [FOSSGIS](https://www.fossgis.de)
- Public transport by [Transitous](https://transitous.org), with timetables from
  [these sources](https://transitous.org/sources/)
- Summaries and photos from [Wikipedia](https://www.wikipedia.org) and
  [Wikimedia Commons](https://commons.wikimedia.org), under the licences linked on each card
- Time zone borders from OpenStreetMap, under the Open Database Licence
- [Inter](https://rsms.me/inter/) by The Inter Project Authors, under the
  [SIL Open Font Licence](assets/fonts/Inter-LICENSE.txt)

## Licence

Rhumb is available under the [MIT licence](LICENSE).
