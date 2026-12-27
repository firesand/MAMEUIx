//! Native arcade player. The board's refresh rate drives emulation independently
//! of window redraws and the host's display refresh rate.

use crate::{gamepads::Gamepads, state};
use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rmame_core::{AUDIO_SAMPLE_RATE, ArcadeInput, Machine, PlatformKind};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

pub(crate) fn play(
    machine: Box<dyn Machine>,
    muted: bool,
    maximize: bool,
    pads: bool,
    state_dir: Option<PathBuf>,
    window_frames: Option<u32>,
) -> Result<()> {
    let events = EventLoop::new().context("Opening display")?;
    let mut player = Player {
        period: Duration::from_secs_f64(1.0 / machine.metadata().refresh_hz),
        next: Instant::now(),
        machine,
        screen: None,
        keys: Keys::default(),
        pads: pads.then(Gamepads::new),
        state_dir,
        window_frames,
        paused: false,
        notice_until: None,
        audio: None,
        muted,
        maximize,
        samples: Vec::new(),
        error: None,
    };
    events.run_app(&mut player)?;
    player.error.map_or(Ok(()), Err)
}

#[derive(Default)]
struct Keys {
    held: HashSet<KeyCode>,
    // Keep taps shorter than one frame, particularly the coin and start keys.
    pressed: HashSet<KeyCode>,
    motion: [f64; 2],
    panels: crate::panels::Panels,
}

impl Keys {
    fn sample(&mut self) -> ArcadeInput {
        use KeyCode::*;
        let active = |k| self.held.contains(&k) || self.pressed.contains(&k);
        let mut input = ArcadeInput::default();
        input.p1.coin = active(Digit5);
        input.p1.start = active(Digit1);
        input.p1.select = active(Digit3);
        input.service = active(Digit9);
        input.test = active(F2);
        input.p1.up = active(ArrowUp);
        input.p1.down = active(ArrowDown);
        input.p1.left = active(ArrowLeft);
        input.p1.right = active(ArrowRight);
        input.p1.buttons = [KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN].map(active);
        for (button, key) in input
            .p1
            .buttons
            .iter_mut()
            .zip([Numpad4, Numpad5, Numpad6, Numpad1, Numpad2, Numpad3])
        {
            *button |= active(key);
        }
        input.p2.coin = active(Digit6);
        input.p3.coin = active(Digit7);
        input.p2.start = active(Digit2);
        input.p2.select = active(Digit4);
        input.p2.up = active(KeyW);
        input.p2.down = active(KeyS);
        input.p2.left = active(KeyA);
        input.p2.right = active(KeyD);
        input.p2.buttons = [KeyG, KeyH, KeyJ, KeyK, KeyL, Semicolon].map(active);
        for (i, key) in [
            KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN,
            KeyZ, KeyX, KeyT, KeyV, Space,
        ]
        .into_iter()
        .enumerate()
        {
            if active(key) {
                input.mahjong[i / 7] |= 1 << (i % 7);
            }
        }
        for (count, delta) in input.motion.iter_mut().zip(&mut self.motion) {
            *count = *delta as i16;
            *delta -= f64::from(*count);
        }
        input.touch = self.panels.sample();
        self.pressed.clear();
        input
    }
}

struct Player {
    machine: Box<dyn Machine>,
    screen: Option<Screen>,
    keys: Keys,
    pads: Option<Gamepads>,
    state_dir: Option<PathBuf>,
    window_frames: Option<u32>,
    paused: bool,
    notice_until: Option<Instant>,
    period: Duration,
    next: Instant,
    audio: Option<Audio>,
    muted: bool,
    maximize: bool,
    samples: Vec<i16>,
    error: Option<anyhow::Error>,
}

impl Player {
    fn resync(&mut self) {
        self.keys = Keys::default();
        if let Some(audio) = &self.audio {
            audio.queue.lock().unwrap().clear();
        }
        self.next = Instant::now();
    }

    fn title(&self, note: &str) {
        if let Some(screen) = &self.screen {
            let pause = if self.paused { " [paused]" } else { "" };
            screen.window.set_title(&format!(
                "rmame - {}{pause}{note}",
                self.machine.metadata().description
            ));
        }
    }

