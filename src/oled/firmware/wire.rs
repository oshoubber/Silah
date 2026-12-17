use super::{
    TARGET, error,
    package::{Package, Part},
};
use crate::{
    oled::{frame, packet, send, timestamp},
    usb::{InstallAck, Usb},
};
use std::{io, time::Duration};

const STAGE: &str = "/tmp/ota_v2026091101";
const PAGE_BYTES: usize = 512;
const FILE_SIZE: u8 = 0x62;

// The OLED echoes the request timestamp in bytes 2..6. Unlike the path
// length in the request, the file size in the reply is little-endian.
fn size_reply(reply: &[u8], stamp: u32) -> io::Result<usize> {
    if reply.len() != PAGE_BYTES
        || reply[..2] != [FILE_SIZE, 200]
        || reply[2..6] != stamp.to_le_bytes()
    {
        return Err(error("Invalid or stale OLED file size reply."));
    }
    Ok(u32::from_le_bytes(reply[8..12].try_into().unwrap()) as usize)
}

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

#[derive(Debug, Default)]
pub(super) struct Listing {
    dirs: String,
    files: String,
}

pub(super) trait Link {
    fn stop(&self) -> io::Result<()>;
    fn list(&self, dir: &str) -> io::Result<Listing>;
    fn file_size(&self, path: &str) -> io::Result<usize>;
    fn put(&self, path: &str, data: &[u8]) -> io::Result<()>;
    fn commit(&self) -> io::Result<InstallAck>;
    fn current_version(&self) -> io::Result<u32>;
    fn restart_screen(&self) -> io::Result<()>;
}

impl Link for Usb {
    fn stop(&self) -> io::Result<()> {
        send(self, 0x7b, 0, &[]).map(drop)
    }
    fn list(&self, dir: &str) -> io::Result<Listing> {
        read_listing(dir, || {
            let p = frame(file_header(0x63, dir, 0, timestamp()), &[])?;
            self.oled_listing_fragment(&p)
        })
    }
    fn file_size(&self, path: &str) -> io::Result<usize> {
        let stamp = timestamp();
        let request = frame(file_header(FILE_SIZE, path, 0, stamp), &[])?;
        size_reply(&self.exchange_oled(&request, FILE_SIZE, 2000)?, stamp)
    }
    fn put(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let p = frame(file_header(0x28, path, data.len(), timestamp()), data)?;
        self.exchange_oled(&p, 0x28, 5000).map(drop)
    }
    fn commit(&self) -> io::Result<InstallAck> {
        self.install_oled(&packet(0x2b, 0, &[], false, 0)?)
    }
    fn current_version(&self) -> io::Result<u32> {
        read_version(self)
    }
    fn restart_screen(&self) -> io::Result<()> {
        self.oled_restart(&packet(0x0b, 0, &[], false, 0)?)
    }
}

fn read_listing(
    dir: &str,
    mut next_page: impl FnMut() -> io::Result<Vec<u8>>,
) -> io::Result<Listing> {
    // Drain all 20 pages even when the first contains a complete list.
    // Otherwise the next directory can receive padding from this request.
    let mut bytes = Vec::with_capacity(20 * PAGE_BYTES);
    for index in 1..=20 {
        let page =
            next_page().map_err(|e| error(format!("Couldn’t read {dir} page {index}. {e}")))?;
        if page.len() != PAGE_BYTES {
            return Err(error(format!(
                "Incomplete OLED listing for {dir} on page {index}."
            )));
        }
        bytes.extend(page);
    }
    let (dirs, files) = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_prefix("result:dir:"))
        .and_then(|s| s.split_once("file:"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("The OLED returned an invalid file list for {dir}."),
            )
        })?;
    Ok(Listing {
        dirs: dirs.to_owned(),
        files: files.trim_end_matches('\0').to_owned(),
    })
}

fn contains(list: &str, name: &str) -> bool {
    list.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '.' | '-'))
        .any(|s| s == name)
}

