use std::{
    env,
    path::{Path, PathBuf},
};

pub(crate) const DEFAULT_DIR: &str = ".";

pub(crate) fn home() -> PathBuf {
    env::home_dir()
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("~"))
}

pub(crate) fn expand_home(path: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => home().join(rest),
        Err(_) => path.to_owned(),
    }
}

pub(crate) fn normalize(path: impl AsRef<Path>) -> PathBuf {
    let path = expand_home(path.as_ref());
    path.canonicalize()
        .or_else(|_| std::path::absolute(&path))
        .unwrap_or(path)
}

pub(crate) fn display_path(path: &Path) -> String {
    let path = path
        .strip_prefix(home())
        .map(|p| Path::new("~").join(p))
        .unwrap_or_else(|_| path.to_owned());
    path.to_string_lossy()
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}
