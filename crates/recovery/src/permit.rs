use std::{
    fs::{self, File},
    io::{Error, Read, Result},
    os::unix::fs::MetadataExt,
    path::Path,
};

pub(crate) fn require(ok: bool, msg: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(Error::other(msg)) }
}

pub(crate) fn private_dir(dir: &Path, uid: u32) -> Result<()> {
    let meta = dir.symlink_metadata()?;
    require(
        meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700,
        "invalid private recovery directory",
    )
}

pub(crate) fn read_private(path: &Path, uid: u32) -> Result<(fs::Metadata, String)> {
    read_bounded(path, uid, 256)
}

pub(crate) fn read_bounded(path: &Path, uid: u32, limit: usize) -> Result<(fs::Metadata, String)> {
    let before = path.symlink_metadata()?;
    require(
        before.is_file()
            && before.uid() == uid
            && before.mode() & 0o777 == 0o600
            && before.nlink() == 1,
        "invalid recovery permit",
    )?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    require(
        meta.ino() == before.ino() && meta.dev() == before.dev(),
        "recovery permit changed during open",
    )?;
    let mut contents = String::new();
    file.take(limit as u64 + 1).read_to_string(&mut contents)?;
    require(contents.len() <= limit, "recovery permit too large")?;
    Ok((meta, contents))
}

pub(crate) fn claim(session: &Path, expected: &str, uid: u32) -> Result<()> {
    let path = session.join("permit");
    let attempted = session.join("claimed");
    let (meta, contents) = read_private(&path, uid)?;
    require(contents == expected, "recovery permit mismatch")?;
    fs::hard_link(&path, &attempted)?;
    let claimed = attempted.symlink_metadata()?;
    require(
        claimed.ino() == meta.ino() && claimed.dev() == meta.dev() && claimed.nlink() == 2,
        "failed to claim recovery permit",
    )?;
    fs::remove_file(path)?;
    require(
        attempted.symlink_metadata()?.nlink() == 1 && fs::read_to_string(attempted)? == expected,
        "recovery permit claim verification failed",
    )
}
