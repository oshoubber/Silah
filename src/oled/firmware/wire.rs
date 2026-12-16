use super::{TARGET, error, package::Package};
use crate::{
    oled::{frame, packet, send, timestamp},
    usb::Usb,
};
use std::{io, time::Duration};

const STAGE: &str = "/tmp/ota_v2026091101";

fn file_header(command: u8, path: &str, len: usize, time: u32) -> [u8; 500] {
    let mut h = [0; 500];
    h[0] = command;
    h[2..4].copy_from_slice(&[0x1a, 0x6d]);
    h[4..8].copy_from_slice(&time.to_le_bytes());
    h[8..12].copy_from_slice(&(path.len() as u32).to_be_bytes());
    h[12..16].copy_from_slice(&(len as u32).to_be_bytes());
    h[16..16 + path.len()].copy_from_slice(path.as_bytes());
    h
}

fn version(reply: &[u8]) -> io::Result<u32> {
    let invalid = || error("Couldn’t confirm the screen firmware version.");
    if reply.first() != Some(&10) {
        return Err(invalid());
    }
    let raw = std::str::from_utf8(reply.get(8..40).ok_or_else(invalid)?)
        .map_err(|_| invalid())?
        .trim_end_matches('\0');
    let digits = raw
        .get(raw.len().saturating_sub(10)..)
        .ok_or_else(invalid)?;
    if digits.len() != 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    digits.parse().map_err(|_| invalid())
}

pub(super) fn read_version(usb: &Usb) -> io::Result<u32> {
    version(&send(usb, 10, 0, &[])?)
}

pub(super) trait Link {
    fn stop(&self) -> io::Result<()>;
    fn list(&self, dir: &str) -> io::Result<String>;
    fn put(&self, path: &str, data: &[u8]) -> io::Result<()>;
    fn commit(&self) -> io::Result<()>;
    fn restart_screen(&self) -> io::Result<()>;
}

impl Link for Usb {
    fn stop(&self) -> io::Result<()> {
        send(self, 0x7b, 0, &[]).map(drop)
    }
    fn list(&self, dir: &str) -> io::Result<String> {
        // The screen pages directory listings over 20 requests. Some pages
        // have no data. Missing evidence must never authorize a commit.
        let mut bytes = Vec::new();
        for _ in 0..20 {
            let p = frame(file_header(0x63, dir, 0, timestamp()), &[])?;
            let page = self.oled_listing_fragment(&p)?;
            bytes.extend(page);
        }
        let text = String::from_utf8_lossy(&bytes);
        text.split_once("file:")
            .map(|(_, s)| s.to_string())
            .ok_or_else(|| error("The screen did not return a file list."))
    }
    fn put(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let p = frame(file_header(0x28, path, data.len(), timestamp()), data)?;
        self.exchange_oled(&p, 0x28, 5000).map(drop)
    }
    fn commit(&self) -> io::Result<()> {
        send(self, 0x2b, 0, &[]).map(drop)
    }
    fn restart_screen(&self) -> io::Result<()> {
        self.oled_restart(&packet(0x0b, 0, &[], false, 0)?)
    }
}

fn contains(list: &str, name: &str) -> bool {
    list.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '-'))
        .any(|s| s == name)
}

// Never delete the device's existing application. Stop on any missing
// acknowledgement or incomplete staging list. Never replay commit or reboot.
pub(super) fn transfer(
    link: &impl Link,
    image: &Package,
    committed: &mut bool,
    mut progress: impl FnMut(String),
    mut wait: impl FnMut(Duration),
) -> io::Result<()> {
    link.stop()?;
    if contains(&link.list("/tmp")?, "ota_boot_set") {
        return Err(error(
            "An earlier screen update is pending. No files were sent.",
        ));
    }
    if contains(&link.list("/usr/data")?, "mainapp") {
        return Err(error(
            "This screen has a separate system application. Use L-Connect for this revision.",
        ));
    }
    link.put("/tmp/ota_config.in", &image.config)?;
    // Query the staging directory before transferring the numbered parts.
    let _ = link.list(STAGE)?;
    for (i, p) in image.parts.iter().enumerate() {
        progress(format!("Sending file {} of {}", i + 1, image.parts.len()));
        link.put(&format!("{STAGE}/{}", p.name), &p.data)?;
    }
    progress("Checking files on the screen…".into());
    let folder = link.list(STAGE)?;
    if image.parts.iter().any(|p| !contains(&folder, &p.name)) {
        return Err(error(
            "The OLED couldn’t confirm all files. Firmware installation was not started.",
        ));
    }
    if contains(&link.list("/tmp")?, "ota_boot_set") {
        return Err(error(
            "Unexpected update status. Stopped before installation.",
        ));
    }
    *committed = true;
    progress(format!("Installing {TARGET} on the OLED…"));
    link.commit()?;
    wait(Duration::from_secs(5));
    for _ in 0..15 {
        wait(Duration::from_secs(2));
        if contains(&link.list("/tmp")?, "ota_boot_set") {
            progress("Restarting the OLED…".into());
            return link.restart_screen();
        }
    }
    Err(error("No boot confirmation from the OLED."))
}

