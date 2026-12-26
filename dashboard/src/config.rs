use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::paths::expand_home;

#[derive(Default)]
pub(crate) struct Config {
    pub directory: Option<PathBuf>,
    pub sessions: Option<PathBuf>,
}

pub(crate) fn load(path: &Path) -> io::Result<Config> {
    let path = expand_home(path);
    let contents = fs::read(&path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    let invalid = |reason: String| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{}: {reason}", path.display()),
        )
    };
    let fields: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&contents).map_err(|e| invalid(e.to_string()))?;
    let mut config = Config::default();
    let base = path.parent().unwrap_or(Path::new("."));
    for (key, value) in fields {
        let field = match key.as_str() {
            "directory" => &mut config.directory,
            "sessions" => &mut config.sessions,
            _ => return Err(invalid(format!("不明な設定項目 {key}"))),
        };
        let raw = value
            .as_str()
            .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
            .ok_or_else(|| invalid(format!("{key} には空でないパスを指定してください")))?;
        *field = Some(base.join(expand_home(Path::new(raw))));
    }
    Ok(config)
}
