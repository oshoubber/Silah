# Silah

Control the **Lian Li HydroShift II OLED Curved** on Windows 11. Tune your fans and pump, preview lighting, and design what appears on the OLED.

**[Download Silah.exe](https://github.com/oshoubber/Silah/releases/latest/download/Silah.exe)** · [Windows x64 ZIP](https://github.com/oshoubber/Silah/releases/latest/download/Silah-win-x64.zip) · [Checksums](https://github.com/oshoubber/Silah/releases/latest/download/SHA256SUMS.txt)

![Silah dashboard showing simulated CPU, coolant and GPU temperatures, pump speed and the active profile](docs/screenshots/dashboard.png)

## Features

- **Cooling** — Set fixed speeds or draw a curve based on CPU, GPU or coolant temperature.
- **Lighting** — Preview effects and adjust color, brightness, speed and direction per device.
- **Display** — Preview videos and GIFs as you arrange artwork and live readings. Create, duplicate and save display presets, then choose one per profile.
- **Profiles** — Switch cooling, lighting and display settings together in one click.
- **Updates** — Click the arrow beside Settings to download a verified release and restart.

| Cooling | Lighting | Display studio |
| :---: | :---: | :---: |
| [![Pump curve based on coolant temperature](docs/screenshots/cooling.png)](docs/screenshots/cooling.png) | [![Rainbow lighting preview](docs/screenshots/lighting.png)](docs/screenshots/lighting.png) | [![OLED layout with temperature overlays](docs/screenshots/display.png)](docs/screenshots/display.png) |

## Limitations

**Motherboard-connected P28 fans** currently work only on the **Gigabyte X870E AORUS MASTER** (IT8696E). Silah’s [P28 fan controls](docs/guide.md#p28-fans) are hardcoded to `SYS_FAN1` and `SYS_FAN3`. Use **Identify** to check which fans each header controls. P28 USB receivers work independently.

## Performance by design

| Windows x64 | EXE | ZIP | Tray RAM | Tray CPU |
| --- | ---: | ---: | ---: | ---: |
| [v0.4.11](https://github.com/oshoubber/Silah/releases/tag/v0.4.11) | 12.6 MiB | 6.9 MiB | 26.4 MiB | 0.03% |

With the editor closed, we measured the controller, GPU reader and optional CPU sensor together for 55 seconds on one PC with 16 logical processors. The table shows their average private working set and share of system CPU capacity. Usage can rise while editing or encoding video.

- **Small download.** Silah ships as one native Rust executable and uses Windows’ built-in video codecs.
- **Lower memory use.** Closing the editor releases its graphics resources. The tray controller keeps cooling and OLED playback running.
- **Less idle work.** Extra sensor polling stops when the dashboard is hidden. The animated background pauses when the editor loses focus or is minimized.
- **Efficient playback.** Silah streams cached video in small blocks and updates live readings without re-encoding the loop.

> Hardware control is experimental. Verify fan assignments before enabling control and keep firmware thermal protection enabled.

[Setup and supported hardware](docs/guide.md) · [Build from source](docs/development.md) · [GPL-3.0](LICENSE) · [Third-party notices](third_party/README.md)
