use std::io;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the database is damaged")]
    Damaged,
    #[error("this data was written by a newer version, Serenade {0} or later is needed")]
    TooNew(String),
    #[error("the database failed: {0}")]
    Database(#[source] rusqlite::Error),
    #[error("a file could not be used: {0}")]
    File(#[from] io::Error),
    #[error("Windows could not decrypt {0}")]
    Locked(String),
    #[error("the database is closed")]
    Closed,
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        match error.sqlite_error_code() {
            Some(DatabaseCorrupt | NotADatabase) => Self::Damaged,
            _ => Self::Database(error),
        }
    }
}
