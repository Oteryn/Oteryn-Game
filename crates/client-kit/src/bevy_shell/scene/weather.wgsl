// Fog, clouds, rain, snow and sand over the map. Everything stands in the world, so that it
// stays behind when the player walks; the picture has one texel to a pixel of a sprite.

struct Weather {
    // The tile at the top left corner, then the size of the map; in tiles.
    place: vec4<f32>,
    // The sky (weather.rs), its strength from 0 to 1, seconds.
    state: vec4<f32>,
    // The light of the world without lamps.
    ambient: vec4<f32>,
    // The place of the first bit of `dry`, in the same tiles as `place`.
    roofs: vec4<f32>,
    // A set bit is a tile under a roof: a number holds a row of 32 tiles.
    dry: array<vec4<u32>, 4>,
}

// 2 is the group that Bevy gives the material of a 2D mesh.
@group(2) @binding(0) var<uniform> weather: Weather;

const CLOUDS: i32 = 1;
const RAIN: i32 = 2;
const STORM: i32 = 3;
const FOG: i32 = 4;
const SNOW: i32 = 5;
const BLIZZARD: i32 = 6;
const SAND: i32 = 7;

const TILE: f32 = 32.0;

fn mixed(seed: u32) -> u32 {
    let state = seed * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// Three numbers from 0 to 1 of a cell. The place starts again after 256 tiles (weather.rs);
// so do the cells, with a power of two of them to these tiles.
fn chance(cell: vec2<i32>, cells: i32, salt: u32) -> vec3<f32> {
    let at = vec2<u32>(cell & vec2<i32>(cells - 1, cells - 1));
    let a = mixed(at.x + mixed(at.y + mixed(salt)));
    let b = mixed(a);
    return vec3<f32>(vec3<u32>(a, b, mixed(b)) >> vec3<u32>(8u)) / 16777216.0;
}

// Smooth noise with one value to `side` tiles.
fn noise(at: vec2<f32>, side: f32, salt: u32) -> f32 {
    let cells = i32(256.0 / side);
    let grid = at / side;
    let cell = vec2<i32>(floor(grid));
    let part = fract(grid);
    let soft = part * part * (3.0 - 2.0 * part);
    let top = mix(
        chance(cell, cells, salt).x,
        chance(cell + vec2<i32>(1, 0), cells, salt).x,
        soft.x,
    );
    let bottom = mix(
        chance(cell + vec2<i32>(0, 1), cells, salt).x,
        chance(cell + vec2<i32>(1, 1), cells, salt).x,
        soft.x,
    );
    return mix(top, bottom, soft.y);
}

// Billows: large swathes with torn edges.
fn billow(at: vec2<f32>, salt: u32) -> f32 {
    return 0.5 * noise(at, 4.0, salt)
        + 0.28 * noise(at, 2.0, salt + 1u)
        + 0.15 * noise(at, 1.0, salt + 2u)
        + 0.07 * noise(at, 0.5, salt + 3u);
}

// Puts `front` over `back`; both not premultiplied.
fn over(back: vec4<f32>, front: vec4<f32>) -> vec4<f32> {
    let alpha = front.a + back.a * (1.0 - front.a);
    if alpha <= 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>((front.rgb * front.a + back.rgb * back.a * (1.0 - front.a)) / alpha, alpha);
}

// Slanting drops: a cell is 8 by 64 pixels, and holds a drop or none.
fn drops(pixel: vec2<f32>, time: f32, share: f32, speed: f32, salt: u32) -> f32 {
    let at = vec2<f32>(floor(pixel.x + pixel.y * 0.25), pixel.y);
    let column = i32(floor(at.x / 8.0));
    let own = chance(vec2<i32>(column, 0), 256, salt);
    let fallen = at.y - time * speed * (0.85 + 0.3 * own.x) + own.y * 64.0;
    let row = i32(floor(fallen / 64.0));
    let drop = chance(vec2<i32>(column, row), 128, salt + 1u);
    if drop.x > share {
        return 0.0;
    }
    let tall = 9.0 + 7.0 * drop.y;
    let along = fallen - f32(row) * 64.0 - drop.z * (64.0 - tall);
    let here = f32(column * 8) + floor(own.z * 8.0);
    if at.x != here || along < 0.0 || along > tall {
        return 0.0;
    }
    // Brighter at the lower end.
    return 0.35 + 0.65 * along / tall;
}

// Where drops hit the ground: a small ring that opens and is gone.
fn splashes(pixel: vec2<f32>, time: f32, share: f32) -> f32 {
    let cell = vec2<i32>(floor(pixel / 16.0));
    let beat = time * 2.5 + chance(cell, 512, 31u).x;
    let hit = chance(cell, 512, 32u + (u32(floor(beat)) & 1023u));
    if hit.x > share {
        return 0.0;
    }
    let middle = vec2<f32>(cell) * 16.0 + 4.0 + 8.0 * hit.yz;
    let away = (pixel - middle) * vec2<f32>(1.0, 2.0);
    let age = fract(beat);
    let ring = abs(length(away) - 1.0 - 3.0 * age);
    return (1.0 - age) * (1.0 - smoothstep(0.4, 1.0, ring));
}

// Flakes that sway: one or none to a cell of `side` pixels.
fn flakes(
    pixel: vec2<f32>,
    time: f32,
    wind: vec2<f32>,
    side: f32,
    share: f32,
    salt: u32,
) -> f32 {
    let drift = pixel - wind * time;
    let cell = vec2<i32>(floor(drift / side));
    let flake = chance(cell, i32(256.0 * TILE / side), salt);
    if flake.x > share {
        return 0.0;
    }
    let radius = 0.8 + 1.1 * flake.y;
    let room = side - 2.0 * (radius + 3.0);
    let sway = 2.0 * sin(time * (1.0 + flake.y) + flake.z * 40.0);
    let middle = vec2<f32>(cell) * side
        + radius + 3.0
        + room * vec2<f32>(fract(flake.x * 57.0 / share), flake.z)
        + vec2<f32>(sway, 0.0);
    return 1.0 - smoothstep(radius - 0.5, radius + 0.5, distance(drift, middle));
}

fn rain(pixel: vec2<f32>, time: f32, strength: f32) -> vec4<f32> {
    let near = drops(pixel, time, 0.10 + 0.30 * strength, 620.0, 11u);
    let far = drops(pixel + vec2<f32>(3.0, 17.0), time, 0.10 + 0.35 * strength, 430.0, 21u);
    let wet = vec4<f32>(0.03, 0.05, 0.09, 0.05 + 0.13 * strength);
    let ring = vec4<f32>(0.62, 0.72, 0.85, 0.45 * splashes(pixel, time, 0.1 + 0.25 * strength));
    let back = over(wet, ring);
    let drop = max(0.5 * near, 0.28 * far);
    return over(back, vec4<f32>(0.60, 0.70, 0.85, drop));
}

// Whether the tile of this pixel lies under a roof.
fn sheltered(pixel: vec2<f32>) -> bool {
    let tile = vec2<i32>(floor(pixel / TILE)) - vec2<i32>(weather.roofs.xy);
    if tile.x < 0 || tile.x > 31 || tile.y < 0 || tile.y > 15 {
        return false;
    }
    let row = weather.dry[tile.y / 4][tile.y % 4];
    return ((row >> u32(tile.x)) & 1u) == 1u;
}

// Location 2 is the texture coordinate of Bevy's own vertex shader of a 2D mesh.
@fragment
fn fragment(@location(2) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let sky = i32(weather.state.x);
    let strength = weather.state.y;
    let time = weather.state.z;
    let at = weather.place.xy + uv * weather.place.zw;
    let pixel = floor(at * TILE);
    if sheltered(pixel) {
        return vec4<f32>(0.0);
    }
    var seen = vec4<f32>(0.0);
    if sky == FOG {
        // Two sheets that pass each other tear open and close again.
        let low = billow(at - time * vec2<f32>(0.32, 0.10), 1u);
        let high = billow(at + time * vec2<f32>(0.14, -0.05), 5u);
        let thick = smoothstep(0.40, 0.68, 0.6 * low + 0.4 * high);
        seen = vec4<f32>(0.66, 0.70, 0.73, thick * (0.20 + 0.45 * strength));
    } else if sky == CLOUDS {
        let shade = smoothstep(0.48, 0.66, billow(at - time * vec2<f32>(0.5, 0.2), 9u));
        seen = vec4<f32>(0.0, 0.0, 0.02, shade * (0.12 + 0.2 * strength));
    } else if sky == RAIN {
        seen = rain(pixel, time, strength);
    } else if sky == STORM {
        let dark = vec4<f32>(0.01, 0.015, 0.04, 0.12 + 0.18 * strength);
        seen = over(dark, rain(pixel, time, 0.5 + 0.5 * strength));
        // At most one stroke of lightning in seven seconds, a soft one.
        let stroke = chance(vec2<i32>(i32(floor(time / 7.0)), 3), 256, 41u);
        let since = fract(time / 7.0) * 7.0 - 1.0 - 4.0 * stroke.y;
        if stroke.x < 0.6 && since > 0.0 {
            seen = over(seen, vec4<f32>(0.75, 0.8, 1.0, 0.3 * exp(-since * 6.0)));
        }
    } else if sky == SNOW {
        let wind = vec2<f32>(7.0, 0.0);
        let near = flakes(pixel, time, wind + vec2<f32>(0.0, 46.0), 16.0, 0.15 + 0.3 * strength, 51u);
        let middle = flakes(pixel, time, wind + vec2<f32>(0.0, 34.0), 16.0, 0.15 + 0.35 * strength, 52u);
        let far = flakes(pixel, time, wind + vec2<f32>(0.0, 25.0), 16.0, 0.2 + 0.4 * strength, 53u);
        let flake = max(0.95 * near, max(0.7 * middle, 0.45 * far));
        seen = vec4<f32>(0.90, 0.94, 1.0, flake);
    } else if sky == BLIZZARD {
        let drift = billow(at - time * vec2<f32>(3.2, 0.7), 61u);
        let veil = smoothstep(0.35, 0.7, drift) * (0.15 + 0.3 * strength);
        let near = flakes(pixel, time, vec2<f32>(190.0, 95.0), 16.0, 0.4 + 0.4 * strength, 62u);
        let far = flakes(pixel, time, vec2<f32>(140.0, 70.0), 16.0, 0.4 + 0.5 * strength, 63u);
        seen = over(
            vec4<f32>(0.70, 0.77, 0.86, veil),
            vec4<f32>(0.92, 0.96, 1.0, max(0.9 * near, 0.6 * far)),
        );
    } else if sky == SAND {
        let drift = billow(at - time * vec2<f32>(4.0, 0.4), 71u);
        let veil = smoothstep(0.32, 0.7, drift) * (0.2 + 0.35 * strength);
        let grain = flakes(pixel, time, vec2<f32>(260.0, 25.0), 16.0, 0.3 + 0.4 * strength, 72u);
        seen = over(
            vec4<f32>(0.42, 0.27, 0.10, veil),
            vec4<f32>(0.62, 0.43, 0.18, 0.6 * grain),
        );
    }
    // The night darkens it as it darkens the map.
    return vec4<f32>(seen.rgb * weather.ambient.rgb, seen.a);
}
