//! The setup exe's icon, version and manifest.
use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    #[cfg(windows)]
    {
        let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("cargo names the crate"))
            .join("../../assets/windows/ytdlpd.ico");
        println!("cargo:rerun-if-changed={}", icon.display());
        // without asInvoker Windows takes a program named "setup" for one that needs an
        // administrator
        winresource::WindowsResource::new()
            .set_icon(icon.to_str().expect("a utf-8 path"))
            .set("ProductName", "ytdlpd")
            .set("FileDescription", "ytdlpd Setup")
            .set_manifest(MANIFEST)
            .compile_for("ytdlpd-setup")
            .expect("cannot embed the Windows resources");
        // imports are resolved before main: without this a planted DLL beside the download loads
        println!("cargo:rustc-link-arg-bin=ytdlpd-setup=/DEPENDENTLOADFLAG:0x800");
    }
}

#[cfg(windows)]
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;
