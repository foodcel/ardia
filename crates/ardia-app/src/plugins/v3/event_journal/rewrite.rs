use crate::plugins::v3::host::storage::set_private_file;
use std::io::Write as _;
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) struct RewriteIo {
    pub(super) replace: fn(&Path, &[u8]) -> std::io::Result<()>,
    pub(super) overwrite: fn(&Path, &[u8]) -> std::io::Result<()>,
}

impl RewriteIo {
    pub(super) const DISK: Self = Self {
        replace: replace_atomically,
        overwrite: overwrite_in_place,
    };

    pub(super) fn write(&self, path: &Path, bytes: &[u8]) -> bool {
        match (self.replace)(path, bytes) {
            Ok(()) => true,
            Err(problem) => refused_replacement(&problem) && (self.overwrite)(path, bytes).is_ok(),
        }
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
