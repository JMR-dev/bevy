//! What a coding scope knows of its encode session's state: the quality
//! level and rate control mode its encodes run with. No Vulkan calls.

use ash::vk;
use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

use super::{VideoCodingControl, VideoRateControl};
use crate::commands::CommandError;

/// The encode state of a coding scope.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EncodeScope {
    /// The quality level the scope's parameters were made for.
    parameters_level: u32,
    /// The session's quality level, once a control in the scope has set
    /// it. Until then it is whatever earlier lists left.
    session_level: Option<u32>,
    /// The session's rate control mode, which scopes begin by naming.
    mode: Mode,
}

impl EncodeScope {
    /// A scope begun with parameters made for `parameters_level`, in
    /// `rate_control` or the default one.
    pub fn new(parameters_level: u32, rate_control: Option<&VideoRateControl<'_>>) -> Self {
        Self {
            parameters_level,
            session_level: None,
            mode: rate_control.map_or(Mode::DEFAULT, |rate| rate.mode),
        }
    }

    /// Notes a control: a reset returns the session to level 0 and the
    /// default rate control, before anything the control sets.
    pub fn note_control(&mut self, control: &VideoCodingControl<'_>) {
        if control.reset {
            self.session_level = Some(0);
            self.mode = Mode::DEFAULT;
        }
        self.session_level = control.quality_level.or(self.session_level);
        if let Some(rate_control) = &control.rate_control {
            self.mode = rate_control.mode;
        }
    }

    /// The rate control mode encodes run in now.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Checks an encode's quality levels agree, as far as the scope knows.
    pub fn check_quality_level(&self) -> Result<(), CommandError> {
        if self
            .session_level
            .is_some_and(|level| level != self.parameters_level)
        {
            return Err(CommandError::Invalid(
                "encodes run at the quality level their parameters were made for",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;
    use vk::VideoEncodeRateControlModeFlagsKHR as Mode;

    use super::EncodeScope;
    use crate::commands::CommandError;
    use crate::video::{VideoCodingControl, VideoRateControl};

    fn rate_control(mode: Mode) -> VideoRateControl<'static> {
        VideoRateControl {
            mode,
            layers: &[],
            virtual_buffer_size_ms: 0,
            initial_virtual_buffer_size_ms: 0,
        }
    }

    #[test]
    fn encodes_need_the_level_a_scope_set_to_be_the_parameters() {
        let control = |reset, quality_level| VideoCodingControl {
            reset,
            quality_level,
            ..VideoCodingControl::default()
        };
        let after = |parameters, controls: &[VideoCodingControl<'_>]| {
            let mut scope = EncodeScope::new(parameters, None);
            controls
                .iter()
                .for_each(|control| scope.note_control(control));
            scope.check_quality_level()
        };
        // Earlier lists may have set any level, so the caller vouches for it.
        assert!(after(1, &[]).is_ok());
        assert!(after(1, &[control(false, None)]).is_ok());
        assert!(after(0, &[control(true, None)]).is_ok());
        assert!(after(1, &[control(true, Some(1))]).is_ok());
        assert!(after(1, &[control(true, None), control(false, Some(1))]).is_ok());
        let mismatched = [
            after(1, &[control(true, None)]),
            after(0, &[control(true, Some(1))]),
            after(1, &[control(false, Some(1)), control(true, None)]),
        ];
        for result in mismatched {
            assert!(matches!(
                result,
                Err(CommandError::Invalid(
                    "encodes run at the quality level their parameters were made for"
                ))
            ));
        }
    }

    #[test]
    fn the_mode_follows_the_scope_and_its_controls() {
        let disabled = rate_control(Mode::DISABLED);
        let mut scope = EncodeScope::new(0, None);
        assert_eq!(scope.mode(), Mode::DEFAULT);
        scope.note_control(&VideoCodingControl {
            reset: true,
            rate_control: Some(disabled),
            ..VideoCodingControl::default()
        });
        assert_eq!(scope.mode(), Mode::DISABLED);

        let mut scope = EncodeScope::new(0, Some(&disabled));
        scope.note_control(&VideoCodingControl {
            quality_level: Some(0),
            ..VideoCodingControl::default()
        });
        assert_eq!(scope.mode(), Mode::DISABLED);
        scope.note_control(&VideoCodingControl {
            reset: true,
            ..VideoCodingControl::default()
        });
        assert_eq!(scope.mode(), Mode::DEFAULT);
    }
}
