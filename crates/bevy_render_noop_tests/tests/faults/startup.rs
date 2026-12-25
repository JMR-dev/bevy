//! Faults that happen before the first frame, while the plugins are finished.

use bevy_app::{App, Plugin};
use bevy_render::renderer::RenderDevice;
use bevy_render_noop_tests::{DeviceProfile, RenderTestApp};

use crate::texture_without_size;

/// A plugin that misuses the device as soon as it gets it.
struct FaultyFinish;

impl Plugin for FaultyFinish {
    fn build(&self, _: &mut App) {}

    fn finish(&self, app: &mut App) {
        let device = app.world().resource::<RenderDevice>();
        device.create_texture(&texture_without_size());
    }
}

#[test]
fn a_wgpu_error_while_plugins_finish_is_reported_before_the_first_frame() {
    let built = RenderTestApp::try_on_device(&DeviceProfile::default(), |app: &mut App| {
        app.add_plugins(FaultyFinish);
    });

    let Err(failure) = built else {
        panic!("the plugin's texture is invalid, so the app shouldn't be handed out");
    };
    assert!(
        failure.has_wgpu_error("planted texture"),
        "unexpected failure: {failure}"
    );
}
