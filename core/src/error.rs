

#[derive(Debug)]
pub enum Error {
    IOError(std::io::Error),
    JsonError(json::JsonError),
    TimeError(std::time::SystemTimeError),
    OtherError(String),
}

impl std::error::Error for Error {}
/// 出力は derive した Debug と同じ（`IOError(...)` の形）
/// 各要素をここで読むので、要素を読まない警告も出ない
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::IOError(e) => write!(f, "IOError({:?})", e),
            Error::JsonError(e) => write!(f, "JsonError({:?})", e),
            Error::TimeError(e) => write!(f, "TimeError({:?})", e),
            Error::OtherError(e) => write!(f, "OtherError({:?})", e),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Error::IOError(value)
    }
}
impl From<json::JsonError> for Error {
    fn from(value: json::JsonError) -> Self {
        Error::JsonError(value)
    }
}
impl From<std::time::SystemTimeError> for Error {
    fn from(value: std::time::SystemTimeError) -> Self {
        Error::TimeError(value)
    }
}
impl From<&str> for Error {
    fn from(value: &str) -> Self {
        Error::OtherError(value.to_string())
    }
}
impl From<String> for Error {
    fn from(value: String) -> Self {
        Error::OtherError(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_is_the_same_as_debug() {
        let errors = [
            Error::from(std::io::Error::new(std::io::ErrorKind::NotFound, "no file")),
            Error::from(json::parse("{").unwrap_err()),
            Error::from(
                std::time::UNIX_EPOCH
                    .duration_since(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
                    .unwrap_err(),
            ),
            Error::from("other \"quoted\""),
        ];
        for e in errors {
            assert_eq!(e.to_string(), format!("{:?}", e));
        }
    }
}
