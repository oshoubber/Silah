# Silah for Windows

Silah is a native Rust controller for the Lian Li HydroShift II OLED Curved on Windows. Set fan curves, adjust lighting, switch profiles and compose custom layouts across the front and curved display.

**[Download Silah.exe](https://github.com/oshoubber/Silah/releases/latest/download/Silah.exe)** · [Windows x64 ZIP](https://github.com/oshoubber/Silah/releases/latest/download/Silah-win-x64.zip) · [SHA-256 checksums](https://github.com/oshoubber/Silah/releases/latest/download/SHA256SUMS.txt)

> [!WARNING]
> Hardware control is experimental. Check each assignment and keep thermal protection enabled in firmware. Exit previous copies before running Silah.

The Windows 11 x64 download contains a single **Silah.exe**. Extract it into any folder and run it as a normal user. No installer, .NET runtime, monitoring app, FFmpeg download or internet connection is required to open the app. Hardware access still depends on compatible devices and Windows drivers.

Moving Silah.exe moves the software. Your settings, cached video and media files stay on the original PC. The optional CPU sensor is installed per machine. Keep your previous version until you verify your own cooling, lighting and OLED.

## First run

Open **Silah.exe**. If an older Rust copy is running, choose **Settings → Exit Silah** in that copy first. If the original Windows app owns the hardware, the new panel stays read-only. Exit that copy from the notification area and relaunch the Rust build when you want to switch. Windows needs to allow the app to access the selected devices.

Review the imported settings in Cooling, Lighting and Display, including the sensor assigned to each managed fan. **Take control** saves the settings and enables the selected outputs. Subsequent launches restore the last applied state.

Once Silah has control, selecting a dashboard profile immediately activates its saved cooling, lighting and display settings. Use **Save** in the top toolbar or **Ctrl+S** to update the selected profile and apply your edits. Without a selected profile, Save updates the current settings. To make a separate preset, choose **New profile**, enter a name, then save.

If you switch away from a profile with unfinished edits, the editor keeps that draft for the session. Returning to the profile applies its saved values and brings back the draft for editing. **Revert** discards the current edits. Exiting Silah completely discards unsaved drafts.

Press **F5** to rescan devices. In Cooling, **Rename** lets you edit the name in the device header. Press Enter or click **Done** to finish, or press Escape to cancel.

Silah first looks for its own rust.json and rust.bak files in the current user's LocalAppData Silah folder. It can import settings.json or settings.json.bak from the original app. It never writes those two files. Switching back is possible by choosing **Settings → Exit Silah** and launching the previous executable. If you changed the Windows startup task or L-Connect services, review those settings too.

## Running in the background

After taking control, closing the editor leaves the controller running in the notification area. Hover over the icon to see the running version. Click it to reopen or right-click for **Open Silah** and **Exit Silah**. If Windows cannot add the icon, the editor stays accessible from the taskbar. Use Settings to exit. **Start Silah with Windows** launches this executable in the tray at sign-in using your Windows account. Keep it in a stable folder. If you used the legacy app, remove its separate **Silah Fan Control** task in Task Scheduler before enabling startup.

The same executable runs separate controller, editor and optional NVIDIA temperature processes. Only the editor creates an OpenGL context. The controller and editor communicate through inherited process pipes. The controller keeps the cooling loop and OLED transfers alive when the editor exits. The GPU reader requests temperature only, with a timeout and delayed retry.

The footer shows short confirmations for actions such as saving and changing profiles. It also shows video preparation progress, reconnection attempts and errors. Routine playback stays quiet. Adjust OLED brightness in Display.

The Lagoon background is a live GPU simulation. It animates at the display’s refresh rate, pauses when the editor loses focus or is minimized, and settles after ten seconds without input. Clicks, typing and scrolling resume it. Passive pointer movement and new readings don't restart it. The dashboard still shows fresh readings, and an active lighting preview keeps playing while focused. Silah respects the Windows animation setting. Cooling and OLED playback run independently of the editor.

## CPU temperature

If the dashboard shows a temperature, no setup is needed. If the CPU card shows **Setup needed**, choose **Open sensor settings** and then **Enable CPU temperature**. Review the Windows setup dialog. You can cancel and continue using Silah without a CPU reading.

Setup uses the offline package inside Silah.exe. Windows asks for administrator approval to add the Silah CPU Sensor service and, where needed, the signed PawnIO driver. The setup process runs separately. Silah continues under your normal account. The app, service and embedded MSI are unsigned. Verify the release hash before use.

The optional service starts with Windows and sleeps until Silah needs a reading. It shares one time-stamped temperature through a volatile value in the machine registry. A read older than 1.8 seconds is discarded. The service accepts no hardware commands. It releases the sensor within about 13 seconds of the last request. Uninstall **Silah CPU Sensor** in Windows Settings to remove the service. The shared driver remains installed.

Verify a live temperature on the dashboard before assigning CPU-based fan curves. Check the reading again after a restart. If the service is running but the CPU is unsupported or the driver is unavailable, Silah leaves the reading blank. Motherboard fan control remains a separate optional feature.

## Hardware and limits

- USB support targets HydroShift II OLED, its pump and ring, P28 receivers, the SL-Infinity controller and Strimer Plus. Cooling lists detected outputs. Expand **Ports with no RPM** to inspect a stopped or unoccupied port. Saved assignments for missing devices stay in your profile. The dashboard tracks up to 40 readings per sensor. The visible dashboard requests extra readings between control updates, about every 667 ms at the default two-second control interval. Sensors that update more slowly can repeat values. The live dot draws across a fixed chart. When the dot starts a new sweep, the previous trace clears. Low and high still cover the last 40 readings. The scale expands if a new reading falls outside the chart. Numbers and extrema use the actual readings. Changing tabs or minimizing suspends extra polling.
- Silah CPU Sensor reads the processor directly through the signed PawnIO driver. No other temperature monitor is used. Three consecutive misses request full speed for that managed curve. **Device default** leaves speed control to the device. **Fixed speed** shows the target separately from measured RPM. **Temperature curve** uses the selected sensor and the shared curve. Timing and smoothing settings are under **Advanced cooling**.
- **Settings → Sensors and fans → Advanced cooling → Motherboard fan control** is for fans connected directly to motherboard headers. It defaults to off and shows saved header names only when enabled. USB fan control and CPU temperature curves work independently. The adapter checks the X870E AORUS MASTER board name and the primary IT8689E or IT8696E chip. It requires an enabled header, a valid tachometer and an installed PawnIO driver. It saves the existing mode and duty and attempts restoration on release and normal exit. Other boards and secondary embedded controllers remain unsupported. Never rely on software control as the only protection against a cooling failure.
- Identify runs an eligible output at full speed for five seconds. The pump is excluded. Right-click curve points for numeric editing or removal. Drag the points to adjust them.
- In Display, choose **Add layer** or drop media onto the canvas. Drag rows in Layers to reorder them. Ctrl-click to select multiple layers. Click a grouped item once to select the group, then click the member you want to move. Click the group heading to select the whole group again. Drag on the canvas to move a layer or use the lower-right handle to resize it.
- Scroll over an image or video to zoom around the pointer from 1× to 20×. Drag to pan even at 1×. **Center** keeps the current zoom. **Reset** restores the original framing. The editor keeps a decoded first frame visible while dragging or zooming media, including MP4 and GIF files. Device text uses Windows font rasterization and can differ from the editor preview. **Send to display** saves changes and sends the composition to the OLED. The screen movement controls work while held.
- The real CPU sensor, fan duty, lighting, screen positioning, display transfers and Explorer tray integration require verification on the target machine. The original installation remains available during this preview.

## Media

**Both** spans one continuous crop across Front and Curve. When a placement change would leave the other side without media, Silah uses **Both** and shows **Use Curve only** or **Use Front only** in the Inspector. Choose that link for an intentionally empty side. Other layers keep their stacking order, so an existing overlay can still cover part of the video. To restore a background already confined to one side, select it in Layers and choose **Both**.

Select a video or image, then scroll up over it to zoom in or down to zoom out. Overlapping labels leave that selection in control. Otherwise the wheel targets the top layer under the pointer. It changes a label's font size or resizes a shape around its center. The canvas keeps the page still, including at the zoom limits. A continuous wheel gesture takes a single Undo.

The editor reads video through Windows Media Foundation. Animated GIFs use the Rust image and gif crates. H.264 MP4 is the recommended video input. Other containers and codecs depend on the Windows installation. Use an H.264 MP4 with even dimensions if a file cannot be read. New video preparation on Windows N requires the Media Feature Pack. The app checks for media support on demand.

Silah switches the OLED out of its built-in clock mode before sending a layout. If setup fails, Silah reconnects up to twice and reuses the prepared media. It requires a matching response before sending the layout. If the error persists, the status area shows which step failed and the USB error. Hover over a shortened status message to see the full text.

When you send a new composition, Silah crops, scales and rotates each region and prepares a 60 fps H.264 loop once. A progress percentage appears during preparation. Playback can start while encoding continues if enough video has buffered. Only finished loops enter the cache. Live CPU, GPU, liquid and clock labels update separately, with no new encode for sensor changes. Static artwork can be baked into the video when no live overlay is needed. Live compositions support clips up to 60 seconds. Longer non-live media uses the first 30 seconds.

Silah looks for compatible original v3 and Rust video caches before starting the encoder. New loops are stored under LocalAppData in Silah/rust-cache. Cache files can be removed while the app is closed. Keep the original files in place. The settings store their paths.

## Building and checking

Use x64 Windows, stable Rust for x86_64-pc-windows-msvc, Visual Studio C++ build tools, a Windows SDK with rc.exe and PowerShell 7.4 or later. This repository includes the app icons, notices and signed sensor installer needed for packaging. Fetch the locked crates once if the cache is empty.

```powershell
cargo fetch --locked --target x86_64-pc-windows-msvc
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release
cargo audit --deny unmaintained
.\package.ps1
.\smoke.ps1
.\measure-motion.ps1
```

Exit the running Rust copy from Settings before packaging. The packaging script builds and verifies the optional CPU service, embeds its offline installer and replaces `dist/Silah.exe`. A plain cargo build omits the optional setup. Settings includes the notices and licenses. The transfer ZIP, checksums and setup files stay in the ignored `target/portable` build directory.

For optional independent media checks, use the original pinned FFmpeg executable in the checkout's third_party/FFmpeg directory. Run `cargo test --locked --release -- --include-ignored` and `.\smoke.ps1 -WithMedia`. Only the tests use FFmpeg. The app never looks for an external encoder. The ignored tests include a Windows popup menu check that briefly opens and dismisses native menus. Run these on a test desktop.

Run `Silah.exe --demo` for simulated readings without device access. Use `--read-only` for CPU and GPU monitoring without USB control. Use `--probe` with redirected output to check device IDs and temperature availability. Use `--probe-media first.mp4 second.gif` to test video preparation and caching without sending anything to the OLED. Use `--minimized` for tray startup after applying a configuration. The PowerShell smoke test checks the packaged executable in a separate directory, compares the four window corners, checks for a line above the footer and verifies the bundled installer contents without installing anything. The motion test reports the editor frame interval and process load using simulated readings. It does not measure physical presentation.

## Releases

Push a version bump in Cargo.toml and Cargo.lock to `main`. [Windows release](.github/workflows/release.yml) runs formatting, tests and Clippy. If the package version is newer than the existing version tags, it builds the signed driver bundle into the portable app, checks the ZIP and publishes the executable, ZIP and checksums under `vX.Y.Z`. The app and CPU service are unsigned. You can also run the workflow from the Actions tab. Existing release tags are never overwritten.

## Source map

- main.rs, runtime.rs, platform.rs and platform/tray.rs manage process lifetime, Windows integration, tray and single-instance ownership.
- app.rs, theme.rs, studio.rs and shell.rs implement the interface, editing, DPI handling and native window controls.
- controller.rs, sensors.rs, sensors/board.rs and usb.rs implement polling, sensor isolation, guarded hardware access and device protocols.
- sensor_service.rs is the optional standalone CPU reader. pawn.rs contains the fixed driver entry points. sensor_wire.rs defines sample validation and the service signal.
- model.rs holds the settings schema, migration and cooling policy.
- media.rs and media/ manage caching, Windows codecs, animated GIF input and the two-region compositor. oled.rs streams acknowledged packets and live overlays.
- setup.rs stages the embedded CPU installer only on request and verifies its contents. The diagnostic flag `--check-bundle` exercises staging and cleanup without installing anything.

The vendored AccessKit winit adapter keeps the Windows accessibility backend. The upstream revision and changes are recorded in its README. The notice generator uses locked package metadata and pinned upstream license files. See [third-party notices](THIRD_PARTY.md) for bundled components.

## License

Silah's original source code is licensed under the [GNU General Public License version 3 only](LICENSE). Bundled third-party software, fonts and driver modules retain their own licenses.
