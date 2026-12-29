# Changelog

All notable changes are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.9.1] - Unreleased

### Added

- [Files](docs/FILES.md) describes the settings and the files Rhumb keeps. Their formats are
  fixed from 1.0.0 on.

### Changed

- `offline.sqlite3` carries the number of its format, and one made by a newer version is left
  alone.

### Fixed

- Rhumb says so in the window when favourites, downloaded areas or settings cannot be opened
  or saved. Until now, places could be lost without a word.
- One wrong entry in `settings.toml` no longer resets all the others, which could turn
  services back on. A service whose address cannot be read stays off.
- Settings of newer versions are kept when an older one saves the file, and the file
  survives a power failure while it is saved.
- An upgrade of the library happens completely or not at all.
- A damaged cache is started afresh instead of being left unused, and no longer hides
  downloaded areas.
- Damaged map tiles could fill the memory, and pictures too large for the graphics card could
  stop Rhumb.
- The panel shows the progress of a download, and *Stop*, as soon as it begins.
- The panels come back if the directions are closed while a picture of a route is taken.

### Security

- On Linux, another program could cut Rhumb off from D-Bus, and so from your location and the
  light or dark setting, with an unusual message (RUSTSEC-2026-0724).

## [0.9.0] - Unreleased

### Added

- Show your position with the new button above the compass, or with `L`. The position
  comes from the system's location service on macOS, Windows and Linux, and stays on your
  computer.
- Save the chosen route or journey as a GPX file, with its stops, its line and every
  instruction, or as a picture of the map with the credits.
- The interface in German and French, chosen from the system's language or the new
  `language` setting. Numbers use the language's decimal commas and separators.
- `Ctrl` or `⌘` with `+`, `-` and `0` makes the whole interface larger or smaller, from
  80 to 160 percent, and the size is kept.
- `Tab` and `Shift` `Tab` move between text fields, and `Tab` opens search when nothing
  else is shown.
- Installers: a disk image for macOS, an installer for Windows, and Debian and AppImage
  packages for Linux, made with cargo-packager and built for each version tag.
- The logo is the window icon on Windows and Linux.

### Changed

- The program is called `rhumb` instead of `rhumb-app`.

## [0.8.0] - Unreleased

### Added

- Offline maps. Frame an area and download it, and its map and names keep working without
  a network. Each download stays within OpenFreeMap's limits of 3,000 tiles and 50 MB, and
  an area that needs more can be resumed for the rest.
- Searches that cannot reach the search service look in downloaded areas instead.
- Downloaded areas are named after their largest town, listed with their size, and kept up
  to date as the map is used online.

## [0.7.0] - Unreleased

### Added

- Tilt the map by dragging with the right button, with `Shift` and the up and down arrows,
  or with the new *3D* button. The tilt is remembered.
- Buildings rise in 3D when zoomed in, lit from the north-west.
- Hills are shaded with elevation from Mapterhorn. A setting replaces or turns off the
  terrain service, which has its own cache of up to 256 MB.
- Zoomed out, the map becomes a globe, and turns back into a flat map without a jump.

### Changed

- Dragging with the right button turns the map by moving sideways, instead of around the
  centre, so that moving up and down can tilt it.
- Search results are shown where most of them are, instead of around the first one, so
  that one far-away match no longer moves the map away from the others.

## [0.6.0] - Unreleased

### Added

- Satellite style, with imagery of the whole Earth from Sentinel-2 cloudless by EOX.
- Hybrid style, with roads, borders and names drawn over the imagery.
- A setting to replace or turn off the imagery service. Imagery has its own cache of up to
  512 MB, so it does not push the map out of the cache.

## [0.5.0] - Unreleased

### Added

- Favourites, with a note for each place.
- Collections of places, with a colour, a name and a count.
- Saved places are drawn on the map in the colour of their collection, and open with a
  click.
- Import places from GPX and GeoJSON files into a new collection, and export a collection
  or the favourites to either format.

## [0.4.0] - Unreleased

### Added

- Journeys by public transport, with changes, line colours, platforms and live delays.
- Leave now, leave at or arrive by a time, which is chosen on the clocks at the start.
- Earlier and later journeys.
- The legs of a journey are drawn on the map in the colours of their lines, and walks as
  dots.
- Stations and stops show their next departures.
- A setting to replace or turn off the public transport service.

## [0.3.0] - Unreleased

### Added

- Directions for driving, walking and cycling, with up to ten places.
- Other routes are drawn on the map and can be chosen there or in the list.
- Every turn in a list; clicking one shows it on the map.
- An elevation profile with the metres of climbing and descending.
- Tolls, highways and ferries can be avoided.
- A setting to replace or turn off the routing service.

## [0.2.0] - Unreleased

### Added

- Search for places and addresses, with suggestions from the map and recent places.
- Coordinates, `geo:` addresses, OpenStreetMap links and Plus Codes can be typed in.
- Place cards with the address, opening hours, website, phone number, and a summary and
  photo from Wikipedia.
- Places on the map can be clicked, and a right-click drops a pin.
- Links, `geo:` addresses, coordinates and Plus Codes can be copied to share a place.
- The map flies to places and keeps them clear of the panel.
- Settings to replace or turn off each online service, and to not remember places.

## [0.1.0] - Unreleased

### Added

- World map from open data, drawn on the GPU by Rhumb's own renderer.
- Dragging with inertia, smooth zooming, and turning with the mouse or keyboard.
- Names for places, roads and water, road numbers, and icons for points of interest.
- Three map styles, Daylight, Midnight and Quiet, and one that follows the system.
- Floating frosted-glass controls, a compass and a scale bar in local units.
- Tiles are kept on disk, so places seen before open without a connection.
- The map reopens where it was left.
