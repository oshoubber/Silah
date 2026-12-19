//! Imported media belongs to the profile library, separate from the disposable
//! playback cache. A published filename always represents one immutable file.
use super::Settings;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static SERIAL: AtomicU64 = AtomicU64::new(0);

fn extension(source: &Path) -> io::Result<String> {
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "svg"
    ) && !super::is_video(source)
    {
        return Err(io::Error::other("Unsupported media type"));
    }
    Ok(ext)
}

// Never expose a partial copy, even if a read, write or flush fails.
fn staged<T>(folder: &Path, write: impl FnOnce(File, &Path) -> io::Result<T>) -> io::Result<T> {
    fs::create_dir_all(folder)?;
    let (path, file) = loop {
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".{}-{serial}.part", std::process::id()));
        match File::create_new(&path) {
            Ok(file) => break (path, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = write(file, &path);
    let _ = fs::remove_file(path);
    result
}

pub(crate) fn import(dir: &Path, source: &Path) -> io::Result<PathBuf> {
    let ext = extension(source)?;
    let mut input = File::open(source)?;
    let before = input.metadata()?;
    if !before.is_file() || before.len() == 0 {
        return Err(io::Error::other("Expected a nonempty media file"));
    }
    let folder = dir.join("Media");
    staged(&folder, |out, temp| {
        let mut hash = Sha256::new();
        let mut out = BufWriter::with_capacity(256 * 1024, out);
        let mut copied = 0;
        let mut emit = |bytes: &[u8]| -> io::Result<()> {
            out.write_all(bytes)?;
            hash.update(bytes);
            copied += bytes.len() as u64;
            Ok(())
        };
        let mut input = BufReader::with_capacity(256 * 1024, &mut input);
        if let Some(plan) = crate::media::mp4::VideoCopy::plan(&ext, &mut input, before.len()) {
            plan.write(&mut input, emit)?;
        } else {
            input.rewind()?;
            loop {
                let buffer = input.fill_buf()?;
                let n = buffer.len();
                if n == 0 {
                    break;
                }
                emit(buffer)?;
                input.consume(n);
            }
            if copied != before.len() {
                return Err(io::Error::other("File changed during import. Try again."));
            }
        }
        let after = input.get_ref().metadata()?;
        if after.len() != before.len() || after.modified()? != before.modified()? {
            return Err(io::Error::other("File changed during import. Try again."));
        }
        let digest = hash.finalize();
        let target = folder.join(format!("{digest:x}.{ext}"));
        if let Ok(mut existing) = File::open(&target)
            && existing.metadata()?.len() == copied
        {
            let mut check = Sha256::new();
            io::copy(&mut existing, &mut check)?;
            if check.finalize() == digest {
                return Ok(target);
            }
        }
        out.flush()?;
        out.get_ref().sync_all()?;
        drop(out);
        fs::rename(temp, &target)?;
        Ok(target)
    })
}

// Previous versions stored absolute source paths. Remember their mapping
// separately so an old settings backup can still open after the source moves.
fn legacy(dir: &Path, original: &str) -> io::Result<String> {
    let source = Path::new(original);
    let ext = extension(source)?;
    let folder = dir.join("Media");
    let links = folder.join("legacy");
    let link = links.join(format!("{:x}", Sha256::digest(original.as_bytes())));
    if let Ok(hash) = fs::read_to_string(&link)
        && hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let target = folder.join(format!("{hash}.{ext}"));
        if target.is_file() {
            return Ok(target.to_string_lossy().into_owned());
        }
    }
    let target = import(dir, source)?;
    staged(&links, |mut file, temp| {
        file.write_all(target.file_stem().unwrap().as_encoded_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, link)
    })?;
    Ok(target.to_string_lossy().into_owned())
}

