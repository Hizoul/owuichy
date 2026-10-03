use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("both XDG_DATA_HOME and HOME are unavailable")]
pub enum DataDirectoryError {
    Unavailable,
}

pub fn database_path(
    xdg_data_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, DataDirectoryError> {
    let data_directory = match (xdg_data_home, home) {
        (Some(xdg_data_home), _) => xdg_data_home.to_path_buf(),
        (None, Some(home)) => home.join(".local/share"),
        (None, None) => return Err(DataDirectoryError::Unavailable),
    };
    Ok(data_directory.join("omarchy-owui").join("client.sqlite3"))
}

#[cfg(test)]
mod tests {
    use super::database_path;
    use std::path::Path;

    #[test]
    fn prefers_xdg_data_home() {
        let result =
            database_path(Some(Path::new("/tmp/xdg")), Some(Path::new("/home/test"))).unwrap();

        assert_eq!(result, Path::new("/tmp/xdg/omarchy-owui/client.sqlite3"));
    }

    #[test]
    fn falls_back_to_home_local_share() {
        let result = database_path(None, Some(Path::new("/home/test"))).unwrap();

        assert_eq!(
            result,
            Path::new("/home/test/.local/share/omarchy-owui/client.sqlite3")
        );
    }

    #[test]
    fn rejects_missing_data_directories() {
        assert!(database_path(None, None).is_err());
    }
}
