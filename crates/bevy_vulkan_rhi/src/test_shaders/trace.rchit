#version 460
#extension GL_EXT_ray_tracing : require

// A ray that hits the triangle reports the value in its hit group's shader
// binding table record.

layout(location = 0) rayPayloadInEXT uint payload;
layout(shaderRecordEXT, std430) buffer Record {
    uint value;
} record;

void main() {
    payload = record.value;
}
