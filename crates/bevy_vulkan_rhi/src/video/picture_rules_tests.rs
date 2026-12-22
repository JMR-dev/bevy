//! Unit tests for the video picture rules.

use ash::vk;
use ash::vk::Handle;

use super::picture_rules::check_reference_images;
use crate::commands::CommandError;

#[test]
fn reference_pictures_share_an_image_unless_the_profile_separates_them() {
    let [first, second] = [1, 2].map(vk::Image::from_raw);
    let none = vk::VideoCapabilityFlagsKHR::empty();
    let separate = vk::VideoCapabilityFlagsKHR::SEPARATE_REFERENCE_IMAGES;
    assert!(check_reference_images(none, &[]).is_ok());
    assert!(check_reference_images(none, &[first, first]).is_ok());
    assert!(check_reference_images(separate, &[first, second]).is_ok());
    assert!(matches!(
        check_reference_images(none, &[first, first, second]),
        Err(CommandError::Invalid(
            "reference pictures share one image unless the profile allows separate ones"
        ))
    ));
}
