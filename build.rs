use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/Silah.ico");
    let icon = std::fs::canonicalize("assets/Silah.ico").unwrap();

    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    // Keep the main UI usable on Windows editions without Media Foundation.
    // Load both system DLLs explicitly before entering the video path.
    println!("cargo:rustc-link-lib=delayimp");
    for dll in ["mfplat.dll", "mfreadwrite.dll"] {
        println!("cargo:rustc-link-arg-bin=Silah=/DELAYLOAD:{dll}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // package.ps1 first builds the small service on its own, then embeds
    // its complete offline MSI into the UI. Plain cargo builds stay usable.
    println!("cargo:rerun-if-env-changed=SILAH_SENSOR_MSI");
    let setup = out.join("sensor.msi");
    if let Some(path) = env::var_os("SILAH_SENSOR_MSI") {
        let path = PathBuf::from(path);
        println!("cargo:rerun-if-changed={}", path.display());
        fs::copy(path, setup).expect("Missing offline sensor installer");
    } else {
        fs::write(setup, []).unwrap();
    }
    let source = out.join("silah.rc");
    let version = env!("CARGO_PKG_VERSION");
    let numeric = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
    );
    fs::write(
        &source,
        format!(
            r#"1 ICON "{}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "Silah"
            VALUE "FileVersion", "{version}"
            VALUE "OriginalFilename", "Silah.exe"
            VALUE "ProductName", "Silah"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#,
            icon.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .replace('\\', "/")
        ),
    )
    .unwrap();
    let kits = PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap()).join("Windows Kits/10/bin");
    let mut candidates: Vec<_> = fs::read_dir(kits)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    let rc = candidates.pop().unwrap_or_else(|| "rc.exe".into());
    let service = out.join("sensor.rc");
    let template = fs::read_to_string(&source).unwrap();
    let info = template.split_once("1 VERSIONINFO").unwrap().1;
    fs::write(
        &service,
        format!(
            "1 VERSIONINFO{}",
            info.replace("Silah.exe", "SilahCpuSensor.exe")
                .replace("\"Silah\"", "\"Silah CPU Sensor\"")
        ),
    )
    .unwrap();
    for (name, source) in [("Silah", source), ("SilahCpuSensor", service)] {
        let res = source.with_extension("res");
        assert!(
            Command::new(&rc)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res)
                .arg(source)
                .status()
                .expect("Windows SDK resource compiler is required to embed Silah's icon")
                .success()
        );
        println!("cargo:rustc-link-arg-bin={name}={}", res.display());
    }
}
