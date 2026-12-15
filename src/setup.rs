//! On-demand CPU setup. No action at startup, on sensor loss, or in demo mode.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

static PACKAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sensor.msi"));

pub fn available() -> bool {
    !PACKAGE.is_empty()
}

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("SilahCpuSensor.msi"));
        let _ = fs::remove_dir(&self.0);
    }
}
fn staged<T>(data: &[u8], use_file: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    if data.is_empty() {
        return Err(io::Error::other("Missing CPU setup in this build."));
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("Silah setup {}-{stamp}", std::process::id()));
    fs::create_dir(&dir)?;
    let stage = Stage(dir);
    let path = stage.0.join("SilahCpuSensor.msi");
    let mut out = OpenOptions::new()
        .write(true)
        .share_mode(0)
        .create_new(true)
        .open(&path)?;
    out.write_all(data)?;
    drop(out);
    // Keep a read-only handle open through the install. Recheck the exact file
    // that Windows Installer will read after changing from write to read access.
    let mut locked = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)?;
    let mut digest = Sha256::new();
    io::copy(&mut locked, &mut digest)?;
    if digest.finalize() != Sha256::digest(data) {
        return Err(io::Error::other("CPU setup did not pass verification."));
    }
    let result = use_file(&path);
    drop(locked);
    result
}

// Package verification uses the same staging and cleanup as a real install.
// It never invokes msiexec or opens a driver.
pub fn check() -> io::Result<String> {
    staged(PACKAGE, |_| Ok(format!("{:X}", Sha256::digest(PACKAGE))))
}

fn installer() -> io::Result<PathBuf> {
    crate::platform::system_tool("msiexec.exe")
}

fn outcome(code: Option<i32>) -> String {
    match code {
        Some(0) => "Sensor setup finished. Checking readings…".into(),
        Some(1602 | 1223) => "Setup canceled. You can try again later.".into(),
        Some(1641 | 3010) => "Restart Windows to finish sensor setup.".into(),
        Some(1618) => "Another setup is running. Try again when it finishes.".into(),
        Some(1638) => {
            "Remove the previous Silah CPU Sensor in Windows Settings, then try again.".into()
        }
        _ => format!(
            "Windows couldn't complete CPU setup ({}). You can keep using Silah.",
            code.unwrap_or(-1)
        ),
    }
}

pub fn run(upgrade: bool) -> String {
    let result = staged(PACKAGE, |path| {
        let exe = installer()?;
        // Standard interactive Windows Installer UI and Windows consent.
        let mut cmd = Command::new(&exe);
        cmd.current_dir(exe.parent().unwrap())
            .arg("/i")
            .arg(path)
            .arg("/norestart");
        if upgrade {
            cmd.args(["REINSTALL=ALL", "REINSTALLMODE=vomus"]);
        }
        cmd.status().map(|status| outcome(status.code()))
    });
    result.unwrap_or_else(|e| format!("Could not start CPU setup. {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleanup_and_cancel_without_installing() {
        assert!(staged::<()>(&[], |_| panic!()).is_err());
        let path = staged(b"test", |path| {
            assert_eq!(fs::read(path)?, b"test");
            assert!(File::create(path).is_err());
            Ok(path.to_owned())
        })
        .unwrap();
        assert!(!path.exists() && !path.parent().unwrap().exists());
        assert!(outcome(Some(1602)).contains("canceled"));
        assert!(outcome(Some(3010)).contains("Restart"));
        assert!(installer().unwrap().is_file());
    }
}
