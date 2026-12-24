//! Unit tests for what allows the extended dynamic state setters.

use super::dynamic_support::{check_setter, BESIDE};
use super::CommandError;

const POLYGON_MODE: &str = "extendedDynamicState3PolygonMode";

#[test]
fn a_setters_own_feature_or_shader_objects_allow_it() {
    assert!(matches!(
        check_setter(POLYGON_MODE, |_| false),
        Err(CommandError::FeatureNotEnabled(POLYGON_MODE))
    ));
    for on in [POLYGON_MODE, "shaderObject"] {
        assert!(check_setter(POLYGON_MODE, |name| name == on).is_ok());
    }
}

#[test]
fn shader_objects_bring_some_setters_only_beside_an_extension() {
    for (feature, extensions) in BESIDE {
        let alone = check_setter(feature, |on| on == "shaderObject");
        assert!(
            matches!(alone, Err(CommandError::NeedsExtension(name)) if name == extensions[0]),
            "{feature}: {alone:?}"
        );
        assert!(check_setter(feature, |on| on == feature).is_ok());
        for extension in extensions {
            let is_on = |on: &str| on == "shaderObject" || on == *extension;
            assert!(check_setter(feature, is_on).is_ok(), "{extension}");
        }
    }
}
