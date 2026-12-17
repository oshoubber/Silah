//! Only complete, regenerable Silah movie encodes count toward the budget.
//! Never walk subdirectories or touch the Media library, legacy cache or partials.
use std::{
    fs::{self, FileTimes},
    os::windows::fs::MetadataExt,
    path::Path,
    time::SystemTime,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

fn direct(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

pub(super) fn touch(path: &Path) {
    // Explicit access time works even with automatic NTFS access updates off.
    // Never change the modification time used for warm-cache validation.
    if path.symlink_metadata().is_ok_and(|m| direct(&m))
        && let Ok(file) = fs::OpenOptions::new().write(true).open(path)
    {
        let _ = file.set_times(FileTimes::new().set_accessed(SystemTime::now()));
    }
}

pub(super) fn trim(dir: &Path, current: &Path, budget: u64) {
    if dir.file_name().is_none_or(|name| name != "rust-cache")
        || current.parent() != Some(dir)
        || !dir.symlink_metadata().is_ok_and(|m| direct(&m))
    {
        return;
    }
    let Ok(files) = dir.read_dir() else { return };
    let mut total = 0_u64;
    let mut candidates = Vec::new();
    for entry in files.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "h264")
            || !path.file_stem().is_some_and(|stem| {
                stem.len() == 64 && stem.as_encoded_bytes().iter().all(u8::is_ascii_hexdigit)
            })
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || !direct(&meta) {
            continue;
        }
        total = total.saturating_add(meta.len());
        if path != current
            && let Ok(time) = meta.accessed().or_else(|_| meta.modified())
        {
            candidates.push((time, path, meta.len()));
        }
    }
    if total > budget {
        candidates.sort_unstable();
        for (_, path, size) in candidates {
            if fs::remove_file(path).is_ok() {
                total -= size;
                if total <= budget {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn eviction_protects_current_recent_foreign_and_unfinished_files() {
        let root = std::env::temp_dir().join(format!(
            "silah-cache-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let dir = root.join("rust-cache");
        fs::create_dir_all(&dir).unwrap();
        let create = |name: &str| {
            let path = dir.join(name);
            fs::write(&path, [0; 10]).unwrap();
            path
        };
        let old = create(&format!("{:064x}.h264", 1));
        let recent = create(&format!("{:064x}.h264", 2));
        let current = create(&format!("{:064x}.h264", 3));
        let partial = create(&format!("{:064x}.part", 4));
        let foreign = create("custom.h264");
        let save_time = recent.metadata().unwrap().modified().unwrap();
        for path in [&old, &recent, &current] {
            fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(FileTimes::new().set_accessed(SystemTime::UNIX_EPOCH))
                .unwrap();
        }
        touch(&recent);
        assert_eq!(recent.metadata().unwrap().modified().unwrap(), save_time);
        trim(&dir, &current, 20);
        assert!(!old.exists());
        assert!(recent.exists());
        trim(&dir, &current, 0);
        assert!(!recent.exists());
        assert!(current.exists() && foreign.exists() && partial.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
