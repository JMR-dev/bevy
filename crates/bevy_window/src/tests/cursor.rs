use crate::{CursorIcon, SystemCursorIcon};

#[test]
fn system_cursor_keeps_its_icon() {
    let icon = CursorIcon::from(SystemCursorIcon::ZoomOut);
    assert_eq!(icon, CursorIcon::System(SystemCursorIcon::ZoomOut));
    assert_eq!(icon.as_system(), Some(&SystemCursorIcon::ZoomOut));
}

#[test]
fn default_cursor_is_the_default_of_the_system() {
    let icon = CursorIcon::default();
    assert_eq!(icon.as_system(), Some(&SystemCursorIcon::Default));
}

#[cfg(feature = "custom_cursor")]
mod custom {
    use super::*;
    use crate::{
        CustomCursor, CustomCursorImage, CustomCursorImageTemplate, CustomCursorTemplate,
        CustomCursorUrl,
    };
    use bevy_asset::{uuid::Uuid, Handle};
    use bevy_ecs::{
        template::{Template, TemplateContext},
        world::World,
    };
    use bevy_math::URect;

    #[test]
    fn custom_cursor_has_no_system_icon() {
        let cursor = CustomCursor::Url(CustomCursorUrl {
            url: "https://example.com/cursor.png".into(),
            hotspot: (3, 4),
        });
        let icon = CursorIcon::from(cursor.clone());
        assert_eq!(icon, CursorIcon::Custom(cursor));
        assert_eq!(icon.as_system(), None);
    }

    fn build<T: Template>(template: &T) -> T::Output {
        let mut world = World::new();
        let mut references = Default::default();
        let mut entity = world.spawn_empty();
        let mut context = TemplateContext::new(&mut entity, &mut references);
        template.build_template(&mut context).unwrap()
    }

    #[test]
    fn templates_build_the_cursor_they_describe() {
        let handle = Handle::from(Uuid::from_u128(7));
        let rect = Some(URect::new(1, 2, 30, 40));
        let image = CustomCursorImage {
            handle: handle.clone(),
            texture_atlas: None,
            flip_x: false,
            flip_y: true,
            rect,
            hotspot: (5, 6),
        };
        let template = CustomCursorTemplate::Image(CustomCursorImageTemplate {
            handle: handle.into(),
            flip_y: true,
            rect,
            hotspot: (5, 6),
            ..Default::default()
        });

        assert_eq!(build(&template), CustomCursor::Image(image.clone()));
        let copy = template.clone_template();
        assert_eq!(build(&copy), CustomCursor::Image(image));
        assert_eq!(
            build(&CustomCursorTemplate::default()),
            CustomCursor::Image(CustomCursorImage::default())
        );
    }
}
