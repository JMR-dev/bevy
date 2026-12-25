// Device-test shader: writes the fragment's shading rate flags into red
// as a whole byte, and the vertex color's other channels as they are.
#version 460
#extension GL_EXT_fragment_shading_rate : require

layout(location = 0) in vec4 vertex_color;

layout(location = 0) out vec4 fragment_color;

void main() {
    fragment_color = vec4(float(gl_ShadingRateEXT) / 255.0, vertex_color.gba);
}
