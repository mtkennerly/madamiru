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
pub fn video_available() -> bool {
    use std::sync::OnceLock;
    static AVAILABLE: OnceLock<bool> = OnceLock::new();

    *AVAILABLE.get_or_init(|| {
        #[cfg(all(windows, target_env = "msvc"))]
        {
            use windows::{
                Win32::{Foundation::FreeLibrary, System::LibraryLoader::LoadLibraryW},
                core::HSTRING,
            };

            for dll in env!("MADAMIRU_DELAYLOAD_DLLS").split(',') {
                let dll = HSTRING::from(dll);
                match unsafe { LoadLibraryW(&dll) } {
                    Ok(handle) => {
                        let _ = unsafe { FreeLibrary(handle) };
                    }
                    Err(e) => {
                        log::warn!("GStreamer unavailable (failed to load {dll}): {e}");
                        return false;
                    }
                }
            }
            true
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
}
