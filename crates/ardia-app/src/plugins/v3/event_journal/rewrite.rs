use crate::plugins::v3::host::storage::set_private_file;
use std::io::Write as _;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub(super) struct RewriteIo {
    pub(super) replace: fn(&Path, &[u8]) -> std::io::Result<()>,
    pub(super) stage: fn(&Path, &[u8]) -> std::io::Result<()>,
    pub(super) overwrite: fn(&Path, &[u8]) -> std::io::Result<()>,
}

impl RewriteIo {
    pub(super) const DISK: Self = Self {
        replace: replace_atomically,
        stage: stage_durably,
        overwrite: overwrite_in_place,
    };

    pub(super) fn write(&self, path: &Path, bytes: &[u8]) -> bool {
        let recovery = recovery_path(path);
        match (self.replace)(path, bytes) {
            Ok(()) => {}
            Err(problem) if !refused_replacement(&problem) => return false,
            Err(_) => {
                if (self.stage)(&recovery, bytes).is_err() || (self.overwrite)(path, bytes).is_err()
                {
                    return false;
                }
            }
        }
        retired(&recovery)
    }
}

pub(super) fn recovery_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".compacting");
    PathBuf::from(name)
}

fn retired(recovery: &Path) -> bool {
    match std::fs::remove_file(recovery) {
        Ok(()) => true,
        Err(problem) => problem.kind() == std::io::ErrorKind::NotFound,
    }
}

fn latest_seq(bytes: &[u8]) -> u64 {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|entry| entry.get("seq").and_then(serde_json::Value::as_u64))
        .max()
        .unwrap_or(0)
}

pub(super) fn recovered(path: &Path, max_bytes: u64) -> (PathBuf, bool) {
    let recovery = recovery_path(path);
    let staged = std::fs::metadata(&recovery).is_ok_and(|meta| meta.len() <= max_bytes);
    let Some(bytes) = staged.then(|| std::fs::read(&recovery).ok()).flatten() else {
        return (path.to_path_buf(), !retired(&recovery));
    };
    let primary = std::fs::metadata(path)
        .is_ok_and(|meta| meta.len() <= max_bytes)
        .then(|| std::fs::read(path).ok())
        .flatten();
    if primary.is_some_and(|primary| latest_seq(&primary) >= latest_seq(&bytes)) {
        return (path.to_path_buf(), !retired(&recovery));
    }
    if overwrite_in_place(path, &bytes).is_err() {
        return (recovery, true);
    }
    (path.to_path_buf(), !retired(&recovery))
}

fn refused_replacement(problem: &std::io::Error) -> bool {
    use std::io::ErrorKind::{FileTooLarge, OutOfMemory, QuotaExceeded, StorageFull, WriteZero};
    !matches!(
        problem.kind(),
        StorageFull | QuotaExceeded | FileTooLarge | WriteZero | OutOfMemory
    )
}

fn stage_durably(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    ardia_fs::durable::replace_durably(path, bytes, ardia_fs::durable::Options::PLAIN.private())
}

pub(super) fn replace_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    ardia_fs::durable::replace(path, bytes, ardia_fs::durable::Options::PLAIN.private())
}

pub(super) fn overwrite_in_place(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    set_private_file(path);
    file.write_all(bytes)?;
    file.sync_all()
}

pub(super) fn open_journal(path: Option<&Path>, max_bytes: u64) -> (Option<std::fs::File>, bool) {
    let Some(path) = path else {
        return (None, false);
    };
    let (source, unrestored) = recovered(path, max_bytes);
    (std::fs::File::open(source).ok(), unrestored)
}
