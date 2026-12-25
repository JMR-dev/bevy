// Device-test shader: places each tessellated vertex inside its triangle
// patch and blends the corners' colors.
#version 450

layout(triangles, equal_spacing, ccw) in;

layout(location = 0) in vec4 control_color[];

layout(location = 0) out vec4 vertex_color;

void main() {
    vec3 weights = gl_TessCoord;
    vertex_color = weights.x * control_color[0] + weights.y * control_color[1]
        + weights.z * control_color[2];
    gl_Position = weights.x * gl_in[0].gl_Position + weights.y * gl_in[1].gl_Position
        + weights.z * gl_in[2].gl_Position;
}
