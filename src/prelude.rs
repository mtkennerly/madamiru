use std::{path::PathBuf, sync::Mutex};

use std::sync::LazyLock;

use crate::path::CommonPath;
pub use crate::path::StrictPath;

pub static VERSION: LazyLock<&'static str> =
    LazyLock::new(|| option_env!("MADAMIRU_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")));
pub static USER_AGENT: LazyLock<String> = LazyLock::new(|| format!("madamiru/{}", *VERSION));
pub static CANONICAL_VERSION: LazyLock<(u32, u32, u32)> = LazyLock::new(|| {
    let version_parts: Vec<u32> = env!("CARGO_PKG_VERSION")
        .split('.')
        .map(|x| x.parse().unwrap_or(0))
        .collect();
    if version_parts.len() != 3 {
        (0, 0, 0)
    } else {
        (version_parts[0], version_parts[1], version_parts[2])
    }
});

pub type AnyError = Box<dyn std::error::Error>;

pub const APP_DIR_NAME: &str = "com.mtkennerly.madamiru";
#[allow(unused)]
pub const LINUX_APP_ID: &str = "com.mtkennerly.madamiru";
const PORTABLE_FLAG_FILE_NAME: &str = "madamiru.portable";

pub static STEAM_DECK: LazyLock<bool> =
    LazyLock::new(|| cfg!(target_os = "linux") && StrictPath::new("/home/deck".to_string()).exists());

pub static CONFIG_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

#[allow(unused)]
pub const ENV_DEBUG: &str = "MADAMIRU_DEBUG";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    ConfigInvalid { why: String },
    NoMediaFound,
    PlaylistInvalid { why: String },
    UnableToOpenPath(StrictPath),
    UnableToOpenUrl(String),
    UnableToSavePlaylist { why: String },
    VideosDisabled,
}

fn macos_app_bundle_parent(exe_dir: &StrictPath) -> Option<StrictPath> {
    let rendered = exe_dir.render().to_ascii_lowercase();
    let prefix = rendered.strip_suffix(".app/contents/macos")?;
    if prefix.is_empty() || prefix.ends_with('/') {
        return None;
    }

    exe_dir.parent()?.parent()?.parent()
}

fn portable_app_dir_direct(exe: &StrictPath, check_macos_bundle: bool) -> Option<StrictPath> {
    let exe_dir = exe.parent()?;
    if exe_dir.joined(PORTABLE_FLAG_FILE_NAME).exists() {
        return Some(exe_dir);
    }

    if check_macos_bundle
        && let Some(bundle_parent) = macos_app_bundle_parent(&exe_dir)
        && bundle_parent.joined(PORTABLE_FLAG_FILE_NAME).exists()
    {
        return Some(bundle_parent);
    }

    None
}

fn portable_app_dir(exe: &StrictPath, check_macos_bundle: bool) -> Option<StrictPath> {
    if let Some(dir) = portable_app_dir_direct(exe, check_macos_bundle) {
        return Some(dir);
    }

    let resolved = StrictPath::new(exe.interpret().ok()?);
    if resolved == *exe {
        return None;
    }

    portable_app_dir_direct(&resolved, check_macos_bundle)
}

fn resolve_config_dir(dir: &std::path::Path) -> StrictPath {
    if dir.is_absolute() {
        StrictPath::from(dir)
    } else {
        StrictPath::relative(
            dir.to_string_lossy().into_owned(),
            StrictPath::cwd().ok().map(|x| x.render()),
        )
    }
}

