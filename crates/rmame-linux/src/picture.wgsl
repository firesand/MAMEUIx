// The board's picture on an arcade tube, or as plain pixels. Everything here
// works in linear light and averages over whole window pixels, so no window
// size makes some lines or pixels look thicker or brighter than others.

struct View {
    origin: vec2f,  // of the picture in the window, in window pixels
    size: vec2f,
    upright: f32,   // 1 if the tube stands on its side
    encode: f32,    // 1 if the window doesn't convert to sRGB by itself
    stripe: f32,    // width of a phosphor stripe in window pixels
    stripes: f32,   // how strongly they show
}

@group(0) @binding(0) var frame: texture_2d<f32>;
@group(0) @binding(1) var<uniform> view: View;
@group(0) @binding(2) var halo: texture_2d<f32>;
@group(0) @binding(3) var smooth_: sampler;

@vertex fn cover(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = array(vec2f(-1, 1), vec2f(3, 1), vec2f(-1, -3))[index];
    return vec4f(corner, 0, 1);
}

fn pixel(at: vec2i) -> vec3f {
    return textureLoad(frame, clamp(at, vec2i(0), vec2i(textureDimensions(frame)) - 1), 0).rgb;
}

fn finish(light: vec3f) -> vec4f {
    let c = clamp(light, vec3f(0), vec3f(1));
    let curve = select(1.055 * pow(c, vec3f(1 / 2.4)) - 0.055, 12.92 * c, c < vec3f(0.0031308));
    return vec4f(mix(c, curve, view.encode), 1);
}

/// The part of the game's picture under this window pixel: near and far corner.
fn footprint(position: vec4f) -> mat2x2f {
    let scale = vec2f(textureDimensions(frame)) / view.size;
    let near = (floor(position.xy) - view.origin) * scale;
    return mat2x2f(near, near + scale);
}

@fragment fn sharp(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let area = footprint(position);
    let first = vec2i(floor(area[0] + 0.0005));
    let last = min(vec2i(ceil(area[1] - 0.0005)) - 1, first + 3);
    var light = vec3f(0);
    var total = 0.0;
    for (var y = first.y; y <= last.y; y++) {
        for (var x = first.x; x <= last.x; x++) {
            let at = vec2f(vec2i(x, y));
            let side = min(area[1], at + 1) - max(area[0], at);
            light += pixel(vec2i(x, y)) * side.x * side.y;
            total += side.x * side.y;
        }
    }
    return finish(light / total);
}

/// Share of a round, soft spot of width 1 that lies before `t`.
fn before(t: vec3f) -> vec3f {
    return 0.5 + 0.5 * tanh(0.851 * t);
}

/// Light the beam has while drawing `line` at `x`. The electronics that drive
/// it can't switch at once, so neighbouring pixels run into each other a bit.
fn beam(line: i32, x: f32, blur: f32) -> vec3f {
    var light = vec3f(0);
    var total = 0.0;
    let middle = i32(floor(x));
    for (var i = middle - 2; i <= middle + 2; i++) {
        let edges = before((vec3f(f32(i), f32(i + 1), 0) - x) / blur);
        let at = select(vec2i(i, line), vec2i(line, i), view.upright > 0.5);
        light += pixel(at) * (edges.y - edges.x);
        total += edges.y - edges.x;
    }
    return light / total;
}

@fragment fn tube(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let area = footprint(position);
    let turned = view.upright > 0.5;
    let along = select(vec2f(area[0].x, area[1].x), vec2f(area[0].y, area[1].y), turned);
    let across = select(vec2f(area[0].y, area[1].y), vec2f(area[0].x, area[1].x), turned);
    let height = across.y - across.x;
    let width = along.y - along.x;

    // Every line is a stripe of light with dark on both sides. More current
    // makes a wider spot: bright lines touch, dim ones stay apart. A line
    // always gives off the same light in total, however it falls on the pixels.
    let blur = sqrt(0.09 + width * width / 12);
    let narrow = max(0.21, 0.5 * height);
    var light = vec3f(0);
    let first = i32(floor(across.x - 1.0));
    let last = min(i32(floor(across.y + 1.0)), first + 6);
    for (var line = first; line <= last; line++) {
        let level = beam(line, 0.5 * (along.x + along.y), blur);
        let spot = narrow + 0.23 * level;
        let centre = f32(line) + 0.5;
        light += level * (before((across.y - centre) / spot) - before((across.x - centre) / spot));
    }
    light /= height;

    // Light scattered in the glass.
    let uv = (position.xy - view.origin) / view.size;
    light += 0.07 * (textureSampleLevel(halo, smooth_, uv, 0.0).rgb - light);
    light = min(light, vec3f(1));

    // Red, green and blue phosphor side by side. They average to white, and
    // the bright parts of the picture spill over them.
    let place = floor(position.xy) - view.origin;
    let stripe = u32(max(select(place.x, place.y, turned), 0) / view.stripe) % 3;
    let phosphor = 3 * vec3f(vec3u(stripe) == vec3u(0, 1, 2)) - 1;
    return finish(light * (1 + view.stripes * phosphor * (1 - light)));
}

/// A quarter-size, heavily blurred copy of the picture.
@fragment fn scatter(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(frame));
    var light = vec3f(0);
    var total = 0.0;
    for (var y = -4; y <= 4; y++) {
        for (var x = -4; x <= 4; x++) {
            let offset = 2 * vec2f(vec2i(x, y));
            let share = exp(-dot(offset, offset) / 24);
            light += share * textureSampleLevel(frame, smooth_, (position.xy * 4 + offset) / size, 0.0).rgb;
            total += share;
        }
    }
    return vec4f(light / total, 1);
}
