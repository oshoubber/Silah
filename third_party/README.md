# Additional third-party notices

Silah’s original code is distributed under GPL-3.0-only. The components listed below retain their own licenses.

Silah includes DM Sans by the DM Sans Project Authors under the SIL Open Font License 1.1. The full text is in Settings under Font license.

The Rust package inventory and license texts are in Settings under Third-party notices. The native application uses unmodified signed PawnIO modules from the LibreHardwareMonitorLib 0.9.6 resources. The three files are AMDFamily17.bin, IntelMSR.bin and LpcIO.bin. The module source project is [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) under LGPL 2.1. The signed images are also available through the matching [LibreHardwareMonitor source tree](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/3d331e3370efb858411f19511373eff65a218701). LibreHardwareMonitor is licensed under MPL 2.0. The embedded, optional Silah CPU Sensor setup includes the unmodified [signed PawnIO 2.2.0 installer](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) by namazso, SHA-256 1F519A22E47187F70A1379A48CA604981C4FCF694F4E65B734AAA74A9FBA3032. See the [distribution guidance](https://github.com/namazso/PawnIO.Modules/wiki/Using-PawnIO-Modules#licensing-considerations). Setup reuses an existing driver where available. The driver and Silah service are installed only after the user starts setup and authorizes installation.

Video preparation uses Windows Media Foundation and the Rust image and gif crates. Silah does not distribute FFmpeg. Developers can optionally use the original pinned FFmpeg build to generate test inputs and independently decode output.

For device protocol references, see [liquidctl](https://github.com/liquidctl/liquidctl/blob/main/liquidctl/driver/lianli_uni.py) and [FanControl.LianLi](https://github.com/EightB1ts/FanControl.LianLi). No L-Connect binaries, firmware or themes are included.
