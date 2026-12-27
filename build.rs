#[cfg(docsrs)]
fn main() {}

#[cfg(not(docsrs))]
fn main() {
    println!("cargo:rerun-if-env-changed=MADAMIRU_VERSION");
    println!("cargo:rerun-if-changed=assets/windows/manifest.xml");

    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set_manifest_file("assets/windows/manifest.xml");
        res.compile().unwrap();
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=madamiru=/EXPORT:RTSSHooksCompatibility,DATA");
    }

    #[cfg(all(feature = "video", windows, target_env = "msvc"))]
    {
        const DELAYLOAD_DLLS: &[&str] = &[
            "gstreamer-1.0-0.dll",
            "gstvideo-1.0-0.dll",
            "gstapp-1.0-0.dll",
            "gobject-2.0-0.dll",
            "glib-2.0-0.dll",
        ];

        println!("cargo:rustc-env=MADAMIRU_DELAYLOAD_DLLS={}", DELAYLOAD_DLLS.join(","));
        println!("cargo:rustc-link-arg-bin=madamiru=delayimp.lib");
        for dll in DELAYLOAD_DLLS {
            println!("cargo:rustc-link-arg-bin=madamiru=/DELAYLOAD:{dll}");
        }
    }

    // https://gitlab.freedesktop.org/gstreamer/gstreamer-rs/-/merge_requests/1516
    #[cfg(all(feature = "video", target_os = "macos"))]
    match system_deps::Config::new().probe() {
        Ok(deps) => {
            let usr = std::path::Path::new("/usr/lib");
            let usr_local = std::path::Path::new("/usr/local/lib");
            for dep in deps.all_link_paths() {
                if dep != &usr && dep != &usr_local {
                    println!("cargo:rustc-link-arg=-Wl,-rpath,{:?}", dep.as_os_str());
                }
            }
        }
        Err(s) => {
            println!("cargo:warning={s}");
            std::process::exit(1);
        }
    }
}