pub fn app_dir() -> StrictPath {
    if let Some(dir) = CONFIG_DIR.lock().unwrap().as_ref() {
        return resolve_config_dir(dir);
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = portable_app_dir(&StrictPath::from(exe), cfg!(target_os = "macos"))
    {
        return dir;
    }

    if let Some(config) = CommonPath::Config.get() {
        StrictPath::new(format!("{config}/{APP_DIR_NAME}"))
    } else {
        StrictPath::relative(APP_DIR_NAME.to_string(), StrictPath::cwd().ok().map(|x| x.render()))
    }
}

pub fn timestamp_mmss(seconds: u64) -> String {
    let minutes = seconds / 60;
    let seconds = seconds % 60;

    format!("{minutes:02}:{seconds:02}")
}

pub fn timestamp_hhmmss(mut seconds: u64) -> String {
    let hours = seconds / (60 * 60);
    seconds %= 60 * 60;

    let minutes = seconds / 60;
    seconds %= 60;

    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

pub fn default_true() -> bool {
    true
}

pub fn is_true(value: &bool) -> bool {
    *value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Same,
    Different,
}

#[cfg(feature = "video")]
static VIDEO_AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

#[cfg(any(all(feature = "video", windows, target_env = "msvc"), test))]
mod gstreamer_fallback {
    use std::{
        ffi::{OsStr, OsString},
        path::{Path, PathBuf},
    };

    #[cfg(all(feature = "video", windows, target_env = "msvc", target_arch = "x86"))]
    pub const ROOT_ENV_VARS: &[&str] = &["GSTREAMER_1_0_ROOT_MSVC_X86", "GSTREAMER_1_0_ROOT_X86"];
    #[cfg(all(feature = "video", windows, target_env = "msvc", target_arch = "aarch64"))]
    pub const ROOT_ENV_VARS: &[&str] = &["GSTREAMER_1_0_ROOT_MSVC_ARM64", "GSTREAMER_1_0_ROOT_ARM64"];
    #[cfg(all(
        feature = "video",
        windows,
        target_env = "msvc",
        not(any(target_arch = "x86", target_arch = "aarch64"))
    ))]
    pub const ROOT_ENV_VARS: &[&str] = &["GSTREAMER_1_0_ROOT_MSVC_X86_64", "GSTREAMER_1_0_ROOT_X86_64"];

    #[cfg(all(feature = "video", windows, target_env = "msvc", target_arch = "x86"))]
    pub const MSVC_ARCH_SUBDIR: &str = "msvc_x86";
    #[cfg(all(feature = "video", windows, target_env = "msvc", target_arch = "aarch64"))]
    pub const MSVC_ARCH_SUBDIR: &str = "msvc_arm64";
    #[cfg(all(
        feature = "video",
        windows,
        target_env = "msvc",
        not(any(target_arch = "x86", target_arch = "aarch64"))
    ))]
    pub const MSVC_ARCH_SUBDIR: &str = "msvc_x86_64";

    fn normalize_dir_key(path: &Path) -> String {
        path.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_ascii_lowercase()
    }

    fn push_unique_absolute(out: &mut Vec<PathBuf>, seen: &mut Vec<String>, candidate: PathBuf) {
        if !candidate.is_absolute() {
            return;
        }
        let key = normalize_dir_key(&candidate);
        if key.is_empty() || seen.contains(&key) {
            return;
        }
        seen.push(key);
        out.push(candidate);
    }

    /// Collect candidate GStreamer `bin` directories in priority order:
    /// 1. Architecture-matched `GSTREAMER_1_0_ROOT_*` environment variables
    /// 2. Per-user Inno Setup default (`%LOCALAPPDATA%\Programs\gstreamer`)
    /// 3. System-wide Inno Setup default (`%ProgramFiles%\gstreamer`)
    ///
    /// Legacy root paths like `C:\gstreamer` are intentionally excluded unless referenced by
    /// `GSTREAMER_1_0_ROOT_*`, since standard users can create top-level directories under `C:\`.
    pub fn collect_candidate_bin_dirs(
        root_env_values: &[Option<OsString>],
        local_app_data: Option<&OsStr>,
        program_files: Option<&OsStr>,
        arch_subdir: &str,
    ) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut seen = Vec::new();

        for value in root_env_values.iter().flatten() {
            let trimmed = value.to_string_lossy().trim().trim_matches('"').trim().to_owned();
            if trimmed.is_empty() {
                continue;
            }
            push_unique_absolute(&mut out, &mut seen, PathBuf::from(trimmed).join("bin"));
        }

        if let Some(base) = local_app_data.filter(|x| !x.is_empty()) {
            let root = PathBuf::from(base).join("Programs").join("gstreamer");
            push_unique_absolute(&mut out, &mut seen, root.join("1.0").join(arch_subdir).join("bin"));
            push_unique_absolute(&mut out, &mut seen, root.join("bin"));
        }

        if let Some(base) = program_files.filter(|x| !x.is_empty()) {
            let root = PathBuf::from(base).join("gstreamer");
            push_unique_absolute(&mut out, &mut seen, root.join("1.0").join(arch_subdir).join("bin"));
            push_unique_absolute(&mut out, &mut seen, root.join("bin"));
        }

        out
    }

    pub fn has_required_dlls(dir: &Path, dlls: &[&str]) -> bool {
        dlls.iter().all(|dll| dir.join(dll).is_file())
    }

    pub fn path_contains_dir(path_env: Option<&OsStr>, dir: &Path) -> bool {
        let Some(path_env) = path_env else {
            return false;
        };
        let target = normalize_dir_key(dir);
        path_env
            .to_string_lossy()
            .split(';')
            .map(|entry| entry.trim().trim_matches('"'))
            .filter(|entry| !entry.is_empty())
            .any(|entry| normalize_dir_key(Path::new(entry)) == target)
    }

    pub fn append_to_windows_path(existing: Option<&OsStr>, dir: &Path) -> Option<OsString> {
        if dir.as_os_str().to_string_lossy().contains(';') {
            return None;
        }

        let Some(existing) = existing.filter(|x| !x.is_empty()) else {
            return Some(dir.as_os_str().to_os_string());
        };

        let mut updated = existing.to_os_string();
        if !existing.to_string_lossy().ends_with(';') {
            updated.push(";");
        }
        updated.push(dir.as_os_str());
        Some(updated)
    }
}

