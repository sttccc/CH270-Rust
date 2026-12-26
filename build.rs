use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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

// ICO with a dark, rounded base and three illuminated bars. Draw at build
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
                    [240, 244, 242, 255]
                } else if y < 10.0
                    && ((y >= 6. && (3.0..5.0).contains(&x))
                        || (y >= 3. && (7.0..9.0).contains(&x))
                        || (y >= 5. && (11.0..13.0).contains(&x)))
                {
                    [183, 232, 65, 255]
                } else {
                    [39, 34, 19, 255]
                };
                data.extend(px);
            }
        }
        data.resize(data.len() + mask as usize, 0);
    }
    out.extend(data);
    out
}
