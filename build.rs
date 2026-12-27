//! Embeds the Windows manifest: run as administrator (needed for high GPU scheduling priority, the
//! same trick OBS uses so capture doesn't stutter when the game pins the GPU at 100 %) and
//! per-monitor DPI awareness (so the output window covers the monitor pixel-exactly).

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

fn main() {
    // Baked in by CI (src/update.rs): the repo to update from and this build's release tag.
    println!("cargo::rerun-if-env-changed=GP_REPO");
    println!("cargo::rerun-if-env-changed=GP_BUILD");
    // Only when building for Windows with the MSVC toolchain (resource compiler available).
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" && env == "msvc" && std::env::var_os("GP_SKIP_RESOURCES").is_none() {
        let mut res = winresource::WindowsResource::new();
        res.set_manifest(MANIFEST);
        if let Err(e) = res.compile() {
            println!("cargo::warning=manifest not embedded: {e}");
        }
    }
}
