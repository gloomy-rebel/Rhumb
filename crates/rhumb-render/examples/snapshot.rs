//! Draws a view of the map to a PNG file without opening a window.
//!
//! `cargo run -p rhumb-render --example snapshot -- out.png 13.4 52.52 12 [bearing] [style] [tilt]`
//!
//! Set `RHUMB_TIMING=1` to also measure how long frames take while the map moves.

use anyhow::{Context, Result, bail};
use rhumb_geo::{Camera, LonLat, Viewport};
use rhumb_render::{Area, GlassPanel, Map, Renderer, Theme, TileData};
use rhumb_tiles::{Cache, Source, SourceConfig, TileLoader};
use std::time::{Duration, Instant};

const WIDTH: u32 = 1200;
const HEIGHT: u32 = 800;
const SCALE: u32 = 2;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, lon, lat, zoom, rest @ ..] = args.as_slice() else {
        bail!("expected: out.png longitude latitude zoom [bearing] [style] [tilt]");
    };
    let mut camera = Camera::new(LonLat::new(lon.parse()?, lat.parse()?), zoom.parse()?);
    let viewport = Viewport::new(f64::from(WIDTH), f64::from(HEIGHT));
    if let Some(bearing) = rest.first() {
        camera.bearing = bearing.parse::<f64>()?.to_radians();
    }
    if let Some(tilt) = rest.get(2) {
        camera.pitch = tilt.parse::<f64>()?.to_radians();
    }
    camera.constrain(viewport);
    let theme = match rest.get(1).map(String::as_str) {
        None | Some("daylight") => Theme::daylight(),
        Some("midnight") => Theme::midnight(),
        Some("quiet") => Theme::quiet(),
        Some(other) => bail!("unknown style {other}"),
    };

    let config = SourceConfig {
        url: "https://tiles.openfreemap.org/planet".into(),
        user_agent: concat!("rhumb-snapshot/", env!("CARGO_PKG_VERSION")).into(),
    };
    let cache = Cache::open(
        &std::env::temp_dir().join("rhumb-snapshot.sqlite3"),
        500_000_000,
    )?;
    let source = Source::new(config, Some(cache))?;
    let runtime = tokio::runtime::Handle::current();
    let (loader, mut finished) =
        TileLoader::new(runtime, std::sync::Arc::new(source), |id, tile| {
            TileData::new(id.z, tile, "en")
        });
    let mut map = Map::new(theme);
    let started = Instant::now();
    loop {
        let missing = map.missing_tiles(&camera, viewport);
        if missing.is_empty() {
            break;
        }
        loader.want(&missing);
        let loaded = tokio::time::timeout(Duration::from_secs(30), finished.recv())
            .await
            .context("the map service did not answer in time")?
            .context("the loader stopped")?;
        map.insert_tile(loaded.id, loaded.value);
    }
    eprintln!("tiles ready after {:?}", started.elapsed());

    let started = Instant::now();
    let (frame, _) = map.frame(&camera, viewport, f32::INFINITY);
    eprintln!("first frame laid out in {:?}", started.elapsed());
    let started = Instant::now();
    for _ in 0..20 {
        map.frame(&camera, viewport, 0.016);
    }
    eprintln!("later frames laid out in {:?}", started.elapsed() / 20);

    let instance = wgpu::Instance::default();
    let adapter = instance.request_adapter(&Default::default()).await?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            // The same limit that the app has to work with.
            required_limits: wgpu::Limits {
                max_bind_groups: 2,
                ..Default::default()
            },
            ..Default::default()
        })
        .await?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = Renderer::new(&device, &queue, format);
    let size = wgpu::Extent3d {
        width: WIDTH * SCALE,
        height: HEIGHT * SCALE,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let area = Area {
        width: WIDTH as f32,
        height: HEIGHT as f32,
        scale: SCALE as f32,
    };
    let panel = GlassPanel {
        x: 20.0,
        y: 20.0,
        width: 320.0,
        height: 90.0,
        radius: 18.0,
    };
    renderer.prepare(&device, &queue, &frame, area, &[panel]);
    if std::env::var_os("RHUMB_TIMING").is_some() {
        let view = target.create_view(&Default::default());
        let mut times = Vec::new();
        for step in 0..300 {
            let started = Instant::now();
            let mut moving = camera;
            moving.bearing += f64::from(step) * 0.004;
            moving.zoom -= f64::from(step) * 0.002;
            let (frame, _) = map.frame(&moving, viewport, 0.016);
            renderer.prepare(&device, &queue, &frame, area, &[panel]);
            let mut encoder = device.create_command_encoder(&Default::default());
            let all = (0, 0, size.width, size.height);
            renderer.render(&mut encoder, &view, (0.0, 0.0), all);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely())?;
            times.push(started.elapsed());
        }
        times.sort();
        let at = |percent: usize| times[(times.len() - 1) * percent / 100];
        eprintln!(
            "{}x{} frames: median {:.1?}, 95% within {:.1?}, slowest {:.1?}",
            size.width,
            size.height,
            at(50),
            at(95),
            at(100),
        );
        renderer.prepare(&device, &queue, &frame, area, &[panel]);
    }
    let bytes_per_row = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(bytes_per_row) * u64::from(size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let view = target.create_view(&Default::default());
    renderer.render(
        &mut encoder,
        &view,
        (0.0, 0.0),
        (0, 0, size.width, size.height),
    );
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &output,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    output.map_async(wgpu::MapMode::Read, .., |result| {
        result.expect("the finished picture can be read");
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let pixels: Vec<u8> = output
        .get_mapped_range(..)
        .chunks(bytes_per_row as usize)
        .flat_map(|row| row[..size.width as usize * 4].to_vec())
        .collect();
    image::save_buffer(
        path,
        &pixels,
        size.width,
        size.height,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(())
}
