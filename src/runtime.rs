// The small owner process keeps device handles alive. A disposable panel connects
// through inherited anonymous pipes only. Never expose a listening port or service.
use crate::{
    controller::{Cmd, Controller, Notice},
    model::*,
    oled::{Action, Screen, firmware},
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
    pub before_preview: Option<State>,
    pub profile_edits: std::collections::BTreeMap<String, State>,
}
#[derive(Serialize, Deserialize)]
pub struct Start {
    pub from_tray: bool,
    // The controller can outlive its editor and any unsaved speed preview.
    pub live: Option<State>,
    pub draft: Option<Draft>,
    pub blocked: bool,
}
#[derive(Serialize, Deserialize)]
pub enum Request {
    Control(Cmd),
    Display(Action),
    Updater(crate::updater::Action),
    Ready,
    Install,
    Closed(Option<Box<Draft>>),
}
#[derive(Serialize, Deserialize)]
pub struct Update {
    pub firmware: firmware::View,
    pub view: crate::updater::View,
    pub data: Snapshot,
    notice: Option<String>,
    display_notice: Option<String>,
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
pub fn subscribe(ctx: Context, notices: Sender<String>) -> Receiver<Update> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(mut u) = serde_json::from_str::<Update>(&line) else {
                break;
            };
            if let Some(s) = u.display_notice.take() {
                let _ = notices.send(s);
            }
            if let Some(s) = u.notice.take() {
                let _ = notices.send(s);
            }
            if tx.send(u).is_err() {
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
    // A fan or service notice must not overwrite completion of an OLED send.
    let display_slot = Latest::default();
    let firmware = firmware::Shared::default();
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
        screen = Some(Screen::new(
            ctrl.snap.clone(),
            notice(&display_slot, &wake),
            firmware.clone(),
            wake.clone(),
        ));
        if armed {
            if cfg.disable_l_connect_on_startup
                && !std::env::args()
                    .any(|v| matches!(v.as_str(), "--update-start" | "--update-rollback"))
            {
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
    let (updater, actions) = crate::updater::start(wake.clone(), demo, blocked);
    let mut ready = false;
    let mut draft: Option<Draft> = None;
    let mut rotation = cfg.rotation;
    let mut live = armed.then_some(cfg.state);
    let mut park = minimized && (armed || demo);
    let receiver = Arc::new(Mutex::new(rx));
    loop {
        let owner = if park {
            if let Some(d) = &draft {
                rotation = d.cfg.rotation;
            }
            match platform::wait_in_tray(demo, || {
                if !armed || !rotation.enabled() {
                    return None;
                }
                let screen = screen.as_ref()?;
                let now = Rotation::now();
                if now >= rotation.next {
                    if firmware.lock().unwrap().busy() {
                        return Some(30_000);
                    }
                    match rotate_parked(&home(), now, &mut rotation, draft.as_mut(), live.as_mut())
                    {
                        Ok(Some(action)) => screen.tx.send(action).ok()?,
                        Ok(None) => return None,
                        Err(err) => {
                            *display_slot.lock().unwrap() = Some(format!(
                                "@display-error:Could not save display rotation. {err}"
                            ));
                            return Some(60_000);
                        }
                    }
                }
                Some((rotation.next.saturating_sub(now).clamp(1, 86_400) * 1000) as u32)
            }) {
                platform::TrayExit::Quit => break,
                platform::TrayExit::Open(owner) => Some(owner),
                platform::TrayExit::Unavailable => None,
            }
        } else {
            None
        };
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--panel")
            .creation_flags(0x08000000)
            .stdout(Stdio::piped())
            .stdin(Stdio::piped());
        if demo {
            cmd.args(["--demo", "--tray-test"]);
        }
        if std::env::args().any(|v| v == "--small") {
            cmd.arg("--small");
        }
        let mut child = cmd.spawn()?;
        let from_tray = owner.is_some();
        if let Some(owner) = owner {
            owner.hand_off(child.id());
        }
        let mut input = child.stdin.take().unwrap();
        send(
            &mut input,
            &Start {
                from_tray,
                live: live.clone(),
                draft: draft.take(),
                blocked,
            },
        )?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = {
            let snap = controller
                .as_ref()
                .map(|ctrl| ctrl.snap.clone())
                .unwrap_or_default();
            let views = updater.view.clone();
            let firmware = firmware.clone();
            let slot = slot.clone();
            let display_slot = display_slot.clone();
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
                    let display_notice = display_slot.lock().unwrap().take();
                    let view = views.lock().unwrap().clone();
                    if send(
                        &mut input,
                        &Update {
                            firmware: firmware.lock().unwrap().clone(),
                            data,
                            notice,
                            display_notice,
                            view,
                        },
                    )
                    .is_err()
                        || rx.recv().is_err()
                    {
                        break;
                    }
                }
            })
        };
        let mut install = false;
        let mut closed = false;
        for line in io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
        {
            let Ok(msg) = serde_json::from_str::<Request>(&line) else {
                continue;
            };
            match msg {
                Request::Updater(a) => {
                    let _ = actions.send(a);
                }
                Request::Ready if !ready => {
                    ready = true;
                    crate::updater::handoff::startup_ready();
                }
                Request::Install
                    if ready
                        && matches!(
                            updater.view.lock().unwrap().phase,
                            crate::updater::Phase::Restarting
                        ) =>
                {
                    install = true;
                    break;
                }
                Request::Closed(value) => {
                    draft = value.map(|d| *d);
                    closed = true;
                    break;
                }
                Request::Control(c) if !matches!(c, Cmd::Stop) => {
                    if !blocked && let Cmd::Sync(state) = &c {
                        live = Some((**state).clone());
                        armed = true
                    }
                    if let Some(ctrl) = &controller {
                        let _ = ctrl.tx.send(c);
                    }
                }
                Request::Display(a) if armed && !matches!(a, Action::Quit) => {
                    if let Action::Firmware(ref cmd) = a {
                        let mut state = firmware.lock().unwrap();
                        if state.busy()
                            || matches!(cmd, firmware::Command::Install)
                                && !matches!(*state, firmware::View::Ready(_))
                        {
                            continue;
                        }
                        *state = firmware::View::Busy("Waiting for the display…".into());
                        let _ = wake.try_send(());
                    }
                    let maintenance = matches!(a, Action::Firmware(_));
                    if !screen.as_ref().is_some_and(|o| o.tx.send(a).is_ok()) {
                        if maintenance {
                            *firmware.lock().unwrap() =
                                firmware::View::Failed("Display worker unavailable.".into());
                        }
                        notice(&display_slot, &wake)(
                            "@display-error:Display worker unavailable".into(),
                        );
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
        let status = child.wait()?;
        let _ = writer.join();
        if let Some(ctrl) = &controller {
            let _ = ctrl.tx.send(Cmd::Jog(0, 0));
        }
        if !ready && std::env::args().any(|a| a == "--update-start") {
            return Err(io::Error::other(
                "The updated editor did not finish starting.",
            ));
        }
        if install {
            if !status.success()
                || firmware.lock().unwrap().busy()
                || controller.as_ref().is_some_and(|ctrl| !ctrl.can_restart())
            {
                updater.fail("Silah kept running because the editor or cooling controller wasn’t ready. Check the readings and retry.".into());
            } else if let Err(e) = updater.install() {
                updater.fail(format!("Couldn’t restart Silah. {e}"));
            } else {
                break;
            }
            park = false;
            continue;
        }
        let _ = actions.send(crate::updater::Action::Cancel);
        if !closed && !status.success() && (armed || demo) {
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
// Only the tray owner writes while the editor is closed. Mirror the new
// layout into the parked draft without activating any of its other edits.
fn rotate_parked(
    dir: &std::path::Path,
    now: u64,
    rotation: &mut Rotation,
    draft: Option<&mut Draft>,
    live: Option<&mut State>,
) -> io::Result<Option<Action>> {
    let (mut stored, warning) = load(dir);
    if !warning.is_empty()
        || stored.rotation != *rotation
        || draft
            .as_ref()
            .is_some_and(|d| d.cfg.state.display_composition != stored.state.display_composition)
    {
        return Ok(None);
    }
    let Some(index) = stored.rotation_index(now) else {
        return Ok(None);
    };
    stored.select_preset(index);
    stored.rotation.restart(now);
    save(dir, &stored)?;
    *rotation = stored.rotation;
    if let Some(d) = draft {
        d.cfg.rotation = *rotation;
        d.cfg.state.copy_layout(&stored.state);
    }
    if let Some(active) = live {
        active.copy_layout(&stored.state);
    }
    Ok(Some(display_action(&stored.state, true)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_rotation_restores_the_right_canvas_without_saving_fan_edits() {
        let dir = std::env::temp_dir().join(format!("silah-rotation-{}", std::process::id()));
        let mut cfg = Settings::default();
        cfg.state
            .display_composition
            .layers
            .push(Layer::new_widget(Widget::new(FLIP, 1)));
        cfg.create_preset("Manual only".into());
        cfg.display_presets[0].skip_rotation = true;
        cfg.create_preset("Clock".into());
        cfg.state.display_composition.layers[0] = Layer::new_widget(Widget::new(HALO, 1));
        cfg.create_preset("Rings".into());
        cfg.profiles.push(Profile {
            state: cfg.state.clone(),
            ..Default::default()
        });
        cfg.rotation.mode = 1;
        cfg.rotation.restart(0);
        save(&dir, &cfg).unwrap();
        let mut draft = Draft {
            cfg: cfg.clone(),
            ..Default::default()
        };
        draft.cfg.state.automatic_cooling = !cfg.state.automatic_cooling;
        let mut live = cfg.state.clone();
        let mut schedule = cfg.rotation;
        let action =
            rotate_parked(&dir, 3600, &mut schedule, Some(&mut draft), Some(&mut live)).unwrap();
        assert!(matches!(action, Some(Action::Scene(_, 80))));
        assert_eq!(schedule.next, 7200);
        assert_eq!(draft.cfg.selected_preset(), Some(1));
        assert_eq!(draft.cfg.rotation, schedule);
        let (saved, _) = load(&dir);
        assert!(saved.display_presets[0].skip_rotation);
        assert_eq!(saved.state.display_preset_id, live.display_preset_id);
        assert_eq!(saved.profiles, cfg.profiles);
        assert_ne!(
            draft.cfg.state.automatic_cooling,
            saved.state.automatic_cooling
        );
        assert!(
            rotate_parked(&dir, 3601, &mut schedule, None, None)
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
