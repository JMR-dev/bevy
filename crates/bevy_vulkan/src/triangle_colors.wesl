// Corner colors for the spike's triangle. A separate module so the triangle
// shader exercises WESL imports through Bevy's ShaderCache.

fn corner_color(index: u32) -> vec4<f32> {
    switch index {
        case 0u: { return vec4<f32>(0.95, 0.30, 0.25, 1.0); }
        case 1u: { return vec4<f32>(0.30, 0.85, 0.40, 1.0); }
        default: { return vec4<f32>(0.25, 0.45, 0.95, 1.0); }
    }
}
