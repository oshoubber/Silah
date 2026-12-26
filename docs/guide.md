# Using Silah

[Download for Windows x64](https://github.com/oshoubber/Silah/releases/latest) · [Cooling](#cooling) · [CPU temperature](#cpu-temperature) · [Display studio](#display-studio) · [Profiles](#profiles)

## First run

1. Exit any previous copy of Silah from the tray. If another copy owns the hardware, the new window opens in read-only mode.
2. Put `Silah.exe` in a permanent folder and open it as a normal user. The app and optional CPU sensor installer are unsigned. You can compare `Get-FileHash .\Silah.exe` in PowerShell with the checksums on the release page.
3. Review each output in **Cooling**, its temperature source and the settings in **Lighting** and **Display**. Press **F5** to rescan devices.
4. Choose **Take control** to save the settings and enable the selected outputs. Silah restores them on subsequent launches.

> [!WARNING]
> Hardware support is experimental. Verify the RPM and sensor readings on your own system. Keep thermal protection enabled in firmware.

To explore the interface with simulated readings, run `Silah.exe --demo`.

## Updating Silah

**Upgrading from a version before 0.4.19?** Exit Silah from the tray, replace your EXE with the [latest download](https://github.com/oshoubber/Silah/releases/latest/download/Silah.exe) and reopen it. Your saved profiles stay in your Windows account. Future updates can run inside Silah.

When a new version is available, click the download arrow next to Settings. Silah verifies the download and reopens in place. Finish any sensor setup and save or revert edits in each profile first. The sensor installer runs separately, only when you request it.

Open **Settings → About Silah** to check now or turn off daily checks. If Windows blocks the update, exit Silah and put the EXE in a folder you can write to.

## Supported hardware

| Device | Controls |
| --- | --- |
| Lian Li HydroShift II OLED Curved | Pump speed, coolant temperature, ring lighting, OLED content, brightness and screen position |
| P28 receiver | Fan speed |
| UNI FAN SL-Infinity controller | Fan speed and lighting by port |
| Strimer Plus | Lighting |
| X870E AORUS MASTER | Optional motherboard fan control on supported headers |

## Cooling

The graph shows temperature in °C along the bottom and target speed in percent on the left. Hover over a point or drag it to see both values. The green line marks the current temperature.

Choose an output, then select **Device default**, **Fixed speed** or **Temperature curve**. Click **Apply** in the same panel to try the selected speed immediately. **Save profile** writes the profile for future launches and profile switches. **Revert** undoes an unsaved trial. The button stays gray until the speed settings differ from the current selection. The Fan control switch affects all assigned outputs. The curve is shared. Select the temperature source for each output separately.

- **Shift-click** points to move them together. Raising a point lifts lower points to its right. Lowering it brings down higher points to its left.
- Right-click a point to adjust its temperature or speed, type an exact value or choose **Remove**. **Add point** extends the right end by up to 5°C at the same speed, up to 120°C.
- **Ctrl+Z** undoes one edit, including all points moved during a drag. Use **Apply** to send the edited curve to the hardware.

- **Identify** runs an eligible fan output at full speed for five seconds. This excludes the pump.
- **Rename** edits the name in the device header. Press Enter or click **Done** to finish, or Escape to cancel.
- **Ports with no RPM** includes stopped fans and unoccupied ports. Silah keeps assignments for disconnected devices.
- The pump and radiator fans report separately. A P28 USB receiver reports one speed for its group. For fans wired to the motherboard, Silah also shows live RPM for named X870E AORUS MASTER headers saved in your profile. Each header reports one speed, even with several fans attached.
- **Settings → Sensors and fans → Advanced cooling** controls the update interval, temperature threshold and speed change limit. After three consecutive missing readings, Silah requests full speed for the affected managed curve.

### P28 fans

On the X870E AORUS MASTER with IT8696E, profiles with both supported system fan headers named P28 get one **P28 fans** row. The two readings represent separate tachometer inputs. Silah cannot tell which side of the radiator they run or how many fans share a cable.

Leave **Motherboard** selected to keep the existing settings. Use **Identify** on one header at a time. Select **Both** only if both headers run the intended fans. Choose **Fixed speed** or **Temperature curve**, turn on **Fan control**, and click **Apply**. Check each header’s mode and RPM. Click **Save profile** to restore that choice at sign-in. These two headers use Silah CPU Sensor, so leave the separate advanced motherboard switch off.

The service accepts speeds from 30% to 100% for these two outputs from the installing Windows account. It attempts to restore the original settings on release, shutdown, or after 12 seconds without a fresh request. An older sensor can show RPM without supporting speed changes. Use **Update sensor** in Settings to upgrade.

### Motherboard headers

For RPM readings alone, leave **Motherboard fan control** off. If you have an older sensor, choose **Settings → Sensors and fans → Update sensor**. This preserves the motherboard’s speed settings.

Enable **Motherboard fan control** under **Advanced cooling** only for fans wired directly to the board. This switch defaults to off. Saved header names appear when enabled. USB fan control and CPU temperature curves work independently.

This feature requires administrator access, PawnIO, an enabled header with a tachometer reading and a primary IT8689E or IT8696E chip on the X870E AORUS MASTER. Silah saves the previous mode and duty and attempts to restore them when it releases control or exits normally. Secondary controllers are unsupported.

## CPU temperature

If you already see a CPU temperature, skip setup. Otherwise choose **Open sensor settings → Enable CPU temperature** and review the Windows approval prompt. The offline installer adds the **Silah CPU Sensor** service and the signed PawnIO driver if needed. You can cancel setup and continue without CPU readings.

Check the temperature before selecting a CPU curve and again after restarting Windows. A blank reading can indicate an unsupported processor or missing driver. Removing **Silah CPU Sensor** in Windows Settings leaves the shared driver installed.

## Display studio

- Open **Display presets** on the Dashboard or click the preset name beside Brightness. Click a thumbnail to send that layout to the OLED. The card shows **Loading** during the transfer. The gallery stays open so you can try another preset. Press Esc to close it. In Display, **Create new** starts blank and **Duplicate** copies the current canvas, including edits.
- Click the sliders icon beside Brightness to preview **Vibrance** and **Contrast**. **Blend curve** softens the seam between two media layers, one on Front and one on Curve. Text and readings stay sharp. Click the floppy disk beside the preset name to save these adjustments to that preset. Use **Send to display** to see the result on the OLED.
- Silah remembers your last canvas across restarts. Select the current profile again to restore its saved layout, or use **Save profile** to keep the new layout in that profile.
- Deleting the selected preset restores the last preset you used in this profile that still exists. If none remains in your history, the canvas keeps its layout. Other profiles keep their saved layouts.
- The floppy disk beside the picker saves the current preset. With no preset selected, it lets you name the current canvas. **Save profile** remembers the selected preset, layout, brightness and other settings for this profile. Use **Undo** to recover edits after switching.
- Drop media onto the canvas or choose **Add layer**. Drag layers to move them. Clock, CPU, GPU and liquid temperature boxes fit their readings automatically. Drag anywhere in a box to move it and change its font size in the Inspector. Drag rows in **Layers** to change the stacking order.
- Select a temperature layer and choose **CPU**, **GPU** or **Liquid** under **Temperature sensor** in the Inspector. Changing a copied reading updates its default layer name and preserves custom names.
- Click the **Color** swatch to choose a hue and shade. Use the **Opacity** slider to fade a layer from 100% (opaque) to 0% (transparent).
- Font size uses a 572 × 270 design canvas. Hover over the font size for its OLED equivalent. Resizing the editor changes only the preview scale.
- In **Position**, drag **X** or **Y** for small adjustments or click a coordinate to type it. Shapes and SVGs have a matching **W** and **H** row for width and height.
- Drag the corner of manual text to change the font size. Hold **Shift** while resizing an ellipse or rectangle for a perfect circle or square. Drag a layer or group near the center of another object, either screen or the full canvas to snap to its guides.
- Use **← ↑ ↓ →** to move the selection by one OLED pixel, or hold **Shift** for ten. Each group has a single center for snapping and guides.
- Drop a layer onto a group heading or between its indented rows to join it. Drop it outside the group to detach it. Select the group heading to rename it in the Inspector. Drag the heading to move the whole group.
- For text, clocks and live readings, open **Typeface** to search installed Windows font families. ↑ and ↓ select the font immediately. Click away to keep it or press Escape to restore the original. Reopen the list after installing a font.
- Shift-click a grouped item on the canvas or in Layers to add or remove its entire group from the selection. Ctrl-click toggles individual layers. A plain click selects a group, then another click selects its member. Click a group heading to fold or expand it. Drag it or use the arrow buttons at the bottom of Layers to reorder it.
- **Front** moves the selected media to the flat screen. **Curve** moves it to the curved side. **Both** spans the two screens with one continuous image. Switching placement keeps your zoom and pan. Use **Add layer** to bring in another file.
- Scroll over selected media to zoom from 1× to 20× around the pointer. Drag to pan even at 1×. **Center** preserves zoom and **Reset** restores the original framing. Videos and GIFs loop as you edit. Switching tabs or leaving Silah pauses the preview.
- With no selected media under the pointer, scrolling targets the top layer. It changes the size of manual text or resizes a shape around its center. One continuous scroll gesture takes one **Undo**.
- Choose **Send to display** to send the layout without changing the saved profile. Hold the screen position buttons to move the panel. Text rendering may differ slightly from the preview.

### Rotating presets

Open **Dashboard → Display presets**. Choose **Cycle** for gallery order or **Random** to shuffle without repeating the current preset. Click the name or checkbox below a thumbnail to include or exclude it. All nonempty presets start checked. Click the thumbnail itself to play it immediately, even if it's unchecked.

Automatic switches wait while the gallery is open. Changing the mode or checklist starts a fresh interval and keeps the current preset playing.

Set **Hours** (0–24) and **Minutes** (0–60). For half an hour, enter 0 hours and 30 minutes. A zero interval keeps the previous setting. Playing a preset manually or changing the selection restarts the timer.

Rotation continues in the tray. It pauses when fewer than two nonempty presets are checked, the display is off, or the selected preset has unsaved edits. **Off** hides the checkboxes and remembers your choices.

### Clock and temperature widgets

Choose **Add layer → Widgets → Clocks**, then **Horizontal** or **Vertical**. **Flip** uses split panels, **Halo** tracks the hour and minute with rings, and **Crest** uses an ornamental frame. The Inspector lets you change the layout, 12- or 24-hour format, accent, scale, background and typeface.

Choose **Add layer → Widgets**, pick **Single**, **Pair** or **Trio**, then click a design. **Relic** frames the readings in gold, **Spine** uses a colored rail, **Orbit** shows dials and **Pulse** plots recent temperatures. Pulse builds its history as Silah collects readings.

- In the Inspector, select a reading to change its sensor, color or dial maximum. Use **+ Add**, **Up**, **Down** and **Remove** to arrange up to eight readings in a column, row or grid.
- The **Opacity** slider sits between **Scale** and **Background**. It fades the entire widget. **Background** adjusts only the panel behind the readings or clock.
- Drag the widget to move it. Scroll over it or drag its corner to scale it. **Ungroup into layers** gives each reading its own independently editable widget.
- Select a widget or a group and choose **Save as widget**. Find it under **My widgets** in the gallery. Each copy can be edited independently.

### Video and troubleshooting

H.264 MP4 with even dimensions is the recommended format. Silah uses Windows Media Foundation for video and decodes GIFs in Rust. Other video formats depend on installed codecs. Windows N needs the Media Feature Pack to prepare new video.

Silah prepares a 60 fps loop and can start playback while encoding continues. Layouts with live overlays support clips up to 60 seconds. Other layouts use up to 30 seconds. Temperature and clock readings update independently of the video.

Silah checks the screen’s queue after each video block. If the connection drops, it retries with increasing delays and restarts the saved scene when the display responds. Check `%LOCALAPPDATA%\Silah\oled.log` for the failed step and USB error.

### OLED firmware (experimental)

In **Settings → OLED firmware**, choose **Check firmware ZIP**. Silah verifies the original [Lian Li HydroShift II OLED Curved screen ZIP](https://lian-li.com/l-connect3/l3_update_manually/) and reads the connected screen’s version. Checking alone never starts an installation. This build supports only `2026042202` → `2026091101`. It requires a single responsive screen and will stop if an existing system application needs removal.

**Install firmware…** opens a warning. Choose **Cancel** or press Escape to leave the screen unchanged. Only the red **Install anyway** button pauses playback and starts the update.

This update is highly experimental and could permanently disable the OLED. Keep power and USB connected throughout. Silah waits for the screen to confirm installation, restarts only the OLED, checks the running version against the ZIP, and restores the active display layout and brightness. A display error after version verification does not require another installation.

If the result is uncertain, keep power connected and use **Check firmware ZIP** again to read the version. Avoid repeating the installation. If Windows cannot identify the OLED, see [Lian Li’s troubleshooting guide](https://lian-li.com/faq/hydroshift-ii-oled-curved/).

## Profiles

Selecting a profile immediately applies its saved settings. **Save profile** or **Ctrl+S** updates the selected profile. With no profile selected, Save profile updates the current settings. To create a separate preset, choose **New profile**, enter a name and save.

Switching profiles keeps unfinished edits for the session. Returning to a profile applies its saved settings and reopens its draft in the editor. **Revert** discards the current edits. Exiting Silah completely discards all unsaved drafts.

## Editing controls

- **Ctrl+Z** undoes and **Ctrl+Shift+Z** or **Ctrl+Y** redoes on the current screen. Cooling, Lighting, Display and Settings each keep up to 50 edits while the editor is open. Dashboard has no edit history. Switching profiles or reverting clears the histories. In a text field the shortcuts edit the text.
- A slider thumb follows the pointer directly. For finer adjustments, drag the number beside the slider or click it to type an exact value. Each drag counts as one edit.
- Undo changes the editor. Use **Apply** for speeds or **Send to display** for the OLED. Windows startup, daily update checks and library edits retain their usual immediate behavior. Undo cannot reverse an installation, firmware update or physical screen movement.

## Tray and startup

Closing the editor after taking control leaves Silah running in the tray. Click the tray icon to reopen it or right-click for **Exit Silah**. If Windows cannot add the icon, the editor stays on the taskbar.

**Start Silah with Windows** launches this copy in the tray when you sign in. If you used the legacy app, remove its separate **Silah Fan Control** task in Task Scheduler before enabling startup.

## Files and migration

Silah saves settings in `%LOCALAPPDATA%\Silah\rust.json` and keeps a backup in `rust.bak`. It can import the previous app’s `settings.json` or `settings.json.bak` without changing them.

Silah copies imported videos, GIFs, images and SVGs into `%LOCALAPPDATA%\Silah\Media` without re-encoding them. Identical files of the same type share one copy. For supported single-video MP4, M4V and MOV files, new copies omit audio and embedded cover art. Silah keeps the encoded video and its timing intact. Other files are copied in full. Existing library copies stay unchanged.

Wait for **Copying media…** to finish and save the preset or profile. Keep the original if you want the sound or cover art later. Silah also copies accessible media from older layouts when it opens them. If an old file is missing, restore it or add it again before saving.

Keep the **Media** folder with your settings when backing up Silah. You can clear `%LOCALAPPDATA%\Silah\rust-cache` while the app is closed. Removing a layer leaves the library copy available for other profiles, presets and backups.