    fn quick_state(&mut self, save: bool) {
        let base = self.state_dir.as_deref();
        let result = if save {
            state::save(base, &*self.machine)
        } else {
            state::load(base, &mut *self.machine)
        };
        match result {
            Ok(path) => {
                let note = if save { "saved" } else { "loaded" };
                eprintln!("{note} {}", path.display());
                self.title(&format!(" [{note}]"));
                if !save {
                    self.resync();
                    if let Some(screen) = &self.screen {
                        screen.window.request_redraw();
                    }
                }
            }
            Err(err) => {
                eprintln!("Quick state failed ({err:#})");
                self.title(if save {
                    " [save failed]"
                } else {
                    " [load failed]"
                });
            }
        }
        self.notice_until = Some(Instant::now() + Duration::from_secs(2));
    }
}

impl ApplicationHandler for Player {
    fn device_event(
        &mut self,
        _: &ActiveEventLoop,
        _: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        if let winit::event::DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && !self.paused
            && self.screen.as_ref().is_some_and(|s| s.window.has_focus())
        {
            let [x, y] = &mut self.keys.motion;
            match self.machine.metadata().short_name {
                "irrmaze" => {
                    *x += dx * 0.1;
                    *y += dy * 0.1;
                }
                "popbounc" => *x += dx * 0.25,
                _ => (),
            }
        }
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_some() {
            return;
        }
        match pollster::block_on(Screen::open(events, &*self.machine, self.maximize)) {
            Ok(screen) => self.screen = Some(screen),
            Err(err) => {
                self.error = Some(err);
                return events.exit();
            }
        }
        if !self.muted {
            match Audio::open() {
                Ok(audio) => self.audio = Some(audio),
                Err(err) => eprintln!("Sound unavailable, continuing muted ({err:#})"),
            }
        }
        self.next = Instant::now();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(screen) = self.screen.as_mut() else {
            return;
        };
        let name = self.machine.metadata().short_name;
        if matches!(name, "ppsatan" | "mmmbanc") {
            self.keys.panels.event(
                &event,
                screen.config.width,
                screen.config.height,
                name == "mmmbanc",
            );
        }
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Focused(false) => self.keys = Keys::default(),
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                let PhysicalKey::Code(key) = event.physical_key else {
                    return;
                };
                if !event.state.is_pressed() {
                    self.keys.held.remove(&key);
                } else if key == KeyCode::Escape {
                    events.exit();
                } else if key == KeyCode::F3 {
                    self.machine.reset();
                    self.paused = false;
                    self.resync();
                    self.title("");
                } else if key == KeyCode::KeyP {
                    self.paused = !self.paused;
                    self.resync();
                    self.title("");
                } else if matches!(key, KeyCode::F5 | KeyCode::F7) {
                    self.quick_state(key == KeyCode::F5);
                } else {
                    self.keys.held.insert(key);
                    self.keys.pressed.insert(key);
                }
            }
            WindowEvent::Resized(size) => screen.resize(size),
            WindowEvent::RedrawRequested => {
                if let Err(err) = screen.draw(self.machine.framebuffer_rgba()) {
                    self.error = Some(err);
                    events.exit();
                }
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // run_app consumes the event loop. EGL can still send protocol
        // requests in eglTerminate, so release wgpu before winit disconnects
        // the Wayland display, including when exit originated from Esc.
        self.audio.take();
        self.screen.take();
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(screen) = &self.screen else { return };
        let now = Instant::now();
        if self.notice_until.is_some_and(|end| now >= end) {
            self.notice_until = None;
            self.title("");
        }
        if self.paused {
            events.set_control_flow(
                self.notice_until
                    .map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            );
            return;
        }
        // Avoid replaying an entire desktop suspension or a long window drag.
        if now > self.next + 3 * self.period {
            self.next = now;
        }
        if now >= self.next {
            while self.next <= now {
                let mut input = self.keys.sample();
                if let Some(pads) = &mut self.pads {
                    pads.sample(&mut input);
                }
                self.machine.run_frame(&input);
                self.samples.clear();
                self.machine.take_audio_samples(&mut self.samples);
                if let Some(audio) = &self.audio {
                    audio.push(&self.samples);
                }
                self.next += self.period;
                if let Some(remaining) = &mut self.window_frames {
                    *remaining -= 1;
                    if *remaining == 0 {
                        eprintln!("Window test complete. {}", self.machine.debug_summary());
                        events.exit();
                        return;
                    }
                }
            }
            screen.window.request_redraw();
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next));
    }
}

