//! Draws the board's picture, as an arcade monitor shows it or as plain pixels.

use crate::settings::Picture;
use anyhow::{Context, Result, ensure};

/// Proportions of the picture. Cabinets have a 4:3 tube, which stands on its
/// side for upright games, whatever the number of pixels the board draws.
pub(crate) fn shape((width, height): (u32, u32), square_pixels: bool) -> (u32, u32) {
    match (square_pixels, height > width) {
        (true, _) => (width, height),
        (false, true) => (3, 4),
        (false, false) => (4, 3),
    }
}

/// The largest area of this shape in the middle of a window: x, y, width, height.
pub(crate) fn fit((w, h): (u32, u32), (sw, sh): (u32, u32)) -> [f32; 4] {
    let scale = (w as f32 / sw as f32).min(h as f32 / sh as f32);
    let width = (sw as f32 * scale).round().max(1.);
    let height = (sh as f32 * scale).round().max(1.);
    [
        ((w as f32 - width) * 0.5).floor(),
        ((h as f32 - height) * 0.5).floor(),
        width,
        height,
    ]
}

/// A window with a whole number of rows for each line of the game, as large as
/// fits well on the monitor.
pub(crate) fn window_size(
    (width, height): (u32, u32),
    (sw, sh): (u32, u32),
    (mw, mh): (u32, u32),
) -> (u32, u32) {
    // The lines of an upright tube run from top to bottom.
    let upright = height > width;
    let lines = width.min(height);
    let size = |n: u32| {
        if upright {
            (lines * n, (lines * n * sh).div_ceil(sw))
        } else {
            ((lines * n * sw).div_ceil(sh), lines * n)
        }
    };
    (2..=16)
        .map(size)
        .take_while(|&(w, h)| w * 4 <= mw * 3 && h * 4 <= mh * 3)
        .last()
        .unwrap_or(size(2))
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct View {
    origin: [f32; 2],
    size: [f32; 2],
    upright: f32,
    encode: f32,
    stripe: f32,
    stripes: f32,
}

pub(crate) struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    frame: wgpu::Texture,
    halo: wgpu::TextureView,
    view: wgpu::Buffer,
    scatter: (wgpu::RenderPipeline, wgpu::BindGroup),
    tube: (wgpu::RenderPipeline, wgpu::BindGroup),
    sharp: (wgpu::RenderPipeline, wgpu::BindGroup),
    encode: bool,
}