#[cfg(test)]
mod tests {
    use super::super::package::Part;
    use super::*;
    use std::cell::RefCell;
    #[derive(Default)]
    struct Mock {
        log: RefCell<Vec<String>>,
        fail: &'static str,
    }
    impl Link for Mock {
        fn stop(&self) -> io::Result<()> {
            self.log.borrow_mut().push("stop".into());
            Ok(())
        }
        fn list(&self, d: &str) -> io::Result<String> {
            let log = self.log.borrow();
            Ok(match d {
                "/tmp"
                    if self.fail == "stale"
                        || (log.iter().any(|s| s == "commit") && self.fail != "timeout") =>
                {
                    "ota_boot_set"
                }
                "/usr/data" if self.fail == "legacy" => "mainapp",
                STAGE if self.fail == "missing" => "part-1.backup",
                STAGE => "part-1",
                _ => "",
            }
            .into())
        }
        fn put(&self, name: &str, _: &[u8]) -> io::Result<()> {
            self.log.borrow_mut().push(name.into());
            if self.fail == "write" {
                return Err(error("timeout"));
            }
            Ok(())
        }
        fn commit(&self) -> io::Result<()> {
            self.log.borrow_mut().push("commit".into());
            if self.fail == "commit" {
                return Err(error("no ack"));
            }
            Ok(())
        }
        fn restart_screen(&self) -> io::Result<()> {
            self.log.borrow_mut().push("restart".into());
            Ok(())
        }
    }
    #[test]
    fn only_a_complete_confirmed_update_reboots() {
        let image = Package {
            config: vec![1],
            parts: vec![Part {
                name: "part-1".into(),
                data: vec![2],
            }],
        };
        for fail in [
            "stale", "legacy", "write", "missing", "commit", "timeout", "",
        ] {
            let m = Mock {
                fail,
                ..Default::default()
            };
            let mut started = false;
            let result = transfer(&m, &image, &mut started, |_| {}, |_| {});
            let log = m.log.borrow();
            assert_eq!(result.is_ok(), fail.is_empty());
            assert_eq!(started, matches!(fail, "commit" | "timeout" | ""));
            assert_eq!(
                log.iter().filter(|s| *s == "commit").count(),
                usize::from(started)
            );
            assert_eq!(
                log.iter().filter(|s| *s == "restart").count(),
                usize::from(fail.is_empty())
            );
            if matches!(fail, "stale" | "legacy") {
                assert_eq!(log.len(), 1)
            }
        }
    }
    #[test]
    fn names_require_full_tokens_even_in_padded_replies() {
        assert!(contains("a\0ota_boot_set\0b", "ota_boot_set"));
        assert!(!contains(
            "a:ota_boot_set.old;ota_boot_set-2",
            "ota_boot_set"
        ));
        assert_eq!(STAGE, format!("/tmp/ota_v{TARGET}"));
    }
    #[test]
    fn check_framing_and_truncated_replies() {
        let h = file_header(40, "/tmp/ota_config.in", 219, 1);
        assert_eq!(
            &h[..16],
            &[40, 0, 26, 109, 1, 0, 0, 0, 0, 0, 0, 18, 0, 0, 0, 219]
        );
        assert_eq!(&h[16..34], b"/tmp/ota_config.in");
        let mut reply = [0; 512];
        reply[0] = 10;
        reply[8..18].copy_from_slice(b"2026042202");
        assert_eq!(version(&reply).unwrap(), 2026042202);
        assert!(version(&reply[..18]).is_err());
        reply[0] = 0x79;
        assert!(version(&reply).is_err());
    }
}
