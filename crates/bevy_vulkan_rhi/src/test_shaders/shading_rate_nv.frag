// Device-test shader: writes the fragment's size in pixels into red as
// width * 16 + height, and the vertex color's other channels as they are.
#version 460
#extension GL_NV_shading_rate_image : require

layout(location = 0) in vec4 vertex_color;

layout(location = 0) out vec4 fragment_color;

void main() {
    float size = float(gl_FragmentSizeNV.x * 16 + gl_FragmentSizeNV.y);
    fragment_color = vec4(size / 255.0, vertex_color.gba);
}
