# Silah

Control the **Lian Li HydroShift II OLED Curved** on Windows 11. Tune your fans and pump, preview lighting, and design what appears on the OLED.

**[Download Silah.exe](https://github.com/oshoubber/Silah/releases/latest/download/Silah.exe)** · [Windows x64 ZIP](https://github.com/oshoubber/Silah/releases/latest/download/Silah-win-x64.zip) · [Checksums](https://github.com/oshoubber/Silah/releases/latest/download/SHA256SUMS.txt)

![Silah dashboard showing simulated CPU, coolant and GPU temperatures, pump speed and the active profile](docs/screenshots/dashboard.png)

## Features

- **Cooling** — Set fixed speeds or draw a curve based on CPU, GPU or coolant temperature.
- **Lighting** — Preview effects and adjust color, brightness, speed and direction per device.
- **Display** — Layer videos, GIFs, artwork and live readings across the front and curved panels.
- **Profiles** — Switch cooling, lighting and display settings together in one click.

| Cooling | Lighting | Display studio |
| :---: | :---: | :---: |
| [![Pump curve based on coolant temperature](docs/screenshots/cooling.png)](docs/screenshots/cooling.png) | [![Rainbow lighting preview](docs/screenshots/lighting.png)](docs/screenshots/lighting.png) | [![OLED layout with temperature overlays](docs/screenshots/display.png)](docs/screenshots/display.png) |

## Design decisions

- **One portable EXE.** Silah runs locally in Rust. Install the optional CPU sensor only if you need it.
- **Separate editor and controller.** Closing the window frees graphics resources while cooling and OLED playback continue in the tray.
- **Cached video.** Silah prepares each loop once, so temperature changes update the overlay without re-encoding the video.

> Hardware control is experimental. Verify fan assignments before enabling control and keep firmware thermal protection enabled.

[Setup and supported hardware](docs/guide.md) · [Build from source](docs/development.md) · [GPL-3.0](LICENSE) · [Third-party notices](third_party/README.md)
