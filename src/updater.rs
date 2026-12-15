//! One worker per host, including while the editor is parked. No device thread
//! waits on a network request, cache write, digest, or child process here.
pub mod handoff;
mod net;
mod verify;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    Current,
    Available,
    Downloading(u64, u64),
    Verifying,
    Installing,
    Restarting,
    CheckFailed(String),
    Failed(String),
}
impl Phase {
    pub fn busy(&self) -> bool {
        matches!(
            self,
            Self::Downloading(..) | Self::Verifying | Self::Installing | Self::Restarting
        )
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct View {
    pub automatic: bool,
    pub version: Option<String>,
    pub phase: Phase,
}
#[derive(Serialize, Deserialize)]
pub enum Action {
    Check,
    Auto(bool),
    Install,
    Cancel,
    Dismiss,
}
#[derive(Serialize, Deserialize)]
struct Cache {
    automatic: bool,
    checked: u64,
    offer: Option<String>,
}
impl Default for Cache {
    fn default() -> Self {
        Self {
            automatic: true,
            checked: 0,
            offer: None,
        }
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Cache {
    fn delay(&self, now: u64) -> Duration {
        Duration::from_secs(if !self.automatic {
            86400
        } else if self.checked > now {
            0
        } else {
            86400u64.saturating_sub(now - self.checked)
        })
    }
    fn save(&self) -> io::Result<()> {
        let folder = crate::model::home();
        fs::create_dir_all(&folder)?;
        let tmp = folder.join(format!("updates-{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, folder.join("updates.json"))
    }
    fn idle(&self) -> Phase {
        if self.offer.is_some() {
            Phase::Available
        } else if self.checked != 0 {
            Phase::Current
        } else {
            Phase::Idle
        }
    }
}
fn check() -> io::Result<Option<String>> {
    let mut bytes = vec![];
    net::get("latest", 1024 * 1024, &mut bytes, &mut |_| {})?;
    verify::discover(&bytes)
}
#[derive(Clone)]
pub struct Shared {
    pub view: Arc<Mutex<View>>,
    stage: Arc<Mutex<Option<handoff::Stage>>>,
    notify: SyncSender<()>,
}
impl Shared {
    pub fn phase(&self, p: Phase) {
        self.view.lock().unwrap().phase = p;
        let _ = self.notify.try_send(());
    }
    pub fn install(&self) -> io::Result<()> {
        self.stage
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| io::Error::other("Update expired. Please retry."))?
            .commit()
    }
    pub fn fail(&self, msg: String) {
        self.stage.lock().unwrap().take();
        self.phase(Phase::Failed(msg));
    }
}

pub fn start(notify: SyncSender<()>, demo: bool, blocked: bool) -> (Shared, mpsc::Sender<Action>) {
    let (tx, rx) = mpsc::channel();
    let shared = Shared {
        view: Default::default(),
        stage: Default::default(),
        notify,
    };
    let worker = shared.clone();
    thread::spawn(move || {
        let mut cache: Cache = if demo {
            Cache {
                automatic: false,
                ..Default::default()
            }
        } else {
            fs::read(crate::model::home().join("updates.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        };
        cache.offer = cache.offer.filter(|v| verify::newer(v));
        let mut backoff = 0;
        let mut retry_after = std::time::Instant::now();
        *worker.view.lock().unwrap() = View {
            automatic: cache.automatic,
            version: cache.offer.clone(),
            phase: cache.idle(),
        };
        if std::env::args().any(|a| a == "--update-rollback") {
            worker.fail(
                "Silah couldn’t start the update. Your previous version was restored.".into(),
            );
        } else {
            let _ = worker.notify.try_send(());
        }
        loop {
            let busy = worker.view.lock().unwrap().phase.busy();
            let timeout = if busy {
                Duration::from_secs(300)
            } else {
                cache
                    .delay(now())
                    .max(retry_after.saturating_duration_since(std::time::Instant::now()))
            };
            let received = rx.recv_timeout(timeout);
            let manual = matches!(received, Ok(Action::Check));
            match received {
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Ok(Action::Cancel) => {
                    if busy {
                        worker.fail(
                            "The editor closed during installation. Your version is unchanged."
                                .into(),
                        );
                    }
                }
                _ if busy => {
                    if received.is_err() {
                        worker.fail("The editor did not complete the update.".into());
                    }
                }
                Ok(Action::Dismiss) => worker.phase(cache.idle()),
                Ok(Action::Auto(on)) => {
                    cache.automatic = on && !demo;
                    worker.view.lock().unwrap().automatic = cache.automatic;
                    if !demo && cache.save().is_err() {
                        worker.phase(Phase::CheckFailed(
                            "Could not save the update preference.".into(),
                        ));
                    }
                    let _ = worker.notify.try_send(());
                }
                Ok(Action::Install) => {
                    let Some(v) = cache.offer.as_deref() else {
                        worker.fail("Check again for the latest release.".into());
                        continue;
                    };
                    worker.phase(Phase::Downloading(0, 0));
                    match handoff::prepare(v, demo, blocked, &mut |p| worker.phase(p)) {
                        Ok(stage) => {
                            *worker.stage.lock().unwrap() = Some(stage);
                            worker.phase(Phase::Installing);
                            thread::sleep(Duration::from_millis(320));
                            worker.phase(Phase::Restarting);
                        }
                        Err(e) => worker.fail(format!("Update stopped. {e}")),
                    }
                }
                _ if demo => worker.phase(Phase::CheckFailed(
                    "Update checks are disabled in the demo.".into(),
                )),
                _ if manual || cache.automatic => {
                    if manual {
                        worker.phase(Phase::Checking);
                    }
                    match check() {
                        Ok(version) => {
                            cache.offer = version;
                            cache.checked = now();
                            backoff = 0;
                            retry_after = std::time::Instant::now();
                            worker.view.lock().unwrap().version = cache.offer.clone();
                            let _ = cache.save();
                            worker.phase(cache.idle());
                        }
                        Err(e) => {
                            backoff = (backoff * 2).clamp(300, 3600);
                            retry_after = std::time::Instant::now() + Duration::from_secs(backoff);
                            if manual {
                                worker.phase(Phase::CheckFailed(format!(
                                    "Couldn’t check GitHub. {e}"
                                )))
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    });
    (shared, tx)
}
#[test]
fn daily_and_opt_out() {
    let mut c = Cache {
        checked: 100,
        ..Default::default()
    };
    assert_eq!(c.delay(86499).as_secs(), 1);
    assert!(c.delay(86500).is_zero());
    assert!(c.delay(1).is_zero());
    c.automatic = false;
    assert!(!c.delay(999999).is_zero());
}