fn check_tmp(link: &impl Link) -> io::Result<Listing> {
    let tmp = link.list("/tmp")?;
    if contains(&tmp.files, "ota_boot_set") {
        return Err(error(
            "An OLED update is already pending. Stopped before installation.",
        ));
    }
    Ok(tmp)
}

// A write acknowledgement can precede directory creation and file visibility.
// Retry only complete listing reads. Never retry a partial USB exchange or a write.
fn wait_for_listing(
    link: &impl Link,
    wait: &mut impl FnMut(Duration),
    confirmed: impl Fn(&Listing) -> bool,
    failure: &str,
) -> io::Result<()> {
    let check = || -> io::Result<bool> {
        let tmp = check_tmp(link)?;
        if !contains(&tmp.files, "ota_config.in") || !contains(&tmp.dirs, &format!("ota_v{TARGET}"))
        {
            return Ok(false);
        }
        Ok(confirmed(&link.list(STAGE)?))
    };
    for attempt in 1..=12 {
        wait(Duration::from_millis(250));
        match check() {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) if e.kind() == io::ErrorKind::InvalidData && attempt < 12 => {}
            Err(e) => return Err(e),
        }
    }
    Err(error(failure))
}

fn expected_listing(stage: &Listing, parts: &[Part]) -> bool {
    let Some((first, rest)) = parts.split_first() else {
        return false;
    };
    if parts.iter().all(|p| contains(&stage.files, &p.name)) {
        return true;
    }
    // 2026042202 reports whole entries newest first on page one, then padding.
    // The pinned ZIP needs 550 bytes. A previous attempt can leave the list
    // full from the start. Confirm every path separately before committing.
    let used = "result:dir:file:".len() + stage.files.len();
    first.name.starts_with("ota_md5_rootfs.squashfs.")
        && stage.dirs.is_empty()
        && used <= PAGE_BYTES
        && used + first.name.len() + 1 > PAGE_BYTES
        && stage.files.strip_suffix('/').is_some_and(|files| {
            files
                .split('/')
                .eq(rest.iter().rev().map(|p| p.name.as_str()))
        })
}

fn verify_size(
    link: &impl Link,
    path: &str,
    expected: usize,
    label: &str,
    wait: &mut impl FnMut(Duration),
) -> io::Result<()> {
    // Separate request timestamps even for adjacent, equal-sized chunks.
    let mut size = 0;
    for delay in [3, 250, 250, 250] {
        wait(Duration::from_millis(delay));
        size = link
            .file_size(path)
            .map_err(|err| error(format!("Couldn’t verify {label} on the OLED. {err}")))?;
        if size == expected && size != 0 {
            return Ok(());
        }
    }
    Err(error(format!(
        "OLED {label} returned {size} of {expected} bytes. Stopped before installation."
    )))
}

