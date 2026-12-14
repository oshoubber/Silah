# Verifying Silah on Windows

Use a clean x64 Windows checkout and the [build steps](README.md#building-and-checking). The default tests run in memory without claiming a controller. The two optional video tests use the pinned FFmpeg test executable and Windows Media Foundation. An additional ignored tray test requires an interactive desktop.

## Release checks

- Run formatting, the default tests, Clippy and the RustSec audit against Cargo.lock.
- Run `./package.ps1`. It verifies the bundled driver signature and hash, inspects the MSI without installing it, checks the embedded payload and compares the ZIP entry with the standalone executable.
- Compare `Get-FileHash dist/Silah.exe` and `Get-FileHash target/portable/Silah-win-x64.zip` with the matching build's SHA256SUMS.txt. Separate builds can have different hashes.
- Run `./smoke.ps1` on a test desktop to exercise a clean profile, window edges and startup. Run `./measure-motion.ps1` for simulated frame pacing. Neither check validates physical control.
- On compatible hardware, review saved fan assignments, telemetry, display playback, tray exit and settings recovery. Keep firmware thermal protection active throughout.
