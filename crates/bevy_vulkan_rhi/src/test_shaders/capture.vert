// Device-test shader: the triangle's vertex shader, also capturing each
// vertex's position and color into transform feedback buffer 0 in the
// triangle's own vertex layout, so the capture can be drawn again.
#version 450

layout(location = 0) in vec2 position;
layout(location = 1) in vec4 color;

layout(location = 0) out vec4 vertex_color;
layout(location = 1, xfb_buffer = 0, xfb_offset = 0, xfb_stride = 24) out vec2 captured_position;
layout(location = 2, xfb_buffer = 0, xfb_offset = 8) out vec4 captured_color;

void main() {
    vertex_color = color;
    captured_position = position;
    captured_color = color;
    gl_Position = vec4(position, 0.0, 1.0);
}
