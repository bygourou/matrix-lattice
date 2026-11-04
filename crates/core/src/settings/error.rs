//! Errors of the settings area, and how they map to what the UI can show.

use crate::api::ErrorKind;

/// A failure of a settings command.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The local settings file could not be read or written.
    #[error("settings file I/O failed: {0}")]
    Io(String),
    /// The local settings file exists but is not a JSON object. It is left untouched.
    #[error("settings file is corrupt: {0}")]
    Corrupt(String),
}

impl SettingsError {
    /// The category the UI shows for this failure.
    pub fn kind(&self) -> ErrorKind {
        ErrorKind::Other(self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_map_to_other_with_message() {
        let kind = SettingsError::Io("disk full".to_owned()).kind();

        assert_eq!(
            kind,
            ErrorKind::Other("settings file I/O failed: disk full".to_owned())
        );
    }
}
