// Device-test shader: passes each triangle patch through, split into
// four triangles along each edge.
#version 450

layout(vertices = 3) out;

layout(location = 0) in vec4 vertex_color[];

layout(location = 0) out vec4 control_color[];

void main() {
    control_color[gl_InvocationID] = vertex_color[gl_InvocationID];
    gl_out[gl_InvocationID].gl_Position = gl_in[gl_InvocationID].gl_Position;
    if (gl_InvocationID == 0) {
        gl_TessLevelOuter[0] = 4.0;
        gl_TessLevelOuter[1] = 4.0;
        gl_TessLevelOuter[2] = 4.0;
        gl_TessLevelInner[0] = 4.0;
    }
}
