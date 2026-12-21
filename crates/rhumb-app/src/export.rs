//! Saving the chosen route as a GPX file or as a picture of the map.

use crate::app::{App, Message as AppMessage};
use crate::directions::{Directions, Message, Trip};
use iced::{Task, window};
use rhumb_geo::LonLat;
use rhumb_store::Way;
use std::io::Cursor;

/// Long enough for the window to be drawn without its panels.
const CAPTURE_DELAY: std::time::Duration = std::time::Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Gpx,
    Picture,
}

impl App {
    pub fn export_route(&mut self, export: Export) -> Task<AppMessage> {
        let Some(way) = self.directions.as_ref().and_then(way) else {
            return Task::none();
        };
        match export {
            Export::Gpx => match rhumb_store::export_way(&way) {
                Ok(bytes) => save(&way.name, tr!("gpx-file"), "gpx", bytes),
                Err(error) => {
                    tracing::warn!(%error, "could not write a route");
                    self.export_done(Err(tr!("file-not-made").to_owned()));
                    Task::none()
                }
            },
            Export::Picture => {
                // The panels are hidden while the window is captured, the credits are not.
                self.capturing = true;
                // The window is captured once it has been drawn without them.
                Task::perform(tokio::time::sleep(CAPTURE_DELAY), move |()| {
                    Message::Capture(way.name.clone()).into()
                })
            }
        }
    }

    pub fn capture(name: String) -> Task<AppMessage> {
        window::latest()
            .and_then(window::screenshot)
            .map(move |shot| Message::Shot(name.clone(), shot).into())
    }

    pub fn shot(&mut self, name: String, shot: window::Screenshot) -> Task<AppMessage> {
        self.capturing = false;
        let window::Screenshot { rgba, size, .. } = shot;
        let png = image::RgbaImage::from_raw(size.width, size.height, rgba.to_vec())
            .ok_or_else(|| "the picture is incomplete".to_owned())
            .and_then(|picture| {
                let mut bytes = Vec::new();
                picture
                    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
                    .map_err(|error| error.to_string())?;
                Ok(bytes)
            });
        match png {
            Ok(bytes) => save(&name, tr!("png-picture"), "png", bytes),
            Err(error) => {
                tracing::warn!(%error, "could not make a picture");
                self.export_done(Err(tr!("picture-not-made").to_owned()));
                Task::none()
            }
        }
    }

    pub fn export_done(&mut self, result: Result<Option<String>, String>) {
        if let Some(directions) = &mut self.directions {
            directions.notice = match result {
                Ok(Some(file)) => Some(tr!("saved", file = file)),
                Ok(None) => None,
                Err(problem) => Some(problem),
            };
        }
    }
}

/// The chosen route or journey, ready to be written down.
fn way(directions: &Directions) -> Option<Way> {
    let stops: Vec<(String, LonLat)> = directions
        .stops
        .iter()
        .flatten()
        .map(|place| (place.name.clone(), place.position))
        .collect();
    let name = match (stops.first(), stops.last()) {
        (Some((from, _)), Some((to, _))) if stops.len() > 1 => {
            tr!("route-name", from = from.as_str(), to = to.as_str())
        }
        _ => tr!("route").to_owned(),
    };
    let (path, instructions) = match &directions.trip {
        Trip::Ready { routes, chosen, .. } => {
            let route = &routes.get(*chosen)?.route;
            let instructions = route
                .steps
                .iter()
                .filter_map(|step| Some((step.text.clone(), *route.path.get(step.at)?)))
                .collect();
            (route.path.clone(), instructions)
        }
        Trip::Transit {
            journeys, chosen, ..
        } => {
            let journey = &journeys.get(*chosen)?.journey;
            let path = journey
                .legs
                .iter()
                .flat_map(|leg| leg.path.clone())
                .collect();
            let instructions = journey
                .legs
                .iter()
                .map(|leg| {
                    let to = leg.to.name.as_deref().unwrap_or(tr!("the-destination"));
                    let text = match &leg.ride {
                        Some(ride) => {
                            tr!(
                                "ride-to",
                                line = ride.line.name.as_str(),
                                towards = ride.headsign.as_str(),
                                to = to
                            )
                        }
                        None => tr!("walk-to", to = to),
                    };
                    (text, leg.from.position)
                })
                .collect();
            (path, instructions)
        }
        _ => return None,
    };
    Some(Way {
        name,
        stops,
        path,
        instructions,
    })
}

/// Asks where to keep a file, and writes it there.
fn save(name: &str, kind: &str, extension: &str, bytes: Vec<u8>) -> Task<AppMessage> {
    let file: String = name
        .chars()
        .map(|c| if r#"/\:*?"<>|"#.contains(c) { '-' } else { c })
        .collect();
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(tr!("save-title", name = name))
        .set_file_name(format!("{}.{extension}", file.trim()))
        .add_filter(kind, &[extension]);
    Task::perform(
        async move {
            let Some(handle) = dialog.save_file().await else {
                return Ok(None);
            };
            match handle.write(&bytes).await {
                Ok(()) => Ok(Some(handle.file_name())),
                Err(error) => {
                    tracing::warn!(%error, "could not write a file");
                    Err(tr!("not-saved", file = handle.file_name()))
                }
            }
        },
        |result| Message::Exported(result).into(),
    )
}
