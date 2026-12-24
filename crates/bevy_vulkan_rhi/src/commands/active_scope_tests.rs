//! Unit tests for tracking work that is active over a span of a list,
//! such as conditional rendering and transform feedback.

use super::active_scope::ActiveScope;
use super::CommandError;

#[test]
fn work_ends_in_the_scope_it_began_and_before_the_list_does() {
    let mut scope = ActiveScope::new("conditional rendering");
    assert!(scope.check_finished().is_ok());
    assert!(!scope.is_active());
    assert!(matches!(
        scope.end(None),
        Err(CommandError::NotActive("conditional rendering"))
    ));
    scope.begin(None).unwrap();
    assert!(scope.is_active());
    assert!(matches!(
        scope.begin(None),
        Err(CommandError::AlreadyActive("conditional rendering"))
    ));
    assert!(matches!(
        scope.check_finished(),
        Err(CommandError::StillActive("conditional rendering"))
    ));
    assert!(matches!(
        scope.end(Some(1)),
        Err(CommandError::WrongScope("conditional rendering"))
    ));
    scope.end(None).unwrap();

    scope.begin(Some(2)).unwrap();
    assert!(matches!(
        scope.end(Some(3)),
        Err(CommandError::WrongScope(_))
    ));
    assert!(matches!(scope.end(None), Err(CommandError::WrongScope(_))));
    scope.end(Some(2)).unwrap();
    assert!(scope.check_finished().is_ok());
}

#[test]
fn errors_name_the_work() {
    let mut scope = ActiveScope::new("transform feedback");
    assert!(matches!(
        scope.end(Some(0)),
        Err(CommandError::NotActive("transform feedback"))
    ));
}
