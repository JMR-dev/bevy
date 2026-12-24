//! Work active over a span of a list, such as conditional rendering and
//! transform feedback: it doesn't nest, ends in the rendering scope it
//! began in, and ends before the list does.

use super::CommandError;

/// Whether one kind of work is active in a list, and where it began.
#[derive(Debug)]
pub(crate) struct ActiveScope {
    /// The work, as errors name it.
    what: &'static str,
    /// The rendering scope it began in, while active: the rendering
    /// instance, or `None` outside rendering.
    active: Option<Option<u32>>,
}

impl ActiveScope {
    /// `what`, not active.
    pub(crate) fn new(what: &'static str) -> Self {
        Self { what, active: None }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// The work begins in `rendering`.
    pub(crate) fn begin(&mut self, rendering: Option<u32>) -> Result<(), CommandError> {
        if self.is_active() {
            return Err(CommandError::AlreadyActive(self.what));
        }
        self.active = Some(rendering);
        Ok(())
    }

    /// The work ends in `rendering`, the scope it began in.
    pub(crate) fn end(&mut self, rendering: Option<u32>) -> Result<(), CommandError> {
        match self.active {
            None => Err(CommandError::NotActive(self.what)),
            Some(began) if began != rendering => Err(CommandError::WrongScope(self.what)),
            Some(_) => {
                self.active = None;
                Ok(())
            }
        }
    }

    /// Checks a list may end: the work isn't active.
    pub(crate) fn check_finished(&self) -> Result<(), CommandError> {
        if self.is_active() {
            Err(CommandError::StillActive(self.what))
        } else {
            Ok(())
        }
    }
}