pub(super) fn protect(dir: &Path, cfg: &mut Settings) -> io::Result<()> {
    let folder = dir.join("Media");
    let mut seen = BTreeMap::new();
    let mut error = None;
    let states =
        std::iter::once(&mut cfg.state).chain(cfg.profiles.iter_mut().map(|p| &mut p.state));
    let scenes = states
        .flat_map(|s| std::iter::once(&mut s.display_composition).chain(&mut s.custom_display))
        .chain(cfg.display_presets.iter_mut().map(|p| &mut p.scene))
        .chain(cfg.widgets.iter_mut().map(|p| &mut p.scene));
    for scene in scenes {
        let files = scene
            .layers
            .iter_mut()
            .flat_map(|l| [&mut l.media_path, &mut l.svg_path]);
        for path in files.chain([&mut scene.background_path]).flatten() {
            let source = Path::new(path);
            if !source.is_absolute() || source.parent() == Some(&folder) {
                continue;
            }
            let stored = seen
                .entry(path.clone())
                .or_insert_with(|| match legacy(dir, path) {
                    Ok(stored) => Some(stored),
                    // Do not break unrelated profiles when an old drive is offline.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                    Err(e) => {
                        error = Some(io::Error::other(format!("Could not import {path}: {e}")));
                        None
                    }
                });
            if let Some(stored) = stored {
                path.clone_from(stored);
            }
        }
    }
    error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Layer, Profile, Scene, load, save};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "silah-library-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn config(file: &Path) -> Settings {
        let mut cfg = Settings::default();
        let scene = Scene {
            layers: vec![Layer {
                kind: 7,
                media_path: Some(file.to_str().unwrap().into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        cfg.state.display_composition = scene.clone();
        cfg.create_preset("Saved".into());
        cfg.profiles.push(Profile {
            state: cfg.state.clone(),
            ..Default::default()
        });
        cfg.state.custom_display = Some(Scene {
            image_zoom: 2.,
            ..scene
        });
        cfg
    }

    #[test]
    fn saved_layout_preset_profile_and_recovery_survive_source_removal() {
        let fixture = Fixture::new();
        let dir = &fixture.0;
        let file = dir.join("Météore.MP4");
        let bytes = vec![97; 810_001];
        fs::write(&file, &bytes).unwrap();
        let cfg = config(&file);
        fs::write(dir.join("rust.json"), serde_json::to_vec(&cfg).unwrap()).unwrap();
        let migrated = load(dir).0;
        save(dir, &migrated).unwrap();
        fs::remove_file(&file).unwrap();
        let saved = load(dir).0;
        for scene in [
            &saved.state.display_composition,
            &saved.profiles[0].state.display_composition,
            &saved.display_presets[0].scene,
            saved.state.custom_display.as_ref().unwrap(),
        ] {
            let path = Path::new(scene.layers[0].path().unwrap());
            assert_eq!(path.parent().unwrap(), dir.join("Media"));
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
        assert_eq!(
            fs::read_dir(dir.join("Media"))
                .unwrap()
                .flatten()
                .filter(|f| f.path().is_file())
                .count(),
            1
        );
        fs::remove_file(dir.join("rust.json")).unwrap();
        assert_eq!(load(dir).0, saved);
    }

    #[test]
    fn imports_are_independent_and_deduplicate_content_not_names() {
        let fixture = Fixture::new();
        let dir = &fixture.0;
        let a = dir.join("clip.gif");
        let b = dir.join("other.GIF");
        fs::write(&a, b"original").unwrap();
        fs::copy(&a, &b).unwrap();
        let first = import(dir, &a).unwrap();
        assert_eq!(first, import(dir, &b).unwrap());
        fs::write(&a, b"modified").unwrap();
        let next = import(dir, &a).unwrap();
        assert_ne!(first, next);
        assert_eq!(fs::read(&first).unwrap(), b"original");
        assert_eq!(fs::read(&next).unwrap(), b"modified");
        fs::write(&first, b"corrupt!").unwrap();
        assert_eq!(import(dir, &b).unwrap(), first);
        assert_eq!(fs::read(first).unwrap(), b"original");
    }

    #[test]
    fn interrupted_import_leaves_no_partial_file_and_failed_save_preserves_settings() {
        let fixture = Fixture::new();
        let dir = &fixture.0;
        let folder = dir.join("Media");
        let attempt: io::Result<()> = staged(&folder, |mut f, _| {
            f.write_all(b"truncated")?;
            Err(io::Error::other("write interrupted"))
        });
        assert!(attempt.is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        let cfg = Settings::default();
        save(dir, &cfg).unwrap();
        let file = dir.join("bad.mp4");
        fs::write(&file, []).unwrap();
        assert!(save(dir, &config(&file)).is_err());
        assert_eq!(load(dir).0, cfg);
    }

    #[test]
    #[ignore = "requires the pinned FFmpeg to verify every compressed video packet"]
    fn video_import_preserves_packets_and_timing() {
        use std::os::windows::process::CommandExt;
        let fixture = Fixture::new();
        let dir = &fixture.0;
        let encoder = crate::media::encoder().unwrap();
        let ffmpeg = || {
            let mut cmd = std::process::Command::new(&encoder);
            cmd.creation_flags(0x08000000)
                .args(["-nostdin", "-v", "error", "-xerror"]);
            cmd
        };
        let packets = |path: &Path, ignore_edits: bool| {
            let mut cmd = ffmpeg();
            // Otherwise FFmpeg normalizes against the earliest stream (often audio).
            cmd.arg("-copyts");
            if ignore_edits {
                cmd.args(["-ignore_editlist", "1"]);
            }
            let output = cmd
                .arg("-i")
                .arg(path)
                .args(["-map", "0:v:0", "-c", "copy", "-f", "framehash", "-"])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(!output.stdout.is_empty());
            output.stdout
        };
        let verify = |file: &Path| {
            let source = fs::read(file).unwrap();
            let saved = import(dir, file).unwrap();
            let bytes = fs::read(&saved).unwrap();
            println!("Video import {} -> {} bytes", source.len(), bytes.len());
            assert!(bytes.len() < source.len());
            assert_eq!(fs::read(file).unwrap(), source);
            assert_eq!(saved, import(dir, file).unwrap());
            assert_eq!(saved, import(dir, &saved).unwrap());
            assert!(!bytes.windows(4).any(|s| s == b"covr" || s == b"soun"));
            for ignore in [false, true] {
                let original = packets(file, ignore);
                let copied = packets(&saved, ignore);
                let a = String::from_utf8(original).unwrap();
                let b = String::from_utf8(copied).unwrap();
                assert_eq!(a.lines().count(), b.lines().count());
                for (left, right) in a.lines().zip(b.lines()) {
                    assert_eq!(
                        left, right,
                        "Video data or timestamps changed (ignore edits {ignore})"
                    );
                }
            }
            let mut frames = 0;
            crate::media::preview_frames(&saved, |_, _| {
                frames += 1;
                frames < 3
            })
            .unwrap();
            assert_eq!(frames, 3);
        };
        if let Some(file) = std::env::var_os("SILAH_TEST_VIDEO") {
            verify(Path::new(&file));
            return;
        }
        for fast_start in [false, true] {
            let file = dir.join(format!("source-{fast_start}.mp4"));
            let mut cmd = ffmpeg();
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x120:r=24:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=duration=1",
                "-f",
                "lavfi",
                "-i",
                "color=red:s=64x64:d=0.04",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:v",
                "-c:v:0",
                "libx264",
                "-c:a",
                "aac",
                "-c:v:1",
                "mjpeg",
                "-disposition:v:1",
                "attached_pic",
            ]);
            if fast_start {
                cmd.args(["-movflags", "+faststart"]);
            }
            assert!(cmd.arg(&file).status().unwrap().success());
            verify(&file);
        }
    }

    #[test]
    #[ignore = "requires the pinned encoder to generate a real MP4 and GIF"]
    fn saved_media_decodes_after_deleting_the_original() {
        use std::os::windows::process::CommandExt;
        for ext in ["mp4", "gif"] {
            let fixture = Fixture::new();
            let dir = &fixture.0;
            let file = dir.join(format!("source.{ext}"));
            assert!(
                std::process::Command::new(crate::media::encoder().unwrap())
                    .creation_flags(0x08000000)
                    .args([
                        "-nostdin",
                        "-loglevel",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=s=160x120:r=12:d=0.3"
                    ])
                    .arg(&file)
                    .status()
                    .unwrap()
                    .success()
            );
            let original = fs::read(&file).unwrap();
            save(dir, &config(&file)).unwrap();
            fs::remove_file(file).unwrap();
            let cfg = load(dir).0;
            let layer = &cfg.profiles[0].state.display_composition.layers[0];
            let saved_path = Path::new(layer.path().unwrap());
            assert_eq!(fs::read(saved_path).unwrap(), original);
            assert!(crate::media::thumbnail(layer).is_ok());
            let mut frames = 0;
            crate::media::preview_frames(saved_path, |_, _| {
                frames += 1;
                frames < 3
            })
            .unwrap();
            assert_eq!(frames, 3);
        }
    }
}
