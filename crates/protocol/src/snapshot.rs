use crate::curve::UniqueValue;
use rustix::fs::{Mode, OFlags, open};
use serde_json::Value;
use std::{
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
};

pub(crate) fn load(path: &Path) -> Option<Value> {
    let UniqueValue(value) = serde_json::from_slice(&bytes(path)?).ok()?;
    Some(value)
}

pub(crate) fn bytes(path: &Path) -> Option<Vec<u8>> {
    let prior = path.symlink_metadata().ok()?;
    if !prior.is_file() || prior.len() == 0 || prior.len() > super::MAX {
        return None;
    }
    read_bytes(path, &prior)
}

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.len() == b.len()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
        && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec()
}

fn read_bytes(path: &Path, prior: &Metadata) -> Option<Vec<u8>> {
    let flags =
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
    let file = File::from(open(path, flags, Mode::empty()).ok()?);
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || !same_file(prior, &metadata) {
        return None;
    }
    let mut data = Vec::new();
    (&file).take(super::MAX + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 != prior.len() || !same_file(prior, &file.metadata().ok()?) {
        return None;
    }
    Some(data)
}

#[test]
fn draft_open_rejects_replacement_after_metadata_check() -> std::io::Result<()> {
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink};
    let dir = std::env::temp_dir().join(format!("tuf-draft-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("draft");
    let saved = dir.join("original");
    let sample = json!({"format":"tuf-vf-draft-v1","writable":false,"changes":[],"points":[{
        "index":8,"configured":null,"comparison":"no_setting",
        "reported":{"index":8,"voltage_mv":890,"frequency_mhz":1980,"base_voltage_mv":885,"base_frequency_mhz":1930,"offset_mhz":65}
    }]}).to_string();
    fs::write(&path, &sample)?;
    let prior = path.symlink_metadata()?;
    assert!(read_bytes(&path, &prior).is_some());
    fs::rename(&path, &saved)?;
    fs::write(&path, sample.replace("1980", "1985"))?;
    assert!(crate::curve::load(&path).is_some());
    assert!(read_bytes(&path, &prior).is_none());
    fs::remove_file(&path)?;
    symlink(&saved, &path)?;
    assert!(read_bytes(&path, &saved.metadata()?).is_none());
    fs::remove_dir_all(dir)
}
