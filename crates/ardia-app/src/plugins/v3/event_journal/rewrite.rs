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
        stage: replace_atomically,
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
        let _ = std::fs::remove_file(&recovery);
        true
    }
}

pub(super) fn recovery_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".compacting");
    PathBuf::from(name)
}

pub(super) fn recovered(path: &Path, max_bytes: u64) -> PathBuf {
    let recovery = recovery_path(path);
    let staged = std::fs::metadata(&recovery).is_ok_and(|meta| meta.len() <= max_bytes);
    if !staged {
        let _ = std::fs::remove_file(&recovery);
        return path.to_path_buf();
    }
    match std::fs::read(&recovery).and_then(|bytes| overwrite_in_place(path, &bytes)) {
        Ok(()) => {
            let _ = std::fs::remove_file(&recovery);
            path.to_path_buf()
        }
        Err(_) => recovery,
    }
}

fn refused_replacement(problem: &std::io::Error) -> bool {
    use std::io::ErrorKind::{FileTooLarge, OutOfMemory, QuotaExceeded, StorageFull, WriteZero};
    !matches!(
        problem.kind(),
        StorageFull | QuotaExceeded | FileTooLarge | WriteZero | OutOfMemory
    )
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