#[cfg(all(feature = "video", windows, target_env = "msvc"))]
fn try_load_gstreamer_dlls() -> Result<(), (&'static str, windows::core::Error)> {
    use windows::{
        Win32::{Foundation::FreeLibrary, System::LibraryLoader::LoadLibraryW},
        core::HSTRING,
    };

    for dll in env!("MADAMIRU_DELAYLOAD_DLLS").split(',') {
        let wide = HSTRING::from(dll);
        match unsafe { LoadLibraryW(&wide) } {
            Ok(handle) => {
                let _ = unsafe { FreeLibrary(handle) };
            }
            Err(e) => return Err((dll, e)),
        }
    }
    Ok(())
}

#[cfg(all(feature = "video", windows, target_env = "msvc"))]
fn restore_path(original: Option<&std::ffi::OsStr>) {
    // SAFETY: `prepare_gstreamer` runs on the main thread before any background threads are spawned.
    unsafe {
        match original {
            Some(value) => std::env::set_var("PATH", value),
            None => std::env::remove_var("PATH"),
        }
    }
}

/// Probe for GStreamer DLLs and, on Windows, fall back to trusted GStreamer install directories
/// if they are not already on `PATH`.
///
/// Must be called on the main thread before any background threads are spawned, because it may
/// append a fallback directory to the process `PATH` environment variable. Returns log messages
/// to emit once logging is initialized.
pub fn prepare_gstreamer() -> Vec<(log::Level, String)> {
    #[cfg(all(feature = "video", windows, target_env = "msvc"))]
    {
        let mut logs = Vec::new();
        VIDEO_AVAILABLE.get_or_init(|| {
            let (initial_dll, initial_err) = match try_load_gstreamer_dlls() {
                Ok(()) => return true,
                Err(err) => err,
            };

            let dlls: Vec<&str> = env!("MADAMIRU_DELAYLOAD_DLLS").split(',').collect();
            let root_env_values: Vec<Option<std::ffi::OsString>> =
                gstreamer_fallback::ROOT_ENV_VARS.iter().map(std::env::var_os).collect();
            let local_app_data = std::env::var_os("LOCALAPPDATA");
            let program_files = std::env::var_os("ProgramFiles");
            let candidates = gstreamer_fallback::collect_candidate_bin_dirs(
                &root_env_values,
                local_app_data.as_deref(),
                program_files.as_deref(),
                gstreamer_fallback::MSVC_ARCH_SUBDIR,
            );

            let original_path = std::env::var_os("PATH");
            for dir in candidates {
                if gstreamer_fallback::path_contains_dir(original_path.as_deref(), &dir) {
                    continue;
                }
                if !gstreamer_fallback::has_required_dlls(&dir, &dlls) {
                    continue;
                }
                let Some(updated_path) = gstreamer_fallback::append_to_windows_path(original_path.as_deref(), &dir)
                else {
                    continue;
                };

                // SAFETY: `prepare_gstreamer` runs on the main thread before any background threads are spawned.
                unsafe {
                    std::env::set_var("PATH", &updated_path);
                }

                match try_load_gstreamer_dlls() {
                    Ok(()) => {
                        logs.push((
                            log::Level::Info,
                            format!("Found GStreamer outside PATH: {}", dir.display()),
                        ));
                        return true;
                    }
                    Err((dll, e)) => {
                        logs.push((
                            log::Level::Warn,
                            format!(
                                "GStreamer fallback directory '{}' failed to load {dll}: {e}",
                                dir.display()
                            ),
                        ));
                        restore_path(original_path.as_deref());
                    }
                }
            }

            logs.push((
                log::Level::Warn,
                format!("GStreamer unavailable (failed to load {initial_dll}): {initial_err}"),
            ));
            false
        });
        logs
    }

    #[cfg(not(all(feature = "video", windows, target_env = "msvc")))]
    {
        Vec::new()
    }
}

