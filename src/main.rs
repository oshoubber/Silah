#![windows_subsystem = "windows"]
mod app;
mod controller;
mod glass;
mod hardware;
mod history;
mod ite;
mod media;
mod model;
mod oled;
#[macro_use]
mod pawn;
mod platform;
mod runtime;
mod sensor_wire;
mod sensors;
mod setup;
mod shell;
mod studio;
mod theme;
mod updater;
mod usb;

use eframe::egui;
const ICON: &[u8] = include_bytes!("../assets/SilahIcon.png");
const TITLE: &str = "Silah · HydroShift II OLED";
fn main() -> eframe::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.get(1).is_some_and(|v| v == "--install-update") {
        if let Err(e) = updater::handoff::helper(&args) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return Ok(());
    }
    if args.get(1).is_some_and(|v| v == "--check-bundle") {
        match setup::check() {
            Ok(hash) => println!("{hash}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
        return Ok(());
    }
    if args.get(1).is_some_and(|v| v == "--probe-media") {
        match media::probe(&args[2..]) {
            Ok(path) => println!("{}", path.display()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
        return Ok(());
    }
    if args.get(1).is_some_and(|v| v == "--gpu") {
        sensors::gpu_child();
        return Ok(());
    }
    if args.get(1).is_some_and(|v| v == "--probe-fans") {
        // Only read the fixed sensor sample. No profile, USB or control path.
        for _ in 0..20 {
            if let Some(sample) = sensors::fan_sample() {
                println!("IT{:04X}E RPM {:?}", sample.chip, sample.rpm);
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        if let Some(sample) = ite::Reader::open().and_then(|r| r.sample()) {
            println!("Direct IT{:04X}E RPM {:?}", sample.chip, sample.rpm);
            return Ok(());
        }
        eprintln!("No fresh motherboard RPM sample");
        std::process::exit(1);
    }
    if args.get(1).is_some_and(|v| v == "--probe") {
        let gpu = sensors::Gpu::new();
        let mut cpu = sensors::Temperatures::default();
        // Wake an idle service before the probe's existing GPU warm-up.
        // The first signal alone cannot return a fresh sample.
        let _ = cpu.sample();
        for hid in [false, true] {
            for s in usb::paths(hid) {
                if [usb::UNI, usb::CABLE, usb::COOL, usb::OLED, usb::RECEIVER]
                    .iter()
                    .any(|id| s.contains(id))
                {
                    println!("{}", s.split('#').nth(1).unwrap_or(""))
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1800));
        println!("GPU {:?}, CPU {:?}", gpu.read(), cpu.sample());
        println!("Video backend: Windows Media Foundation");
        return Ok(());
    }
    let demo = args.iter().any(|v| v == "--demo");
    let panel = args.iter().any(|v| v == "--panel");
    if !panel && (!demo || args.iter().any(|v| v == "--tray-test")) {
        let lease = (!demo)
            .then(|| platform::Lease::take(r"Local\Silah.Rust.v1"))
            .flatten();
        if !demo && lease.is_none() {
            platform::activate();
            return Ok(());
        }
        let hw = (!demo && !args.iter().any(|s| s == "--read-only"))
            .then(|| platform::Lease::take(r"Local\Silah.SingleInstance.v1"))
            .flatten();
        if let Err(e) = runtime::host(demo, hw.is_none(), args.iter().any(|v| v == "--minimized")) {
            eprintln!("Silah controller error {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let start = if panel {
        match runtime::begin() {
            Ok(v) => Some(v),
            Err(_) => return Ok(()),
        }
    } else {
        None
    };
    let icon = eframe::icon_data::from_png_bytes(ICON).unwrap();
    let small = args.iter().any(|v| v == "--small");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_icon(icon)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(true)
            .with_inner_size(if small { [990., 660.] } else { [1240., 810.] })
            .with_min_inner_size([980., 650.]),
        run_and_return: true,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Silah",
        options,
        Box::new(move |cc| {
            shell::attach(cc)?;
            let mut panel = app::App::new(demo, start);
            panel.open(cc);
            Ok(Box::new(panel))
        }),
    )?;
    Ok(())
}
