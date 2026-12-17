//! Manual HydroShift II OLED Curved updates. This lives on the display
//! worker so playback and maintenance never issue overlapping USB commands.
mod package;
mod wire;

use super::{OLED, Usb, display_log, locate, paths};
use package::Package;
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc::SyncSender},
    thread,
    time::Duration,
};

pub const TARGET: u32 = 2026091101;
const SOURCE: u32 = 2026042202;
fn error(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}

#[derive(Serialize, Deserialize)]
pub enum Command {
    Inspect(PathBuf),
    Cancel,
    Install,
}

#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Debug)]
pub enum View {
    #[default]
    Idle,
    Busy(String),
    Ready(u32),
    Done(String),
    Failed(String),
}
impl View {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Busy(_))
    }
}

pub type Shared = Arc<Mutex<View>>;

struct Prepared {
    path: String,
    package: Package,
}

#[derive(Default)]
pub(super) struct Session {
    prepared: Option<Prepared>,
    pub paused: bool,
    restoring: Option<u32>,
    checked_startup: bool,
}

fn unique_path(devices: &[String]) -> io::Result<String> {
    let mut matches = devices
        .iter()
        .filter(|d| locate(std::slice::from_ref(*d), OLED).is_some());
    let path = matches.next().ok_or_else(|| {
        error("Windows can’t see the OLED. Check its USB connection before updating.")
    })?;
    if matches.next().is_some() {
        return Err(error(
            "More than one OLED connected. Cannot select a single target.",
        ));
    }
    Ok(path.clone())
}
fn open_screen(path: &str) -> io::Result<Usb> {
    Usb::try_open(path, 512).map_err(|err| {
        if err.kind() == io::ErrorKind::PermissionDenied {
            error("Windows denied access to the OLED. Close any other display control app and try again.")
        } else {
            error(format!("Couldn’t open the OLED. {err}"))
        }
    })
}

// WinUSB can deny a second open while playback owns the screen. The
// display worker serializes both operations. Borrow the matching connection
// for this query without taking it away from the video loop, even on error.
fn inspect_version<D>(
    path: &str,
    active: Option<(&str, &D)>,
    open: impl FnOnce(&str) -> io::Result<D>,
    read: impl FnOnce(&D) -> io::Result<u32>,
) -> io::Result<u32> {
    match active {
        Some((current, device)) if current == path => read(device),
        Some(_) => Err(error("The connected OLED changed. Check the ZIP again.")),
        None => read(&open(path)?),
    }
}

fn connect(expected: &str) -> io::Result<(Usb, u32)> {
    if unique_path(&paths(false))? != expected {
        return Err(error("The connected OLED changed. Check the ZIP again."));
    }
    let usb = open_screen(expected)?;
    let version = wire::read_version(&usb)?;
    Ok((usb, version))
}

fn compatible(current: u32) -> io::Result<bool> {
    match current {
        SOURCE => Ok(true),
        TARGET.. => Ok(false),
        _ => Err(error(format!(
            "Screen version {current} is outside the supported upgrade path."
        ))),
    }
}
impl Session {
    fn verified(&mut self, version: u32) -> View {
        self.paused = false;
        self.restoring = Some(version);
        self.checked_startup = true;
        View::Busy(format!("Verified {version}. Restoring display…"))
    }

    // One read on the first connection also covers an app relaunch after
    // a separately completed screen restart. Never interrupt a ZIP check.
    pub(super) fn check_startup(&mut self, usb: &Usb, view: &Shared) {
        if self.checked_startup {
            return;
        }
        self.checked_startup = true;
        let idle = matches!(*view.lock().unwrap(), View::Idle);
        if idle
            && let Ok(version) = wire::read_version(usb)
            && version >= TARGET
        {
            let mut state = view.lock().unwrap();
            if matches!(*state, View::Idle) {
                *state = self.verified(version);
            }
        }
    }

    pub(super) fn restoring(&self) -> bool {
        self.restoring.is_some()
    }

    pub(super) fn display_result(&mut self, view: &Shared, wake: &SyncSender<()>, restored: bool) {
        let Some(version) = self.restoring.take() else {
            return;
        };
        let result = if restored {
            View::Done(format!(
                "Up to date · Firmware {version} verified. Display restored."
            ))
        } else {
            View::Failed(format!(
                "Firmware {version} verified. Couldn’t restore the display."
            ))
        };
        #[cfg(not(test))]
        if let View::Done(text) | View::Failed(text) = &result {
            display_log(text);
        }
        *view.lock().unwrap() = result;
        let _ = wake.try_send(());
    }

