//! Embeds the icon, version information and the application manifest.

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Meniscus" version="{VERSION}"/>
  <msix xmlns="urn:schemas-microsoft-com:msix.v1" publisher="CN=Meniscus" packageName="Meniscus.Desktop" applicationId="App"/>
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
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Loaded with their first use, which many computers never come to.
    for dll in ["wlanapi.dll", "D3DCOMPILER_47.dll", "dxva2.dll"] {
        println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
    }
    println!("cargo:rustc-link-lib=delayimp");
    // Libraries named in the import table come from System32 (0x800), never from the folder of the program.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    println!("cargo:rerun-if-changed=assets/meniscus.ico");
    let mut res = winresource::WindowsResource::new();
    let version = format!("{}.0", env!("CARGO_PKG_VERSION"));
    res.set_manifest(&MANIFEST.replace("{VERSION}", &version));
    res.set("ProductName", "Meniscus");
    res.set("FileDescription", "Meniscus");
    res.set("OriginalFilename", "Meniscus.exe");
    res.set("LegalCopyright", "Copyright (c) 2026 The Meniscus contributors. MIT OR Apache-2.0.");
    if std::path::Path::new("assets/meniscus.ico").exists() {
        res.set_icon_with_id("assets/meniscus.ico", "1");
    }
    if let Err(e) = res.compile() {
        // Without a manifest the program would run, but blurred on scaled displays.
        panic!("the resources could not be compiled: {e}");
    }
}
