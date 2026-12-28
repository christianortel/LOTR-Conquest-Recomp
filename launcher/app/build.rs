//! Gives the program its icon, its name for Windows (which the firewall's
//! question shows) and its manifest: a resource file for the linker, written
//! here so that no resource compiler is needed.

#[path = "../../crates/recompiler/src/resource.rs"]
mod resource;
use resource::entry;

fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") { return; }
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("launcher.res");
    let mut res = entry(0, 0, &[]);
    icon(&std::fs::read("icon.ico").unwrap(), &mut res);
    res.extend(resource::version("Conquest Launcher"));
    res.extend(entry(24, 1, MANIFEST.as_bytes()));
    std::fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
  <dependency><dependentAssembly><assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/></dependentAssembly></dependency>
</assembly>
"#;

/// Each picture of the file is a resource; the list refers to them by number.
fn icon(ico: &[u8], res: &mut Vec<u8>) {
    let count = ico[4] as usize;
    let mut list = ico[..6].to_vec();
    for n in 0..count {
        let line = &ico[6 + 16 * n..][..16];
        let at = |o: usize| u32::from_le_bytes(line[o..o + 4].try_into().unwrap()) as usize;
        res.extend(entry(3, n as u16 + 1, &ico[at(12)..][..at(8)]));
        list.extend(&line[..12]);
        list.extend((n as u16 + 1).to_le_bytes());
    }
    res.extend(entry(14, 1, &list));
}
