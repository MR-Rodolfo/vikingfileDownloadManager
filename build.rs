// Genera el icono (.ico) por código y lo incrusta en el .exe junto con la
// información de versión. Así el repositorio no necesita archivos binarios.
#[path = "src/iconart.rs"]
mod iconart;

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/iconart.rs");

    if env::var("CARGO_CFG_TARGET_OS").map(|v| v == "windows").unwrap_or(false) {
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        let ico = out.join("icon.ico");
        fs::write(&ico, iconart::make_ico(&[16, 24, 32, 48, 64, 128])).unwrap();

        let rc = r#"1 ICON "@ICO@"
1 VERSIONINFO
FILEVERSION 0,1,0,0
PRODUCTVERSION 0,1,0,0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "ProductName", "Viking Download Manager"
      VALUE "FileDescription", "Viking Download Manager"
      VALUE "CompanyName", "xyvenqorix"
      VALUE "LegalCopyright", "(c) 2026 xyvenqorix - MIT License"
      VALUE "FileVersion", "0.1.0"
      VALUE "ProductVersion", "0.1.0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
        .replace("@ICO@", &ico.display().to_string().replace('\\', "/"));

        let rc_path = out.join("app.rc");
        fs::write(&rc_path, rc).unwrap();
        let _ = embed_resource::compile(&rc_path, embed_resource::NONE);
    }
}
