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
fn connect(expected: &str) -> io::Result<(Usb, u32)> {
    if unique_path(&paths(false))? != expected {
        return Err(error("The connected OLED changed. Check the ZIP again."));
    }
    let usb = Usb::try_open(expected, 512)?;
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
                    let (_, version) = connect(&path)?;
                    if !compatible(version)? {
                        if self.paused {
                            self.paused = false;
                            restore = true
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
                            self.paused = false;
                            display_log("OLED firmware version confirmed after restart");
                            return Ok(View::Done(format!(
                                "OLED firmware {TARGET} installed and verified."
                            )));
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
