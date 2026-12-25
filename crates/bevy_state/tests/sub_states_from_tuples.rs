//! A sub state with a tuple of source states reacts once to a change, however many of its sources
//! changed at the same time.

use bevy_ecs::{
    message::{MessageRegistry, Messages},
    prelude::*,
};
use bevy_state::{
    prelude::*,
    state::{setup_state_transitions_in_world, FreelyMutableState, StateSet},
};

#[derive(States, Clone, PartialEq, Eq, Hash, Debug, Default)]
struct Level(u32);

#[derive(States, Clone, PartialEq, Eq, Hash, Debug, Default)]
struct Weather(u32);

/// Exists in every level but the first.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Playing;

impl SubStates for Playing {
    type SourceStates = (Level, Weather);

    fn should_exist((level, _): (Level, Weather)) -> Option<Self> {
        (level.0 > 0).then_some(Self)
    }
}

impl States for Playing {
    const DEPENDENCY_DEPTH: usize = <Self as SubStates>::SourceStates::SET_DEPENDENCY_DEPTH + 1;
}

impl FreelyMutableState for Playing {}

fn world_with_states() -> World {
    let mut world = World::new();
    setup_state_transitions_in_world(&mut world);
    MessageRegistry::register_message::<StateTransitionEvent<Level>>(&mut world);
    MessageRegistry::register_message::<StateTransitionEvent<Weather>>(&mut world);
    MessageRegistry::register_message::<StateTransitionEvent<Playing>>(&mut world);
    world.init_resource::<State<Level>>();
    world.init_resource::<State<Weather>>();

    let mut schedules = world.resource_mut::<Schedules>();
    let transitions = schedules.get_mut(StateTransition).unwrap();
    Level::register_state(transitions);
    Weather::register_state(transitions);
    Playing::register_sub_state_systems(transitions);
    world
}

fn transitions_of_sub_state(world: &World) -> usize {
    world
        .resource::<Messages<StateTransitionEvent<Playing>>>()
        .len()
}

#[test]
fn a_sub_state_reacts_once_if_two_sources_change_together() {
    let mut world = world_with_states();
    world.insert_resource(NextState::Pending(Level(1)));
    world.insert_resource(NextState::Pending(Weather(1)));

    world.run_schedule(StateTransition);
    assert_eq!(world.resource::<State<Playing>>().get(), &Playing);
    assert_eq!(transitions_of_sub_state(&world), 1);

    // Nothing changes any more
    world.run_schedule(StateTransition);
    assert_eq!(transitions_of_sub_state(&world), 1);
}
