use serde::{Deserialize, Serialize};
use std::{io, path::Path};

#[derive(Serialize, Deserialize)]
struct Position<'a> {
    run: &'a str,
    cursor: u64,
}

pub fn load(path: &Path, run: &str) -> io::Result<u64> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let saved: Position = serde_json::from_slice(&bytes)?;
    if saved.run != run {
        return Err(io::Error::other("cursor belongs to another run"));
    }
    Ok(saved.cursor)
}

pub fn save(path: &Path, run: &str, cursor: u64) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(temp.as_file_mut(), &Position { run, cursor })?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}