    pub fn handle(
        &mut self,
        cmd: Command,
        view: &Shared,
        wake: &SyncSender<()>,
        dev: &mut Option<Usb>,
    ) -> bool {
        let publish = |v: View| {
            *view.lock().unwrap() = v;
            let _ = wake.try_send(());
        };
        let mut restore = false;
        let result = (|| -> io::Result<View> {
            match cmd {
                Command::Cancel => {
                    self.prepared = None;
                    Ok(View::Idle)
                }
                Command::Inspect(file) => {
                    self.prepared = None;
                    publish(View::Busy("Verifying ZIP and checking the OLED…".into()));
                    let package = Package::open(&file)?;
                    let path = unique_path(&paths(false))?;
                    let version = inspect_version(
                        &path,
                        dev.as_ref().map(|screen| (screen.path(), screen)),
                        open_screen,
                        wire::read_version,
                    )?;
                    if !compatible(version)? {
                        if self.paused {
                            restore = true;
                            return Ok(self.verified(version));
                        }
                        return Ok(View::Done(format!(
                            "OLED firmware {version} is already up to date."
                        )));
                    }
                    if self.paused {
                        return Err(error(
                            "Previous installation unconfirmed. Leave power connected and check the screen again later.",
                        ));
                    }
                    self.prepared = Some(Prepared { path, package });
                    Ok(View::Ready(version))
                }
                Command::Install => {
                    let item = self
                        .prepared
                        .take()
                        .ok_or_else(|| error("Choose and verify a firmware ZIP first."))?;
                    publish(View::Busy("Rechecking the OLED…".into()));
                    drop(dev.take());
                    restore = true;
                    let (usb, version) = connect(&item.path)?;
                    if version != SOURCE {
                        return Err(error("The screen firmware changed. Check the ZIP again."));
                    }
                    display_log("Starting manual OLED firmware update");
                    let result = wire::transfer(
                        &usb,
                        &item.package,
                        &mut self.paused,
                        |s| publish(View::Busy(s)),
                        thread::sleep,
                    );
                    drop(usb);
                    result?;
                    publish(View::Busy("Checking the new firmware version…".into()));
                    for _ in 0..30 {
                        thread::sleep(Duration::from_secs(2));
                        if let Ok((_, TARGET)) = connect(&item.path) {
                            return Ok(self.verified(TARGET));
                        }
                    }
                    Err(error("Couldn’t verify the new version."))
                }
            }
        })();
        let state = result.unwrap_or_else(|err| {
            if restore {
                display_log(&format!("OLED firmware update stopped · {err}"));
            }
            if self.paused {
                View::Failed("Installation status unknown. Keep power connected. Playback paused. Check the ZIP again later to verify the screen version.".into())
            } else {
                View::Failed(err.to_string())
            }
        });
        publish(state);
        restore
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verification_waits_for_display_restore_and_distinguishes_playback_failure() {
        for restored in [true, false] {
            let mut session = Session {
                paused: true,
                ..Default::default()
            };
            let view = Shared::default();
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            *view.lock().unwrap() = session.verified(TARGET);
            assert!(!session.paused && session.restoring());
            assert!(view.lock().unwrap().busy());
            session.display_result(&view, &tx, restored);
            assert!(rx.try_recv().is_ok());
            assert!(!session.restoring());
            session.display_result(&view, &tx, !restored);
            assert!(rx.try_recv().is_err());
            match &*view.lock().unwrap() {
                View::Done(text) if restored => {
                    assert!(text.contains("Display restored") && text.contains(&TARGET.to_string()))
                }
                View::Failed(text) if !restored => {
                    assert!(text.contains("verified") && text.contains("Couldn’t restore"))
                }
                state => panic!("{state:?}"),
            }
        }
    }
    #[test]
    fn firmware_check_uses_the_active_screen_even_when_a_second_open_would_fail() {
        let screen = String::from("streaming");
        let active = Some(("oled-a", &screen));
        let denied =
            |_: &str| -> io::Result<String> { panic!("the checker must not open a second handle") };
        let result = inspect_version("oled-a", active, denied, |device| {
            assert!(std::ptr::eq(device, &screen));
            Ok(SOURCE)
        });
        assert_eq!(result.unwrap(), SOURCE);
        let failed = inspect_version("oled-a", active, denied, |_| Err(error("timeout")));
        assert_eq!(failed.unwrap_err().to_string(), "timeout");
        assert_eq!(screen, "streaming");
    }
    #[test]
    fn firmware_check_never_queries_a_different_screen() {
        let changed = inspect_version(
            "oled-b",
            Some(("oled-a", &1)),
            |_| panic!("unexpected open"),
            |_| panic!("unexpected read"),
        );
        assert!(changed.unwrap_err().to_string().contains("changed"));
    }
    #[test]
    fn firmware_check_can_open_an_idle_screen() {
        let version = inspect_version(
            "oled-a",
            None,
            |path| {
                assert_eq!(path, "oled-a");
                Ok(42)
            },
            |dev| {
                assert_eq!(*dev, 42);
                Ok(TARGET)
            },
        );
        assert_eq!(version.unwrap(), TARGET);
    }

    #[test]
    fn screen_only_no_ambiguous_devices_or_downgrades() {
        let other = r"\\?\usb#vid_0416&pid_8051#foo".to_string();
        let screen = r"\\?\usb#vid_1cbe&pid_a068#foo".to_string();
        assert!(unique_path(std::slice::from_ref(&other)).is_err());
        assert_eq!(unique_path(&[other, screen.clone()]).unwrap(), screen);
        assert!(unique_path(&[screen.clone(), screen]).is_err());
        assert!(compatible(SOURCE).unwrap());
        assert!(!compatible(TARGET).unwrap());
        assert!(!compatible(TARGET + 1).unwrap());
        assert!(compatible(0).is_err());
    }
    #[test]
    fn installation_cannot_be_requested_without_a_prepared_package() {
        let view = Shared::default();
        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        let mut session = Session::default();
        assert!(!session.handle(Command::Install, &view, &tx, &mut None));
        assert!(matches!(*view.lock().unwrap(), View::Failed(_)));
    }
}