struct Audio {
    _stream: cpal::Stream,
    queue: Arc<Mutex<VecDeque<i16>>>,
}

impl Audio {
    fn open() -> Result<Self> {
        let host = cpal::default_host();
        let default =
            || Self::open_device(host.default_output_device().context("No audio device")?);
        let named = |name: &str| -> Result<Self> {
            let device = host
                .devices()?
                .find(|d| d.name().is_ok_and(|s| s == name))
                .with_context(|| format!("Audio device {name:?} unavailable"))?;
            Self::open_device(device)
        };
        if let Some(name) = std::env::var_os("RMAME_AUDIO_DEVICE") {
            return match name.to_str().context("Invalid audio device name")? {
                "default" => default(),
                name => named(name),
            };
        }
        // Access the named ALSA PipeWire PCM directly on an active desktop.
        // The ALSA default may be a broken Pulse bridge. If the daemon goes
        // away or the plugin isn't installed, retain the normal default path.
        let live = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .is_some_and(|dir| dir.join("pipewire-0").exists());
        if live {
            named("pipewire").or_else(|_| default())
        } else {
            default().or_else(|_| named("pipewire"))
        }
    }

    fn open_device(device: cpal::Device) -> Result<Self> {
        let supported = device
            .supported_output_configs()?
            .filter(|c| c.channels() == 2)
            .filter_map(|c| c.try_with_sample_rate(cpal::SampleRate(AUDIO_SAMPLE_RATE)))
            .find(|c| {
                matches!(
                    c.sample_format(),
                    cpal::SampleFormat::F32 | cpal::SampleFormat::I16 | cpal::SampleFormat::U16
                )
            })
            .context("No 48 kHz stereo output")?;
        // Prime the stream with about two frames of silence.
        let queue = Arc::new(Mutex::new(VecDeque::from(vec![0i16; 3200])));
        let config = supported.config();
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => Self::stream::<f32>(&device, &config, queue.clone()),
            cpal::SampleFormat::I16 => Self::stream::<i16>(&device, &config, queue.clone()),
            cpal::SampleFormat::U16 => Self::stream::<u16>(&device, &config, queue.clone()),
            _ => unreachable!(),
        }?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            queue,
        })
    }

    fn stream<T: cpal::SizedSample + cpal::FromSample<i16>>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        queue: Arc<Mutex<VecDeque<i16>>>,
    ) -> Result<cpal::Stream> {
        Ok(device.build_output_stream(
            config,
            move |out: &mut [T], _| {
                let Ok(mut samples) = queue.try_lock() else {
                    out.fill(T::EQUILIBRIUM);
                    return;
                };
                for sample in out {
                    *sample = T::from_sample(samples.pop_front().unwrap_or(0));
                }
            },
            |err| eprintln!("Audio output error ({err})"),
            None,
        )?)
    }

    fn push(&self, samples: &[i16]) {
        // Cap latency at 100 ms even if the device stops pulling samples.
        const LIMIT: usize = AUDIO_SAMPLE_RATE as usize * 2 / 10;
        let mut queue = self.queue.lock().unwrap();
        queue.extend(samples);
        let drop_count = queue.len().saturating_sub(LIMIT);
        queue.drain(..drop_count);
    }
}

// A single oversized triangle covers the viewport. Integer texture reads
// preserve hard pixel edges without a filtering sampler or CPU-side scaling.
const SHADER: &str = r#"
struct Vertex { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@vertex fn vs(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = array(vec2f(0,0), vec2f(2,0), vec2f(0,2))[index];
    return Vertex(vec4f(uv * vec2f(2,-2) + vec2f(-1,1), 0, 1), uv);
}
@group(0) @binding(0) var frame: texture_2d<f32>;
@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    return textureLoad(frame, vec2i(v.uv * vec2f(textureDimensions(frame))), 0);
}
"#;

/// Picture size on the monitor. PGM squeezes 448 pixels into each line of a
/// 4:3 tube, which stands on its side for the shooters. Other boards are shown
/// with square pixels.
fn display_size(platform: PlatformKind, (width, height): (u32, u32)) -> (u32, u32) {
    match platform {
        PlatformKind::Pgm if height > width => (height * 3 / 4, height),
        PlatformKind::Pgm => (width, width * 3 / 4),
        _ => (width, height),
    }
}

