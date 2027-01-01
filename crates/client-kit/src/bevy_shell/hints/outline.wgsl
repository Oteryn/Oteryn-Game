// The outline of a shape: every texel beside the shape, and none of the shape itself.
// The quad is one texel larger than the texture on each side.

// 2 is the group that Bevy gives the material of a 2D mesh.
@group(2) @binding(0) var shape: texture_2d<f32>;

// Linear, not premultiplied.
const COLOUR: vec4<f32> = vec4<f32>(1.0, 0.9, 0.2, 0.6);

// There is nothing outside the texture, also where the shape touches its edge.
fn covered(at: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(shape));
    if any(at < vec2<i32>(0, 0)) || any(at >= size) {
        return 0.0;
    }
    return textureLoad(shape, at, 0).a;
}

// Location 2 is the texture coordinate of Bevy's own vertex shader of a 2D mesh.
@fragment
fn fragment(@location(2) uv: vec2<f32>) -> @location(0) vec4<f32> {
    let padded = vec2<f32>(textureDimensions(shape)) + vec2<f32>(2.0, 2.0);
    let texel = vec2<i32>(floor(uv * padded)) - vec2<i32>(1, 1);
    var beside = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            beside = max(beside, covered(texel + vec2<i32>(x, y)));
        }
    }
    return vec4<f32>(COLOUR.rgb, COLOUR.a * beside * (1.0 - covered(texel)));
}
