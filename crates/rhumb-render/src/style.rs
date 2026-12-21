//! What is drawn, in which order, and how wide it is at each zoom level.

use crate::theme::{Color, Theme};

/// A kind of geometry found in tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Farmland,
    Residential,
    Commercial,
    Industrial,
    School,
    Hospital,
    Protected,
    Grass,
    Wood,
    Wetland,
    Sand,
    Ice,
    Cemetery,
    Pitch,
    River,
    Stream,
    Water,
    Pier,
    Pedestrian,
    Apron,
    Runway,
    Taxiway,
    Ferry,
    /// Building footprints, which are also their roofs when raised.
    Building,
    BuildingEdge,
    /// The sides of raised buildings.
    BuildingWall,
    RegionBoundary,
    CountryBoundary,
    Road(Level, Road),
}

/// Whether a road runs below, on or above the ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Tunnel,
    Ground,
    Bridge,
}

/// Roads and railways, least important first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Road {
    Path,
    Rail,
    Service,
    Minor,
    Tertiary,
    Secondary,
    Link,
    Primary,
    Trunk,
    Motorway,
}

const ROADS: [Road; 10] = [
    Road::Path,
    Road::Rail,
    Road::Service,
    Road::Minor,
    Road::Tertiary,
    Road::Secondary,
    Road::Link,
    Road::Primary,
    Road::Trunk,
    Road::Motorway,
];

const AREAS_AND_LINES: [Kind; 28] = [
    Kind::Farmland,
    Kind::Residential,
    Kind::Commercial,
    Kind::Industrial,
    Kind::School,
    Kind::Hospital,
    Kind::Protected,
    Kind::Grass,
    Kind::Wood,
    Kind::Wetland,
    Kind::Sand,
    Kind::Ice,
    Kind::Cemetery,
    Kind::Pitch,
    Kind::River,
    Kind::Stream,
    Kind::Water,
    Kind::Pier,
    Kind::Pedestrian,
    Kind::Apron,
    Kind::Runway,
    Kind::Taxiway,
    Kind::Ferry,
    Kind::Building,
    Kind::BuildingEdge,
    Kind::BuildingWall,
    Kind::RegionBoundary,
    Kind::CountryBoundary,
];

impl Kind {
    pub(crate) const COUNT: usize = AREAS_AND_LINES.len() + 3 * ROADS.len();

    pub(crate) fn index(self) -> usize {
        match self {
            Self::Road(level, road) => {
                AREAS_AND_LINES.len() + level as usize * ROADS.len() + road as usize
            }
            other => AREAS_AND_LINES
                .iter()
                .position(|kind| *kind == other)
                .unwrap_or_default(),
        }
    }
}

/// How one kind of geometry is painted at the current zoom level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    pub color: [f32; 4],
    /// Line width in logical pixels, or zero for areas.
    pub width: f32,
    /// Length of dashes and of the gaps between them, or zero for solid lines.
    pub dash: f32,
}

/// Collects paints from bottom to top.
#[derive(Default)]
struct Painter(Vec<(Kind, Paint)>);

impl Painter {
    fn area(&mut self, kind: Kind, color: Color, alpha: f32) {
        if alpha > 0.0 {
            self.0.push((
                kind,
                Paint {
                    color: color.with_alpha(alpha),
                    width: 0.0,
                    dash: 0.0,
                },
            ));
        }
    }

    /// Lines thinner than a pixel fade out instead of breaking up.
    fn line(&mut self, kind: Kind, color: Color, width: f32, dash: f32) {
        if width > 0.0 {
            self.0.push((
                kind,
                Paint {
                    color: color.with_alpha(width.min(1.0)),
                    width: width.max(1.0),
                    dash,
                },
            ));
        }
    }
}

