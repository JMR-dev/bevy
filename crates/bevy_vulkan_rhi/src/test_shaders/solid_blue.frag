// Device-test shader: writes opaque blue, whatever the vertex color, so a
// draw shows which shader group ran.
#version 450

layout(location = 0) in vec4 vertex_color;

layout(location = 0) out vec4 fragment_color;

void main() {
    fragment_color = vec4(0.0, 0.0, 1.0, 1.0);
}
