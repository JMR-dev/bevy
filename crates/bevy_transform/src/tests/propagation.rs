#[cfg(feature = "std")]
use crate::systems::PropagateTransformsParams;

/// `bevy_tasks` shares the state between threads if its own `multi_threaded` is on, whatever the
/// features of this crate are. The test fails to compile if that isn't possible.
#[cfg(feature = "std")]
#[test]
fn threads_can_share_the_state() {
    fn is_shareable<T: Sync>() {}
    is_shareable::<PropagateTransformsParams<'static, 'static>>();
}
