use crate::sensors::board::Board;
use crate::{
    model::*,
    sensor_wire::BACKGROUND_MS,
    sensors::{Gpu, Temperatures},
    usb::*,
};
use std::sync::mpsc::SyncSender;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};
pub type Notice = Box<dyn Fn(String) + Send>;
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Cmd {
    Sync(Box<State>),
    Refresh,
    Observe(bool),
    Identify(String),
    Jog(u8, u8),
    #[serde(skip)]
    CanRestart(SyncSender<bool>),
    Stop,
}
pub struct Controller {
    pub tx: Sender<Cmd>,
    pub snap: Arc<Mutex<Snapshot>>,
    join: Option<thread::JoinHandle<()>>,
}
// Keep chart motion in step with the evenly spaced dashboard reads.
pub(crate) fn dashboard_interval(interval: Duration) -> Duration {
    let divisions = ((interval.as_millis() + 375) / 750).max(1) as u32;
    interval / divisions
}
// Snap to the next full poll when a delayed read would land too close to it.
fn next_read(now: Instant, poll: Instant, interval: Duration) -> Instant {
    let next = now + dashboard_interval(interval);
    if poll.saturating_duration_since(next) < Duration::from_millis(375) {
        poll
    } else {
        next
    }
}
impl Controller {
    pub fn can_restart(&self) -> bool {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.tx.send(Cmd::CanRestart(tx)).is_ok()
            && rx.recv_timeout(Duration::from_secs(4)).unwrap_or(false)
    }
    pub fn start(ctx: SyncSender<()>, blocked: bool, state: State, notice: Notice) -> Self {
        let (tx, rx) = channel();
        let snap = Arc::new(Mutex::new(Snapshot {
            blocked,
            ..Default::default()
        }));
        let out = snap.clone();
        let join =
            Some(thread::spawn(move || {
                let mut cooling = Devices::default();
                let mut cpu = Temperatures::default();
                let gpu = Gpu::new();
                let mut s = state;
                let mut poll = Instant::now();
                let base = poll;
                let mut observe = false;
                let mut read = poll;
                let mut rgb = poll;
                let mut initial = true;
                let mut readings = Snapshot {
                    blocked,
                    ..Default::default()
                };
                loop {
                    let now = Instant::now();
                    let control_due = now >= poll;
                    if control_due || observe && now >= read {
                        if observe || s.poll_interval_ms < u64::from(BACKGROUND_MS) {
                            crate::sensors::request_fast_samples();
                        }
                        (readings.cpu, readings.cpu_source) = cpu.sample();
                        readings.gpu = gpu.read();
                        if !blocked && !control_due {
                            cooling.sample_pump(&mut readings);
                            if let Some(f) = readings.fans.iter_mut().find(|f| f.id == PUMP) {
                                f.rpm = readings.pump;
                            }
                        } else if !blocked {
                            let before = readings.lights.clone();
                            cooling.poll(&mut readings, &s, &notice);
                            if before != readings.lights {
                                initial = true;
                            }
                            cooling.apply(&s, &readings, &notice);
                            cooling.radiator.sync(&s, &readings, &notice);
                            if initial {
                                cooling.lights(&s, &notice);
                                initial = false
                            }
                        }
                        // Count polls even on plateaus. UI notifications can repeat the same sample.
                        readings.sample = readings.sample.wrapping_add(1);
                        readings.record_temperatures();
                        *out.lock().unwrap() = readings.clone();
                        let _ = ctx.try_send(());
                        let interval = Duration::from_millis(s.poll_interval_ms.clamp(750, 10000));
                        if control_due {
                            poll = now + interval;
                        }
                        read = next_read(now, poll, interval);
                    }
                    let mut wake = if observe { read.min(poll) } else { poll };
                    if !blocked {
                        if let Some(light) = s
                            .lighting_assignments
                            .get(RING)
                            .filter(|l| !matches!(l.effect, 1 | 7))
                            && cooling.pump.is_some()
                        {
                            if now >= rgb {
                                cooling.ring(light, base.elapsed().as_secs_f32());
                                rgb = Instant::now() + Duration::from_millis(90);
                            }
                            wake = wake.min(rgb);
                        }
                        if let Some((_, until)) = cooling.radiator.test {
                            wake = wake.min(until);
                            if now >= until {
                                cooling.radiator.test = None;
                                poll = now;
                            }
                        }
                        if let Some((_, until)) = &cooling.identifying {
                            wake = wake.min(*until);
                            if now >= *until {
                                cooling.end_identify();
                                poll = now;
                            }
                        }
                        if let Some((_, until)) = cooling.jog {
                            wake = wake.min(until);
                            if now >= until {
                                cooling.stop_motor()
                            }
                        }
                    }
                    match rx.recv_timeout(wake.saturating_duration_since(Instant::now())) {
                        Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Ok(Cmd::CanRestart(reply)) => {
                            // Evaluated by the owner between polls. Never interrupt an
                            // identification pulse, jog, or unconfirmed cooling output.
                            let ok = blocked
                                || (readings.sample != 0 && cooling.restart_ready(&readings, &s));
                            let _ = reply.try_send(ok);
                        }
                        Ok(Cmd::Observe(enabled)) => {
                            observe = enabled;
                        }
                        Ok(Cmd::Refresh) => {
                            cooling.tried_board = cooling.board.is_some();
                            initial = true;
                            poll = Instant::now();
                        }
                        Ok(_) if blocked => notice(
                            "Exit the original Silah and relaunch this build to control devices."
                                .into(),
                        ),
                        Ok(Cmd::Sync(next)) => {
                            if s.curve != next.curve {
                                cooling.radiator.ramp = Ramp::default();
                                for (_, r) in cooling.ramps.values_mut() {
                                    *r = Ramp::default()
                                }
                            }
                            if s.lighting_assignments != next.lighting_assignments {
                                cooling.lights(&next, &notice)
                            }
                            s = *next;
                            poll = Instant::now();
                        }
                        Ok(Cmd::Identify(id)) => {
                            if let Some(slot) = HEADERS.iter().position(|h| *h == id)
                                && s.paired()
                                && readings.header_rpm[slot].is_some()
                                && readings.header_status.is_some()
                            {
                                cooling.radiator.test =
                                    Some((slot, Instant::now() + Duration::from_secs(5)));
                                poll = Instant::now();
                                notice("Identifying for five seconds".into());
                            } else if id != PUMP
                                && cooling.identifying.is_none()
                                && readings
                                    .fans
                                    .iter()
                                    .any(|fan| !fan.read_only && fan.id == id)
                            {
                                // Speed up just the selected output, never stop a cooling fan for identification.
                                if cooling.write(&id, Some(100.)) {
                                    cooling.identifying =
                                        Some((id, Instant::now() + Duration::from_secs(5)));
                                    notice("Identifying for five seconds".into())
                                } else {
                                    notice("Fan did not accept the identify request".into())
                                }
                            }
                        }
                        Ok(Cmd::Jog(motor, direction)) => {
                            cooling.stop_motor();
                            if matches!(motor, 1 | 2) && matches!(direction, 1 | 2) {
                                if cooling.pump.as_ref().is_some_and(|p| {
                                    p.send(&[0x50, motor, direction, 0, 0, 7, 208, 1])
                                }) {
                                    cooling.jog =
                                        Some((motor, Instant::now() + Duration::from_millis(1400)))
                                } else {
                                    notice("Screen motor unavailable".into())
                                }
                            }
                        }
                    }
                }
            }));
        Self { tx, snap, join }
    }
}
#[test]
fn dashboard_reads_preserve_the_control_deadline() {
    let now = Instant::now();
    let interval = Duration::from_secs(2);
    let poll = now + interval;
    let a = next_read(now, poll, interval);
    let b = next_read(a, poll, interval);
    assert_eq!(a - now, interval / 3);
    assert_eq!(b - a, interval / 3);
    assert_eq!(next_read(b, poll, interval), poll);
    assert_eq!(
        next_read(
            now,
            now + Duration::from_millis(750),
            Duration::from_millis(750)
        ),
        now + Duration::from_millis(750)
    );
}
impl Drop for Controller {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
#[derive(Default)]
struct Radiator {
    last: Option<(Fan, u8)>,
    ramp: Ramp,
    test: Option<(usize, Instant)>,
    active: bool,
}
impl Radiator {
    fn desired(&mut self, s: &State, data: &Snapshot) -> [u8; 2] {
        let mut pair = [0; 2];
        if !s.paired() || data.header_status.is_none() {
            self.last = None;
            self.ramp = Ramp::default();
            self.test = None;
            return pair;
        }
        let spec = (s.radiator, s.radiator_target);
        if self.last != Some(spec) || !s.automatic_cooling {
            self.ramp = Ramp::default();
            self.last = Some(spec);
        }
        if s.automatic_cooling && matches!(s.radiator.mode, 1 | 2) {
            if let Some(v) = self.ramp.next(s.radiator, s, data.temp(s.radiator.source)) {
                self.ramp.last = Some(v);
            }
            let duty = self
                .ramp
                .last
                .unwrap_or(100.)
                .round()
                .clamp(crate::sensor_wire::MIN_DUTY as f32, 100.) as u8;
            for (i, x) in pair.iter_mut().enumerate() {
                if s.radiator_target == 0 || s.radiator_target == i as u8 + 1 {
                    *x = duty;
                }
            }
        }
        if let Some((slot, _)) = self.test {
            pair[slot] = 100;
        }
        for (i, x) in pair.iter_mut().enumerate() {
            if data.header_rpm[i].is_none() {
                *x = 0;
            }
        }
        pair
    }
    fn sync(&mut self, s: &State, data: &Snapshot, note: &Notice) {
        let duty = self.desired(s, data);
        let active = duty != [0; 2];
        if active || self.active {
            if crate::sensors::request_headers(duty) {
                self.active = active;
            } else {
                note("Could not send the radiator speed to Silah CPU Sensor.".into());
            }
        }
    }
}
impl Drop for Radiator {
    fn drop(&mut self) {
        if self.active {
            crate::sensors::request_headers([0; 2]);
        }
    }
}
#[derive(Default)]
struct Devices {
    board: Option<Board>,
    radiator: Radiator,
    tried_board: bool,
    pump: Option<Usb>,
    p28: Option<Usb>,
    uni: Option<Hid>,
    strimer: Option<Hid>,
    ramps: BTreeMap<String, (Fan, Ramp)>,
    identifying: Option<(String, Instant)>,
    jog: Option<(u8, Instant)>,
    last_lights: BTreeMap<String, Light>,
}
impl Devices {
    fn restart_ready(&self, snap: &Snapshot, state: &State) -> bool {
        if self.identifying.is_some() || self.radiator.test.is_some() || self.jog.is_some() {
            return false;
        }
        if self.radiator.active
            && !snap
                .header_status
                .is_some_and(|pair| pair.iter().all(|v| matches!(v, 1 | 2 | 30..=100)))
        {
            return false;
        }
        if state.automatic_cooling
            && state
                .fan_assignments
                .get(PUMP)
                .is_some_and(|f| matches!(f.mode, 1 | 2))
            && (!snap.telemetry || snap.pump.unwrap_or(0) == 0 || snap.liquid.is_none())
        {
            return false;
        }
        self.ramps.iter().all(|(id, (_, ramp))| {
            ramp.last.is_some() && snap.fans.iter().any(|f| &f.id == id && f.rpm.is_some())
        })
    }
    fn stop_motor(&mut self) {
        if let Some((m, _)) = self.jog.take()
            && let Some(p) = &self.pump
        {
            p.send(&[0x51, m, 0, 0, 0, 0, 0, 0]);
        }
    }
    fn end_identify(&mut self) {
        if let Some((id, _)) = self.identifying.take() {
            self.write(&id, None);
            self.ramps.remove(&id);
        }
    }
    fn sample_pump(&mut self, s: &mut Snapshot) {
        s.pump = None;
        s.liquid = None;
        if let Some(p) = &self.pump {
            let a = p.exchange(&[0x60, 0, 0, 0, 0, 0, 0, 0], 0x60, 550);
            let b = p.exchange(&[0x62, 0, 0, 0, 0, 0, 0, 0], 0x62, 550);
            s.liquid = a.as_deref().and_then(coolant);
            s.pump = b.as_deref().and_then(rpm);
            if a.is_none() && b.is_none() {
                self.pump = None;
                self.last_lights.remove(RING);
            }
        }
        s.telemetry = self.pump.is_some();
    }
    fn poll(&mut self, s: &mut Snapshot, state: &State, note: &Notice) {
        let u = paths(false);
        let h = paths(true);
        s.oled = locate(&u, OLED).is_some();
        s.fans.clear();
        s.lights.clear();
        if self.pump.is_none() {
            self.pump = locate(&u, COOL).and_then(|p| Usb::open(p, 64))
        }
        self.sample_pump(s);
        if s.telemetry {
            s.fans.push(Output {
                read_only: false,
                id: PUMP.into(),
                name: "HydroShift II Pump".into(),
                rpm: s.pump,
            });
            s.lights
                .push((RING.into(), "HydroShift II OLED Curve".into()));
        }
        if state.motherboard_headers {
            if !self.tried_board {
                self.tried_board = true;
                self.board = Board::open();
                if self.board.is_none() {
                    note("No supported primary ITE controller or PawnIO unavailable".into())
                }
            }
            if let Some(board) = &self.board {
                board.collect(&mut s.fans);
            }
        } else if self.tried_board {
            self.tried_board = false;
            self.board = None;
            self.ramps.retain(|id, _| !id.starts_with("/lpc/"));
        }
        s.header_status = None;
        s.header_rpm = [None; 2];
        s.needs_sensor_update =
            s.cpu_source == "Silah CPU Sensor" && !crate::sensors::supports_adaptive_sampling();
        if self.board.is_none()
            && state
                .fan_aliases
                .iter()
                .any(|(k, v)| k.starts_with("/lpc/") && !v.trim().is_empty())
            && let Some(sample) = crate::sensors::fan_sample()
        {
            if sample.chip == 0x8696 && state.paired() {
                s.header_status = crate::sensors::header_status();
                s.needs_sensor_update |= s.header_status.is_none();
                s.header_rpm = [sample.rpm[1], sample.rpm[3]];
            }
            crate::sensors::board::add_readings(state, sample, &mut s.fans);
        }
        if self.p28.is_none() {
            self.p28 = locate(&u, RECEIVER).and_then(|p| Usb::open(p, 64))
        }
        if let Some(p) = &self.p28 {
            let mut q = [0u8; 64];
            q[0] = 0x12;
            if let Some(v) = p
                .exchange(&q, 0x12, 550)
                .filter(|v| v.len() >= 42 && v[25] == 63)
            {
                s.fans.push(Output {
                    read_only: false,
                    id: P28.into(),
                    name: "P28 fan group".into(),
                    rpm: Some((((v[29] & 15) as u32) << 8) + v[30] as u32),
                })
            } else {
                self.p28 = None
            }
        }
        if self.uni.is_none() {
            self.uni = locate(&h, UNI).and_then(Hid::open)
        }
        if let Some(device) = &self.uni {
            if let Some(values) = device.rpms() {
                for (i, rpm) in values.into_iter().enumerate() {
                    let id = format!("{}{}", device.prefix, i + 1);
                    let name = format!("SL-Infinity  ·  Port {}", i + 1);
                    if rpm != 0 {
                        s.lights.push((id.clone(), name.clone()))
                    }
                    s.fans.push(Output {
                        read_only: false,
                        id,
                        name,
                        rpm: (rpm != 0).then_some(rpm),
                    });
                }
            } else {
                self.uni = None;
                self.last_lights
                    .retain(|id, _| !id.starts_with("hid:0cf2:a102:"))
            }
        }
        if let Some(path) = locate(&h, CABLE) {
            if self.strimer.is_none() {
                self.strimer = Hid::open(path)
            }
            if self.strimer.is_some() {
                s.lights.push((STRIMER.into(), "Strimer Plus".into()))
            }
        } else {
            self.strimer = None;
            self.last_lights.remove(STRIMER);
        }
    }
    fn write(&mut self, id: &str, d: Option<f32>) -> bool {
        match id {
            PUMP => d.is_none_or(|d| self.pump.as_ref().is_some_and(|p| p.send(&pump_packet(d)))),
            P28 => self.p28.as_ref().is_some_and(|p| {
                p.exchange(&p28(d), 0x13, 650)
                    .is_some_and(|r| r.get(1) == Some(&0))
            }),
            _ if id.starts_with("/lpc/") => self.board.as_mut().is_some_and(|v| v.duty(id, d)),
            _ => self.uni.as_mut().is_some_and(|u| u.duty(id, d)),
        }
    }
    fn apply(&mut self, s: &State, v: &Snapshot, note: &Notice) {
        let remove: Vec<_> = self
            .ramps
            .keys()
            .filter(|id| {
                !s.automatic_cooling
                    || !v.fans.iter().any(|f| !f.read_only && f.id == **id)
                    || !s
                        .fan_assignments
                        .get(*id)
                        .is_some_and(|f| matches!(f.mode, 1 | 2))
            })
            .cloned()
            .collect();
        for id in remove {
            if !self.write(&id, None) {
                note(format!("Could not release {id}"))
            }
            self.ramps.remove(&id);
        }
        if !s.automatic_cooling {
            return;
        }
        for fan in v.fans.iter().filter(|fan| !fan.read_only) {
            let id = &fan.id;
            if self.identifying.as_ref().is_some_and(|(k, _)| k == id) {
                continue;
            }
            let Some(f) = s
                .fan_assignments
                .get(id)
                .filter(|f| matches!(f.mode, 1 | 2))
            else {
                continue;
            };
            let (old, ramp) = self.ramps.entry(id.clone()).or_default();
            if old != f {
                *old = *f;
                *ramp = Ramp::default()
            }
            if let Some(d) = ramp.next(*f, s, v.temp(f.source)) {
                if self.write(id, Some(d)) {
                    self.ramps.get_mut(id).unwrap().1.last = Some(d)
                } else {
                    note(format!("Write failed · {}", fan.name))
                }
            }
        }
    }
    fn ring(&self, l: &Light, t: f32) -> bool {
        self.pump
            .as_ref()
            .is_some_and(|p| ring(l, t).iter().all(|v| p.send(v)))
    }
    fn lights(&mut self, s: &State, note: &Notice) {
        self.last_lights
            .retain(|id, _| s.lighting_assignments.contains_key(id));
        for (id, l) in &s.lighting_assignments {
            if self.last_lights.get(id) == Some(l) {
                continue;
            }
            let ok = match id.as_str() {
                RING => self.ring(l, 0.),
                STRIMER => self.strimer.as_mut().is_some_and(|h| h.light(id, l)),
                _ => self.uni.as_mut().is_some_and(|h| h.light(id, l)),
            };
            if ok {
                self.last_lights.insert(id.clone(), l.clone());
            } else {
                note(format!("Lighting unavailable · {id}"))
            }
        }
    }
}
impl Drop for Devices {
    fn drop(&mut self) {
        self.stop_motor();
        self.end_identify();
        for id in std::mem::take(&mut self.ramps).into_keys() {
            self.write(&id, None);
        }
    }
}
#[test]
fn monitored_fans_cannot_reactivate_saved_duties() {
    let mut state = State {
        automatic_cooling: true,
        ..Default::default()
    };
    let mut device = Devices::default();
    let mut snapshot = Snapshot::default();
    for index in [1, 3] {
        let id = format!("/lpc/it8696e/0/control/{index}");
        state.fan_assignments.insert(
            id.clone(),
            Fan {
                mode: 1,
                static_duty: 25.,
                ..Default::default()
            },
        );
        state.fan_aliases.insert(id, format!("Group {index}"));
    }
    let rpm = [Some(1901), Some(770), None, Some(1075), None, None];
    let mut add = |chip| {
        crate::sensors::board::add_readings(
            &state,
            crate::sensor_wire::FanSample { chip, rpm },
            &mut snapshot.fans,
        )
    };
    add(0x8689);
    add(0x8696);
    assert_eq!(snapshot.fans.len(), 2);
    assert!(snapshot.fans.iter().all(|f| f.read_only));
    assert_eq!(snapshot.fans[0].rpm, Some(770));
    assert_eq!(snapshot.fans[1].rpm, Some(1075));
    let fail: Notice = Box::new(|msg| panic!("Unexpected control attempt {msg}"));
    device.apply(&state, &snapshot, &fail);
    assert!(device.ramps.is_empty());
}
#[test]
fn radiator_follows_only_explicit_group_choices() {
    let mut cfg = State {
        automatic_cooling: true,
        ..Default::default()
    };
    for (i, k) in HEADERS.iter().enumerate() {
        cfg.fan_aliases
            .insert(k.to_string(), format!("P28 {}", i + 1));
        cfg.fan_assignments.insert(
            k.to_string(),
            Fan {
                mode: 1,
                static_duty: 25.,
                ..Default::default()
            },
        );
    }
    let mut d = Snapshot {
        header_status: Some([1, 2]),
        header_rpm: [Some(775), Some(1078)],
        ..Default::default()
    };
    let mut r = Radiator::default();
    assert_eq!(r.desired(&cfg, &d), [0, 0]);
    r.test = Some((1, Instant::now()));
    assert_eq!(r.desired(&cfg, &d), [0, 100]);
    r.test = None;
    cfg.radiator = Fan {
        mode: 1,
        static_duty: 55.,
        ..Default::default()
    };
    assert_eq!(r.desired(&cfg, &d), [55, 55]);
    cfg.radiator_target = 1;
    assert_eq!(r.desired(&cfg, &d), [55, 0]);
    cfg.radiator_target = 2;
    assert_eq!(r.desired(&cfg, &d), [0, 55]);
    cfg.radiator.mode = 2;
    assert_eq!(r.desired(&cfg, &d), [0, 100]);
    d.header_rpm[1] = None;
    assert_eq!(r.desired(&cfg, &d), [0, 0]);
    cfg.automatic_cooling = false;
    assert_eq!(r.desired(&cfg, &d), [0, 0]);
}
#[test]
fn update_waits_for_cooling_and_identify() {
    let mut state = State {
        automatic_cooling: true,
        ..Default::default()
    };
    state.fan_assignments.insert(
        PUMP.into(),
        Fan {
            mode: 2,
            ..Default::default()
        },
    );
    let mut sample = Snapshot::default();
    let mut d = Devices::default();
    assert!(!d.restart_ready(&sample, &state));
    sample.pump = Some(1900);
    sample.telemetry = true;
    sample.liquid = Some(31.);
    assert!(d.restart_ready(&sample, &state));
    d.radiator.test = Some((1, Instant::now()));
    assert!(!d.restart_ready(&sample, &state));
    d.radiator.test = None;
    d.jog = Some((1, Instant::now()));
    assert!(!d.restart_ready(&sample, &state));
    d.jog = None;
    sample.pump = Some(0);
    assert!(!d.restart_ready(&sample, &state));
}
