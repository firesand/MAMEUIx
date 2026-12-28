//! Native arcade player. The board's refresh rate drives emulation independently
//! of window redraws and the host's display refresh rate.

use crate::picture::{Renderer, fit, shape, window_size};
use crate::settings::{Picture, Settings};
use crate::{gamepads::Gamepads, sound::Sound, state};
use anyhow::{Context, Result};
use rmame_core::{ArcadeInput, Machine};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

pub(crate) fn play(
    machine: Box<dyn Machine>,
    settings: Settings,
    muted: bool,
    pads: bool,
    window_frames: Option<u32>,
) -> Result<()> {
    let events = EventLoop::new().context("Opening display")?;
    let mut player = Player {
        period: Duration::from_secs_f64(1.0 / machine.metadata().refresh_hz),
        next: Instant::now(),
        ahead: RunAhead::new(settings.run_ahead),
        machine,
        settings,
        screen: None,
        keys: Keys::default(),
        pads: pads.then(Gamepads::new),
        window_frames,
        paused: false,
        notice_until: None,
        sound: None,
        muted,
        samples: Vec::new(),
        pace: Pace::default(),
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
    /// Forget taps and motion meant for the game before a break in it. Keys
    /// still held go on counting, as F2 does through a reset.
    fn settle(&mut self) {
        self.pressed.clear();
        self.motion = [0.; 2];
        self.panels.settle();
    }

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

/// Shows the game a few frames into the future, as it will be if the controls
/// stay as they are, and then returns. Most games take two or three frames to
/// answer a button. This hides that time, but never changes the game itself.
struct RunAhead {
    frames: u8,
    picture: Vec<u8>,
    /// The picture is of the game as it is now.
    fresh: bool,
    /// Rises with each look ahead that takes too long and falls with the
    /// others, so that a hiccup doesn't count.
    strain: u32,
}

impl RunAhead {
    fn new(frames: u8) -> Self {
        Self {
            frames,
            picture: Vec::new(),
            fresh: false,
            strain: 0,
        }
    }

    /// Run one frame and take its sound, then look ahead.
    fn step(
        &mut self,
        machine: &mut dyn Machine,
        input: &ArcadeInput,
        samples: &mut Vec<i16>,
        period: Duration,
    ) -> Result<()> {
        machine.run_frame(input);
        samples.clear();
        machine.take_audio_samples(samples);
        if self.frames == 0 {
            return Ok(());
        }
        let start = Instant::now();
        let present = machine.save_state()?;
        let mut unheard = Vec::new();
        for _ in 0..self.frames {
            machine.run_frame(input);
            unheard.clear();
            machine.take_audio_samples(&mut unheard);
        }
        self.picture.clear();
        self.picture.extend_from_slice(machine.framebuffer_rgba());
        machine.load_state(&present)?;
        self.strain = if start.elapsed() > period * 4 / 5 {
            self.strain + 1
        } else {
            self.strain.saturating_sub(1)
        };
        self.fresh = true;
        Ok(())
    }

    fn too_slow(&self) -> bool {
        self.strain > 60
    }

    fn picture<'a>(&'a self, machine: &'a dyn Machine) -> &'a [u8] {
        if self.fresh {
            &self.picture
        } else {
            machine.framebuffer_rgba()
        }
    }
}

/// How evenly the game ran.
#[derive(Default)]
struct Pace {
    frames: u32,
    /// Frames that began more than half a frame after their time.
    late: u32,
    running: Duration,
    last: Option<Instant>,
}

impl Pace {
    fn frame(&mut self, now: Instant, due: Instant, period: Duration) {
        // The first frame after a start or pause has nothing to be late for.
        if let Some(last) = self.last {
            self.running += now - last;
            self.frames += 1;
            self.late += u32::from(now.saturating_duration_since(due) > period / 2);
        }
        self.last = Some(now);
    }
}

struct Player {
    machine: Box<dyn Machine>,
    settings: Settings,
    screen: Option<Screen>,
    keys: Keys,
    pads: Option<Gamepads>,
    window_frames: Option<u32>,
    paused: bool,
    notice_until: Option<Instant>,
    period: Duration,
    next: Instant,
    ahead: RunAhead,
    sound: Option<Sound>,
    muted: bool,
    samples: Vec<i16>,
    pace: Pace,
    error: Option<anyhow::Error>,
}

impl Player {
    /// Panels a player touches on the screen itself.
    fn touch_panels(&self) -> bool {
        matches!(self.machine.metadata().short_name, "ppsatan" | "mmmbanc")
    }

    fn resync(&mut self) {
        self.keys.settle();
        if let Some(sound) = &self.sound {
            sound.hush();
        }
        // The picture ahead belongs to a game that no longer happens.
        self.ahead.fresh = false;
        self.pace.last = None;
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

    /// Show a note in the title for two seconds.
    fn notice(&mut self, note: &str) {
        self.title(&format!(" [{note}]"));
        self.notice_until = Some(Instant::now() + Duration::from_secs(2));
    }

    fn quick_state(&mut self, save: bool) {
        let base = self.settings.saves.as_deref();
        let result = if save {
            state::save(base, &*self.machine)
        } else {
            state::load(base, &mut *self.machine)
        };
        match result {
            Ok(path) => {
                let note = if save { "saved" } else { "loaded" };
                eprintln!("{note} {}", path.display());
                self.notice(note);
                if !save {
                    self.resync();
                    self.redraw();
                }
            }
            Err(err) => {
                eprintln!("Quick state failed ({err:#})");
                self.notice(if save { "save failed" } else { "load failed" });
            }
        }
    }

    fn redraw(&self) {
        if let Some(screen) = &self.screen {
            screen.window.request_redraw();
        }
    }

    fn set_fullscreen(&mut self, on: bool) {
        self.settings.fullscreen = on;
        if let Some(screen) = &self.screen {
            let mode = on.then_some(Fullscreen::Borderless(None));
            screen.window.set_fullscreen(mode);
            screen.window.set_cursor_visible(!on || self.touch_panels());
        }
    }

    fn report(&self) {
        let Pace {
            frames,
            late,
            running,
            ..
        } = self.pace;
        if frames == 0 {
            return;
        }
        let rate = f64::from(frames) / running.as_secs_f64();
        let wanted = self.machine.metadata().refresh_hz;
        eprint!("{rate:.2} pictures a second of {wanted:.2}, {late} of {frames} late");
        if let Some(sound) = &self.sound {
            let (gaps, delay) = sound.report();
            eprint!(", {gaps} sound gaps, sound delay {} ms", delay.as_millis());
        }
        eprintln!();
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
        let square = self.settings.square_pixels;
        match pollster::block_on(Screen::open(events, &*self.machine, square)) {
            Ok(screen) => self.screen = Some(screen),
            Err(err) => {
                self.error = Some(err);
                return events.exit();
            }
        }
        if self.settings.fullscreen {
            self.set_fullscreen(true);
        }
        // Graphics drivers prepare on first use, which must not hold up the game.
        if let Some(screen) = &self.screen
            && let Err(err) = screen.draw(self.settings.picture, self.machine.framebuffer_rgba())
        {
            self.error = Some(err);
            return events.exit();
        }
        if !self.muted {
            match Sound::open(self.settings.volume) {
                Ok(sound) => self.sound = Some(sound),
                Err(err) => eprintln!("Sound unavailable, continuing muted ({err:#})"),
            }
        }
        self.next = Instant::now();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let touch = self.touch_panels();
        let Some(screen) = self.screen.as_mut() else {
            return;
        };
        if touch {
            let single = self.machine.metadata().short_name == "mmmbanc";
            self.keys.panels.event(&event, screen.area(), single);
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
                } else if key == KeyCode::F4 {
                    let (look, note) = match self.settings.picture {
                        Picture::Crt => (Picture::Sharp, "sharp pixels"),
                        Picture::Sharp => (Picture::Crt, "arcade monitor"),
                    };
                    self.settings.picture = look;
                    self.notice(note);
                    self.redraw();
                } else if key == KeyCode::F11 {
                    self.set_fullscreen(!self.settings.fullscreen);
                } else if matches!(key, KeyCode::F5 | KeyCode::F7) {
                    self.quick_state(key == KeyCode::F5);
                } else {
                    self.keys.held.insert(key);
                    self.keys.pressed.insert(key);
                }
            }
            WindowEvent::Resized(size) => screen.resize(size),
            WindowEvent::RedrawRequested => {
                let picture = self.ahead.picture(&*self.machine);
                if let Err(err) = screen.draw(self.settings.picture, picture) {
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
        self.report();
        self.sound.take();
        self.screen.take();
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_none() {
            return;
        }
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
            self.pace.late += 1;
        }
        if now >= self.next {
            while self.next <= now {
                let mut input = self.keys.sample();
                if let Some(pads) = &mut self.pads {
                    pads.sample(&mut input);
                }
                self.pace.frame(Instant::now(), self.next, self.period);
                let step =
                    self.ahead
                        .step(&mut *self.machine, &input, &mut self.samples, self.period);
                if let Err(err) = step {
                    self.error = Some(err.context("Running ahead"));
                    return events.exit();
                }
                if self.ahead.too_slow() {
                    eprintln!("This game is too heavy to run ahead, so it now plays without.");
                    self.ahead = RunAhead::new(0);
                }
                if let Some(sound) = &self.sound {
                    sound.push(&self.samples);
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
            self.redraw();
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next));
    }
}

struct Screen {
    shape: (u32, u32),
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    // Fields drop in declaration order. Keep the native window until after
    // the last GPU handle (and the underlying instance) has been released.
    window: Arc<Window>,
}

impl Screen {
    async fn open(events: &ActiveEventLoop, machine: &dyn Machine, square: bool) -> Result<Self> {
        let frame = machine.screen_size();
        let shape = shape(frame, square);
        let monitor = events
            .primary_monitor()
            .or_else(|| events.available_monitors().next())
            .map_or((0, 0), |m| m.size().into());
        let (width, height) = window_size(frame, shape, monitor);
        let attrs = Window::default_attributes()
            .with_title(format!("rmame - {}", machine.metadata().description))
            .with_inner_size(PhysicalSize::new(width, height));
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
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("No compatible presentation surface")?;
        let able = surface.get_capabilities(&adapter);
        if let Some(format) = able.formats.iter().find(|f| f.is_srgb()) {
            config.format = *format;
        }
        // The newest picture at each refresh, without tearing and without a
        // queue. Where that isn't possible, keep the queue at its shortest.
        (config.present_mode, config.desired_maximum_frame_latency) =
            if able.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                (wgpu::PresentMode::Mailbox, 2)
            } else {
                (wgpu::PresentMode::Fifo, 1)
            };
        let renderer = Renderer::new(&adapter, frame, config.format).await?;
        surface.configure(renderer.device(), &config);
        Ok(Self {
            shape,
            surface,
            config,
            renderer,
            window,
        })
    }

    /// Where the picture is in the window.
    fn area(&self) -> [f32; 4] {
        fit((self.config.width, self.config.height), self.shape)
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.config.width = size.width;
        self.config.height = size.height;
        if size.width != 0 && size.height != 0 {
            self.surface.configure(self.renderer.device(), &self.config);
        }
    }

    fn draw(&self, look: Picture, pixels: &[u8]) -> Result<()> {
        if self.config.width == 0 || self.config.height == 0 {
            return Ok(());
        }
        let output = match self.surface.get_current_texture() {
            Ok(output) => output,
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) => {
                self.surface.configure(self.renderer.device(), &self.config);
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        };
        let view = output.texture.create_view(&Default::default());
        self.renderer.draw(look, pixels, &view, self.area())?;
        self.window.pre_present_notify();
        output.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game whose picture is the number of its frame, which moves twice as
    /// fast with the first button held.
    struct Counter {
        meta: rmame_core::MachineMetadata,
        count: u8,
        picture: [u8; 4],
        pause: Duration,
    }

    const PERIOD: Duration = Duration::from_millis(16);
    const METADATA: rmame_core::MachineMetadata = rmame_core::MachineMetadata {
        short_name: "counter",
        description: "Counter",
        year: "2026",
        manufacturer: "",
        platform: rmame_core::PlatformKind::Cave,
        clone_of: None,
        rom_of: None,
        screen_width: 1,
        screen_height: 1,
        refresh_hz: 60.,
        is_bios: false,
        is_synthetic_demo: true,
        roms: &[],
    };

    impl Machine for Counter {
        fn metadata(&self) -> &rmame_core::MachineMetadata {
            &self.meta
        }
        fn screen_size(&self) -> (u32, u32) {
            (1, 1)
        }
        fn framebuffer_rgba(&self) -> &[u8] {
            &self.picture
        }
        fn reset(&mut self) {}
        fn run_frame(&mut self, input: &ArcadeInput) {
            std::thread::sleep(self.pause);
            self.count += 1 + u8::from(input.p1.buttons[0]);
            self.picture = [self.count; 4];
        }
        fn take_audio_samples(&mut self, out: &mut Vec<i16>) {
            out.push(i16::from(self.count));
        }
        fn debug_summary(&self) -> String {
            String::new()
        }
        fn save_state(&self) -> Result<Vec<u8>, rmame_core::CoreError> {
            Ok(vec![self.count])
        }
        fn load_state(&mut self, state: &[u8]) -> Result<(), rmame_core::CoreError> {
            self.count = state[0];
            Ok(())
        }
    }

    #[test]
    fn running_ahead_shows_the_future_and_leaves_the_game_alone() {
        let mut game = Counter {
            meta: METADATA,
            count: 0,
            picture: [0; 4],
            pause: Duration::ZERO,
        };
        let mut ahead = RunAhead::new(2);
        let (mut input, mut sound) = (ArcadeInput::default(), Vec::new());
        for n in 1..=5 {
            ahead.step(&mut game, &input, &mut sound, PERIOD).unwrap();
            assert_eq!((game.count, &sound[..]), (n, &[i16::from(n)][..]));
            assert_eq!(ahead.picture(&game), [n + 2; 4]);
        }
        // A new button shows at once.
        input.p1.buttons[0] = true;
        ahead.step(&mut game, &input, &mut sound, PERIOD).unwrap();
        assert_eq!((game.count, ahead.picture(&game)[0]), (7, 11));
        let mut off = RunAhead::new(0);
        off.step(&mut game, &input, &mut sound, PERIOD).unwrap();
        assert_eq!((game.count, off.picture(&game)[0]), (9, 9));
    }

    #[test]
    fn a_game_too_heavy_to_run_ahead_is_noticed() {
        let mut game = Counter {
            meta: METADATA,
            count: 0,
            picture: [0; 4],
            pause: Duration::from_millis(1),
        };
        let mut run = |period, steps| {
            let mut ahead = RunAhead::new(2);
            for _ in 0..steps {
                game.count = 0;
                let (input, mut sound) = (ArcadeInput::default(), Vec::new());
                ahead.step(&mut game, &input, &mut sound, period).unwrap();
            }
            ahead.too_slow()
        };
        assert!(run(Duration::from_millis(2), 70));
        assert!(!run(Duration::from_millis(2), 30));
        assert!(!run(Duration::from_secs(1), 70));
    }

    #[test]
    fn late_frames_and_speed_leave_pauses_out() {
        let (start, period) = (Instant::now(), Duration::from_millis(16));
        let mut pace = Pace::default();
        for n in 0..10 {
            pace.frame(start + n * period, start + n * period, period);
        }
        pace.last = None;
        let later = start + Duration::from_secs(9);
        pace.frame(later, start, period);
        pace.frame(later + period, later + period / 4, period);
        assert_eq!((pace.frames, pace.late), (10, 1));
        assert_eq!(pace.running, 10 * period);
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
    fn a_held_key_outlasts_a_reset_and_a_tap_does_not() {
        let mut keys = Keys::default();
        keys.held.insert(KeyCode::F2);
        keys.pressed.extend([KeyCode::F2, KeyCode::Digit5]);
        keys.motion = [3., 3.];
        keys.settle();
        for _ in 0..3 {
            let input = keys.sample();
            assert!(input.test && !input.p1.coin);
            assert_eq!(input.motion, [0, 0]);
        }
        keys.held.remove(&KeyCode::F2);
        assert!(!keys.sample().test);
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
