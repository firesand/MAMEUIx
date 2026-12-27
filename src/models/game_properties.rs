use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameProperties {
    pub game_name: String,
    pub display: DisplayProperties,
    pub advanced: AdvancedProperties,
    pub screen: ScreenProperties,
    pub sound: SoundProperties,
    pub miscellaneous: MiscProperties,
    pub sdl_options: SDLDriverOptions, // New field for SDL options
    pub osd_options: OSDOptions,       // New field for OSD options
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayProperties {
    pub run_in_window: bool,
    pub start_out_maximized: bool,
    pub enforce_aspect_ratio: bool,
    pub throttle: bool,
    pub bitmap_prescaling: u8,
    pub gamma_correction: f32,
    pub brightness_correction: f32,
    pub contrast_correction: f32,
    pub pause_brightness: f32,
    pub use_bilinear_filtering: bool,
    pub update_main_window_during_pause: bool,
    pub video_mode: VideoMode,
    pub rotation: RotationMode,
    pub flip_screen_upside_down: bool,
    pub flip_screen_left_right: bool,
    pub use_non_integer_scaling: bool,
    pub stretch_only_x_axis: bool,
    pub stretch_only_y_axis: bool,
    pub auto_select_stretch_axis: bool,
    pub overscan_on_targets: bool,
    pub horizontal_scale_factor: u8,
    pub vertical_scale_factor: u8,
    // Auto rotation options
    pub auto_rotate_right: bool, // -autoror
    pub auto_rotate_left: bool,  // -autorol
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum VideoMode {
    Auto,
    OpenGL,
    Direct3D,
    Software,
    BGFX,
}

impl std::fmt::Display for VideoMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VideoMode::Auto => write!(f, "Auto"),
            VideoMode::OpenGL => write!(f, "OpenGL"),
            VideoMode::Direct3D => write!(f, "Direct3D"),
            VideoMode::Software => write!(f, "Software"),
            VideoMode::BGFX => write!(f, "BGFX"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum RotationMode {
    Default,
    Rotate0,
    Rotate90,
    Rotate180,
    Rotate270,
}

impl std::fmt::Display for RotationMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RotationMode::Default => write!(f, "Default"),
            RotationMode::Rotate0 => write!(f, "0"),
            RotationMode::Rotate90 => write!(f, "90"),
            RotationMode::Rotate180 => write!(f, "180"),
            RotationMode::Rotate270 => write!(f, "270"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedProperties {
    // OpenGL settings
    pub enable_glsl: bool,
    pub glsl_filter: GLSLFilter,
    pub force_power_of_two_textures: bool,
    pub dont_use_gl_arb_texture_rectangle: bool,
    pub enable_vbo: bool,
    pub enable_pbo: bool,

    // GLSL Shader paths (10 slots each for mame and screen)
    // Use Vec<String> instead of Vec<Option<String>> to avoid TOML serialization issues
    // Empty strings represent None values
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub glsl_shader_mame: Vec<String>, // 0-9, empty string = None
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub glsl_shader_screen: Vec<String>, // 0-9, empty string = None

    // BGFX settings
    pub bgfx_settings: BGFXSettings,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum GLSLFilter {
    Plain,    // 0
    Bilinear, // 1 (default)
    Bicubic,  // 2
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BGFXSettings {
    pub screen_chains: String,
    pub backend: BGFXBackend,
    pub enable_debug: bool,
    pub shadow_mask: Option<String>,
    pub lut_texture: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum BGFXBackend {
    Auto,
    D3D9,
    D3D11,
    D3D12,
    OpenGL,
    Metal,
    Vulkan,
}

impl std::fmt::Display for BGFXBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BGFXBackend::Auto => write!(f, "Auto"),
            BGFXBackend::D3D9 => write!(f, "D3D9"),
            BGFXBackend::D3D11 => write!(f, "D3D11"),
            BGFXBackend::D3D12 => write!(f, "D3D12"),
            BGFXBackend::OpenGL => write!(f, "OpenGL"),
            BGFXBackend::Metal => write!(f, "Metal"),
            BGFXBackend::Vulkan => write!(f, "Vulkan"),
        }
    }
}

impl BGFXBackend {
    /// Get available backends for current platform
    pub fn available_backends() -> Vec<BGFXBackend> {
        #[cfg(target_os = "linux")]
        {
            vec![BGFXBackend::Auto, BGFXBackend::OpenGL, BGFXBackend::Vulkan]
        }

        #[cfg(target_os = "windows")]
        {
            vec![
                BGFXBackend::Auto,
                BGFXBackend::D3D9,
                BGFXBackend::D3D11,
                BGFXBackend::D3D12,
                BGFXBackend::OpenGL,
                BGFXBackend::Vulkan,
            ]
        }

        #[cfg(target_os = "macos")]
        {
            vec![BGFXBackend::Auto, BGFXBackend::Metal, BGFXBackend::OpenGL]
        }

        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            vec![BGFXBackend::Auto, BGFXBackend::OpenGL]
        }
    }

    /// Check if this backend is available on current platform
    pub fn is_available(&self) -> bool {
        Self::available_backends().contains(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenProperties {
    pub triple_buffering: bool,
    pub sync_to_monitor_refresh: bool,
    pub wait_for_vertical_sync: bool,
    pub refresh_speed: bool,
    pub low_latency: bool,
    #[serde(rename = "frame_skipping", default, skip_serializing)]
    pub legacy_frame_skipping: Option<FrameSkipping>,
    pub emulation_speed: f32,
    pub effect: Option<String>,
    pub full_screen_gamma: f32,
    pub full_screen_brightness: f32,
    pub full_screen_contrast: f32,
    pub seconds_to_run: u32,
    // Core Performance Options
    pub auto_frameskip: bool,  // -autoframeskip
    pub frameskip_value: u8,   // -frameskip (0-10)
    pub sleep_when_idle: bool, // -sleep
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameSkipping {
    pub automatic: bool,
    pub draw_every_frame: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundProperties {
    pub sound_mode: SoundMode,
    pub use_samples: bool,
    pub sample_rate: u32,
    pub volume_attenuation: i8,
    pub audio_latency: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SoundMode {
    Auto,
    SDL,
    PortAudio,
    PulseAudio,
    None,
}

impl std::fmt::Display for SoundMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SoundMode::Auto => write!(f, "Auto"),
            SoundMode::SDL => write!(f, "SDL"),
            SoundMode::PortAudio => write!(f, "PortAudio"),
            SoundMode::PulseAudio => write!(f, "PulseAudio"),
            SoundMode::None => write!(f, "None"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MiscProperties {
    pub num_screens: u8,
    pub screen_number: ScreenSelection,
    pub resolution: Resolution,
    pub view: ViewSelection,
    pub autoselect_aspect: bool,
    pub aspect_ratio: (u8, u8),
    #[serde(rename = "switch_resolutions_to_fit", default, skip_serializing)]
    pub legacy_switch_resolutions_to_fit: bool,
    pub custom_args: String,
    // Performance options
    pub num_processors: Option<u32>, // None means use system default, Some(n) means override
    // Core Configuration options
    pub write_config: bool, // -writeconfig
    pub auto_save: bool,    // -autosave
    pub rewind: bool,       // -rewind
    pub exit_after: bool,   // -exit_after_playback
    #[serde(rename = "bilinear", default, skip_serializing)]
    pub legacy_bilinear: bool,
    pub burnin: bool, // -burnin
    pub crop: bool,   // -artwork_crop
    // Core Input options
    pub multi_keyboard: bool,   // -multikeyboard
    pub multi_mouse: bool,      // -multimouse
    pub steady_key: bool,       // -steadykey
    pub ui_active: bool,        // -ui_active
    pub offscreen_reload: bool, // legacy UI toggle (omitted from MAME 0.289 CLI)
    pub contradictory: bool,    // -joystick_contradictory
    pub natural: bool,          // -natural
    // Core Debug options
    pub verbose: bool, // -verbose
    pub log: bool,     // -log
    pub oslog: bool,   // -oslog
    pub debug: bool,   // -debug
    #[serde(rename = "update_pause", default, skip_serializing)]
    pub legacy_update_pause: bool,
    pub debuglog: bool,   // -debuglog
    pub drc_c: bool,      // -drc_use_c
    pub log_uml: bool,    // -drc_log_uml
    pub log_native: bool, // -drc_log_native
    pub cheat: bool,      // -cheat
    pub skip: bool,       // -skip_gameinfo
    pub confirm: bool,    // -confirm_quit
    pub console: bool,    // -console
    pub switchres: bool,  // -switchres
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ScreenSelection {
    Default,
    Screen(u8),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Resolution {
    Auto,
    Custom(u32, u32),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ViewSelection {
    Auto,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SDLDriverOptions {
    pub video_driver: Option<String>,  // x11, wayland, directfb, auto
    pub render_driver: Option<String>, // software, opengl, opengles2, auto
    pub audio_driver: Option<String>,  // alsa, pulse, jack, auto
    pub gl_lib: Option<String>,        // path to alternative libGL.so

    // SDL Performance Options
    pub show_video_fps: bool,

    // SDL Video Options
    pub center_horizontal: bool,
    pub center_vertical: bool,
    pub scale_mode: SDLScaleMode,

    // SDL Full Screen Options
    pub use_all_heads: bool,
    pub attach_window: Option<String>,

    // SDL Keyboard Mapping
    pub enable_keymap: bool,
    pub keymap_file: Option<String>,

    // SDL Input Options
    pub enable_touch: bool,
    pub sixaxis_support: bool,
    pub dual_lightgun: bool,

    // SDL Lightgun Mapping (8 slots)
    // Use Vec<String> instead of Vec<Option<String>> to avoid TOML serialization issues
    // Empty strings represent None values
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lightgun_mappings: Vec<String>, // Empty string = None
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum SDLScaleMode {
    None,
    HWBlit,
    HWBest,
    YV12,
    YUY2,
    YV12x2,
    YUY2x2,
}

impl std::fmt::Display for SDLScaleMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SDLScaleMode::None => write!(f, "None"),
            SDLScaleMode::HWBlit => write!(f, "Hardware Blit"),
            SDLScaleMode::HWBest => write!(f, "Hardware Best"),
            SDLScaleMode::YV12 => write!(f, "YV12"),
            SDLScaleMode::YUY2 => write!(f, "YUY2"),
            SDLScaleMode::YV12x2 => write!(f, "YV12 x2"),
            SDLScaleMode::YUY2x2 => write!(f, "YUY2 x2"),
        }
    }
}

impl Default for SDLDriverOptions {
    fn default() -> Self {
        Self {
            video_driver: None, // None means don't pass the option (use SDL default)
            render_driver: None,
            audio_driver: None,
            gl_lib: None,

            // SDL Performance Options
            show_video_fps: false,

            // SDL Video Options
            center_horizontal: false,
            center_vertical: false,
            scale_mode: SDLScaleMode::None,

            // SDL Full Screen Options
            use_all_heads: false,
            attach_window: None,

            // SDL Keyboard Mapping
            enable_keymap: false,
            keymap_file: None,

            // SDL Input Options
            enable_touch: false,
            sixaxis_support: false,
            dual_lightgun: false,

            // SDL Lightgun Mapping
            lightgun_mappings: vec![String::new(); 8], // Empty strings instead of None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OSDOptions {
    // Input Mapping
    pub ui_mode_key: Option<String>,
    pub controller_map_file: Option<String>,
    pub background_input: bool,

    // Providers
    pub ui_font_provider: OSDProvider,
    pub output_provider: OutputProvider,
    pub keyboard_provider: OSDProvider,
    pub mouse_provider: OSDProvider,
    pub lightgun_provider: LightgunProvider,
    pub joystick_provider: JoystickProvider,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum OSDProvider {
    Auto,
    SDL,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum OutputProvider {
    None,
    Console,
    Network,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum LightgunProvider {
    Auto,
    SDL,
    X11,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum JoystickProvider {
    Auto,
    SDLGame,
    SDLJoy,
    None,
}

impl Default for OSDOptions {
    fn default() -> Self {
        Self {
            ui_mode_key: None, // None means use MAME default (ScrollLock)
            controller_map_file: None,
            background_input: false,
            ui_font_provider: OSDProvider::Auto,
            output_provider: OutputProvider::None,
            keyboard_provider: OSDProvider::Auto,
            mouse_provider: OSDProvider::Auto,
            lightgun_provider: LightgunProvider::Auto,
            joystick_provider: JoystickProvider::Auto,
        }
    }
}

impl Default for GameProperties {
    fn default() -> Self {
        Self {
            game_name: "Default Game".to_string(),
            display: DisplayProperties::default(),
            advanced: AdvancedProperties::default(),
            screen: ScreenProperties::default(),
            sound: SoundProperties::default(),
            miscellaneous: MiscProperties::default(),
            sdl_options: SDLDriverOptions::default(),
            osd_options: OSDOptions::default(),
        }
    }
}

impl Default for DisplayProperties {
    fn default() -> Self {
        Self {
            run_in_window: true,
            start_out_maximized: true,
            enforce_aspect_ratio: true,
            throttle: true,
            bitmap_prescaling: 1,
            gamma_correction: 1.0,
            brightness_correction: 1.0,
            contrast_correction: 1.0,
            pause_brightness: 0.65,
            use_bilinear_filtering: false,
            update_main_window_during_pause: false,
            video_mode: VideoMode::Auto,
            rotation: RotationMode::Default,
            flip_screen_upside_down: false,
            flip_screen_left_right: false,
            use_non_integer_scaling: true,
            stretch_only_x_axis: false,
            stretch_only_y_axis: false,
            auto_select_stretch_axis: false,
            overscan_on_targets: false,
            horizontal_scale_factor: 0,
            vertical_scale_factor: 0,
            auto_rotate_right: false,
            auto_rotate_left: false,
        }
    }
}

impl Default for AdvancedProperties {
    fn default() -> Self {
        Self {
            enable_glsl: false,
            glsl_filter: GLSLFilter::Bilinear,
            force_power_of_two_textures: false,
            dont_use_gl_arb_texture_rectangle: true, // default on per MAME
            enable_vbo: true,                        // default on per MAME
            enable_pbo: true,                        // default on per MAME
            glsl_shader_mame: vec![String::new(); 10], // Empty strings instead of None
            glsl_shader_screen: vec![String::new(); 10], // Empty strings instead of None
            bgfx_settings: BGFXSettings::default(),
        }
    }
}

impl Default for BGFXSettings {
    fn default() -> Self {
        Self {
            screen_chains: "default".to_string(),
            backend: BGFXBackend::Auto,
            enable_debug: false,
            shadow_mask: None,
            lut_texture: None,
        }
    }
}

impl Default for ScreenProperties {
    fn default() -> Self {
        Self {
            triple_buffering: false,
            sync_to_monitor_refresh: false,
            wait_for_vertical_sync: false,
            refresh_speed: false,
            low_latency: false,
            legacy_frame_skipping: None,
            emulation_speed: 1.0,
            effect: None,
            full_screen_gamma: 1.10,
            full_screen_brightness: 1.00,
            full_screen_contrast: 1.00,
            seconds_to_run: 0,
            // Core Performance Options defaults
            auto_frameskip: false,
            frameskip_value: 0,
            sleep_when_idle: true,
        }
    }
}

impl Default for FrameSkipping {
    fn default() -> Self {
        Self {
            automatic: false,
            draw_every_frame: 1,
        }
    }
}

impl Default for SoundProperties {
    fn default() -> Self {
        Self {
            sound_mode: SoundMode::Auto,
            use_samples: true,
            sample_rate: 48000,
            volume_attenuation: 0,
            audio_latency: 0.0,
        }
    }
}

impl Default for MiscProperties {
    fn default() -> Self {
        Self {
            num_screens: 1,
            screen_number: ScreenSelection::Default,
            resolution: Resolution::Auto,
            view: ViewSelection::Auto,
            autoselect_aspect: true,
            aspect_ratio: (4, 3),
            legacy_switch_resolutions_to_fit: false,
            custom_args: String::new(),
            num_processors: None, // Use system default
            write_config: false,
            auto_save: false,
            rewind: false,
            exit_after: false,
            legacy_bilinear: false,
            burnin: false,
            crop: false,
            multi_keyboard: false,
            multi_mouse: false,
            steady_key: false,
            ui_active: false,
            offscreen_reload: false,
            contradictory: false,
            natural: false,
            // Core Debug options
            verbose: false,
            log: false,
            oslog: false,
            debug: false,
            legacy_update_pause: false,
            debuglog: false,
            drc_c: false,
            log_uml: false,
            log_native: false,
            cheat: false,
            skip: false,
            confirm: false,
            console: false,
            switchres: false,
        }
    }
}

impl GameProperties {
    /// Merge legacy duplicate TOML fields into their canonical counterparts.
    pub fn migrate_legacy_fields(&mut self) {
        if self.miscellaneous.legacy_bilinear {
            self.display.use_bilinear_filtering = true;
            self.miscellaneous.legacy_bilinear = false;
        }
        if self.miscellaneous.legacy_update_pause {
            self.display.update_main_window_during_pause = true;
            self.miscellaneous.legacy_update_pause = false;
        }
        if self.miscellaneous.legacy_switch_resolutions_to_fit {
            self.miscellaneous.switchres = true;
            self.miscellaneous.legacy_switch_resolutions_to_fit = false;
        }
        if let Some(fs) = self.screen.legacy_frame_skipping.take()
            && fs.automatic
        {
            self.screen.auto_frameskip = true;
        }
    }

    /// Split custom MAME CLI arguments while respecting `'single'`, `"double"`,
    /// and backslash-escaped quotes/spaces.
    pub fn split_custom_args(input: &str) -> Vec<String> {
        let mut args = Vec::new();
        let mut current = String::new();
        let mut in_token = false;
        let mut in_single_quote = false;
        let mut in_double_quote = false;
        let mut chars = input.chars().peekable();

        while let Some(c) = chars.next() {
            if in_single_quote {
                if c == '\'' {
                    in_single_quote = false;
                } else {
                    current.push(c);
                }
            } else if in_double_quote {
                if c == '"' {
                    in_double_quote = false;
                } else if c == '\\' {
                    if let Some(&next) = chars.peek()
                        && (next == '"' || next == '\\')
                    {
                        current.push(chars.next().unwrap());
                    } else {
                        current.push(c);
                    }
                } else {
                    current.push(c);
                }
            } else if c.is_whitespace() {
                if in_token {
                    args.push(std::mem::take(&mut current));
                    in_token = false;
                }
            } else if c == '\'' {
                in_single_quote = true;
                in_token = true;
            } else if c == '"' {
                in_double_quote = true;
                in_token = true;
            } else if c == '\\' {
                in_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else {
                in_token = true;
                current.push(c);
            }
        }

        if in_token {
            args.push(current);
        }

        args
    }

    /// Convert these properties into canonical MAME command-line arguments.
    pub fn to_mame_args(&self) -> Vec<String> {
        let mut args = Vec::new();

        // Display: window / maximize / aspect / scaling
        args.push(if self.display.run_in_window {
            "-window".to_string()
        } else {
            "-nowindow".to_string()
        });

        args.push(if self.display.start_out_maximized {
            "-maximize".to_string()
        } else {
            "-nomaximize".to_string()
        });

        args.push(if self.display.enforce_aspect_ratio {
            "-keepaspect".to_string()
        } else {
            "-nokeepaspect".to_string()
        });

        if self.display.use_non_integer_scaling {
            if self.display.stretch_only_x_axis && self.display.stretch_only_y_axis {
                args.push("-unevenstretch".to_string());
            } else if self.display.stretch_only_x_axis {
                args.push("-unevenstretchx".to_string());
            } else if self.display.stretch_only_y_axis {
                args.push("-unevenstretchy".to_string());
            } else {
                args.push("-unevenstretch".to_string());
            }
        } else {
            args.push("-nounevenstretch".to_string());
        }

        if self.display.auto_select_stretch_axis {
            args.push("-autostretchxy".to_string());
        }

        if self.display.overscan_on_targets {
            args.push("-intoverscan".to_string());
        }

        if self.display.horizontal_scale_factor > 0 {
            args.push("-intscalex".to_string());
            args.push(self.display.horizontal_scale_factor.to_string());
        }

        if self.display.vertical_scale_factor > 0 {
            args.push("-intscaley".to_string());
            args.push(self.display.vertical_scale_factor.to_string());
        }

        if !self.display.throttle {
            args.push("-nothrottle".to_string());
        }

        if self.display.bitmap_prescaling > 1 {
            args.push("-prescale".to_string());
            args.push(self.display.bitmap_prescaling.to_string());
        }

        if (self.display.gamma_correction - 1.0).abs() > 0.001 {
            args.push("-gamma".to_string());
            args.push(format!("{:.2}", self.display.gamma_correction));
        }

        if (self.display.brightness_correction - 1.0).abs() > 0.001 {
            args.push("-brightness".to_string());
            args.push(format!("{:.2}", self.display.brightness_correction));
        }

        if (self.display.contrast_correction - 1.0).abs() > 0.001 {
            args.push("-contrast".to_string());
            args.push(format!("{:.2}", self.display.contrast_correction));
        }

        if (self.display.pause_brightness - 0.65).abs() > 0.001 {
            args.push("-pause_brightness".to_string());
            args.push(format!("{:.2}", self.display.pause_brightness));
        }

        args.push(if self.display.use_bilinear_filtering {
            "-filter".to_string()
        } else {
            "-nofilter".to_string()
        });

        if self.display.update_main_window_during_pause {
            args.push("-update_in_pause".to_string());
        }

        // Video mode
        match self.display.video_mode {
            VideoMode::OpenGL => {
                args.push("-video".to_string());
                args.push("opengl".to_string());
            }
            VideoMode::Direct3D => {
                #[cfg(target_os = "windows")]
                {
                    args.push("-video".to_string());
                    args.push("d3d".to_string());
                }
            }
            VideoMode::BGFX => {
                args.push("-video".to_string());
                args.push("bgfx".to_string());
            }
            VideoMode::Software => {
                args.push("-video".to_string());
                args.push("soft".to_string());
            }
            VideoMode::Auto => {}
        }

        // Rotation & flip (Rotate180 = -flipx -flipy, XORed with manual flip checkboxes)
        match self.display.rotation {
            RotationMode::Rotate90 => args.push("-ror".to_string()),
            RotationMode::Rotate270 => args.push("-rol".to_string()),
            RotationMode::Default | RotationMode::Rotate0 | RotationMode::Rotate180 => {}
        }

        let rotate_180 = matches!(self.display.rotation, RotationMode::Rotate180);
        let flip_x = self.display.flip_screen_left_right ^ rotate_180;
        let flip_y = self.display.flip_screen_upside_down ^ rotate_180;
        if flip_x {
            args.push("-flipx".to_string());
        }
        if flip_y {
            args.push("-flipy".to_string());
        }

        if self.display.auto_rotate_right {
            args.push("-autoror".to_string());
        }
        if self.display.auto_rotate_left {
            args.push("-autorol".to_string());
        }

        // OpenGL-specific options (active in OpenGL mode, or in Auto when overridden)
        let advanced = &self.advanced;
        let has_opengl_override = advanced.enable_glsl
            || advanced.force_power_of_two_textures
            || !advanced.enable_vbo
            || !advanced.enable_pbo
            || advanced.glsl_shader_mame.iter().any(|s| !s.is_empty())
            || advanced.glsl_shader_screen.iter().any(|s| !s.is_empty());

        if matches!(self.display.video_mode, VideoMode::OpenGL)
            || (matches!(self.display.video_mode, VideoMode::Auto) && has_opengl_override)
        {
            if advanced.force_power_of_two_textures {
                args.push("-gl_forcepow2texture".to_string());
            }

            if advanced.dont_use_gl_arb_texture_rectangle {
                args.push("-gl_notexturerect".to_string());
            } else {
                args.push("-nogl_notexturerect".to_string());
            }

            if !advanced.enable_vbo {
                args.push("-nogl_vbo".to_string());
            }

            if !advanced.enable_pbo {
                args.push("-nogl_pbo".to_string());
            }

            if advanced.enable_glsl {
                args.push("-gl_glsl".to_string());
                args.push("-gl_glsl_filter".to_string());
                args.push(
                    match advanced.glsl_filter {
                        GLSLFilter::Plain => "0",
                        GLSLFilter::Bilinear => "1",
                        GLSLFilter::Bicubic => "2",
                    }
                    .to_string(),
                );

                for (i, shader_path) in advanced.glsl_shader_mame.iter().take(10).enumerate() {
                    if !shader_path.is_empty() {
                        args.push(format!("-glsl_shader_mame{}", i));
                        args.push(shader_path.clone());
                    }
                }

                for (i, shader_path) in advanced.glsl_shader_screen.iter().take(10).enumerate() {
                    if !shader_path.is_empty() {
                        args.push(format!("-glsl_shader_screen{}", i));
                        args.push(shader_path.clone());
                    }
                }
            }
        }

        // BGFX-specific options (when using BGFX video mode)
        if matches!(self.display.video_mode, VideoMode::BGFX) {
            let bgfx = &self.advanced.bgfx_settings;

            match bgfx.backend {
                BGFXBackend::Auto => {}
                BGFXBackend::D3D9 => {
                    args.push("-bgfx_backend".to_string());
                    args.push("d3d9".to_string());
                }
                BGFXBackend::D3D11 => {
                    args.push("-bgfx_backend".to_string());
                    args.push("d3d11".to_string());
                }
                BGFXBackend::D3D12 => {
                    args.push("-bgfx_backend".to_string());
                    args.push("d3d12".to_string());
                }
                BGFXBackend::OpenGL => {
                    args.push("-bgfx_backend".to_string());
                    args.push("opengl".to_string());
                }
                BGFXBackend::Metal => {
                    args.push("-bgfx_backend".to_string());
                    args.push("metal".to_string());
                }
                BGFXBackend::Vulkan => {
                    args.push("-bgfx_backend".to_string());
                    args.push("vulkan".to_string());
                }
            }

            if !bgfx.screen_chains.is_empty() && bgfx.screen_chains != "default" {
                args.push("-bgfx_screen_chains".to_string());
                args.push(bgfx.screen_chains.clone());
            }

            if bgfx.enable_debug {
                args.push("-bgfx_debug".to_string());
            }

            if let Some(shadow_mask) = &bgfx.shadow_mask
                && !shadow_mask.is_empty()
            {
                args.push("-bgfx_shadow_mask".to_string());
                args.push(shadow_mask.clone());
            }

            if let Some(lut) = &bgfx.lut_texture
                && !lut.is_empty()
            {
                args.push("-bgfx_lut".to_string());
                args.push(lut.clone());
            }
        }

        // Screen options
        #[cfg(target_os = "windows")]
        if self.screen.triple_buffering {
            args.push("-triplebuffer".to_string());
        }

        if self.screen.sync_to_monitor_refresh {
            args.push("-syncrefresh".to_string());
        }

        if self.screen.wait_for_vertical_sync {
            args.push("-waitvsync".to_string());
        }

        if self.screen.refresh_speed {
            args.push("-refreshspeed".to_string());
        }

        if self.screen.low_latency {
            args.push("-lowlatency".to_string());
        }

        if self.screen.auto_frameskip {
            args.push("-autoframeskip".to_string());
        }

        if self.screen.frameskip_value > 0 {
            args.push("-frameskip".to_string());
            args.push(self.screen.frameskip_value.to_string());
        }

        args.push(if self.screen.sleep_when_idle {
            "-sleep".to_string()
        } else {
            "-nosleep".to_string()
        });

        if (self.screen.emulation_speed - 1.0).abs() > 0.01 {
            args.push("-speed".to_string());
            args.push(format!("{:.2}", self.screen.emulation_speed));
        }

        if let Some(effect) = &self.screen.effect
            && !effect.is_empty()
            && effect != "none"
        {
            args.push("-effect".to_string());
            args.push(effect.clone());
        }

        if self.screen.seconds_to_run > 0 {
            args.push("-seconds_to_run".to_string());
            args.push(self.screen.seconds_to_run.to_string());
        }

        // Sound options
        match self.sound.sound_mode {
            SoundMode::Auto => {}
            SoundMode::SDL => {
                args.push("-sound".to_string());
                args.push("sdl".to_string());
            }
            SoundMode::PortAudio => {
                args.push("-sound".to_string());
                args.push("portaudio".to_string());
            }
            SoundMode::PulseAudio => {
                args.push("-sound".to_string());
                args.push("pulse".to_string());
            }
            SoundMode::None => {
                args.push("-sound".to_string());
                args.push("none".to_string());
            }
        }

        args.push(if self.sound.use_samples {
            "-samples".to_string()
        } else {
            "-nosamples".to_string()
        });

        if self.sound.sample_rate != 48000 {
            args.push("-samplerate".to_string());
            args.push(self.sound.sample_rate.to_string());
        }

        if self.sound.volume_attenuation != 0 {
            args.push("-volume".to_string());
            args.push(self.sound.volume_attenuation.to_string());
        }

        if self.sound.audio_latency > 0.0 {
            args.push("-audio_latency".to_string());
            args.push(format!("{:.2}", self.sound.audio_latency));
        }

        // Miscellaneous options
        if self.miscellaneous.num_screens > 1 {
            args.push("-numscreens".to_string());
            args.push(self.miscellaneous.num_screens.to_string());
        }

        if let ScreenSelection::Screen(n) = self.miscellaneous.screen_number {
            args.push("-screen".to_string());
            args.push(n.to_string());
        }

        if let Resolution::Custom(width, height) = self.miscellaneous.resolution {
            args.push("-resolution".to_string());
            args.push(format!("{}x{}", width, height));
        }

        if let ViewSelection::Custom(view) = &self.miscellaneous.view
            && !view.is_empty()
        {
            args.push("-view".to_string());
            args.push(view.clone());
        }

        if !self.miscellaneous.autoselect_aspect {
            let (x, y) = self.miscellaneous.aspect_ratio;
            args.push("-aspect".to_string());
            args.push(format!("{}:{}", x, y));
        }

        if self.miscellaneous.switchres {
            args.push("-switchres".to_string());
        }

        if let Some(num_procs) = self.miscellaneous.num_processors {
            args.push("-numprocessors".to_string());
            args.push(num_procs.to_string());
        }

        if self.miscellaneous.write_config {
            args.push("-writeconfig".to_string());
        }
        if self.miscellaneous.auto_save {
            args.push("-autosave".to_string());
        }
        if self.miscellaneous.rewind {
            args.push("-rewind".to_string());
        }
        if self.miscellaneous.exit_after {
            args.push("-exit_after_playback".to_string());
        }
        if self.miscellaneous.burnin {
            args.push("-burnin".to_string());
        }
        if self.miscellaneous.crop {
            args.push("-artwork_crop".to_string());
        }

        // Core Input options (Note: -offscreen_reload was removed in MAME 0.2xx and is omitted)
        if self.miscellaneous.multi_keyboard {
            args.push("-multikeyboard".to_string());
        }
        if self.miscellaneous.multi_mouse {
            args.push("-multimouse".to_string());
        }
        if self.miscellaneous.steady_key {
            args.push("-steadykey".to_string());
        }
        if self.miscellaneous.ui_active {
            args.push("-ui_active".to_string());
        }
        if self.miscellaneous.contradictory {
            args.push("-joystick_contradictory".to_string());
        }
        if self.miscellaneous.natural {
            args.push("-natural".to_string());
        }

        // Core Debug options
        if self.miscellaneous.verbose {
            args.push("-verbose".to_string());
        }
        if self.miscellaneous.log {
            args.push("-log".to_string());
        }
        if self.miscellaneous.oslog {
            args.push("-oslog".to_string());
        }
        if self.miscellaneous.debug {
            args.push("-debug".to_string());
        }
        if self.miscellaneous.debuglog {
            args.push("-debuglog".to_string());
        }
        if self.miscellaneous.drc_c {
            args.push("-drc_use_c".to_string());
        }
        if self.miscellaneous.log_uml {
            args.push("-drc_log_uml".to_string());
        }
        if self.miscellaneous.log_native {
            args.push("-drc_log_native".to_string());
        }
        if self.miscellaneous.cheat {
            args.push("-cheat".to_string());
        }
        if self.miscellaneous.skip {
            args.push("-skip_gameinfo".to_string());
        }
        if self.miscellaneous.confirm {
            args.push("-confirm_quit".to_string());
        }
        if self.miscellaneous.console {
            args.push("-console".to_string());
        }

        // SDL driver options
        if let Some(video_driver) = &self.sdl_options.video_driver
            && !video_driver.is_empty()
            && video_driver != "auto"
        {
            args.push("-videodriver".to_string());
            args.push(video_driver.clone());
        }

        if let Some(render_driver) = &self.sdl_options.render_driver
            && !render_driver.is_empty()
            && render_driver != "auto"
        {
            args.push("-renderdriver".to_string());
            args.push(render_driver.clone());
        }

        if let Some(audio_driver) = &self.sdl_options.audio_driver
            && !audio_driver.is_empty()
            && audio_driver != "auto"
        {
            args.push("-audiodriver".to_string());
            args.push(audio_driver.clone());
        }

        if let Some(gl_lib) = &self.sdl_options.gl_lib
            && !gl_lib.is_empty()
            && gl_lib != "auto"
        {
            args.push("-gl_lib".to_string());
            args.push(gl_lib.clone());
        }

        if self.sdl_options.show_video_fps {
            args.push("-sdlvideofps".to_string());
        }
        if self.sdl_options.center_horizontal {
            args.push("-centerh".to_string());
        }
        if self.sdl_options.center_vertical {
            args.push("-centerv".to_string());
        }

        if self.sdl_options.scale_mode != SDLScaleMode::None {
            args.push("-scalemode".to_string());
            args.push(
                match self.sdl_options.scale_mode {
                    SDLScaleMode::HWBlit => "hwblit",
                    SDLScaleMode::HWBest => "hwbest",
                    SDLScaleMode::YV12 => "yv12",
                    SDLScaleMode::YUY2 => "yuy2",
                    SDLScaleMode::YV12x2 => "yv12x2",
                    SDLScaleMode::YUY2x2 => "yuy2x2",
                    SDLScaleMode::None => "none",
                }
                .to_string(),
            );
        }

        if self.sdl_options.use_all_heads {
            args.push("-useallheads".to_string());
        }

        if let Some(window_id) = &self.sdl_options.attach_window
            && !window_id.is_empty()
        {
            args.push("-attach_window".to_string());
            args.push(window_id.clone());
        }

        if self.sdl_options.enable_keymap {
            args.push("-keymap".to_string());
            if let Some(keymap_file) = &self.sdl_options.keymap_file
                && !keymap_file.is_empty()
            {
                args.push("-keymap_file".to_string());
                args.push(keymap_file.clone());
            }
        }

        if self.sdl_options.enable_touch {
            args.push("-enable_touch".to_string());
        }
        if self.sdl_options.sixaxis_support {
            args.push("-sixaxis".to_string());
        }
        if self.sdl_options.dual_lightgun {
            args.push("-dual_lightgun".to_string());
        }

        for (i, mapping) in self.sdl_options.lightgun_mappings.iter().enumerate() {
            if !mapping.is_empty() {
                args.push(format!("-lightgun_index{}", i + 1));
                args.push(mapping.clone());
            }
        }

        // OSD options
        if let Some(ui_key) = &self.osd_options.ui_mode_key
            && !ui_key.is_empty()
        {
            args.push("-uimodekey".to_string());
            args.push(ui_key.clone());
        }

        if let Some(controller_map) = &self.osd_options.controller_map_file
            && !controller_map.is_empty()
        {
            args.push("-controller_map".to_string());
            args.push(controller_map.clone());
        }

        if self.osd_options.background_input {
            args.push("-background_input".to_string());
        }

        match self.osd_options.keyboard_provider {
            OSDProvider::SDL => {
                args.push("-keyboardprovider".to_string());
                args.push("sdl".to_string());
            }
            OSDProvider::None => {
                args.push("-keyboardprovider".to_string());
                args.push("none".to_string());
            }
            OSDProvider::Auto => {}
        }

        match self.osd_options.mouse_provider {
            OSDProvider::SDL => {
                args.push("-mouseprovider".to_string());
                args.push("sdl".to_string());
            }
            OSDProvider::None => {
                args.push("-mouseprovider".to_string());
                args.push("none".to_string());
            }
            OSDProvider::Auto => {}
        }

        match self.osd_options.lightgun_provider {
            LightgunProvider::SDL => {
                args.push("-lightgunprovider".to_string());
                args.push("sdl".to_string());
            }
            LightgunProvider::X11 => {
                args.push("-lightgunprovider".to_string());
                args.push("x11".to_string());
            }
            LightgunProvider::None => {
                args.push("-lightgunprovider".to_string());
                args.push("none".to_string());
            }
            LightgunProvider::Auto => {}
        }

        match self.osd_options.joystick_provider {
            JoystickProvider::SDLGame => {
                args.push("-joystickprovider".to_string());
                args.push("sdlgame".to_string());
            }
            JoystickProvider::SDLJoy => {
                args.push("-joystickprovider".to_string());
                args.push("sdljoy".to_string());
            }
            JoystickProvider::None => {
                args.push("-joystickprovider".to_string());
                args.push("none".to_string());
            }
            JoystickProvider::Auto => {}
        }

        match self.osd_options.ui_font_provider {
            OSDProvider::SDL => {
                args.push("-uifontprovider".to_string());
                args.push("sdl".to_string());
            }
            OSDProvider::None => {
                args.push("-uifontprovider".to_string());
                args.push("none".to_string());
            }
            OSDProvider::Auto => {}
        }

        match self.osd_options.output_provider {
            OutputProvider::Console => {
                args.push("-output".to_string());
                args.push("console".to_string());
            }
            OutputProvider::Network => {
                args.push("-output".to_string());
                args.push("network".to_string());
            }
            OutputProvider::None => {
                args.push("-output".to_string());
                args.push("none".to_string());
            }
        }

        args.extend(Self::split_custom_args(&self.miscellaneous.custom_args));

        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_eq_covers_all_nested_sections() {
        let base = GameProperties::default();

        let mut p = base.clone();
        p.game_name = "pacman".to_string();
        assert_ne!(p, base);

        let mut p = base.clone();
        p.advanced.enable_glsl = true;
        assert_ne!(p, base);

        let mut p = base.clone();
        p.sdl_options.show_video_fps = true;
        assert_ne!(p, base);

        let mut p = base.clone();
        p.osd_options.background_input = true;
        assert_ne!(p, base);

        let mut p = base.clone();
        p.miscellaneous.custom_args = "-verbose".to_string();
        assert_ne!(p, base);

        let mut p = base.clone();
        p.sound.sound_mode = SoundMode::PulseAudio;
        assert_ne!(p, base);

        let mut p = base.clone();
        p.sound.audio_latency = 1.5;
        assert_ne!(p, base);

        let mut p = base.clone();
        p.screen.triple_buffering = true;
        assert_ne!(p, base);

        let mut p = base.clone();
        p.display.use_bilinear_filtering = true;
        assert_ne!(p, base);
    }

    #[test]
    fn split_custom_args_preserves_quotes_and_escapes() {
        assert!(GameProperties::split_custom_args("   ").is_empty());
        assert_eq!(
            GameProperties::split_custom_args(
                r#"-rompath "/my/rom dir" -cheat -title 'Pac Man' -arg "say \"hi\"" -path dir\ with\ space"#
            ),
            vec![
                "-rompath",
                "/my/rom dir",
                "-cheat",
                "-title",
                "Pac Man",
                "-arg",
                "say \"hi\"",
                "-path",
                "dir with space",
            ]
        );
    }

    #[test]
    fn to_mame_args_emits_corrected_b2_b3_flags_and_negative_overrides() {
        let mut props = GameProperties::default();
        props.display.run_in_window = false;
        props.display.start_out_maximized = false;
        props.display.enforce_aspect_ratio = false;
        props.display.use_non_integer_scaling = false;
        props.display.use_bilinear_filtering = true;
        props.display.update_main_window_during_pause = true;
        props.display.rotation = RotationMode::Rotate180;
        props.display.gamma_correction = 1.25;

        props.screen.sleep_when_idle = false;
        props.screen.triple_buffering = true;
        props.screen.sync_to_monitor_refresh = true;
        props.screen.effect = Some("scanlines".to_string());

        props.sound.sound_mode = SoundMode::PulseAudio;
        props.sound.use_samples = false;
        props.sound.audio_latency = 1.5;

        props.miscellaneous.exit_after = true;
        props.miscellaneous.crop = true;
        props.miscellaneous.offscreen_reload = true; // Must be omitted
        props.miscellaneous.view = ViewSelection::Custom("Pixel Aspect (4:3)".to_string());
        props.miscellaneous.custom_args = "-bgfx_lut \"my lut.png\"".to_string();

        let args = props.to_mame_args();
        assert!(args.contains(&"-nowindow".to_string()));
        assert!(args.contains(&"-nomaximize".to_string()));
        assert!(args.contains(&"-nokeepaspect".to_string()));
        assert!(args.contains(&"-nounevenstretch".to_string()));
        assert!(args.contains(&"-filter".to_string()));
        assert!(args.contains(&"-update_in_pause".to_string()));
        assert!(args.contains(&"-flipx".to_string()));
        assert!(args.contains(&"-flipy".to_string()));
        assert!(!args.contains(&"-ror".to_string()));
        assert!(args.contains(&"-nosleep".to_string()));
        assert!(args.contains(&"-syncrefresh".to_string()));
        assert!(args.contains(&"-nosamples".to_string()));
        assert!(args.contains(&"-exit_after_playback".to_string()));
        assert!(args.contains(&"-artwork_crop".to_string()));
        assert!(!args.contains(&"-exit_after".to_string()));
        assert!(!args.contains(&"-crop".to_string()));
        assert!(!args.contains(&"-offscreen_reload".to_string()));

        #[cfg(not(target_os = "windows"))]
        assert!(!args.contains(&"-triplebuffer".to_string()));

        let sound_idx = args.iter().position(|a| a == "-sound").unwrap();
        assert_eq!(args[sound_idx + 1], "pulse");

        let latency_idx = args.iter().position(|a| a == "-audio_latency").unwrap();
        assert_eq!(args[latency_idx + 1], "1.50");

        let view_idx = args.iter().position(|a| a == "-view").unwrap();
        assert_eq!(args[view_idx + 1], "Pixel Aspect (4:3)");

        assert_eq!(
            &args[args.len() - 2..],
            &["-bgfx_lut".to_string(), "my lut.png".to_string()]
        );

        // Rotate180 XOR manual flip_screen_left_right cancels flipx
        props.display.flip_screen_left_right = true;
        let xor_args = props.to_mame_args();
        assert!(!xor_args.contains(&"-flipx".to_string()));
        assert!(xor_args.contains(&"-flipy".to_string()));
    }

    #[test]
    fn to_mame_args_presets_validate_against_installed_mame() {
        let mame_path = std::path::Path::new("/usr/bin/mame");
        if !mame_path.exists() {
            return;
        }

        let mut presets = vec![("default", GameProperties::default())];

        let mut opengl = GameProperties::default();
        opengl.display.video_mode = VideoMode::OpenGL;
        opengl.advanced.enable_glsl = true;
        opengl.advanced.glsl_filter = GLSLFilter::Bicubic;
        opengl.advanced.force_power_of_two_textures = true;
        opengl.advanced.enable_vbo = false;
        opengl.advanced.enable_pbo = false;
        presets.push(("opengl_glsl", opengl));

        let mut bgfx = GameProperties::default();
        bgfx.display.video_mode = VideoMode::BGFX;
        bgfx.advanced.bgfx_settings.backend = BGFXBackend::Vulkan;
        bgfx.advanced.bgfx_settings.screen_chains = "crt-geom".to_string();
        bgfx.advanced.bgfx_settings.enable_debug = true;
        presets.push(("bgfx", bgfx));

        let mut rotate_audio = GameProperties::default();
        rotate_audio.display.video_mode = VideoMode::Software;
        rotate_audio.display.rotation = RotationMode::Rotate180;
        rotate_audio.display.use_bilinear_filtering = true;
        rotate_audio.display.update_main_window_during_pause = true;
        rotate_audio.sound.sound_mode = SoundMode::PulseAudio;
        rotate_audio.sound.audio_latency = 1.5;
        rotate_audio.miscellaneous.exit_after = true;
        rotate_audio.miscellaneous.crop = true;
        presets.push(("rotate_pulse", rotate_audio));

        let mut negative_portaudio = GameProperties::default();
        negative_portaudio.display.run_in_window = false;
        negative_portaudio.display.start_out_maximized = false;
        negative_portaudio.display.enforce_aspect_ratio = false;
        negative_portaudio.display.use_non_integer_scaling = false;
        negative_portaudio.screen.sleep_when_idle = false;
        negative_portaudio.sound.sound_mode = SoundMode::PortAudio;
        negative_portaudio.sound.use_samples = false;
        presets.push(("negative_portaudio", negative_portaudio));

        for (label, props) in presets {
            let args = props.to_mame_args();
            let output = std::process::Command::new(mame_path)
                .arg("-validate")
                .arg("pacman")
                .args(&args)
                .output()
                .expect("failed to execute /usr/bin/mame");
            assert!(
                output.status.success(),
                "MAME -validate pacman failed for preset '{label}' with args {:?}\nstdout: {}\nstderr: {}",
                args,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
