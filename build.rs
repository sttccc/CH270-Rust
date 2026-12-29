use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

#[path = "build/studio.rs"]
mod studio;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    embed_collector();
    println!("cargo:rerun-if-changed=build/studio.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("studio.rgba"), studio::bake()).unwrap();
    compile_shaders();
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("base.ico");
    fs::write(&path, icon()).unwrap();
    winresource::WindowsResource::new()
        .set("ProductName", "CH270 · 数显底座")
        .set("FileDescription", "CH270 DIGITAL 数显底座")
        .set("OriginalFilename", "ch270.exe")
        .set_manifest(r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
          <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
            <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
          </trustInfo>
          <dependency><dependentAssembly>
            <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
          </dependentAssembly></dependency>
        </assembly>"#)
        .set_icon(path.to_str().unwrap())
        .compile()
        .unwrap();
}

// Ship bytecode inside ch270.exe. No shader compiler or loose shader files
// are loaded at runtime, including for elevated logon tasks.
fn compile_shaders() {
    const SOURCE: &str = "src/ui/twin/raster/scene.hlsl";
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
    let kit = env::var_os("WindowsSdkDir")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap()).join("Windows Kits/10")
        });
    let compiler = fs::read_dir(kit.join("bin"))
        .expect("install the Windows 10 or 11 SDK")
        .flatten()
        .map(|entry| entry.path().join("x64/fxc.exe"))
        .filter(|p| p.is_file())
        .max()
        .expect("missing Windows SDK x64/fxc.exe");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (entry, profile) in [
        ("geometry", "vs_5_0"),
        ("screen", "vs_5_0"),
        ("studio", "ps_5_0"),
        ("surface", "ps_5_0"),
        ("resolve", "ps_5_0"),
    ] {
        let result = std::process::Command::new(&compiler)
            .args(["/nologo", "/O3", "/WX", "/T", profile, "/E", entry, "/Fo"])
            .arg(out.join(format!("{entry}.cso")))
            .arg(SOURCE)
            .status()
            .expect("cannot run fxc");
        assert!(result.success(), "shader compilation failed for {entry}");
    }
}

// build.ps1 lists only the compiled collector and pinned dependencies. Never
// sweep an arbitrary staging directory into a public executable.
fn embed_collector() {
    println!("cargo:rerun-if-env-changed=CH270_SENSOR_DIR");
    println!("cargo:rerun-if-env-changed=CH270_SENSOR_HASHES");
    let mut table = String::from("&[\n");
    if let Some(dir) = env::var_os("CH270_SENSOR_DIR") {
        let dir = PathBuf::from(dir);
        let hashes: BTreeMap<String, String> =
            serde_json::from_str(&env::var("CH270_SENSOR_HASHES").unwrap()).unwrap();
        assert!(
            hashes.contains_key("ch270-sensors.exe")
                && hashes.contains_key("LibreHardwareMonitorLib.dll")
        );
        for (name, hash) in hashes {
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
                    && (name.ends_with(".dll") || name == "ch270-sensors.exe")
            );
            assert!(hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
            let src = dir.join(&name);
            println!("cargo:rerun-if-changed={}", src.display());
            writeln!(table, "({name:?}, {hash:?}, include_bytes!({src:?})),").unwrap();
        }
    }
    table.push(']');
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("collector.rs"), table).unwrap();
}

// ICO with a white, rounded base and three turquoise bars. Draw at build
// time so the program and tray do not need vendor resources or loose files.
fn icon() -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0, 3, 0];
    let mut data = Vec::new();
    for n in [16u32, 32, 64] {
        let offset = 54 + data.len() as u32;
        let mask = n.div_ceil(32) * 4 * n;
        let size = 40 + 4 * n * n + mask;
        out.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        out.extend(size.to_le_bytes());
        out.extend(offset.to_le_bytes());
        for field in [40, n, 2 * n, 0x00200001, 0, 0, 0, 0, 0, 0] {
            data.extend(field.to_le_bytes());
        }
        for y in (0..n).rev() {
            for x in 0..n {
                let x = (x as f32 + 0.5) * 16.0 / n as f32;
                let y = (y as f32 + 0.5) * 16.0 / n as f32;
                let edge = |p: f32| ((p - 8.).abs() - 4.).max(0.).powi(2);
                let px = if edge(x) + edge(y) > 16. {
                    [0; 4]
                } else if (11.0..13.0).contains(&y) && (3.0..13.0).contains(&x) {
                    [45, 41, 18, 255]
                } else if y < 10.0
                    && ((y >= 6. && (3.0..5.0).contains(&x))
                        || (y >= 3. && (7.0..9.0).contains(&x))
                        || (y >= 5. && (11.0..13.0).contains(&x)))
                {
                    [167, 201, 0, 255]
                } else {
                    [251, 252, 250, 255]
                };
                data.extend(px);
            }
        }
        data.resize(data.len() + mask as usize, 0);
    }
    out.extend(data);
    out
}
