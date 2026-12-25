use crate::{common_conditions::*, Axis, ButtonInput, ButtonState};
use alloc::vec::Vec;
use bevy_ecs::{
    system::{IntoSystem, System},
    world::World,
};
use bevy_platform::collections::HashSet;

/// What the condition says in three frames: in the first the input `7` is pressed, in the second
/// it's held, and in the third it's released.
fn in_three_frames<M>(condition: impl IntoSystem<(), bool, M>) -> [bool; 3] {
    let mut world = World::new();
    let mut condition = IntoSystem::into_system(condition);
    condition.initialize(&mut world);
    world.init_resource::<ButtonInput<u8>>();
    let actions: [fn(&mut ButtonInput<u8>); 3] =
        [|input| input.press(7), |_| {}, |input| input.release(7)];
    actions.map(|action| {
        let mut input = world.resource_mut::<ButtonInput<u8>>();
        input.clear();
        action(&mut input);
        condition.run((), &mut world).unwrap()
    })
}

#[test]
fn conditions_follow_the_input_through_its_frames() {
    assert_eq!(in_three_frames(input_pressed(7_u8)), [true, true, false]);
    assert_eq!(
        in_three_frames(input_just_pressed(7_u8)),
        [true, false, false]
    );
    assert_eq!(
        in_three_frames(input_just_released(7_u8)),
        [false, false, true]
    );
    assert_eq!(in_three_frames(input_pressed(8_u8)), [false; 3]);
}

#[test]
fn toggle_changes_with_each_press_and_stays() {
    assert_eq!(in_three_frames(input_toggle_active(false, 7_u8)), [true; 3]);
    assert_eq!(in_three_frames(input_toggle_active(true, 7_u8)), [false; 3]);
    assert_eq!(in_three_frames(input_toggle_active(true, 8_u8)), [true; 3]);
}

#[test]
fn all_just_pressed_or_released_needs_every_input() {
    let mut input = ButtonInput::<u8>::default();
    input.press(1);
    input.clear();
    input.press(2);
    input.press(3);
    assert!(input.all_just_pressed([2, 3]));
    assert!(!input.all_just_pressed([1, 2]));
    input.release(1);
    input.release(2);
    assert!(input.all_just_released([1, 2]));
    assert!(!input.all_just_released([2, 3]));
}

#[test]
fn axis_keeps_the_value_that_it_clamps() {
    let mut axis = Axis::<u8>::default();
    assert_eq!(axis.set(1, 2.5), None);
    assert_eq!(axis.set(2, -0.5), None);
    assert_eq!(axis.set(1, 1.5), Some(2.5));
    assert_eq!(axis.get(1), Some(1.0));
    assert_eq!(axis.get_unclamped(1), Some(1.5));
    assert_eq!(axis.get_unclamped(3), None);

    let axes: HashSet<u8> = axis.all_axes().copied().collect();
    assert_eq!(axes, HashSet::from([1, 2]));
    let mut values: Vec<_> = axis.all_axes_and_values().collect();
    values.sort_by_key(|(axis, _)| **axis);
    assert_eq!(values, [(&1, 1.5), (&2, -0.5)]);
}

#[test]
fn only_a_pressed_button_is_pressed() {
    assert!(ButtonState::Pressed.is_pressed());
    assert!(!ButtonState::Released.is_pressed());
}
