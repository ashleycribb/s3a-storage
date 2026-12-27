/// Errors returned by the USDA Food Pack. Missing inputs fail closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoodError {
    MissingField(&'static str),
    PluralCurrent { identity_key: String },
    NotFound,
    Io(String),
    Decode(String),
}

impl std::fmt::Display for FoodError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FoodError::MissingField(name) => write!(f, "missing required field: {name}"),
            FoodError::PluralCurrent { identity_key } => {
                write!(f, "plural current version for identity_key {identity_key}")
            }
            FoodError::NotFound => write!(f, "record not found"),
            FoodError::Io(msg) => write!(f, "{msg}"),
            FoodError::Decode(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for FoodError {}

impl From<std::io::Error> for FoodError {
    fn from(err: std::io::Error) -> Self {
        FoodError::Io(err.to_string())
    }
}
