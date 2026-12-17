//! One encoder for the display. A result channel belongs to one request, so
//! switching scenes can discard old work without ever displaying a stale PNG.
use super::*;
use std::collections::VecDeque;

type Image = Arc<[u8]>;
type ResultRx = mpsc::Receiver<io::Result<Image>>;
struct Job {
    scene: Arc<Scene>,
    sample: Snapshot,
    png: bool,
    reply: mpsc::SyncSender<io::Result<Image>>,
}

#[derive(Default)]
pub(super) struct Overlays {
    worker: Option<mpsc::SyncSender<Job>>,
    result: Option<ResultRx>,
}

impl Overlays {
    pub fn pending(&self) -> bool {
        self.result.is_some()
    }

    pub fn cancel(&mut self) {
        self.result = None;
    }

    pub fn initial(&mut self, bytes: Vec<u8>) {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = tx.send(Ok(bytes.into()));
        self.result = Some(rx);
    }

    pub fn request(&mut self, scene: Arc<Scene>, sample: Snapshot, png: bool) -> bool {
        if self.pending() {
            return false;
        }
        let worker = self.worker.get_or_insert_with(|| {
            let (tx, jobs) = mpsc::sync_channel::<Job>(1);
            thread::spawn(move || {
                let mut cache = Cache::default();
                while let Ok(job) = jobs.recv() {
                    let result = cache.encode(&job.scene, &job.sample, job.png);
                    let _ = job.reply.send(result);
                }
            });
            tx
        });
        let (reply, rx) = mpsc::sync_channel(1);
        match worker.try_send(Job {
            scene,
            sample,
            png,
            reply,
        }) {
            Ok(()) => {
                self.result = Some(rx);
                true
            }
            // Old scene still finishing. Leave the change outstanding for the next tick.
            Err(mpsc::TrySendError::Full(_)) => false,
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.worker = None;
                false
            }
        }
    }

    pub fn take_ready(&mut self) -> Option<io::Result<Image>> {
        let result = match self.result.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                Err(io::Error::other("Overlay encoder stopped"))
            }
        };
        self.cancel();
        Some(result)
    }
}

// Temperatures often bounce between a few values. Reuse compressed pixels
// only within one immutable scene. Charts depend on history and external
// artwork can change without a change to the readings.
#[derive(Default)]
struct Cache {
    scene: std::sync::Weak<Scene>,
    entries: VecDeque<(Vec<String>, Image)>,
}
impl Cache {
    fn encode(&mut self, scene: &Arc<Scene>, sample: &Snapshot, png: bool) -> io::Result<Image> {
        let identity = Arc::downgrade(scene);
        if !self.scene.ptr_eq(&identity) {
            self.entries.clear();
            self.scene = identity;
        }
        if !png
            || scene.layers.iter().any(|l| {
                (matches!(l.kind, 6 | 7) && !l.animated())
                    || l.widget.as_ref().is_some_and(|w| w.style == PULSE)
            })
        {
            return media::encode(scene, sample, png).map(Into::into);
        }
        let key = labels(scene, sample);
        if let Some((_, bytes)) = self.entries.iter().find(|(k, _)| *k == key) {
            return Ok(bytes.clone());
        }
        let bytes: Image = media::encode(scene, sample, true)?.into();
        // A clock can roll over during rendering. Never save under the wrong minute.
        if key == labels(scene, sample) {
            self.remember(key, bytes.clone());
        }
        Ok(bytes)
    }

    fn remember(&mut self, key: Vec<String>, bytes: Image) {
        let mut total = bytes.len() + self.entries.iter().map(|(_, v)| v.len()).sum::<usize>();
        while self.entries.len() >= 12 || total > 512 * 1024 {
            let Some((_, old)) = self.entries.pop_front() else {
                return;
            };
            total -= old.len();
        }
        self.entries.push_back((key, bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_readings_are_exact_and_scoped_to_the_scene() {
        let scene = Arc::new(Scene {
            layers: vec![Layer::new_widget(Widget::default())],
            ..Default::default()
        });
        let mut sample = Snapshot {
            cpu: Some(62.),
            ..Default::default()
        };
        let mut cache = Cache::default();
        let a = cache.encode(&scene, &sample, true).unwrap();
        sample.cpu = Some(63.);
        let b = cache.encode(&scene, &sample, true).unwrap();
        assert_ne!(a, b);
        sample.cpu = Some(62.);
        assert!(Arc::ptr_eq(
            &a,
            &cache.encode(&scene, &sample, true).unwrap()
        ));
        let other = Arc::new(Scene {
            layers: vec![Layer {
                kind: 1,
                ..Default::default()
            }],
            ..Default::default()
        });
        let c = cache.encode(&other, &sample, true).unwrap();
        assert_ne!(a, c);
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn long_sessions_bound_both_overlay_count_and_bytes() {
        let mut cache = Cache::default();
        for size in [20000, 100000] {
            let image: Image = vec![0; size].into();
            for i in 0..10000 {
                cache.remember(vec![i.to_string()], image.clone());
            }
            assert_eq!(cache.entries.len(), (512 * 1024 / size).min(12));
            assert_eq!(cache.entries.back().unwrap().0, ["9999"]);
        }
    }

    #[test]
    fn chart_history_reaches_the_renderer_and_bypasses_the_reading_cache() {
        let mut s = Snapshot {
            cpu: Some(58.5),
            ..Default::default()
        };
        s.record_temperatures();
        let simple = Scene {
            layers: vec![Layer::new_widget(Widget::default())],
            ..Default::default()
        };
        assert!(display_sample(&s, &simple).trends.is_empty());
        let chart = Arc::new(Scene {
            layers: vec![Layer::new_widget(Widget::new(PULSE, 1))],
            ..Default::default()
        });
        let readings = display_sample(&s, &chart);
        assert_eq!(readings.trends, s.trends);
        let mut cache = Cache::default();
        cache.encode(&chart, &readings, true).unwrap();
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn cancelled_overlay_cannot_replace_the_next_scene() {
        let mut overlays = Overlays::default();
        let scene = Arc::new(Scene::default());
        assert!(overlays.request(scene.clone(), Snapshot::default(), true));
        assert!(!overlays.request(scene, Snapshot::default(), true));
        overlays.cancel();
        overlays.initial(vec![42]);
        assert_eq!(&*overlays.take_ready().unwrap().unwrap(), &[42]);
        assert!(!overlays.pending());
    }
}