struct Screen {
    shape: (u32, u32),
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    frame: wgpu::Texture,
    pipeline: wgpu::RenderPipeline,
    binding: wgpu::BindGroup,
    // Fields drop in declaration order. Keep the native window until after
    // the last GPU handle (and the underlying instance) has been released.
    window: Arc<Window>,
}

impl Screen {
    async fn open(events: &ActiveEventLoop, machine: &dyn Machine, maximize: bool) -> Result<Self> {
        let (width, height) = machine.screen_size();
        let shape = display_size(machine.metadata().platform, (width, height));
        let attrs = Window::default_attributes()
            .with_title(format!("rmame - {}", machine.metadata().description))
            .with_maximized(maximize)
            .with_inner_size(PhysicalSize::new(shape.0 * 2, shape.1 * 2));
        let window = Arc::new(events.create_window(attrs)?);
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("No compatible presentation surface")?;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);

        let frame = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("CAVE framebuffer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if config.format.is_srgb() {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: None,
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: None,
                targets: &[Some(config.format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &frame.create_view(&Default::default()),
                ),
            }],
        });
        Ok(Self {
            shape,
            window,
            surface,
            config,
            device,
            queue,
            frame,
            pipeline,
            binding,
        })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.config.width = size.width;
        self.config.height = size.height;
        if size.width != 0 && size.height != 0 {
            self.surface.configure(&self.device, &self.config);
        }
    }

    fn draw(&self, pixels: &[u8]) -> Result<()> {
        let (w, h) = (self.config.width, self.config.height);
        if w == 0 || h == 0 {
            return Ok(());
        }
        let output = match self.surface.get_current_texture() {
            Ok(output) => output,
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        };
        self.queue.write_texture(
            self.frame.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.frame.width() * 4),
                rows_per_image: None,
            },
            self.frame.size(),
        );
        let view = output.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let [x, y, width, height] = crate::panels::viewport(w, h, self.shape.0, self.shape.1);
            pass.set_viewport(x, y, width, height, 0., 1.);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.binding, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        output.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pgm_pictures_fill_a_four_by_three_monitor_in_whole_pixels() {
        // Three window pixels across and two down for each upright pixel.
        assert_eq!(display_size(PlatformKind::Pgm, (224, 448)), (336, 448));
        assert_eq!(display_size(PlatformKind::Pgm, (448, 224)), (448, 336));
        let size = |w, h| crate::panels::viewport(w, h, 336, 448);
        assert_eq!(size(672, 896), [0., 0., 672., 896.]);
        assert_eq!(size(1920, 1080), [555., 0., 810., 1080.]);
        assert_eq!(display_size(PlatformKind::Cave, (240, 320)), (240, 320));
    }

    #[test]
    fn panel_taps_and_fractional_mouse_motion_are_consumed_once() {
        let mut keys = Keys::default();
        keys.pressed
            .extend([KeyCode::KeyA, KeyCode::KeyJ, KeyCode::KeyT, KeyCode::Space]);
        keys.motion = [2.25, -1.5];
        let input = keys.sample();
        assert_eq!(input.mahjong, [1, 4, 20]);
        assert_eq!(input.motion, [2, -1]);
        keys.motion[1] -= 0.75;
        let next = keys.sample();
        assert_eq!(next.mahjong, [0; 3]);
        assert_eq!(next.motion, [0, -1]);
    }

    #[test]
    fn both_players_get_six_buttons_and_brief_taps_last_one_frame() {
        use KeyCode::*;
        let mut keys = Keys::default();
        keys.held.extend([
            KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyG, KeyH, KeyJ, KeyK, KeyL, Semicolon,
        ]);
        keys.pressed
            .extend([Digit5, Digit2, Digit3, Digit4, Digit7, Digit9, F2]);
        let input = keys.sample();
        assert_eq!(input.p1.buttons, [true; 6]);
        assert_eq!(input.p2.buttons, [true; 6]);
        assert!(
            input.p1.coin
                && input.p3.coin
                && input.p2.start
                && input.p1.select
                && input.p2.select
                && input.service
                && input.test
        );
        assert!(!keys.sample().p1.coin);
        keys.held = [Numpad2].into();
        assert_eq!(
            keys.sample().p1.buttons,
            [false, false, false, false, true, false]
        );
    }
}