/// Everything to draw at `zoom`, bottom to top.
pub fn paints(theme: &Theme, zoom: f32) -> Vec<(Kind, Paint)> {
    let c = &theme.colors;
    let mut list = Painter::default();

    list.area(Kind::Farmland, c.farmland, 1.0);
    list.area(Kind::Residential, c.residential, 1.0);
    list.area(Kind::Commercial, c.commercial, 1.0);
    list.area(Kind::Industrial, c.industrial, 1.0);
    list.area(Kind::School, c.school, 1.0);
    list.area(Kind::Hospital, c.hospital, 1.0);
    // Nature reserves overlap towns and each other, so they only tint what is below.
    list.area(Kind::Protected, c.protected, 0.45);
    list.area(Kind::Grass, c.grass, 1.0);
    list.area(Kind::Wood, c.wood, 1.0);
    list.area(Kind::Wetland, c.wetland, 1.0);
    list.area(Kind::Sand, c.sand, 1.0);
    list.area(Kind::Ice, c.ice, 1.0);
    list.area(Kind::Cemetery, c.cemetery, 1.0);
    list.area(Kind::Pitch, c.pitch, 1.0);

    let river = curve(zoom, &[(6.0, 0.4), (10.0, 1.4), (14.0, 3.0), (20.0, 24.0)]);
    let stream = curve(zoom, &[(12.5, 0.4), (14.0, 1.0), (20.0, 10.0)]);
    list.line(Kind::River, c.water, river, 0.0);
    list.line(Kind::Stream, c.water, stream, 0.0);
    list.area(Kind::Water, c.water, 1.0);
    list.area(Kind::Pier, c.land, 1.0);
    list.area(Kind::Pedestrian, c.pedestrian, 1.0);

    let runway = curve(
        zoom,
        &[(10.0, 0.8), (12.0, 4.0), (14.0, 14.0), (18.0, 160.0)],
    );
    let ferry = curve(zoom, &[(6.0, 0.5), (12.0, 1.0), (18.0, 1.5)]);
    list.area(Kind::Apron, c.aeroway, 1.0);
    list.line(Kind::Runway, c.aeroway.mix(c.rail, 0.25), runway, 0.0);
    list.line(Kind::Taxiway, c.aeroway, runway * 0.3, 0.0);
    list.line(Kind::Ferry, c.ferry, ferry, 5.0);

    list.roads(theme, zoom, Level::Tunnel);
    list.roads(theme, zoom, Level::Ground);
    let edges = c.building.mix(c.building_edge, ramp(zoom, 14.6, 16.0));
    list.area(Kind::Building, c.building, ramp(zoom, 13.6, 14.6));
    list.line(Kind::BuildingEdge, edges, ramp(zoom, 14.6, 15.0), 0.0);
    list.roads(theme, zoom, Level::Bridge);

    let region = curve(zoom, &[(3.0, 0.5), (6.0, 1.0), (14.0, 1.6)]);
    let country = curve(zoom, &[(0.0, 0.6), (4.0, 1.1), (10.0, 2.0), (14.0, 2.6)]);
    list.line(Kind::RegionBoundary, c.region_boundary, region, 4.0);
    list.line(Kind::CountryBoundary, c.boundary, country, 0.0);
    list.0
}

impl Painter {
    fn roads(&mut self, theme: &Theme, zoom: f32, level: Level) {
        let c = &theme.colors;
        let tone = |color: Color| match level {
            Level::Tunnel => color.mix(c.land, 0.55),
            Level::Ground | Level::Bridge => color,
        };
        let colors = |road| match road {
            Road::Motorway => (c.motorway, c.motorway_casing),
            Road::Trunk | Road::Link => (c.trunk, c.trunk_casing),
            Road::Primary => (c.primary, c.primary_casing),
            _ => (c.road, c.road_casing),
        };
        // An edge around a hairline would only make it look blurred.
        let has_edge = |width: f32| width >= 1.2;

        let edge = curve(zoom, &[(4.0, 0.8), (12.0, 1.4), (16.0, 2.0), (20.0, 4.0)]);
        for road in ROADS {
            let width = road_width(road, zoom);
            if has_edge(width) && !matches!(road, Road::Path | Road::Rail) {
                let color = tone(colors(road).1);
                self.line(Kind::Road(level, road), color, width + edge, 0.0);
            }
        }
        for road in ROADS {
            let width = road_width(road, zoom);
            let (color, dash) = match road {
                Road::Path => (c.path, curve(zoom, &[(13.0, 2.0), (18.0, 5.0)])),
                Road::Rail => (c.rail, 0.0),
                _ if has_edge(width) => (colors(road).0, 0.0),
                _ => (colors(road).1, 0.0),
            };
            self.line(Kind::Road(level, road), tone(color), width, dash);
        }
    }
}

