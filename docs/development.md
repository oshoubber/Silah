# Building Silah

## Requirements

Use Windows x64, stable Rust with the `x86_64-pc-windows-msvc` toolchain, Visual Studio C++ Build Tools, a Windows SDK with `rc.exe`, and PowerShell 7.4 or later. Run commands from the repository root.

## Build and run

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo run --locked -- --demo
```

Demo mode uses simulated readings. For an optimized build with the optional CPU sensor installer, close any running copy launched from this checkout and run the packaging script.

```powershell
./scripts/package.ps1
```

The script generates license notices, verifies the signed PawnIO installer, builds the sensor service and embeds its offline MSI. It checks the service tables, embedded payload and ZIP contents before replacing `dist/Silah.exe`. A plain Cargo build omits the installer.

## Verification

Install [cargo-audit](https://github.com/rustsec/rustsec/tree/main/cargo-audit) for the dependency check. The default tests run without claiming a controller.

```powershell
cargo fmt --all -- --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo audit --deny unmaintained
```

After packaging, run these checks on a test desktop.

```powershell
./scripts/smoke.ps1
./scripts/measure-motion.ps1
```

The smoke test checks the packaged app with a fresh profile, inspects window corners and the footer, and verifies the embedded setup without installing it. The motion test measures the editor loop and process load with simulated readings. Physical presentation and control of real devices require separate checks. Review fan assignments, telemetry, display playback, tray exit and settings recovery with firmware protection enabled.

For independent video checks, place the pinned FFmpeg executable in `third_party/FFmpeg/ffmpeg.exe`. The required SHA-256 is in [media-check.ps1](../scripts/media-check.ps1). Run `./scripts/smoke.ps1 -WithMedia` to verify stream decoding, layout and cache reuse. The app itself uses Windows Media Foundation. The full `cargo test --locked --release -- --include-ignored` suite also opens and dismisses native tray menus.

## Releases

Push a version bump in `Cargo.toml` and `Cargo.lock` to `main`. The [Windows workflow](../.github/workflows/release.yml) runs formatting, tests and Clippy. When the version is newer than every existing version tag, it packages the app, creates `vX.Y.Z` and publishes the EXE, ZIP, checksums and signed update metadata. You can also run the workflow manually from GitHub Actions.

Compare the output of `Get-FileHash dist/Silah.exe` and `Get-FileHash target/portable/Silah-win-x64.zip` with `target/portable/SHA256SUMS.txt` from the same build. Separate builds may differ. The app, CPU service and MSI are unsigned.

## Runtime and diagnostics

| Argument | Behavior |
| --- | --- |
| `--demo` | Opens the interface with simulated data and no device access. |
| `--probe-fans` | Prints a fresh primary ITE tachometer sample and exits without applying profiles or changing speeds. |
| `--read-only` | Monitors CPU and GPU temperatures without USB control. |
| `--probe` | Reports device IDs and sensor availability through redirected output. |
| `--probe-media first.mp4 second.gif` | Prepares and caches video without sending it to the OLED. |
| `--check-bundle` | Checks staging and cleanup of the embedded installer without installing it. |
| `--minimized` | Starts in the tray after a configuration has been applied. |

The controller, editor and optional NVIDIA temperature reader run as separate processes. Only the editor creates an OpenGL context. It communicates with the controller through inherited pipes. Closing the editor lets Windows release the graphics context while the controller continues cooling and display transfers.

The dashboard shows the latest 40 readings per sensor. Once a chart fills, older readings scroll left while the newest point stays on the right. While visible, the dashboard requests additional samples between control updates. The foreground editor computes one shared 384 × 248 flow texture per refresh. The animation pauses when the editor loses focus, is minimized or Windows animations are disabled.

The optional sensor service samples CPU temperature every 1.2 seconds in the background. The dashboard and fan control intervals shorter than 1.2 seconds request a 600 ms interval. That request expires automatically. The service publishes CPU temperature and, on separate demand, a timestamped read-only tachometer sample in volatile registry values. Only named motherboard headers with live readings appear in the editor when direct control is off. Silah rejects readings older than 1.8 seconds. The service releases the sensor about 13 seconds after its last request. The optional P28 group uses a separate, expiring request from the installing account for IT8696E channels 1 and 3. The service verifies speed commands by reading the hardware mode and duty back.

## Repository layout

| Path | Contents |
| --- | --- |
| [src/](../src/) | Rust application and service, device protocols, shaders and media pipeline |
| [assets/](../assets/) | Icons, fonts, sensor modules and license notices |
| [scripts/](../scripts/) | Packaging, notice generation, verification and performance checks |
| [third_party/](../third_party/) | Signed driver installer, licenses and [Windows AccessKit adapter](../third_party/accesskit_winit/README.md) |
| [docs/](./) | [User guide](guide.md), development notes and screenshots |

See [signed updates](updates.md) for the one-time release key setup, local checks and recovery behavior.
