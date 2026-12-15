use super::*;
use std::{
    sync::mpsc::{RecvTimeoutError, Sender, sync_channel},
    time::{Duration, Instant},
};

pub(super) struct Player {
    frames: Receiver<Result<ColorImage, String>>,
    // Dropping the player wakes a sleeping decoder. A blocked send is
    // also released when the frame receiver goes away.
    _stop: Sender<()>,
}

impl Player {
    fn start(ctx: Context, path: PathBuf) -> Self {
        let (tx, frames) = sync_channel(1);
        let (stop, cancel) = channel();
        std::thread::spawn(move || {
            let mut due = Instant::now();
            let mut previous = None;
            let result = media::preview_frames(&path, |pts, image| {
                let frame = ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                );
                let now = Instant::now();
                if let Some(last) = previous {
                    due += pts.saturating_sub(last);
                } else {
                    due = now;
                }
                previous = Some(pts);
                // No bursts after a suspended window or a slow decode.
                if now.saturating_duration_since(due) > Duration::from_millis(100) {
                    due = now;
                }
                if cancel.recv_timeout(due.saturating_duration_since(now))
                    != Err(RecvTimeoutError::Timeout)
                    || tx.send(Ok(frame)).is_err()
                {
                    return false;
                }
                ctx.request_repaint();
                true
            });
            if let Err(err) = result
                && tx.send(Err(err.to_string())).is_ok()
            {
                ctx.request_repaint();
            }
        });
        Self {
            frames,
            _stop: stop,
        }
    }
}

impl Studio {
    pub fn stop_playback(&mut self) {
        self.players.clear();
    }

    pub(super) fn animate(&mut self, ctx: &Context, scene: &Scene, status: &mut String) {
        if !ctx.input(|i| i.focused && i.viewport().minimized != Some(true)) {
            self.stop_playback();
            return;
        }
        self.players
            .retain(|k, _| scene.layers.iter().any(|l| l.animated() && *k == key(l)));
        for l in scene.layers.iter().filter(|l| l.animated()) {
            let k = key(l);
            let player = self
                .players
                .entry(k.clone())
                .or_insert_with(|| Player::start(ctx.clone(), PathBuf::from(l.path().unwrap())));
            if let Ok(result) = player.frames.try_recv() {
                match result {
                    Ok(frame) => {
                        if let Some(Some(tex)) = self.textures.get_mut(&k) {
                            tex.set(frame, TextureOptions::LINEAR);
                        } else {
                            let tex =
                                ctx.load_texture("OLED animation", frame, TextureOptions::LINEAR);
                            self.textures.insert(k, Some(tex));
                        }
                    }
                    Err(err) => {
                        *status = err;
                        self.textures.entry(k).or_insert(None);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};

    #[test]
    fn gif_advances_at_source_delays_and_shares_one_texture_across_crops() {
        let path = std::env::temp_dir().join(format!("silah-motion-{}.gif", std::process::id()));
        {
            let mut gif = GifEncoder::new(std::fs::File::create(&path).unwrap());
            for (red, delay) in [(255, 40), (0, 90)] {
                gif.encode_frame(Frame::from_parts(
                    RgbaImage::from_pixel(32, 32, Rgba([red, 0, 0, 255])),
                    0,
                    0,
                    Delay::from_numer_denom_ms(delay, 1),
                ))
                .unwrap();
            }
        }
        let mut times = vec![];
        media::preview_frames(&path, |time, _| {
            times.push(time.as_millis());
            times.len() < 4
        })
        .unwrap();
        assert_eq!(times, [0, 40, 130, 170]);
        let mut scene = Scene::default();
        for media_region in [1, 2] {
            scene.layers.push(Layer {
                kind: 7,
                media_path: Some(path.to_string_lossy().into_owned()),
                media_region,
                ..Default::default()
            });
        }
        let ctx = Context::default();
        let mut studio = Studio::default();
        let mut seen = vec![];
        let mut status = String::new();
        let start = Instant::now();
        while seen.len() < 3 && start.elapsed() < Duration::from_secs(4) {
            let mut out = ctx.run_ui(RawInput::default(), |_| {
                studio.animate(&ctx, &scene, &mut status);
            });
            assert!(status.is_empty(), "{status}");
            assert_eq!(studio.players.len(), 1);
            for (id, delta) in &out.textures_delta.set {
                if let Some(Some(tex)) = studio.textures.get(&key(&scene.layers[0]))
                    && *id == tex.id()
                {
                    let ImageData::Color(image) = &delta[0].image;
                    seen.push((*id, image.pixels()[0].r()));
                    scene.layers[0].media_zoom += 0.5;
                }
            }
            out.textures_delta.clear();
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(seen.len(), 3);
        let id = seen[0].0;
        assert_eq!(seen, [(id, 255), (id, 0), (id, 255)]);
        studio.reset();
        assert!(studio.players.is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
