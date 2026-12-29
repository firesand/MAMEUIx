use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsPreset {
    pub name: String,
    pub description: String,
    pub shader_chain: Option<String>,
    pub filter: bool,
    pub prescale: u8,
    pub bgfx_backend: BGFXBackend,
    pub bgfx_options: BGFXOptions,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum BGFXBackend {
    #[default]
    Auto,
    OpenGL,
    DirectX11,
    DirectX12,
    Vulkan,
    Metal,
    Gnm, // PlayStation 4
    Nvn, // Nintendo Switch
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BGFXOptions {
    pub debug: bool,
    pub profile: bool,
    pub vsync: bool,
    pub max_frame_latency: u32,
    pub gamma: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ShaderPreset {
    pub name: String,
    pub description: String,
    pub vertex_shader: Option<String>,
    pub fragment_shader: Option<String>,
    pub parameters: HashMap<String, f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsConfig {
    pub presets: Vec<GraphicsPreset>,
    pub shader_presets: Vec<ShaderPreset>,
    pub global_preset: String,
    pub current_shader: Option<String>,
    pub bgfx_path: Option<String>,
    pub shader_path: Option<String>,
}

impl Default for GraphicsConfig {
    fn default() -> Self {
        Self {
            presets: vec![
                GraphicsPreset {
                    name: "Original".to_string(),
                    description: "Raw pixels without filtering".to_string(),
                    shader_chain: None,
                    filter: false,
                    prescale: 1,
                    bgfx_backend: BGFXBackend::Auto,
                    bgfx_options: BGFXOptions::default(),
                },
                GraphicsPreset {
                    name: "CRT Classic".to_string(),
                    description: "Arcade monitor with scanlines".to_string(),
                    shader_chain: Some("crt-geom".to_string()),
                    filter: true,
                    prescale: 1,
                    bgfx_backend: BGFXBackend::OpenGL,
                    bgfx_options: BGFXOptions {
                        gamma: 1.2,
                        brightness: 1.0,
                        contrast: 1.1,
                        saturation: 1.0,
                        ..Default::default()
                    },
                },
                GraphicsPreset {
                    name: "LCD Sharp".to_string(),
                    description: "Sharp LCD display simulation".to_string(),
                    shader_chain: Some("lcd-sharp".to_string()),
                    filter: true,
                    prescale: 2,
                    bgfx_backend: BGFXBackend::Vulkan,
                    bgfx_options: BGFXOptions {
                        gamma: 1.0,
                        brightness: 1.1,
                        contrast: 1.2,
                        saturation: 0.9,
                        ..Default::default()
                    },
                },
                GraphicsPreset {
                    name: "Retro Scanlines".to_string(),
                    description: "Classic scanline effect".to_string(),
                    shader_chain: Some("scanlines".to_string()),
                    filter: true,
                    prescale: 1,
                    bgfx_backend: BGFXBackend::Auto,
                    bgfx_options: BGFXOptions::default(),
                },
            ],
            shader_presets: vec![
                ShaderPreset {
                    name: "crt-geom".to_string(),
                    description: "CRT geometry with curvature".to_string(),
                    vertex_shader: Some("crt-geom.vert".to_string()),
                    fragment_shader: Some("crt-geom.frag".to_string()),
                    parameters: {
                        let mut params = HashMap::new();
                        params.insert("curvature".to_string(), 4.0);
                        params.insert("scanlines".to_string(), 0.5);
                        params.insert("phosphor".to_string(), 0.3);
                        params
                    },
                },
                ShaderPreset {
                    name: "lcd-sharp".to_string(),
                    description: "Sharp LCD pixel grid".to_string(),
                    vertex_shader: Some("lcd.vert".to_string()),
                    fragment_shader: Some("lcd.frag".to_string()),
                    parameters: {
                        let mut params = HashMap::new();
                        params.insert("pixel_size".to_string(), 1.0);
                        params.insert("sharpness".to_string(), 0.8);
                        params
                    },
                },
                ShaderPreset {
                    name: "scanlines".to_string(),
                    description: "Simple scanline effect".to_string(),
                    vertex_shader: None,
                    fragment_shader: Some("scanlines.frag".to_string()),
                    parameters: {
                        let mut params = HashMap::new();
                        params.insert("intensity".to_string(), 0.7);
                        params.insert("frequency".to_string(), 2.0);
                        params
                    },
                },
            ],
            global_preset: "Original".to_string(),
            current_shader: None,
            bgfx_path: None,
            shader_path: None,
        }
    }
}

impl Default for BGFXOptions {
    fn default() -> Self {
        Self {
            debug: false,
            profile: false,
            vsync: true,
            max_frame_latency: 1,
            gamma: 1.0,
            brightness: 1.0,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}
