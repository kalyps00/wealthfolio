use thiserror::Error;

pub type CustomResult<T> = Result<T, CustomError>;

#[derive(Debug, Error)]
pub enum CustomError {
    #[error("custom database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("external provider error: {0}")]
    External(String),
}
