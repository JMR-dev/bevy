//! Colors as the graphics API and shaders get them.

/// WGSL's `vec4<f32>` has a size and an alignment of 16 bytes:
/// <https://www.w3.org/TR/WGSL/#alignment-and-size>.
#[cfg(feature = "encase")]
#[test]
fn linear_rgba_has_the_layout_of_a_vec4() {
    use crate::LinearRgba;
    use alloc::vec::Vec;
    use encase::{ShaderSize, ShaderType, UniformBuffer};

    #[derive(ShaderType)]
    struct AfterNumber {
        number: f32,
        color: LinearRgba,
    }

    assert_eq!(LinearRgba::SHADER_SIZE.get(), 16);
    assert_eq!(LinearRgba::min_size().get(), 16);

    let color = LinearRgba::new(0.1, 0.2, 0.3, 0.4);
    let mut buffer = UniformBuffer::new(Vec::<u8>::new());
    buffer.write(&AfterNumber { number: 5.0, color }).unwrap();
    let numbers = [5.0, 0.0, 0.0, 0.0, 0.1, 0.2, 0.3, 0.4];
    let bytes: Vec<u8> = numbers.into_iter().flat_map(f32::to_le_bytes).collect();
    assert_eq!(buffer.as_ref(), &bytes);

    let color_buffer = UniformBuffer::new(&bytes[16..]);
    assert_eq!(color_buffer.create::<LinearRgba>().unwrap(), color);
    let mut read = LinearRgba::NONE;
    color_buffer.read(&mut read).unwrap();
    assert_eq!(read, color);
}

#[cfg(feature = "wgpu-types")]
#[test]
fn wgpu_gets_the_channels_of_rgb_colors() {
    use crate::{LinearRgba, Srgba};

    let expected = wgpu_types::Color {
        r: 0.25,
        g: 0.5,
        b: 0.75,
        a: 0.125,
    };
    let linear = LinearRgba::new(0.25, 0.5, 0.75, 0.125);
    assert_eq!(wgpu_types::Color::from(linear), expected);
    let srgba = Srgba::new(0.25, 0.5, 0.75, 0.125);
    assert_eq!(wgpu_types::Color::from(srgba), expected);
}

/// The fields of wgpu's color are red, green and blue, not whatever channels a color has.
#[cfg(feature = "wgpu-types")]
#[test]
fn wgpu_gets_red_green_and_blue_of_other_colors() {
    use super::{assert_same_color, BRICK};
    use crate::LinearRgba;

    for color in [
        wgpu_types::Color::from(BRICK.oklab.with_alpha(0.25)),
        wgpu_types::Color::from(BRICK.okhsl.with_alpha(0.25)),
    ] {
        let [red, green, blue, alpha] = [color.r, color.g, color.b, color.a].map(|v| v as f32);
        let actual = LinearRgba::new(red, green, blue, alpha);
        assert_same_color(actual, BRICK.linear_rgb.with_alpha(0.25), "wgpu");
    }
}
