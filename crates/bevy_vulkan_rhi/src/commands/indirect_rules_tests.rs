//! Unit tests for indirect argument layout and the conditional rendering
//! scope.

use super::conditional::ConditionalScope;
use super::indirect_rules::{
    check_args, check_counted, check_draws, IndirectDraws, IndirectRules, DRAW, DRAW_INDEXED,
};
use super::CommandError;

const RULES: IndirectRules = IndirectRules {
    max_draw_count: 8,
    multi_draw_indirect: true,
};

fn draws(offset: u64, count: u32, stride: u32) -> IndirectDraws {
    IndirectDraws {
        offset,
        count,
        stride,
    }
}

#[test]
fn arguments_start_on_four_bytes_and_fit_the_buffer() {
    assert!(check_args(0, 12, 12).is_ok());
    assert!(check_args(4, 12, 16).is_ok());
    assert!(matches!(
        check_args(2, 12, 64),
        Err(CommandError::Misaligned(_))
    ));
    assert!(matches!(
        check_args(8, 12, 16),
        Err(CommandError::OutOfRange { .. })
    ));
    assert!(matches!(
        check_args(u64::MAX - 3, 12, 16),
        Err(CommandError::OutOfRange { .. })
    ));
}

#[test]
fn several_draws_fit_their_last_command_in_the_buffer() {
    assert!(check_draws(draws(0, 1, 0), DRAW, 16, RULES).is_ok());
    assert!(check_draws(draws(0, 3, 32), DRAW, 80, RULES).is_ok());
    assert!(matches!(
        check_draws(draws(0, 3, 32), DRAW, 79, RULES),
        Err(CommandError::OutOfRange { .. })
    ));
    assert!(check_draws(draws(4, 2, 20), DRAW_INDEXED, 44, RULES).is_ok());
    // Zero draws read nothing.
    assert!(check_draws(draws(0, 0, 0), DRAW, 0, RULES).is_ok());
}

#[test]
fn several_draws_need_a_whole_stride_the_feature_and_the_limit() {
    assert!(matches!(
        check_draws(draws(0, 2, 12), DRAW, 64, RULES),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        check_draws(draws(0, 2, 18), DRAW, 64, RULES),
        Err(CommandError::Misaligned(_))
    ));
    let single = IndirectRules {
        multi_draw_indirect: false,
        ..RULES
    };
    assert!(check_draws(draws(0, 1, 0), DRAW, 16, single).is_ok());
    assert!(matches!(
        check_draws(draws(0, 2, 16), DRAW, 64, single),
        Err(CommandError::FeatureNotEnabled("multiDrawIndirect"))
    ));
    assert!(matches!(
        check_draws(draws(0, 9, 16), DRAW, 1024, RULES),
        Err(CommandError::OverLimit { max: 8, .. })
    ));
}

#[test]
fn counted_draws_fit_their_most_draws_with_any_count() {
    // The count comes from the GPU, so only its maximum is checked, and
    // the stride always is.
    assert!(check_counted(draws(0, 3, 16), DRAW, 48).is_ok());
    assert!(check_counted(draws(0, 0, 16), DRAW, 0).is_ok());
    assert!(matches!(
        check_counted(draws(0, 3, 16), DRAW, 47),
        Err(CommandError::OutOfRange { .. })
    ));
    assert!(matches!(
        check_counted(draws(0, 1, 8), DRAW, 64),
        Err(CommandError::Invalid(_))
    ));
}

#[test]
fn conditional_rendering_ends_in_the_scope_it_began() {
    let mut scope = ConditionalScope::default();
    assert!(scope.check_finished().is_ok());
    assert!(matches!(scope.end(None), Err(CommandError::Invalid(_))));
    scope.begin(None).unwrap();
    assert!(matches!(scope.begin(None), Err(CommandError::Invalid(_))));
    assert!(matches!(
        scope.check_finished(),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(scope.end(Some(1)), Err(CommandError::Invalid(_))));
    scope.end(None).unwrap();

    scope.begin(Some(2)).unwrap();
    assert!(matches!(scope.end(Some(3)), Err(CommandError::Invalid(_))));
    assert!(matches!(scope.end(None), Err(CommandError::Invalid(_))));
    scope.end(Some(2)).unwrap();
    assert!(scope.check_finished().is_ok());
}