impl Renderer {
    pub async fn new(
        adapter: &wgpu::Adapter,
        (width, height): (u32, u32),
        format: wgpu::TextureFormat,
    ) -> Result<Self> {
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;
        let texture = |label, (width, height), format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let frame = texture(
            "board picture",
            (width, height),
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureUsages::COPY_DST,
        );
        const HALO: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
        let halo = texture(
            "scattered light",
            (width.div_ceil(4), height.div_ceil(4)),
            HALO,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: size_of::<View>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("picture.wgsl"));
        let frame_view = frame.create_view(&Default::default());
        let pass = |name: &str, format: wgpu::TextureFormat, uses: &[u32]| {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("cover"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(name),
                    targets: &[Some(format.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            });
            let entries: Vec<_> = uses
                .iter()
                .map(|&binding| wgpu::BindGroupEntry {
                    binding,
                    resource: match binding {
                        0 => wgpu::BindingResource::TextureView(&frame_view),
                        1 => view.as_entire_binding(),
                        2 => wgpu::BindingResource::TextureView(&halo),
                        _ => wgpu::BindingResource::Sampler(&sampler),
                    },
                })
                .collect();
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(name),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            (pipeline, binding)
        };
        Ok(Self {
            scatter: pass("scatter", HALO, &[0, 3]),
            tube: pass("tube", format, &[0, 1, 2, 3]),
            sharp: pass("sharp", format, &[0, 1]),
            encode: !format.is_srgb(),
            device,
            queue,
            frame,
            halo,
            view,
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Draw `pixels` (RGBA) to an `area` of the target and black around it.
    pub fn draw(
        &self,
        look: Picture,
        pixels: &[u8],
        target: &wgpu::TextureView,
        area: [f32; 4],
    ) -> Result<()> {
        let size = self.frame.size();
        ensure!(
            pixels.len() == (size.width * size.height * 4) as usize,
            "the board changed its picture size"
        );
        self.queue.write_texture(
            self.frame.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.width * 4),
                rows_per_image: None,
            },
            size,
        );
        let [x, y, width, height] = area;
        let upright = size.height > size.width;
        // About as many stripes as a real tube has, but whole pixels wide. A
        // small window can't show them, only a coarse pattern.
        let long = width.max(height);
        let view = View {
            origin: [x, y],
            size: [width, height],
            upright: f32::from(upright),
            encode: f32::from(self.encode),
            stripe: (long / 1800.).round().max(1.),
            stripes: 0.3 * ((long - 500.) / 500.).clamp(0., 1.),
        };
        self.queue
            .write_buffer(&self.view, 0, bytemuck::bytes_of(&view));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = |(pipeline, binding): &(wgpu::RenderPipeline, wgpu::BindGroup),
                        target: &wgpu::TextureView,
                        area: Option<[f32; 4]>| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if let Some([x, y, width, height]) = area {
                pass.set_viewport(x, y, width, height, 0., 1.);
            }
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, binding, &[]);
            pass.draw(0..3, 0..1);
        };
        match look {
            Picture::Crt => {
                pass(&self.scatter, &self.halo, None);
                pass(&self.tube, target, Some(area));
            }
            Picture::Sharp => pass(&self.sharp, target, Some(area)),
        }
        self.queue.submit([encoder.finish()]);
        Ok(())
    }
}

