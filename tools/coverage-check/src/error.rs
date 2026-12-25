//! What keeps the tool from checking at all.

use std::{io, path::Path};
use thiserror::Error;

/// Input that can't be read or doesn't fit together.
#[derive(Debug, Error)]
pub enum Error {
    /// A file or folder couldn't be read.
    #[error("{path}: {source}")]
    Unreadable {
        /// Which one.
        path: String,
        /// What the system says.
        source: io::Error,
    },
    /// A file has something wrong in it.
    #[error("{path}:{line}: {problem}")]
    Malformed {
        /// The file.
        path: String,
        /// The line, counted from 1.
        line: usize,
        /// What is wrong there.
        problem: String,
    },
    /// The arguments, reports and checkout don't fit together.
    #[error("{0}")]
    Mismatch(String),
}

impl Error {
    /// For `map_err` on whatever reads `path`.
    pub fn unreadable(path: &Path) -> impl FnOnce(io::Error) -> Self {
        let path = path.display().to_string();
        move |source| Self::Unreadable { path, source }
    }

    /// For something wrong in a line of `path`.
    pub fn malformed(path: &str, line: usize, problem: impl Into<String>) -> Self {
        Self::Malformed {
            path: path.to_owned(),
            line,
            problem: problem.into(),
        }
    }
}
