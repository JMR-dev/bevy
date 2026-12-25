//! A computed state follows [`ComputedStates::ALLOW_SAME_STATE_TRANSITIONS`]
//! whether its source is one state or a tuple of states.

use bevy_ecs::{message::MessageRegistry, prelude::*};
use bevy_state::{
    prelude::*,
    state::{setup_state_transitions_in_world, FreelyMutableState},
};

#[derive(States, Clone, PartialEq, Eq, Hash, Debug, Default)]
enum Screen {
    #[default]
    Menu,
    Game {
        paused: bool,
    },
}

#[derive(States, Clone, PartialEq, Eq, Hash, Debug, Default)]
struct Sound;

fn while_in_game<C>(screen: &Screen, value: C) -> Option<C> {
    matches!(screen, Screen::Game { .. }).then_some(value)
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct FromOneState;

impl ComputedStates for FromOneState {
    type SourceStates = Screen;

    fn compute(screen: Screen) -> Option<Self> {
        while_in_game(&screen, Self)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct FromTuple;

impl ComputedStates for FromTuple {
    type SourceStates = (Screen, Sound);

    fn compute((screen, _): (Screen, Sound)) -> Option<Self> {
        while_in_game(&screen, Self)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct FromTupleOfOne;

impl ComputedStates for FromTupleOfOne {
    type SourceStates = (Screen,);

    fn compute((screen,): (Screen,)) -> Option<Self> {
        while_in_game(&screen, Self)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct FromTupleWithoutRepeats;

impl ComputedStates for FromTupleWithoutRepeats {
    type SourceStates = (Screen, Sound);

    const ALLOW_SAME_STATE_TRANSITIONS: bool = false;

    fn compute((screen, _): (Screen, Sound)) -> Option<Self> {
        while_in_game(&screen, Self)
    }
}

/// How often the schedules for the computed state's only value ran.
#[derive(Resource, Default, Debug, PartialEq)]
struct Runs {
    exit: u32,
    transition: u32,
    enter: u32,
}

fn world_with_states<C: ComputedStates>() -> World {
    let mut world = World::new();
    setup_state_transitions_in_world(&mut world);
    MessageRegistry::register_message::<StateTransitionEvent<Screen>>(&mut world);
    MessageRegistry::register_message::<StateTransitionEvent<Sound>>(&mut world);
    MessageRegistry::register_message::<StateTransitionEvent<C>>(&mut world);
    world.init_resource::<State<Screen>>();
    world.init_resource::<State<Sound>>();

    let mut schedules = world.resource_mut::<Schedules>();
    let transitions = schedules.get_mut(StateTransition).unwrap();
    Screen::register_state(transitions);
    Sound::register_state(transitions);
    C::register_computed_state_systems(transitions);
    world
}

fn count_runs<C: States>(world: &mut World, value: C) {
    world.init_resource::<Runs>();
    let mut schedules = world.resource_mut::<Schedules>();
    schedules.add_systems(OnExit(value.clone()), |mut runs: ResMut<Runs>| {
        runs.exit += 1;
    });
    let same_value = OnTransition {
        exited: value.clone(),
        entered: value.clone(),
    };
    schedules.add_systems(same_value, |mut runs: ResMut<Runs>| {
        runs.transition += 1;
    });
    schedules.add_systems(OnEnter(value), |mut runs: ResMut<Runs>| {
        runs.enter += 1;
    });
}

/// Enters the game, then pauses it, which changes the source and leaves `value` as it is.
fn runs_while_the_value_stays<C: ComputedStates>(value: C) -> Runs {
    let mut world = world_with_states::<C>();
    count_runs(&mut world, value.clone());

    for paused in [false, true] {
        world.insert_resource(NextState::Pending(Screen::Game { paused }));
        world.run_schedule(StateTransition);
        assert_eq!(world.resource::<State<C>>().get(), &value);
    }

    world.remove_resource::<Runs>().unwrap()
}

const ENTERED_AGAIN: Runs = Runs {
    exit: 1,
    transition: 1,
    enter: 2,
};

const ENTERED_ONCE: Runs = Runs {
    exit: 0,
    transition: 1,
    enter: 1,
};

#[test]
fn one_source_state_runs_the_schedules_again_for_the_same_value() {
    assert_eq!(runs_while_the_value_stays(FromOneState), ENTERED_AGAIN);
}

#[test]
fn a_tuple_of_source_states_runs_the_schedules_again_for_the_same_value() {
    assert_eq!(runs_while_the_value_stays(FromTuple), ENTERED_AGAIN);
}

#[test]
fn a_tuple_of_one_source_state_runs_the_schedules_again_for_the_same_value() {
    assert_eq!(runs_while_the_value_stays(FromTupleOfOne), ENTERED_AGAIN);
}

#[test]
fn a_tuple_of_source_states_can_turn_the_repeats_off() {
    assert_eq!(
        runs_while_the_value_stays(FromTupleWithoutRepeats),
        ENTERED_ONCE
    );
}
