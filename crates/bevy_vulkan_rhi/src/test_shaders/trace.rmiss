#version 460
#extension GL_EXT_ray_tracing : require

// A ray that hits nothing reports 0.

layout(location = 0) rayPayloadInEXT uint payload;

void main() {
    payload = 0;
}
