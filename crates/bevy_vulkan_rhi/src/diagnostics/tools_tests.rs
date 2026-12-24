//! Unit tests for reading tool properties.

use ash::vk;

use super::tools::ToolInfo;

fn fill<const N: usize>(text: &[u8]) -> [core::ffi::c_char; N] {
    let mut out = [0; N];
    for (slot, byte) in out.iter_mut().zip(text) {
        *slot = *byte as core::ffi::c_char;
    }
    out
}

#[test]
fn reads_each_field_of_a_tool() {
    let raw = vk::PhysicalDeviceToolProperties {
        name: fill(b"Khronos Validation Layer"),
        version: fill(b"1.4.363"),
        purposes: vk::ToolPurposeFlags::VALIDATION | vk::ToolPurposeFlags::DEBUG_MARKERS_EXT,
        description: fill(b"Checks API usage"),
        layer: fill(b"VK_LAYER_KHRONOS_validation"),
        ..Default::default()
    };
    let tool = ToolInfo::from_raw(&raw);
    assert_eq!(tool.name, "Khronos Validation Layer");
    assert_eq!(tool.version, "1.4.363");
    assert_eq!(tool.description, "Checks API usage");
    assert_eq!(tool.layer.as_deref(), Some("VK_LAYER_KHRONOS_validation"));
    assert!(tool.purposes.contains(vk::ToolPurposeFlags::VALIDATION));
}

#[test]
fn a_tool_outside_a_layer_has_no_layer_name() {
    let raw = vk::PhysicalDeviceToolProperties {
        name: fill(b"capture"),
        ..Default::default()
    };
    assert_eq!(ToolInfo::from_raw(&raw).layer, None);
}

#[test]
fn unterminated_text_is_read_to_the_end_of_its_array() {
    let raw = vk::PhysicalDeviceToolProperties {
        version: [b'7' as core::ffi::c_char; vk::MAX_EXTENSION_NAME_SIZE],
        ..Default::default()
    };
    assert_eq!(
        ToolInfo::from_raw(&raw).version.len(),
        vk::MAX_EXTENSION_NAME_SIZE
    );
}