// Never delete the device's existing application or replay commit or reboot.
// Only a new boot flag on the same connection authorizes the restart.
pub(super) fn transfer(
    link: &impl Link,
    image: &Package,
    committed: &mut bool,
    mut progress: impl FnMut(String),
    mut wait: impl FnMut(Duration),
) -> io::Result<()> {
    link.stop()?;
    check_tmp(link)?;
    if contains(&link.list("/usr/data")?.files, "mainapp") {
        return Err(error(
            "This screen has a separate system application. Use L-Connect for this revision.",
        ));
    }
    link.put("/tmp/ota_config.in", &image.config)?;
    progress("Waiting for the OLED update folder…".into());
    wait_for_listing(
        link,
        &mut wait,
        |_| true,
        "The OLED didn’t make the update folder available. No firmware parts were sent.",
    )?;
    verify_size(
        link,
        "/tmp/ota_config.in",
        image.config.len(),
        "configuration",
        &mut wait,
    )?;
    for (i, p) in image.parts.iter().enumerate() {
        progress(format!("Sending file {} of {}", i + 1, image.parts.len()));
        link.put(&format!("{STAGE}/{}", p.name), &p.data)?;
    }
    progress("Checking files on the screen…".into());
    wait_for_listing(
        link,
        &mut wait,
        |stage| expected_listing(stage, &image.parts),
        "The OLED update folder has an unexpected file list. Stopped before installation.",
    )?;
    for (i, p) in image.parts.iter().enumerate() {
        verify_size(
            link,
            &format!("{STAGE}/{}", p.name),
            p.data.len(),
            &format!("file {} of {}", i + 1, image.parts.len()),
            &mut wait,
        )?;
    }
    check_tmp(link)?;
    *committed = true;
    progress(format!("Installing {TARGET} on the OLED…"));
    let ack = link.commit()?;
    progress("Checking the OLED installation status…".into());
    wait(Duration::from_secs(5));
    if ack == InstallAck::TimedOut {
        // A late 0x2B reply must not be consumed as page one of the listing.
        // A version query drains it and checks the original screen is responsive.
        if link.current_version()? != super::SOURCE {
            return Err(error("The OLED version changed before restart."));
        }
    }
    for _ in 0..15 {
        wait(Duration::from_secs(2));
        if contains(&link.list("/tmp")?.files, "ota_boot_set") {
            progress("Restarting the OLED…".into());
            return link.restart_screen();
        }
    }
    Err(error("No boot confirmation from the OLED."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    #[test]
    fn consecutive_directory_reads_consume_all_padding_and_require_valid_lists() {
        let mut pages = (0..40).map(|i| {
            let mut page = match i {
                0 => b"result:dir:ota_v2026091101/file:ota_config.in/".to_vec(),
                20 => b"result:dir:file:version/app.cfg/boot.h264/boot.sign/fb.cfg/".to_vec(),
                _ => vec![],
            };
            page.resize(512, 0);
            page
        });
        let mut read = || Ok(pages.next().unwrap());
        let tmp = read_listing("/tmp", &mut read).unwrap();
        assert!(contains(&tmp.dirs, "ota_v2026091101"));
        assert!(contains(&tmp.files, "ota_config.in"));
        let listing = read_listing("/usr/data", &mut read).unwrap();
        assert!(contains(&listing.files, "boot.h264"));
        assert_eq!(pages.len(), 0);
        for len in [0, 32, 512] {
            let err = read_listing(STAGE, || Ok(vec![0; len])).unwrap_err();
            assert!(err.to_string().contains(STAGE));
        }
    }
    #[derive(Default)]
    struct Mock {
        log: RefCell<Vec<String>>,
        queries: RefCell<Vec<String>>,
        fail: &'static str,
        reads: std::cell::Cell<usize>,
    }
    impl Link for Mock {
        fn stop(&self) -> io::Result<()> {
            self.log.borrow_mut().push("stop".into());
            Ok(())
        }
        fn list(&self, d: &str) -> io::Result<Listing> {
            let log = self.log.borrow();
            if d == "/tmp" && !log.iter().any(|s| s == "commit") && log.len() > 1 {
                self.reads.set(self.reads.get() + 1);
                if self.fail == "no-folder" || (self.fail == "late" && self.reads.get() == 1) {
                    return Ok(Listing::default());
                }
                if self.fail == "pending" {
                    return Ok(Listing {
                        files: "ota_boot_set".into(),
                        ..Default::default()
                    });
                }
                return Ok(Listing {
                    dirs: "ota_v2026091101/".into(),
                    files: "ota_config.in/".into(),
                });
            }
            if d == STAGE {
                if self.fail == "partial" {
                    return Err(error("Incomplete page"));
                }
                if self.fail == "invalid" || self.fail == "late" && self.reads.get() == 2 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if self.fail.starts_with("page-") {
                    let mut files = String::new();
                    for path in log.iter().rev().filter(|s| s.starts_with(STAGE)) {
                        let name = path.rsplit('/').next().unwrap();
                        if (self.fail == "page-unseen" && name.starts_with("ota_md5_rootfs"))
                            || (self.fail == "page-missing" && name == "ota_update.in")
                        {
                            continue;
                        }
                        if self.fail != "page-full"
                            && "result:dir:file:".len() + files.len() + name.len() + 1 > PAGE_BYTES
                        {
                            break;
                        }
                        files.push_str(name);
                        files.push('/');
                    }
                    return Ok(Listing {
                        files,
                        ..Default::default()
                    });
                }
            }
            let files = match d {
                "/tmp"
                    if self.fail == "stale"
                        || (log.iter().any(|s| s == "commit")
                            && !matches!(self.fail, "timeout" | "missing-ack-no-flag")) =>
                {
                    "ota_boot_set"
                }
                "/usr/data" if self.fail == "legacy" => "mainapp",
                STAGE if log.len() == 2 || self.fail == "late" && self.reads.get() == 4 => "",
                STAGE if self.fail == "missing" => "part-1.backup",
                STAGE => "part-1",
                _ => "",
            };
            Ok(Listing {
                files: files.into(),
                ..Default::default()
            })
        }
        fn file_size(&self, path: &str) -> io::Result<usize> {
            assert!(self.log.borrow().iter().any(|p| p == path));
            assert!(!self.log.borrow().iter().any(|p| p == "commit"));
            let mut queries = self.queries.borrow_mut();
            queries.push(path.into());
            match self.fail {
                "page-unseen" if path.contains("ota_md5_rootfs") => Ok(0),
                "page-truncated" if path.contains("xImage.0003.") => Ok(1),
                "page-delayed" if queries.len() == 2 => Ok(0),
                "size-timeout" => Err(error("timeout")),
                "size-config" if path == "/tmp/ota_config.in" => Ok(0),
                _ if path.contains("xImage.0003.") => Ok(2),
                _ => Ok(1),
            }
        }
        fn put(&self, name: &str, _: &[u8]) -> io::Result<()> {
            self.log.borrow_mut().push(name.into());
            if self.fail == "write" {
                return Err(error("timeout"));
            }
            Ok(())
        }
        fn commit(&self) -> io::Result<InstallAck> {
            self.log.borrow_mut().push("commit".into());
            match self.fail {
                "commit" => Err(error("failed write")),
                "missing-ack" | "missing-ack-no-flag" | "changed" | "offline" => {
                    Ok(InstallAck::TimedOut)
                }
                _ => Ok(InstallAck::Received),
            }
        }
        fn current_version(&self) -> io::Result<u32> {
            self.log.borrow_mut().push("version".into());
            match self.fail {
                "changed" => Ok(TARGET),
                "offline" => Err(error("Disconnected")),
                _ => Ok(super::super::SOURCE),
            }
        }
        fn restart_screen(&self) -> io::Result<()> {
            self.log.borrow_mut().push("restart".into());
            Ok(())
        }
    }
    #[test]
    fn clipped_listing_requires_every_staged_path_and_size_even_on_retry() {
        let mut names = vec![
            format!("ota_md5_rootfs.squashfs.{}", "a".repeat(32)),
            format!("ota_md5_xImage.{}", "b".repeat(32)),
            "ota_update.in".into(),
            format!("ota_v{TARGET}.ok"),
        ];
        for stem in ["rootfs.squashfs", "xImage"] {
            for i in 0..4 {
                names.push(format!("{stem}.{i:04}.{}", "c".repeat(32)));
            }
        }
        let image = Package {
            config: vec![1],
            parts: names
                .into_iter()
                .map(|name| Part {
                    data: if name.starts_with("xImage.0003.") {
                        vec![2, 3]
                    } else {
                        vec![2]
                    },
                    name,
                })
                .collect(),
        };
        for mode in [
            "page-clipped",
            "page-full",
            "page-delayed",
            "page-unseen",
            "page-missing",
            "page-truncated",
        ] {
            let mock = Mock {
                fail: mode,
                ..Default::default()
            };
            let mut committed = false;
            let result = transfer(&mock, &image, &mut committed, |_| {}, |_| {});
            let ok = matches!(mode, "page-clipped" | "page-full" | "page-delayed");
            assert_eq!(result.is_ok(), ok, "{mode} {result:?}");
            assert_eq!(committed, ok);
            assert_eq!(mock.log.borrow().iter().any(|s| s == "restart"), ok);
            if ok {
                let queries = mock.queries.borrow();
                assert_eq!(queries.len(), if mode == "page-delayed" { 14 } else { 13 });
                assert_eq!(queries[0], "/tmp/ota_config.in");
                for part in &image.parts {
                    assert!(queries.contains(&format!("{STAGE}/{}", part.name)));
                }
            } else {
                assert!(!mock.log.borrow().iter().any(|s| s == "commit"));
            }
            if mode == "page-clipped" {
                let mut stage = mock.list(STAGE).unwrap();
                assert_eq!("result:dir:file:".len() + stage.files.len(), 493);
                assert!(expected_listing(&stage, &image.parts));
                stage.files.push_str("other/");
                assert!(!expected_listing(&stage, &image.parts));
            }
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
            "stale",
            "legacy",
            "write",
            "size-timeout",
            "size-config",
            "no-folder",
            "invalid",
            "partial",
            "pending",
            "missing",
            "commit",
            "missing-ack",
            "missing-ack-no-flag",
            "changed",
            "offline",
            "timeout",
            "late",
            "",
        ] {
            let m = Mock {
                fail,
                ..Default::default()
            };
            let mut started = false;
            let result = transfer(&m, &image, &mut started, |_| {}, |_| {});
            let log = m.log.borrow();
            let success = matches!(fail, "" | "late" | "missing-ack");
            assert_eq!(result.is_ok(), success, "{fail} {result:?}");
            assert_eq!(
                started,
                success
                    || matches!(
                        fail,
                        "commit" | "timeout" | "missing-ack-no-flag" | "changed" | "offline"
                    )
            );
            if fail == "missing-ack" {
                assert!(log.ends_with(&["commit".into(), "version".into(), "restart".into()]));
            }
            assert!(log.iter().filter(|s| s.ends_with("ota_config.in")).count() <= 1);
            assert!(log.iter().filter(|s| s.ends_with("part-1")).count() <= 1);
            if matches!(fail, "size-timeout" | "size-config") {
                assert_eq!(log.len(), 2);
                assert_eq!(
                    m.queries.borrow().len(),
                    if fail == "size-timeout" { 1 } else { 4 }
                );
            }
            if matches!(fail, "no-folder" | "invalid" | "partial" | "pending") {
                assert_eq!(log.len(), 2);
                assert_eq!(
                    m.reads.get(),
                    if matches!(fail, "partial" | "pending") {
                        1
                    } else {
                        12
                    }
                );
            }
            assert_eq!(
                log.iter().filter(|s| *s == "commit").count(),
                usize::from(started)
            );
            assert_eq!(
                log.iter().filter(|s| *s == "restart").count(),
                usize::from(success)
            );
            if matches!(fail, "stale" | "legacy") {
                assert_eq!(log.len(), 1)
            }
        }
    }
    #[test]
    fn file_size_requires_a_complete_success_reply_for_this_request() {
        let mut bytes = [0; PAGE_BYTES];
        bytes[..12].copy_from_slice(&[0x62, 200, 0xea, 0x25, 0x80, 0x0a, 0, 0, 132, 0, 0, 0]);
        let stamp = 0x0a8025ea;
        assert_eq!(size_reply(&bytes, stamp).unwrap(), 132);
        bytes[8..12].copy_from_slice(&1_048_576u32.to_le_bytes());
        assert_eq!(size_reply(&bytes, stamp).unwrap(), 1_048_576);
        assert!(size_reply(&bytes, stamp + 1).is_err());
        for len in [0, 11, 12, 511] {
            assert!(size_reply(&bytes[..len], stamp).is_err());
        }
        bytes[0] = 0x28;
        assert!(size_reply(&bytes, stamp).is_err());
        bytes[0] = FILE_SIZE;
        bytes[1] = 0;
        assert!(size_reply(&bytes, stamp).is_err());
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