/// What a window of this size would show, as RGBA bytes.
pub(crate) fn render(
    look: Picture,
    square_pixels: bool,
    pixels: &[u8],
    size: (u32, u32),
    (width, height): (u32, u32),
) -> Result<Vec<u8>> {
    ensure!(
        (1..=8192).contains(&width) && (1..=8192).contains(&height),
        "a picture can be 1 to 8192 pixels wide and high"
    );
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .context("No graphics driver")?;
    let renderer = pollster::block_on(Renderer::new(&adapter, size, FORMAT))?;
    let extent = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let target = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    renderer.draw(
        look,
        pixels,
        &target.create_view(&Default::default()),
        fit((width, height), shape(size, square_pixels)),
    )?;
    let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("snapshot"),
        size: u64::from(stride) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        extent,
    );
    renderer.queue.submit([encoder.finish()]);
    let (done, result) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| _ = done.send(r));
    renderer.device.poll(wgpu::PollType::Wait)?;
    result.recv()??;
    let mapped = buffer.slice(..).get_mapped_range();
    Ok(mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| &row[..width as usize * 4])
        .copied()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_board_fills_a_four_by_three_tube() {
        assert_eq!(shape((384, 224), false), (4, 3));
        assert_eq!(shape((224, 448), false), (3, 4));
        assert_eq!(shape((224, 448), true), (224, 448));
        assert_eq!(fit((1920, 1080), (3, 4)), [555., 0., 810., 1080.]);
        assert_eq!(fit((1280, 1024), (4, 3)), [0., 32., 1280., 960.]);
        assert_eq!(fit((0, 0), (4, 3)), [-1., -1., 1., 1.]);
    }

    #[test]
    fn windows_open_with_whole_lines() {
        let size = |frame, monitor| window_size(frame, shape(frame, false), monitor);
        assert_eq!(size((384, 224), (3840, 2160)), (2091, 1568));
        assert_eq!(size((320, 240), (1920, 1080)), (960, 720));
        assert_eq!(size((224, 448), (1920, 1080)), (448, 598));
        // A tiny or unknown monitor still gets a usable window.
        assert_eq!(size((320, 240), (0, 0)), (640, 480));
    }

    fn light(byte: u8) -> f64 {
        let c = f64::from(byte) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    /// Rendering needs some graphics driver, if only a software one.
    fn draw(look: Picture, pixels: &[u8], size: (u32, u32), to: (u32, u32)) -> Option<Vec<u8>> {
        // Starting Vulkan while another thread shuts it down crashes in its
        // loader, so tests draw one at a time. The player starts it only once.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        match render(look, false, pixels, size, to) {
            Err(e) if e.to_string() == "No graphics driver" => {
                eprintln!("skipped: {e}");
                None
            }
            result => Some(result.unwrap()),
        }
    }

    #[test]
    fn the_tube_is_as_bright_as_the_picture_at_any_size() {
        for (size, to) in [
            ((64, 48), (192, 144)),
            ((64, 48), (1000, 750)),
            ((48, 64), (333, 444)),
        ] {
            for level in [20, 90, 160, 220] {
                let frame = [level, level, level, 255].repeat(64 * 48);
                let Some(out) = draw(Picture::Crt, &frame, size, to) else {
                    return;
                };
                // Whole lines and stripes away from the edges.
                let (w, h) = (to.0 as usize, to.1 as usize);
                for channel in 0..3 {
                    let (mut sum, mut n) = (0., 0.);
                    for y in h / 4..h / 4 * 3 {
                        for x in w / 4..w / 4 * 3 {
                            sum += light(out[(y * w + x) * 4 + channel]);
                            n += 1.;
                        }
                    }
                    let ratio = sum / n / light(level);
                    assert!((0.96..1.04).contains(&ratio), "{to:?} {level}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn lines_are_apart_when_dim_and_run_along_the_tube() {
        let frame = [100, 100, 100, 255].repeat(64 * 48);
        let sums = |out: &[u8], w: usize, down: bool| -> (f64, f64) {
            let mut lines = vec![0.; if down { out.len() / 4 / w } else { w }];
            for (i, p) in out.chunks(4).enumerate() {
                lines[if down { i / w } else { i % w }] += light(p[1]);
            }
            let middle = &lines[lines.len() / 4..lines.len() / 4 * 3];
            let high = middle.iter().copied().fold(0., f64::max);
            (high, middle.iter().copied().fold(high, f64::min))
        };
        // Six window rows to a line, first lying and then upright.
        let Some(out) = draw(Picture::Crt, &frame, (64, 48), (384, 288)) else {
            return;
        };
        let (high, low) = sums(&out, 384, true);
        assert!(low < high * 0.6, "{low} {high}");
        let (high, low) = sums(&out, 384, false);
        assert!(low > high * 0.9, "{low} {high}");
        let out = draw(Picture::Crt, &frame, (48, 64), (288, 384)).unwrap();
        let (high, low) = sums(&out, 288, false);
        assert!(low < high * 0.6, "{low} {high}");
    }

    #[test]
    fn sharp_pixels_are_exact_at_whole_sizes_and_blend_only_at_edges() {
        let frame: Vec<u8> = (0..64 * 48)
            .flat_map(|i| [(i * 7) as u8, (i * 13) as u8, (i / 5) as u8, 255])
            .collect();
        let Some(out) = draw(Picture::Sharp, &frame, (64, 48), (256, 192)) else {
            return;
        };
        for (i, p) in out.chunks(4).enumerate() {
            let (x, y) = (i % 256 / 4, i / 256 / 4);
            assert_eq!(p, &frame[(y * 64 + x) * 4..][..4], "{x},{y}");
        }
        // At 2.5 times the size, two of five window pixels are plain copies.
        let out = draw(Picture::Sharp, &frame, (64, 48), (160, 120)).unwrap();
        for (x, y) in [(0, 0), (5, 5), (155, 115), (54, 109)] {
            let source = (y * 2 / 5) * 64 + x * 2 / 5;
            assert_eq!(out[(y * 160 + x) * 4..][..4], frame[source * 4..][..4]);
        }
    }
}