/// Width of a road in logical pixels, or zero when it is too small to show.
pub(crate) fn road_width(road: Road, zoom: f32) -> f32 {
    let stops: &[(f32, f32)] = match road {
        Road::Motorway => &[
            (4.5, 0.4),
            (8.0, 1.5),
            (10.0, 2.4),
            (12.0, 3.6),
            (14.0, 7.0),
            (16.0, 15.0),
            (20.0, 90.0),
        ],
        Road::Trunk => &[
            (5.5, 0.4),
            (9.0, 1.5),
            (12.0, 3.2),
            (14.0, 6.0),
            (16.0, 14.0),
            (20.0, 84.0),
        ],
        Road::Primary => &[
            (7.5, 0.4),
            (10.0, 1.5),
            (12.0, 2.8),
            (14.0, 5.5),
            (16.0, 13.0),
            (20.0, 80.0),
        ],
        Road::Link => &[
            (10.0, 0.5),
            (12.0, 1.5),
            (14.0, 3.6),
            (16.0, 9.0),
            (20.0, 54.0),
        ],
        Road::Secondary => &[
            (9.0, 0.4),
            (12.0, 2.1),
            (14.0, 4.8),
            (16.0, 12.0),
            (20.0, 74.0),
        ],
        Road::Tertiary => &[
            (10.5, 0.4),
            (12.0, 1.4),
            (14.0, 4.0),
            (16.0, 11.0),
            (20.0, 68.0),
        ],
        Road::Minor => &[
            (11.8, 0.3),
            (13.0, 1.2),
            (14.0, 2.6),
            (16.0, 9.0),
            (20.0, 60.0),
        ],
        Road::Service => &[(13.2, 0.3), (14.0, 1.0), (16.0, 4.5), (20.0, 30.0)],
        Road::Path => &[(13.8, 0.4), (16.0, 1.4), (18.0, 2.6), (20.0, 6.0)],
        Road::Rail => &[(8.5, 0.4), (12.0, 1.0), (16.0, 2.0), (20.0, 5.0)],
    };
    curve(zoom, stops)
}

/// Interpolates between `(zoom, width)` stops so widths grow in step with the map.
///
/// Nothing is shown before the first stop.
pub(crate) fn curve(zoom: f32, stops: &[(f32, f32)]) -> f32 {
    let Some(next) = stops.iter().position(|(at, _)| zoom < *at) else {
        return stops.last().map_or(0.0, |(_, width)| *width);
    };
    let Some(previous) = next.checked_sub(1) else {
        return 0.0;
    };
    let ((z0, w0), (z1, w1)) = (stops[previous], stops[next]);
    w0 * (w1 / w0).powf((zoom - z0) / (z1 - z0))
}

/// Rises from zero to one between two zoom levels.
pub(crate) fn ramp(zoom: f32, from: f32, to: f32) -> f32 {
    ((zoom - from) / (to - from)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_its_own_index() {
        let roads = [Level::Tunnel, Level::Ground, Level::Bridge]
            .into_iter()
            .flat_map(|level| ROADS.map(|road| Kind::Road(level, road)));
        let indices: Vec<_> = AREAS_AND_LINES
            .into_iter()
            .chain(roads)
            .map(Kind::index)
            .collect();
        assert_eq!(indices, (0..Kind::COUNT).collect::<Vec<_>>());
    }

    #[test]
    fn curves_hit_their_stops() {
        let stops = [(10.0, 1.0), (12.0, 4.0)];
        assert_eq!(curve(9.9, &stops), 0.0);
        assert_eq!(curve(10.0, &stops), 1.0);
        assert!((curve(11.0, &stops) - 2.0).abs() < 1e-5);
        assert_eq!(curve(15.0, &stops), 4.0);
    }

    #[test]
    fn bigger_roads_are_wider() {
        for zoom in 14..=20 {
            let width = |road| road_width(road, zoom as f32);
            assert!(width(Road::Motorway) > width(Road::Secondary));
            assert!(width(Road::Secondary) > width(Road::Minor));
            assert!(width(Road::Minor) > width(Road::Path));
        }
    }
}