#[cfg(feature = "video")]
pub fn video_available() -> bool {
    *VIDEO_AVAILABLE.get_or_init(|| {
        #[cfg(all(windows, target_env = "msvc"))]
        {
            match try_load_gstreamer_dlls() {
                Ok(()) => true,
                Err((dll, e)) => {
                    log::warn!("GStreamer unavailable (failed to load {dll}): {e}");
                    false
                }
            }
        }

        #[cfg(not(all(windows, target_env = "msvc")))]
        {
            true
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    use test_case::test_case;

    #[test_case(0, "00:00")]
    #[test_case(9, "00:09")]
    #[test_case(10, "00:10")]
    #[test_case(60, "01:00")]
    #[test_case(60 * 60 + 1, "60:01")]
    pub fn can_format_timestamp_mmss(seconds: u64, formatted: &str) {
        assert_eq!(formatted, timestamp_mmss(seconds));
    }

    #[test_case(0, "00:00:00")]
    #[test_case(9, "00:00:09")]
    #[test_case(10, "00:00:10")]
    #[test_case(60, "00:01:00")]
    #[test_case(60 * 60, "01:00:00")]
    #[test_case(60 * 60 + 1, "01:00:01")]
    #[test_case(60 * 60 * 2 - 1, "01:59:59")]
    pub fn can_format_timestamp_hhmmss(seconds: u64, formatted: &str) {
        assert_eq!(formatted, timestamp_hhmmss(seconds));
    }

    fn temp_root() -> (tempfile::TempDir, StrictPath) {
        let tmp = tempfile::tempdir().unwrap();
        let root = StrictPath::new(StrictPath::from(tmp.path()).render());
        (tmp, root)
    }

    #[test]
    fn portable_app_dir_detects_flag_next_to_exe() {
        let (_tmp, root) = temp_root();
        let exe = root.joined("madamiru");
        root.joined(PORTABLE_FLAG_FILE_NAME).write_with_content("").unwrap();

        assert_eq!(portable_app_dir(&exe, false), Some(root));
    }

    #[test]
    fn portable_app_dir_detects_flag_next_to_macos_app_bundle() {
        let (_tmp, root) = temp_root();
        let macos_dir = root.joined("Madamiru.app/Contents/MacOS");
        macos_dir.create_dirs().unwrap();
        let exe = macos_dir.joined("Madamiru");
        root.joined(PORTABLE_FLAG_FILE_NAME).write_with_content("").unwrap();

        assert_eq!(portable_app_dir(&exe, true), Some(root));
        assert_eq!(portable_app_dir(&exe, false), None);
    }

    #[test]
    fn portable_app_dir_prefers_exe_dir_over_macos_bundle_parent() {
        let (_tmp, root) = temp_root();
        let macos_dir = root.joined("Madamiru.app/Contents/MacOS");
        macos_dir.create_dirs().unwrap();
        let exe = macos_dir.joined("Madamiru");
        root.joined(PORTABLE_FLAG_FILE_NAME).write_with_content("").unwrap();
        macos_dir
            .joined(PORTABLE_FLAG_FILE_NAME)
            .write_with_content("")
            .unwrap();

        assert_eq!(portable_app_dir(&exe, true), Some(macos_dir));
    }

    #[test]
    fn portable_app_dir_ignores_non_bundle_ancestors() {
        let (_tmp, root) = temp_root();
        let nested_dir = root.joined("not-a-bundle/Contents/MacOS");
        nested_dir.create_dirs().unwrap();
        let exe = nested_dir.joined("Madamiru");
        root.joined(PORTABLE_FLAG_FILE_NAME).write_with_content("").unwrap();

        assert_eq!(portable_app_dir(&exe, true), None);
    }

    #[cfg(unix)]
    #[test]
    fn portable_app_dir_follows_symlink_to_macos_app_bundle() {
        let (_tmp, root) = temp_root();
        let portable_root = root.joined("portable");
        let macos_dir = portable_root.joined("Madamiru.app/Contents/MacOS");
        macos_dir.create_dirs().unwrap();
        let real_exe = macos_dir.joined("Madamiru");
        real_exe.write_with_content("").unwrap();
        portable_root
            .joined(PORTABLE_FLAG_FILE_NAME)
            .write_with_content("")
            .unwrap();

        let bin_dir = root.joined("bin");
        bin_dir.create_dirs().unwrap();
        let link_exe = bin_dir.joined("madamiru");
        std::os::unix::fs::symlink(real_exe.as_std_path_buf().unwrap(), link_exe.as_std_path_buf().unwrap()).unwrap();

        let expected = StrictPath::new(portable_root.interpret().unwrap());
        assert_eq!(portable_app_dir(&link_exe, true), Some(expected));
        assert_eq!(portable_app_dir(&link_exe, false), None);

        // A portable flag next to the symlink itself takes precedence over the target.
        bin_dir.joined(PORTABLE_FLAG_FILE_NAME).write_with_content("").unwrap();
        assert_eq!(portable_app_dir(&link_exe, true), Some(bin_dir));
    }

    #[test]
    fn macos_app_bundle_parent_handles_case_insensitivity_and_nameless_bundle() {
        let (_tmp, root) = temp_root();
        let mixed_case = root.joined("Madamiru.APP/contents/MacOS");
        assert_eq!(macos_app_bundle_parent(&mixed_case), Some(root.clone()));

        let nameless = root.joined(".app/Contents/MacOS");
        assert_eq!(macos_app_bundle_parent(&nameless), None);
    }

    #[test]
    fn resolve_config_dir_handles_relative_paths() {
        let resolved = resolve_config_dir(std::path::Path::new("./my-config"));
        let expected = StrictPath::cwd().unwrap().joined("my-config");
        assert_eq!(expected.interpret(), resolved.interpret());
    }

    #[test]
    fn gstreamer_fallback_collects_candidates_in_priority_order_and_deduplicates() {
        use std::ffi::OsString;

        let tmp = tempfile::tempdir().unwrap();
        let env_root = tmp.path().join("custom-gst");
        let local_app_data = tmp.path().join("LocalAppData");
        let program_files = tmp.path().join("ProgramFiles");

        // Second env var points to the same dir as the per-user fallback with a trailing separator.
        let duplicate_env_root = format!(
            "{}{}",
            local_app_data.join("Programs").join("gstreamer").display(),
            std::path::MAIN_SEPARATOR
        );

        let quoted_env_root = format!(" \"{}\" ", env_root.display());

        let candidates = gstreamer_fallback::collect_candidate_bin_dirs(
            &[
                Some(OsString::from("   ")),
                Some(OsString::from("\"\"")),
                Some(OsString::from("relative/gstreamer")),
                Some(OsString::from(quoted_env_root)),
                Some(OsString::from(duplicate_env_root)),
                None,
            ],
            Some(local_app_data.as_os_str()),
            Some(program_files.as_os_str()),
            "msvc_x86_64",
        );

        assert_eq!(
            candidates,
            vec![
                env_root.join("bin"),
                local_app_data.join("Programs").join("gstreamer").join("bin"),
                local_app_data
                    .join("Programs")
                    .join("gstreamer")
                    .join("1.0")
                    .join("msvc_x86_64")
                    .join("bin"),
                program_files
                    .join("gstreamer")
                    .join("1.0")
                    .join("msvc_x86_64")
                    .join("bin"),
                program_files.join("gstreamer").join("bin"),
            ]
        );
    }

    #[test]
    fn gstreamer_fallback_checks_required_dll_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dlls = ["gstreamer-1.0-0.dll", "glib-2.0-0.dll"];

        assert!(!gstreamer_fallback::has_required_dlls(tmp.path(), &dlls));

        std::fs::write(tmp.path().join("gstreamer-1.0-0.dll"), b"").unwrap();
        // A directory with the DLL's name should not count as a file.
        std::fs::create_dir(tmp.path().join("glib-2.0-0.dll")).unwrap();
        assert!(!gstreamer_fallback::has_required_dlls(tmp.path(), &dlls));

        std::fs::remove_dir(tmp.path().join("glib-2.0-0.dll")).unwrap();
        std::fs::write(tmp.path().join("glib-2.0-0.dll"), b"").unwrap();
        assert!(gstreamer_fallback::has_required_dlls(tmp.path(), &dlls));
    }

    #[test]
    fn gstreamer_fallback_path_helpers_handle_quotes_casing_and_separators() {
        use std::{
            ffi::{OsStr, OsString},
            path::Path,
        };

        let path_env = OsStr::new(r#"C:\Windows\System32;"C:\Users\Test\AppData\Local\Programs\gstreamer\bin\";"#);
        assert!(gstreamer_fallback::path_contains_dir(
            Some(path_env),
            Path::new(r"c:\users\test\appdata\local\programs\gstreamer\bin")
        ));
        assert!(!gstreamer_fallback::path_contains_dir(
            Some(path_env),
            Path::new(r"C:\Program Files\gstreamer\bin")
        ));
        assert!(!gstreamer_fallback::path_contains_dir(
            None,
            Path::new(r"C:\Program Files\gstreamer\bin")
        ));

        let dir = Path::new(r"C:\Program Files\gstreamer\bin");
        assert_eq!(
            gstreamer_fallback::append_to_windows_path(None, dir),
            Some(OsString::from(r"C:\Program Files\gstreamer\bin"))
        );
        assert_eq!(
            gstreamer_fallback::append_to_windows_path(Some(OsStr::new("")), dir),
            Some(OsString::from(r"C:\Program Files\gstreamer\bin"))
        );
        assert_eq!(
            gstreamer_fallback::append_to_windows_path(Some(OsStr::new(r"C:\Windows\System32")), dir),
            Some(OsString::from(r"C:\Windows\System32;C:\Program Files\gstreamer\bin"))
        );
        assert_eq!(
            gstreamer_fallback::append_to_windows_path(Some(OsStr::new(r"C:\Windows\System32;")), dir),
            Some(OsString::from(r"C:\Windows\System32;C:\Program Files\gstreamer\bin"))
        );
        assert_eq!(
            gstreamer_fallback::append_to_windows_path(
                Some(OsStr::new(r"C:\Windows\System32")),
                Path::new(r"C:\bad;dir\bin")
            ),
            None
        );
    }
}
