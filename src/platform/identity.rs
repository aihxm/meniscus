//! Package identity without an installer package: a "sparse" package that points at the folder of the
//! program. With it Windows lists Meniscus among the apps in its privacy settings, asks for
//! notification access by itself and delivers the change event for notifications.
//!
//! Windows only registers packages that are signed by somebody this computer trusts, or any package
//! while Developer Mode is on. Meniscus neither brings a certificate nor installs one: that would make
//! every program signed with it trusted. So this works with Developer Mode, which the user switches on in
//! the settings of Windows, and says so otherwise. Everything in Meniscus also works without identity.

use crate::config::settings::data_dir;
use crate::utils::hstr;
use std::path::{Path, PathBuf};
use windows::Foundation::Uri;
use windows::Management::Deployment::{PackageManager, RegisterPackageOptions, RemovalOptions};
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Registry::*;
use windows::core::{PWSTR, w};

/// Must match the `msix` element in the manifest of the program, see `build.rs`.
const NAME: &str = "Meniscus.Desktop";
const PUBLISHER: &str = "CN=Meniscus";

/// Full name of the package this process runs under.
pub fn current() -> Option<String> {
    unsafe {
        let mut b = [0u16; 256];
        let mut n = b.len() as u32;
        let r: WIN32_ERROR = GetCurrentPackageFullName(&mut n, Some(PWSTR(b.as_mut_ptr())));
        (r == ERROR_SUCCESS).then(|| crate::utils::from_wide(&b))
    }
}

pub fn developer_mode() -> bool {
    unsafe {
        let (mut v, mut n) = (0u32, 4);
        let key = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AppModelUnlock");
        let value = w!("AllowDevelopmentWithoutDevLicense");
        let r = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as _),
            Some(&mut n),
        );
        r == ERROR_SUCCESS && v == 1
    }
}

fn folder() -> PathBuf {
    data_dir().join("identity")
}

fn manifest(exe: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:uap3="http://schemas.microsoft.com/appx/manifest/uap/windows10/3"
  xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap uap3 uap10 rescap">
  <Identity Name="{NAME}" Publisher="{PUBLISHER}" Version="{version}.0" ProcessorArchitecture="x64"/>
  <Properties>
    <DisplayName>Meniscus</DisplayName>
    <PublisherDisplayName>Meniscus</PublisherDisplayName>
    <Logo>logo.png</Logo>
    <uap10:AllowExternalContent>true</uap10:AllowExternalContent>
  </Properties>
  <Resources><Resource Language="en-GB"/></Resources>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.22000.0" MaxVersionTested="10.0.26300.0"/>
  </Dependencies>
  <Capabilities>
    <rescap:Capability Name="runFullTrust"/>
    <rescap:Capability Name="unvirtualizedResources"/>
    <uap3:Capability Name="userNotificationListener"/>
  </Capabilities>
  <Applications>
    <Application Id="App" Executable="{exe}" uap10:TrustLevel="mediumIL" uap10:RuntimeBehavior="win32App">
      <uap:VisualElements DisplayName="Meniscus" Description="A liquid glass desktop" BackgroundColor="transparent"
        Square150x150Logo="logo.png" Square44x44Logo="logo.png" AppListEntry="none"/>
    </Application>
  </Applications>
</Package>
"#,
        version = env!("CARGO_PKG_VERSION"),
    )
}

fn address(p: &Path) -> windows::core::Result<Uri> {
    Uri::CreateUri(&hstr(format!("file:///{}", p.to_string_lossy().replace('\\', "/"))))
}

/// Registers the program where it lies. Takes effect with the next start.
pub fn register() -> Result<(), String> {
    if !developer_mode() {
        return Err("Windows registers a program without a trusted certificate only while Developer Mode is on (Settings, System, Advanced).".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (home, file) =
        (exe.parent().ok_or("no folder")?, exe.file_name().unwrap_or_default().to_string_lossy().into_owned());
    let dir = folder();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("AppxManifest.xml"), manifest(&file)).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("logo.png"), include_bytes!("../../assets/meniscus.png")).map_err(|e| e.to_string())?;
    let run = || -> windows::core::Result<()> {
        let o = RegisterPackageOptions::new()?;
        o.SetDeveloperMode(true)?;
        o.SetExternalLocationUri(&address(home)?)?;
        o.SetForceUpdateFromAnyVersion(true)?;
        let r =
            PackageManager::new()?.RegisterPackageByUriAsync(&address(&dir.join("AppxManifest.xml"))?, &o)?.join()?;
        if r.IsRegistered()? { Ok(()) } else { Err(windows::core::Error::from_hresult(r.ExtendedErrorCode()?)) }
    };
    run().map_err(|e| e.message())
}

/// Takes the registration back. Quietly does nothing when there is none.
pub fn unregister() -> Result<(), String> {
    let run = || -> windows::core::Result<()> {
        let m = PackageManager::new()?;
        for p in m.FindPackagesByUserSecurityIdNamePublisher(&hstr(""), &hstr(NAME), &hstr(PUBLISHER))? {
            m.RemovePackageWithOptionsAsync(&p.Id()?.FullName()?, RemovalOptions::None)?.join()?;
        }
        Ok(())
    };
    let done = run().map_err(|e| e.message());
    let _ = std::fs::remove_dir_all(folder());
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_is_well_formed() {
        let d = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
        d.LoadXml(&hstr(manifest("Meniscus.exe"))).unwrap();
        // The program names the same package in its own manifest.
        let build = include_str!("../../build.rs");
        assert!(
            build.contains(&format!("publisher=\"{PUBLISHER}\"")) && build.contains(&format!("packageName=\"{NAME}\""))
        );
    }
}
