// The small owner process keeps device handles alive. A disposable panel connects
// through inherited anonymous pipes only. Never expose a listening port or service.
use crate::{
    controller::{Cmd, Controller, Notice},
    model::*,
    oled::{Action, Screen},
    platform,
};
use eframe::egui::Context;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, SyncSender, channel, sync_channel},
    },
    thread,
};

#[derive(Default, Serialize, Deserialize)]
pub struct Draft {
    pub cfg: Settings,
    pub tab: usize,
    pub profile_edits: std::collections::BTreeMap<String, State>,
}
#[derive(Serialize, Deserialize)]
pub struct Start {
    pub draft: Option<Draft>,
    pub blocked: bool,
}
#[derive(Serialize, Deserialize)]
pub enum Request {
    Control(Cmd),
    Display(Action),
    Closed(Option<Draft>),
}
#[derive(Serialize, Deserialize)]
struct Update {
    data: Snapshot,
    notice: Option<String>,
}

fn send(to: &mut impl Write, obj: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(obj)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}
pub fn request(r: Request) {
    let _ = send(&mut io::stdout().lock(), &r);
}
pub fn begin() -> io::Result<Start> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}
pub fn subscribe(ctx: Context, notices: Sender<String>) -> Receiver<Snapshot> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(u) = serde_json::from_str::<Update>(&line) else {
                break;
            };
            if let Some(s) = u.notice {
                let _ = notices.send(s);
            }
            if tx.send(u.data).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        // Never leave an interactive panel orphaned if the owning process exits.
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
    });
    rx
}
type Latest = Arc<Mutex<Option<String>>>;
fn notice(slot: &Latest, notify: &SyncSender<()>) -> Notice {
    let latest = slot.clone();
    let tx = notify.clone();
    Box::new(move |msg| {
        *latest.lock().unwrap() = Some(msg);
        let _ = tx.try_send(());
    })
}
pub fn host(demo: bool, blocked: bool, minimized: bool) -> io::Result<()> {
    let (cfg, reason) = if demo {
        (Settings::default(), String::new())
    } else {
        load(&home())
    };
    let mut armed = !blocked && reason.is_empty() && !demo;
    let slot = Latest::default();
    let (wake, rx) = sync_channel(1);
    let mut screen = None;
    let controller = (!demo).then(|| {
        Controller::start(
            wake.clone(),
            blocked,
            if armed {
                cfg.state.clone()
            } else {
                State::default()
            },
            notice(&slot, &wake),
        )
    });
    if let Some(ctrl) = &controller
        && !blocked
    {
        screen = Some(Screen::new(ctrl.snap.clone(), notice(&slot, &wake)));
        if armed {
            if cfg.disable_l_connect_on_startup {
                let n = notice(&slot, &wake);
                thread::spawn(move || {
                    if let Err(e) = platform::lconnect(true) {
                        n(e.to_string())
                    }
                });
            }
            if let Some(o) = &screen {
                let _ = o.tx.send(display_action(&cfg.state, false));
            }
        }
    }
    let mut draft = None;
    let mut park = minimized && (armed || demo);
    let receiver = Arc::new(Mutex::new(rx));
    loop {
        if park && !platform::wait_in_tray(demo) {
            break;
        }
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--panel")
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stdin(Stdio::piped());
        if demo {
            cmd.args(["--demo", "--tray-test"]);
        }
        let mut child = cmd.spawn()?;
        let mut input = child.stdin.take().unwrap();
        send(
            &mut input,
            &Start {
                draft: draft.take(),
                blocked,
            },
        )?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = controller.as_ref().map(|ctrl| {
            let snap = ctrl.snap.clone();
            let slot = slot.clone();
            let rx = receiver.clone();
            let done = stop.clone();
            thread::spawn(move || {
                let rx = rx.lock().unwrap();
                loop {
                    if done.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    let data = snap.lock().unwrap().clone();
                    let notice = slot.lock().unwrap().take();
                    if send(&mut input, &Update { data, notice }).is_err() || rx.recv().is_err() {
                        break;
                    }
                }
            })
        });
        let mut closed = false;
        for line in io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
        {
            let Ok(msg) = serde_json::from_str::<Request>(&line) else {
                continue;
            };
            match msg {
                Request::Closed(value) => {
                    draft = value;
                    closed = true;
                    break;
                }
                Request::Control(c) if !matches!(c, Cmd::Stop) => {
                    if !blocked && matches!(c, Cmd::Sync(_)) {
                        armed = true
                    }
                    if let Some(ctrl) = &controller {
                        let _ = ctrl.tx.send(c);
                    }
                }
                Request::Display(a) if armed && !matches!(a, Action::Quit) => {
                    if let Some(o) = &screen {
                        let _ = o.tx.send(a);
                    }
                }
                _ => {}
            }
        }
        if let Some(ctrl) = &controller {
            let _ = ctrl.tx.send(Cmd::Observe(false));
        }
        stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = wake.try_send(());
        if let Some(w) = writer {
            let _ = w.join();
        }
        let status = child.wait()?;
        if let Some(ctrl) = &controller {
            let _ = ctrl.tx.send(Cmd::Jog(0, 0));
        }
        if !closed && !status.success() && armed {
            *slot.lock().unwrap() =
                Some("Editor closed unexpectedly. Hardware control continued.".into());
        } else if draft.is_none() {
            break;
        }
        park = true;
    }
    drop(screen);
    drop(controller);
    Ok(())
}
pub fn display_action(s: &State, force: bool) -> Action {
    if !s.display_enabled || s.screen_brightness == 0 {
        Action::Brightness(0)
    } else if force || !s.display_composition.layers.is_empty() {
        Action::Scene(s.display_composition.clone(), s.screen_brightness)
    } else {
        Action::Brightness(s.screen_brightness)
    }
}
