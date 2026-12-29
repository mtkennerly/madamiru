use std::{
    cmp::Ordering,
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
};

use itertools::Itertools;
use rand::seq::SliceRandom;

use crate::{lang, path::StrictPath};

const MAX_INLINE_IDENTIFY: usize = 16;

mod placeholder {
    pub const PLAYLIST: &str = "<playlist>";
}

pub fn fill_placeholders_in_path(path: &StrictPath, playlist: Option<&StrictPath>) -> StrictPath {
    let playlist = playlist
        .and_then(|x| x.parent_if_file().ok())
        .or_else(|| StrictPath::cwd().ok());
    match playlist {
        Some(playlist) => path.replace_raw_prefix(placeholder::PLAYLIST, playlist.raw_ref()),
        None => path.clone(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefreshContext {
    Launch,
    Edit,
    Playlist,
    Automatic,
    Manual,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    clap::ValueEnum,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SourceOrder {
    #[default]
    Random,
    Sequential,
}

impl SourceOrder {
    pub const ALL: &'static [Self] = &[Self::Random, Self::Sequential];

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl ToString for SourceOrder {
    fn to_string(&self) -> String {
        match self {
            Self::Random => lang::state::random(),
            Self::Sequential => lang::state::sequential(),
        }
    }
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(default)]
pub struct SourceFilter {
    pub audio: bool,
    pub video: bool,
    pub image: bool,
}

impl Default for SourceFilter {
    fn default() -> Self {
        Self {
            audio: true,
            video: true,
            image: true,
        }
    }
}

impl SourceFilter {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn allows(&self, media: &Media) -> bool {
        self.allows_category(media.category())
    }

    pub fn allows_category(&self, category: Category) -> bool {
        match category {
            Category::Image => self.image,
            #[cfg(feature = "audio")]
            Category::Audio => self.audio,
            #[cfg(feature = "video")]
            Category::Video => self.video,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceKey {
    Path { path: StrictPath, recursive: bool },
    Glob(String),
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Path {
        path: StrictPath,
        #[serde(
            default = "crate::prelude::default_true",
            skip_serializing_if = "crate::prelude::is_true"
        )]
        enabled: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        recursive: bool,
        #[serde(default, skip_serializing_if = "SourceOrder::is_default")]
        order: SourceOrder,
        #[serde(default, skip_serializing_if = "SourceFilter::is_default")]
        filter: SourceFilter,
    },
    Glob {
        pattern: String,
        #[serde(
            default = "crate::prelude::default_true",
            skip_serializing_if = "crate::prelude::is_true"
        )]
        enabled: bool,
        #[serde(default, skip_serializing_if = "SourceOrder::is_default")]
        order: SourceOrder,
        #[serde(default, skip_serializing_if = "SourceFilter::is_default")]
        filter: SourceFilter,
    },
}

impl Source {
    pub fn new_path(path: StrictPath) -> Self {
        Self::Path {
            path,
            enabled: true,
            recursive: false,
            order: SourceOrder::default(),
            filter: SourceFilter::default(),
        }
    }

    pub fn new_glob(pattern: String) -> Self {
        Self::Glob {
            pattern,
            enabled: true,
            order: SourceOrder::default(),
            filter: SourceFilter::default(),
        }
    }

    pub fn key(&self) -> SourceKey {
        match self {
            Self::Path { path, recursive, .. } => SourceKey::Path {
                path: path.clone(),
                recursive: *recursive,
            },
            Self::Glob { pattern, .. } => SourceKey::Glob(pattern.clone()),
        }
    }

    pub fn enabled(&self) -> bool {
        match self {
            Self::Path { enabled, .. } | Self::Glob { enabled, .. } => *enabled,
        }
    }

    pub fn set_enabled(&mut self, value: bool) {
        match self {
            Self::Path { enabled, .. } | Self::Glob { enabled, .. } => {
                *enabled = value;
            }
        }
    }

    pub fn recursive(&self) -> bool {
        match self {
            Self::Path { recursive, .. } => *recursive,
            Self::Glob { .. } => false,
        }
    }

    pub fn set_recursive(&mut self, value: bool) {
        if let Self::Path { recursive, .. } = self {
            *recursive = value;
        }
    }

    pub fn order(&self) -> SourceOrder {
        match self {
            Self::Path { order, .. } | Self::Glob { order, .. } => *order,
        }
    }

    pub fn set_order(&mut self, value: SourceOrder) {
        match self {
            Self::Path { order, .. } | Self::Glob { order, .. } => {
                *order = value;
            }
        }
    }

    pub fn filter(&self) -> SourceFilter {
        match self {
            Self::Path { filter, .. } | Self::Glob { filter, .. } => *filter,
        }
    }

    pub fn set_filter(&mut self, value: SourceFilter) {
        match self {
            Self::Path { filter, .. } | Self::Glob { filter, .. } => {
                *filter = value;
            }
        }
    }

    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Path { .. } => SourceKind::Path,
            Self::Glob { .. } => SourceKind::Glob,
        }
    }

    pub fn set_kind(&mut self, kind: SourceKind) {
        if self.kind() == kind {
            return;
        }

        let raw = self.raw().to_string();
        let enabled = self.enabled();
        let order = self.order();
        let filter = self.filter();

        match kind {
            SourceKind::Path => {
                *self = Self::Path {
                    path: StrictPath::new(raw),
                    enabled,
                    recursive: false,
                    order,
                    filter,
                };
            }
            SourceKind::Glob => {
                *self = Self::Glob {
                    pattern: raw,
                    enabled,
                    order,
                    filter,
                };
            }
        }
    }

    pub fn path(&self) -> Option<&StrictPath> {
        match self {
            Self::Path { path, .. } => Some(path),
            Self::Glob { .. } => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Path { path, .. } => path.raw_ref().trim().is_empty(),
            Self::Glob { pattern, .. } => pattern.trim().is_empty(),
        }
    }

    pub fn raw(&self) -> &str {
        match self {
            Self::Path { path, .. } => path.raw_ref(),
            Self::Glob { pattern, .. } => pattern,
        }
    }

    pub fn reset(&mut self, raw: String) {
        match self {
            Self::Path { path, .. } => {
                path.reset(raw);
            }
            Self::Glob { pattern, .. } => {
                *pattern = raw;
            }
        }
    }

    pub fn fill_placeholders(&self, playlist: &StrictPath) -> Self {
        match self {
            Self::Path {
                path,
                enabled,
                recursive,
                order,
                filter,
            } => Self::Path {
                path: fill_placeholders_in_path(path, Some(playlist)),
                enabled: *enabled,
                recursive: *recursive,
                order: *order,
                filter: *filter,
            },
            Self::Glob {
                pattern,
                enabled,
                order,
                filter,
            } => Self::Glob {
                pattern: match pattern.strip_prefix(placeholder::PLAYLIST) {
                    Some(suffix) => format!("{}{}", playlist.render(), suffix),
                    None => pattern.clone(),
                },
                enabled: *enabled,
                order: *order,
                filter: *filter,
            },
        }
    }

    pub fn has_playlist_placeholder(&self) -> bool {
        self.raw().contains(placeholder::PLAYLIST)
    }
}

impl Default for Source {
    fn default() -> Self {
        Self::Path {
            path: Default::default(),
            enabled: true,
            recursive: false,
            order: SourceOrder::default(),
            filter: SourceFilter::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceKind {
    #[default]
    Path,
    Glob,
}

impl SourceKind {
    pub const ALL: &'static [Self] = &[Self::Path, Self::Glob];
}

impl ToString for SourceKind {
    fn to_string(&self) -> String {
        match self {
            Self::Path => lang::thing::path(),
            Self::Glob => lang::thing::glob(),
        }
    }
}

#[derive(Debug)]
enum Mime {
    /// From the `infer` crate.
    /// Based on magic bytes without system dependencies, but not exhaustive.
    Pure(&'static str),
    /// From the `tree_magic_mini` crate.
    /// Uses the system's shared database on Linux and Mac,
    /// but not viable for Windows without bundling GPL data.
    #[allow(unused)]
    Database(&'static str),
    /// From the `mime_guess` crate.
    /// Guesses based on the file extension.
    Extension(mime_guess::Mime),
}

impl Mime {
    fn essence(&self) -> &str {
        match self {
            Self::Pure(raw) => raw,
            Self::Database(raw) => raw,
            Self::Extension(mime) => mime.essence_str(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scan {
    Source {
        source: Source,
        original_source: Option<Source>,
        playlist: Option<StrictPath>,
        context: RefreshContext,
    },
    Identify {
        source: Source,
        path: StrictPath,
        context: RefreshContext,
    },
    IdentifySequential {
        source: Source,
        paths: VecDeque<StrictPath>,
        context: RefreshContext,
    },
    Found {
        source: Source,
        media: Media,
        context: RefreshContext,
    },
    Prune {
        source: Source,
        missing: Vec<Media>,
        context: RefreshContext,
    },
}

impl Scan {
    pub fn source_key(&self) -> SourceKey {
        match self {
            Self::Source {
                source,
                original_source,
                ..
            } => original_source.as_ref().unwrap_or(source).key(),
            Self::Identify { source, .. } => source.key(),
            Self::IdentifySequential { source, .. } => source.key(),
            Self::Found { source, .. } => source.key(),
            Self::Prune { source, .. } => source.key(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Image,
    #[cfg(feature = "audio")]
    Audio,
    #[cfg(feature = "video")]
    Video,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Media {
    Image {
        path: StrictPath,
    },
    Svg {
        path: StrictPath,
    },
    AnimatedImage {
        path: StrictPath,
    },
    #[cfg(feature = "audio")]
    Audio {
        path: StrictPath,
    },
    #[cfg(feature = "video")]
    Video {
        path: StrictPath,
    },
}

impl Media {
    pub fn category(&self) -> Category {
        match self {
            Self::Image { .. } => Category::Image,
            Self::Svg { .. } => Category::Image,
            Self::AnimatedImage { .. } => Category::Image,
            #[cfg(feature = "audio")]
            Self::Audio { .. } => Category::Audio,
            #[cfg(feature = "video")]
            Self::Video { .. } => Category::Video,
        }
    }

    pub fn path(&self) -> &StrictPath {
        match self {
            Self::Image { path } => path,
            Self::Svg { path } => path,
            Self::AnimatedImage { path } => path,
            #[cfg(feature = "audio")]
            Self::Audio { path } => path,
            #[cfg(feature = "video")]
            Self::Video { path } => path,
        }
    }

    fn identify(path: &StrictPath) -> Option<Self> {
        let inferrable = match path.as_std_path_buf() {
            Ok(pb) => pb,
            Err(e) => {
                log::error!("Unable to parse path: {path:?} | {e:?}");
                return None;
            }
        };

        let header = read_header(&inferrable)
            .map_err(|e| {
                log::error!("Error inferring file type: {path:?} | {e:?}");
                e
            })
            .ok();
        let extension = path.file_extension().map(|x| x.to_lowercase());

        #[allow(clippy::unnecessary_lazy_evaluations)]
        let mime = header
            .as_deref()
            .and_then(infer::get)
            .map(|x| Mime::Pure(x.mime_type()))
            .or_else(|| {
                #[cfg(target_os = "windows")]
                {
                    None
                }
                #[cfg(not(target_os = "windows"))]
                {
                    tree_magic_mini::from_filepath(&inferrable)
                        .filter(|mime| !matches!(*mime, "application/octet-stream" | "text/plain"))
                        .map(Mime::Database)
                }
            })
            .or_else(|| mime_guess::from_path(&inferrable).first().map(Mime::Extension));

        log::debug!("Inferred file type '{mime:?}': {path:?}");

        if let Some(mime) = mime {
            let mime = mime.essence();

            #[cfg(feature = "video")]
            if (mime.starts_with("video/")
                && !matches!(extension.as_deref(), Some("m4a" | "m4b" | "m4r" | "mka" | "weba"))
                && (extension.as_deref() != Some("ts") || header.as_deref().is_some_and(is_mpeg_ts)))
                || (mime == "audio/ogg" && is_ogg_video(header.as_deref(), extension.as_deref()))
                || matches!(
                    mime,
                    "application/mxf" | "application/vnd.rn-realmedia" | "application/vnd.rn-realmedia-vbr"
                )
            {
                // The exact formats supported will depend on the user's GStreamer plugins,
                // so just go ahead and try it. Some that work by default on Windows:
                // * video/mp4
                // * video/mpeg
                // * video/quicktime
                // * video/webm
                // * video/x-m4v
                // * video/x-matroska
                // * video/x-msvideo
                return crate::prelude::video_available().then(|| Self::Video {
                    path: path.normalized(),
                });
            }

            let matched = match mime {
                #[cfg(feature = "audio")]
                "audio/aac" | "audio/x-aac" | "audio/aiff" | "audio/x-aiff" | "audio/x-aifc" | "audio/x-caf"
                | "audio/flac" | "audio/x-flac" | "audio/m4a" | "audio/x-m4a" | "audio/m4b" | "audio/x-m4b"
                | "audio/x-m4r" | "audio/mp4" | "audio/x-matroska" | "audio/mpeg" | "audio/mp1" | "audio/mp2"
                | "audio/mp3" | "audio/opus" | "audio/wav" | "audio/x-wav" | "audio/webm" => Some(Self::Audio {
                    path: path.normalized(),
                }),
                #[cfg(feature = "audio")]
                "audio/ogg" if !is_ogg_video(header.as_deref(), extension.as_deref()) => Some(Self::Audio {
                    path: path.normalized(),
                }),
                #[cfg(feature = "audio")]
                "video/mp4" if matches!(extension.as_deref(), Some("m4a" | "m4b" | "m4r")) => Some(Self::Audio {
                    path: path.normalized(),
                }),
                #[cfg(feature = "audio")]
                "video/x-matroska" if extension.as_deref() == Some("mka") => Some(Self::Audio {
                    path: path.normalized(),
                }),
                #[cfg(feature = "audio")]
                "video/webm" if extension.as_deref() == Some("weba") => Some(Self::Audio {
                    path: path.normalized(),
                }),
                "image/avif" | "image/gif" | "image/jxl" | "image/png" | "image/webp" => {
                    if is_animated_image(&inferrable) {
                        Some(Self::AnimatedImage {
                            path: path.normalized(),
                        })
                    } else {
                        Some(Self::Image {
                            path: path.normalized(),
                        })
                    }
                }
                "image/bmp"
                | "image/jpeg"
                | "image/tiff"
                | "image/vnd.microsoft.icon"
                | "image/x-icon"
                | "image/x-tga"
                | "image/x-targa" => Some(Self::Image {
                    path: path.normalized(),
                }),
                "image/svg+xml" => Some(Self::Svg {
                    path: path.normalized(),
                }),
                "text/xml" if extension.as_ref().is_some_and(|ext| ext == "svg") => Some(Self::Svg {
                    path: path.normalized(),
                }),
                _ => None,
            };

            if matched.is_some() {
                return matched;
            }
        }

        if let Some(header) = header.as_deref() {
            match image::guess_format(header) {
                Ok(
                    image::ImageFormat::OpenExr
                    | image::ImageFormat::Hdr
                    | image::ImageFormat::Qoi
                    | image::ImageFormat::Farbfeld,
                ) => {
                    return Some(Self::Image {
                        path: path.normalized(),
                    });
                }
                Ok(image::ImageFormat::Pnm)
                    if matches!(extension.as_deref(), Some("pbm" | "pgm" | "ppm" | "pam" | "pnm")) =>
                {
                    return Some(Self::Image {
                        path: path.normalized(),
                    });
                }
                _ => {}
            }
        }

        if extension.as_deref() == Some("tga") {
            return Some(Self::Image {
                path: path.normalized(),
            });
        }

        None
    }
}

pub fn order_sources_for_scan(sources: Vec<Source>) -> Vec<Source> {
    let mut random_sources: Vec<_> = sources
        .iter()
        .filter(|s| s.order() == SourceOrder::Random)
        .cloned()
        .collect();
    random_sources.shuffle(&mut rand::rng());

    let mut random_iter = random_sources.into_iter();
    sources
        .into_iter()
        .map(|source| match source.order() {
            SourceOrder::Random => random_iter.next().unwrap_or(source),
            SourceOrder::Sequential => source,
        })
        .collect()
}

pub type SourceMap = HashMap<SourceKey, HashSet<Media>>;

#[derive(Debug, Default, Clone)]
pub struct Collection {
    media: SourceMap,
    errored: HashSet<Media>,
}

impl Collection {
    pub fn clear(&mut self) {
        self.media.clear();
        self.errored.clear();
    }

    fn prune_errored(&mut self) {
        self.errored
            .retain(|media| self.media.values().any(|known| known.contains(media)));
    }

    pub fn prune(&mut self, sources: &[Source]) {
        let keys: HashSet<_> = sources.iter().filter(|s| s.enabled()).map(Source::key).collect();
        self.media.retain(|k, _| keys.contains(k));
        self.prune_errored();
    }

    pub fn media_for_source(&self, source: &Source) -> Vec<Media> {
        self.media
            .get(&source.key())
            .map(|known| known.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn remove_all(&mut self, source: &Source, missing: &[Media]) -> bool {
        let mut removed = false;
        if let Some(known) = self.media.get_mut(&source.key()) {
            for media in missing {
                if known.remove(media) {
                    removed = true;
                }
            }
        }
        if removed {
            self.prune_errored();
        }
        removed
    }

    pub fn remove_media(&mut self, media: &Media) {
        for known in self.media.values_mut() {
            known.remove(media);
        }
        self.errored.remove(media);
    }

    pub fn find_missing(known: Vec<Media>) -> Vec<Media> {
        known.into_iter().filter(|media| !media.path().is_file()).collect()
    }

    pub fn mark_error(&mut self, media: &Media) {
        self.errored.insert(media.clone());
    }

    pub fn is_error(&self, media: &Media) -> bool {
        self.errored.contains(media)
    }

    pub fn is_outdated(&self, media: &Media, sources: &[Source]) -> bool {
        if sources.is_empty() {
            return true;
        }

        sources
            .iter()
            .filter(|source| source.enabled() && source.filter().allows(media))
            .filter_map(|source| self.media.get(&source.key()))
            .all(|known| !known.contains(media))
    }

    pub fn find(scan: Scan) -> Vec<Scan> {
        match scan {
            Scan::Source {
                source,
                original_source,
                playlist,
                context,
            } => {
                let basis = playlist
                    .as_ref()
                    .and_then(|x| x.parent_if_file().ok())
                    .or_else(|| StrictPath::cwd().ok());

                let filled = match &basis {
                    Some(basis) => source.fill_placeholders(basis),
                    None => source.clone(),
                };
                let original_source = original_source.unwrap_or(source);

                match filled {
                    Source::Path { path, recursive, .. } => {
                        if path.is_file() {
                            log::debug!("Source is file: {path:?}");
                            vec![Scan::Identify {
                                path,
                                source: original_source,
                                context,
                            }]
                        } else if path.is_dir() {
                            log::debug!("Source is directory (recursive={recursive}): {path:?}");
                            let mut files = match path.read_dir_files(recursive) {
                                Ok(files) => files,
                                Err(error) => {
                                    log::error!("Failed to read directory: {path:?} | {error:?}");
                                    vec![]
                                }
                            };
                            let sequential = match original_source.order() {
                                SourceOrder::Random => {
                                    files.shuffle(&mut rand::rng());
                                    false
                                }
                                SourceOrder::Sequential => {
                                    files.sort_by(natural_cmp_path);
                                    true
                                }
                            };
                            identify_directory_files(files.into(), original_source, context, sequential)
                        } else if path.is_symlink() {
                            // Valid symlinks to files or directories are already handled above since
                            // `is_file`/`is_dir` follow symlinks; anything reaching here is broken or unsupported.
                            log::debug!("Source is broken or unsupported symlink: {path:?}");
                            vec![]
                        } else {
                            log::debug!("Source is unknown path: {path:?}");
                            vec![]
                        }
                    }
                    Source::Glob { pattern, .. } => {
                        let mut matches = StrictPath::new(pattern.clone()).glob();
                        match original_source.order() {
                            SourceOrder::Random => {
                                matches.shuffle(&mut rand::rng());
                            }
                            SourceOrder::Sequential => {
                                matches.sort_by(natural_cmp_path);
                            }
                        }
                        matches
                            .into_iter()
                            .map(|file| {
                                log::debug!("Found file from glob: {file:?} <- {pattern}");
                                Scan::Source {
                                    source: Source::new_path(file),
                                    original_source: Some(original_source.clone()),
                                    playlist: playlist.clone(),
                                    context,
                                }
                            })
                            .collect()
                    }
                }
            }
            Scan::Identify { path, source, context } => match Media::identify(&path) {
                Some(media) => vec![Scan::Found { media, source, context }],
                None => vec![],
            },
            Scan::IdentifySequential { source, paths, context } => {
                identify_directory_files(paths, source, context, true)
            }
            Scan::Found { media, source, context } => vec![Scan::Found { media, source, context }],
            Scan::Prune {
                source,
                missing,
                context,
            } => vec![Scan::Prune {
                source,
                missing,
                context,
            }],
        }
    }

    pub fn insert(&mut self, source: Source, media: Media) {
        let known = self.media.entry(source.key()).or_default();
        if !known.contains(&media) {
            known.retain(|existing| existing.path() != media.path());
            known.insert(media);
        }
    }

    fn ordered_media(&self, source: &Source) -> Vec<&Media> {
        let Some(media) = self.media.get(&source.key()) else {
            return vec![];
        };
        let filter = source.filter();
        let mut items: Vec<_> = media.iter().filter(|m| filter.allows(m)).collect();
        items.sort_by(|x, y| natural_cmp_path(x.path(), y.path()));
        items
    }

    pub fn pick_one(&self, sources: &[Source], old: HashSet<&Media>, current: Option<&Media>) -> Option<Media> {
        let sources: Vec<&Source> = sources.iter().filter(|s| s.enabled()).collect();

        if current.is_some_and(|media| !old.contains(media))
            && let Some(picked) = self.pick_one_excluding(&sources, &old, current, true)
        {
            return Some(picked);
        }

        self.pick_one_excluding(&sources, &old, current, false)
    }

    fn pick_one_excluding(
        &self,
        sources: &[&Source],
        old: &HashSet<&Media>,
        current: Option<&Media>,
        avoid_current: bool,
    ) -> Option<Media> {
        let is_eligible = |media: &&Media| {
            !self.errored.contains(*media) && !old.contains(*media) && (!avoid_current || current != Some(*media))
        };
        let all_sequential = !sources.is_empty()
            && sources.iter().all(|s| match s.order() {
                SourceOrder::Random => false,
                SourceOrder::Sequential => true,
            });

        if let Some(current) = current {
            for (source_idx, source) in sources.iter().enumerate() {
                match source.order() {
                    SourceOrder::Random => continue,
                    SourceOrder::Sequential => {
                        let ordered = self.ordered_media(source);
                        if let Some(pos) = ordered.iter().position(|m| *m == current) {
                            if let Some(next) = ordered[pos + 1..].iter().find(|m| is_eligible(m)) {
                                return Some((*next).clone());
                            }
                            if all_sequential {
                                let ordered_sources = sources[source_idx + 1..].iter().chain(&sources[..=source_idx]);
                                for next_source in ordered_sources {
                                    if let Some(first) =
                                        self.ordered_media(next_source).into_iter().find(|m| is_eligible(m))
                                    {
                                        return Some(first.clone());
                                    }
                                }
                                return None;
                            }
                            break;
                        }
                    }
                }
            }
        }

        if all_sequential {
            for source in sources {
                if let Some(first) = self.ordered_media(source).into_iter().find(|m| is_eligible(m)) {
                    return Some(first.clone());
                }
            }
            return None;
        }

        let mut candidates: Vec<&Media> = Vec::new();
        for source in sources {
            match source.order() {
                SourceOrder::Random => {
                    if let Some(media) = self.media.get(&source.key()) {
                        let filter = source.filter();
                        candidates.extend(media.iter().filter(|m| filter.allows(m) && is_eligible(m)));
                    }
                }
                SourceOrder::Sequential => {
                    if let Some(first) = self.ordered_media(source).into_iter().find(|m| is_eligible(m)) {
                        candidates.push(first);
                    }
                }
            }
        }
        candidates = candidates.into_iter().unique().collect();
        candidates.shuffle(&mut rand::rng());

        candidates.into_iter().next().cloned()
    }

    pub fn all_for_sources(&self, sources: &[Source]) -> BTreeSet<&Media> {
        sources
            .iter()
            .filter(|source| source.enabled())
            .filter_map(|source| {
                let filter = source.filter();
                self.media
                    .get(&source.key())
                    .map(move |known| known.iter().filter(move |media| filter.allows(media)))
            })
            .flatten()
            .unique()
            .collect()
    }
}

fn identify_directory_files(
    mut paths: VecDeque<StrictPath>,
    source: Source,
    context: RefreshContext,
    sequential: bool,
) -> Vec<Scan> {
    let mut scans = Vec::new();
    let mut found_allowed = false;

    for _ in 0..MAX_INLINE_IDENTIFY {
        let Some(file) = paths.pop_front() else {
            break;
        };
        if let Some(media) = Media::identify(&file) {
            if source.filter().allows(&media) {
                found_allowed = true;
            }
            scans.push(Scan::Found {
                media,
                source: source.clone(),
                context,
            });
            if found_allowed {
                break;
            }
        }
    }

    if !paths.is_empty() {
        if sequential && !found_allowed {
            scans.push(Scan::IdentifySequential { source, paths, context });
        } else {
            scans.extend(paths.into_iter().map(|path| Scan::Identify {
                path,
                source: source.clone(),
                context,
            }));
        }
    }

    scans
}

/// Case-insensitive natural comparison for paths, comparing path components
/// individually so `"dir/a"` sorts before `"dir-2/a"`, and digit runs by numeric
/// value without fixed-width integer overflow.
fn natural_cmp_path(x: &StrictPath, y: &StrictPath) -> Ordering {
    let mut xs = x.raw_ref().split(['/', '\\']);
    let mut ys = y.raw_ref().split(['/', '\\']);

    loop {
        match (xs.next(), ys.next()) {
            (Some(x), Some(y)) => {
                let ord = NaturalTokens::new(x).cmp(NaturalTokens::new(y));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return x.cmp(y),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NaturalToken<'a> {
    Char(char),
    Number(&'a str),
}

impl Ord for NaturalToken<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (*self, *other) {
            (Self::Number(x), Self::Number(y)) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
            (Self::Char(x), Self::Char(y)) => x.cmp(&y),
            (Self::Number(_), Self::Char(y)) => '0'.cmp(&y),
            (Self::Char(x), Self::Number(_)) => x.cmp(&'0'),
        }
    }
}

impl PartialOrd for NaturalToken<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct NaturalTokens<'a> {
    rest: &'a str,
    pending_lower: Option<std::char::ToLowercase>,
}

impl<'a> NaturalTokens<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            rest: s,
            pending_lower: None,
        }
    }
}

impl<'a> Iterator for NaturalTokens<'a> {
    type Item = NaturalToken<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(lower) = &mut self.pending_lower {
            if let Some(ch) = lower.next() {
                return Some(NaturalToken::Char(ch));
            }
            self.pending_lower = None;
        }

        let first = self.rest.chars().next()?;
        if first.is_ascii_digit() {
            let end = self.rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(self.rest.len());
            let (digits, remaining) = self.rest.split_at(end);
            self.rest = remaining;
            Some(NaturalToken::Number(digits.trim_start_matches('0')))
        } else {
            self.rest = &self.rest[first.len_utf8()..];
            let mut lower = first.to_lowercase();
            let ch = lower.next()?;
            self.pending_lower = Some(lower);
            Some(NaturalToken::Char(ch))
        }
    }
}

/// Checks for MPEG Transport Stream packet sync bytes (`0x47`),
/// supporting both standard 188-byte packets and 192-byte BDAV packets (4-byte timestamp prefix).
/// Used to distinguish MPEG-TS video from TypeScript `.ts` files, since `mime_guess` maps `.ts` to video.
#[cfg(feature = "video")]
fn is_mpeg_ts(header: &[u8]) -> bool {
    const SYNC_BYTE: u8 = 0x47;
    const STANDARD_PACKET_LEN: usize = 188;
    const BDAV_TIMESTAMP_LEN: usize = 4;
    const BDAV_PACKET_LEN: usize = 192;

    fn has_sync_packets(header: &[u8], offset: usize, stride: usize) -> bool {
        header.len() > offset + stride * 2
            && header[offset] == SYNC_BYTE
            && header[offset + stride] == SYNC_BYTE
            && header[offset + stride * 2] == SYNC_BYTE
    }

    has_sync_packets(header, 0, STANDARD_PACKET_LEN) || has_sync_packets(header, BDAV_TIMESTAMP_LEN, BDAV_PACKET_LEN)
}

/// Checks whether an Ogg container holds video (`.ogv` extension or Theora identification header).
/// Needed because `infer` reports `"audio/ogg"` for all `OggS` files.
#[cfg(any(feature = "audio", feature = "video"))]
fn is_ogg_video(header: Option<&[u8]>, extension: Option<&str>) -> bool {
    const OGG_MAGIC: &[u8] = b"OggS";
    const THEORA_IDENT_HEADER: &[u8] = b"\x80theora";

    extension == Some("ogv")
        || header.is_some_and(|h| {
            h.starts_with(OGG_MAGIC) && h.windows(THEORA_IDENT_HEADER.len()).any(|w| w == THEORA_IDENT_HEADER)
        })
}

fn read_header(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;

    let mut buf = Vec::new();
    std::fs::File::open(path)?.take(8192).read_to_end(&mut buf)?;
    Ok(buf)
}

fn is_animated_image(path: &std::path::Path) -> bool {
    match iced_moving_picture::is_animated_path(path) {
        Ok(animated) => animated,
        Err(e) => {
            log::error!("Unable to inspect image animation: {path:?} | {e:?}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;
    #[cfg(any(feature = "audio", feature = "video"))]
    use test_case::test_case;

    #[test]
    fn can_fill_placeholders_in_path_with_match() {
        let source = Source::new_path(StrictPath::new(format!("{}/foo", placeholder::PLAYLIST)));
        let playlist = StrictPath::new("/tmp");
        let filled = Source::new_path(StrictPath::new("/tmp/foo"));
        assert_eq!(filled, source.fill_placeholders(&playlist))
    }

    #[test]
    fn can_fill_placeholders_in_path_without_match() {
        let source = Source::new_path(StrictPath::new(format!("/{}/foo", placeholder::PLAYLIST)));
        let playlist = StrictPath::new("/tmp");
        assert_eq!(source, source.fill_placeholders(&playlist))
    }

    #[test]
    fn can_fill_placeholders_in_glob_with_match() {
        let source = Source::new_glob(format!("{}/foo", placeholder::PLAYLIST));
        let playlist = StrictPath::new("/tmp");
        let filled = Source::new_glob("/tmp/foo".to_string());
        assert_eq!(filled, source.fill_placeholders(&playlist))
    }

    #[test]
    fn can_fill_placeholders_in_glob_without_match() {
        let source = Source::new_glob(format!("/{}/foo", placeholder::PLAYLIST));
        let playlist = StrictPath::new("/tmp");
        assert_eq!(source, source.fill_placeholders(&playlist))
    }

    #[test]
    fn sequential_source_plays_in_order_and_wraps() {
        let mut source = Source::new_path(StrictPath::new("/album"));
        source.set_order(SourceOrder::Sequential);

        let m1 = Media::Image {
            path: StrictPath::new("/album/01.png"),
        };
        let m2 = Media::Image {
            path: StrictPath::new("/album/02.png"),
        };
        let m3 = Media::Image {
            path: StrictPath::new("/album/03.png"),
        };

        let mut collection = Collection::default();
        collection.insert(source.clone(), m3.clone());
        collection.insert(source.clone(), m1.clone());
        collection.insert(source.clone(), m2.clone());

        let sources = vec![source];

        assert_eq!(Some(m1.clone()), collection.pick_one(&sources, HashSet::new(), None));
        assert_eq!(
            Some(m2.clone()),
            collection.pick_one(&sources, HashSet::from([&m1]), Some(&m1))
        );
        assert_eq!(
            Some(m3.clone()),
            collection.pick_one(&sources, HashSet::from([&m2]), Some(&m2))
        );
        assert_eq!(
            Some(m1.clone()),
            collection.pick_one(&sources, HashSet::from([&m3]), Some(&m3))
        );
    }

    #[test]
    fn multiple_sequential_sources_advance_in_source_order() {
        let mut s1 = Source::new_path(StrictPath::new("/album1"));
        s1.set_order(SourceOrder::Sequential);
        let mut s2 = Source::new_path(StrictPath::new("/album2"));
        s2.set_order(SourceOrder::Sequential);

        let a1 = Media::Image {
            path: StrictPath::new("/album1/01.png"),
        };
        let a2 = Media::Image {
            path: StrictPath::new("/album1/02.png"),
        };
        let b1 = Media::Image {
            path: StrictPath::new("/album2/01.png"),
        };

        let mut collection = Collection::default();
        collection.insert(s1.clone(), a1.clone());
        collection.insert(s1.clone(), a2.clone());
        collection.insert(s2.clone(), b1.clone());

        let sources = vec![s1, s2];

        assert_eq!(Some(a1.clone()), collection.pick_one(&sources, HashSet::new(), None));
        assert_eq!(
            Some(a2.clone()),
            collection.pick_one(&sources, HashSet::from([&a1]), Some(&a1))
        );
        assert_eq!(
            Some(b1.clone()),
            collection.pick_one(&sources, HashSet::from([&a2]), Some(&a2))
        );
        assert_eq!(
            Some(a1.clone()),
            collection.pick_one(&sources, HashSet::from([&b1]), Some(&b1))
        );
    }

    #[test]
    fn mixed_sources_continue_sequential_source_until_finished() {
        let mut seq = Source::new_path(StrictPath::new("/album"));
        seq.set_order(SourceOrder::Sequential);
        let rnd = Source::new_path(StrictPath::new("/random"));

        let a1 = Media::Image {
            path: StrictPath::new("/album/01.png"),
        };
        let a2 = Media::Image {
            path: StrictPath::new("/album/02.png"),
        };
        let r1 = Media::Image {
            path: StrictPath::new("/random/x.png"),
        };

        let mut collection = Collection::default();
        collection.insert(seq.clone(), a1.clone());
        collection.insert(seq.clone(), a2.clone());
        collection.insert(rnd.clone(), r1.clone());

        let sources = vec![rnd, seq];

        // While in sequential source, next must be a2.
        assert_eq!(
            Some(a2.clone()),
            collection.pick_one(&sources, HashSet::from([&a1]), Some(&a1))
        );
    }

    #[test]
    fn random_pick_avoids_current_when_other_media_is_available() {
        let s1 = Source::new_path(StrictPath::new("/media/a.png"));
        let s2 = Source::new_path(StrictPath::new("/media/b.png"));
        let m1 = Media::Image {
            path: StrictPath::new("/media/a.png"),
        };
        let m2 = Media::Image {
            path: StrictPath::new("/media/b.png"),
        };

        let mut collection = Collection::default();
        collection.insert(s1.clone(), m1.clone());
        collection.insert(s2.clone(), m2.clone());

        let sources = vec![s1, s2];

        for _ in 0..20 {
            assert_eq!(
                Some(m2.clone()),
                collection.pick_one(&sources, HashSet::new(), Some(&m1))
            );
            assert_eq!(
                Some(m1.clone()),
                collection.pick_one(&sources, HashSet::new(), Some(&m2))
            );
        }
    }

    #[test]
    fn random_pick_falls_back_to_current_only_when_no_other_option() {
        let s1 = Source::new_path(StrictPath::new("/media/a.png"));
        let s2 = Source::new_path(StrictPath::new("/media/b.png"));
        let m1 = Media::Image {
            path: StrictPath::new("/media/a.png"),
        };
        let m2 = Media::Image {
            path: StrictPath::new("/media/b.png"),
        };

        let mut collection = Collection::default();
        collection.insert(s1.clone(), m1.clone());

        // Only one media exists and `old` does not exclude it: falls back to `m1`.
        assert_eq!(
            Some(m1.clone()),
            collection.pick_one(std::slice::from_ref(&s1), HashSet::new(), Some(&m1))
        );

        // When `old` explicitly excludes `m1` (e.g. EndOfStream/single-player refresh), returns `None`.
        assert_eq!(
            None,
            collection.pick_one(std::slice::from_ref(&s1), HashSet::from([&m1]), Some(&m1))
        );

        // When another media exists but is active in another player or errored, falls back to `m1`.
        collection.insert(s2.clone(), m2.clone());
        let sources = vec![s1, s2];
        assert_eq!(
            Some(m1.clone()),
            collection.pick_one(&sources, HashSet::from([&m2]), Some(&m1))
        );
        collection.mark_error(&m2);
        assert_eq!(
            Some(m1.clone()),
            collection.pick_one(&sources, HashSet::new(), Some(&m1))
        );
    }

    #[test]
    fn mixed_sources_avoid_repeating_single_item_sequential_source() {
        let mut seq = Source::new_path(StrictPath::new("/seq/a.png"));
        seq.set_order(SourceOrder::Sequential);
        let rnd = Source::new_path(StrictPath::new("/rnd/b.png"));

        let a = Media::Image {
            path: StrictPath::new("/seq/a.png"),
        };
        let b = Media::Image {
            path: StrictPath::new("/rnd/b.png"),
        };

        let mut collection = Collection::default();
        collection.insert(seq.clone(), a.clone());
        collection.insert(rnd.clone(), b.clone());

        let sources = vec![seq, rnd];

        for _ in 0..20 {
            assert_eq!(Some(b.clone()), collection.pick_one(&sources, HashSet::new(), Some(&a)));
            assert_eq!(Some(a.clone()), collection.pick_one(&sources, HashSet::new(), Some(&b)));
        }
    }

    fn write_file(dir: &tempfile::TempDir, rel: &str, bytes: &[u8]) {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(full, bytes).unwrap();
    }

    fn write_gif(dir: &tempfile::TempDir, rel: &str) {
        write_file(dir, rel, b"GIF89a\x01\x00\x01\x00\x00\x00\x00;");
    }

    fn scan_source(source: Source) -> Vec<Scan> {
        Collection::find(Scan::Source {
            source,
            original_source: None,
            playlist: None,
            context: RefreshContext::Launch,
        })
    }

    fn drain_scans(initial: Vec<Scan>) -> HashSet<Media> {
        let mut found = HashSet::new();
        let mut queue = initial;
        while let Some(scan) = queue.pop() {
            match scan {
                Scan::Found { media, .. } => {
                    found.insert(media);
                }
                other => {
                    queue.extend(Collection::find(other));
                }
            }
        }
        found
    }

    #[test]
    fn random_directory_first_media_is_distributed_and_complete() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..20 {
            write_gif(&dir, &format!("{i:02}.gif"));
        }
        write_file(&dir, "notes.txt", b"not media");
        write_gif(&dir, "nested/ignored.gif");

        let source = Source::new_path(StrictPath::from(dir.path()));
        let mut first_picks = HashSet::new();
        let mut complete = HashSet::new();

        for trial in 0..20 {
            let scans = scan_source(source.clone());

            match scans.first() {
                Some(Scan::Found { media, .. }) => {
                    first_picks.insert(media.clone());
                }
                other => panic!("expected first scan to be Scan::Found, got {other:?}"),
            }

            if trial == 0 {
                complete = drain_scans(scans);
            }
        }

        assert!(
            first_picks.len() > 1,
            "expected random directory scans to vary the first media"
        );
        assert_eq!(20, complete.len());
    }

    #[test]
    fn sequential_directory_returns_first_alphabetically() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..10 {
            write_gif(&dir, &format!("{i:02}.gif"));
        }
        write_file(&dir, "00_readme.txt", b"not media");

        let mut source = Source::new_path(StrictPath::from(dir.path()));
        source.set_order(SourceOrder::Sequential);

        let scans = scan_source(source);

        match scans.first() {
            Some(Scan::Found { media, .. }) => {
                assert_eq!(Some("00.gif".to_string()), media.path().leaf());
            }
            other => panic!("expected first scan to be Scan::Found, got {other:?}"),
        }

        assert_eq!(10, drain_scans(scans).len());
    }

    #[test]
    fn directory_with_glob_metacharacters_in_name_is_scanned() {
        let root = tempfile::tempdir().unwrap();
        write_gif(&root, "[2025] album/a.gif");
        write_gif(&root, "[2025] album/b.gif");

        let album = root.path().join("[2025] album");
        let scans = scan_source(Source::new_path(StrictPath::from(album.as_path())));

        assert_eq!(2, drain_scans(scans).len());
    }

    #[test]
    fn find_missing_detects_renamed_and_deleted_directory_files() {
        let dir = tempfile::tempdir().unwrap();
        write_gif(&dir, "keep.gif");
        write_gif(&dir, "rename_me.gif");
        write_gif(&dir, "delete_me.gif");

        let source = Source::new_path(StrictPath::from(dir.path()));
        let mut collection = Collection::default();
        for media in drain_scans(scan_source(source.clone())) {
            collection.insert(source.clone(), media);
        }
        assert_eq!(3, collection.media_for_source(&source).len());

        let renamed_old = Media::Image {
            path: StrictPath::from(dir.path().join("rename_me.gif")).normalized(),
        };
        let deleted = Media::Image {
            path: StrictPath::from(dir.path().join("delete_me.gif")).normalized(),
        };
        let kept = Media::Image {
            path: StrictPath::from(dir.path().join("keep.gif")).normalized(),
        };
        collection.mark_error(&deleted);

        std::fs::rename(dir.path().join("rename_me.gif"), dir.path().join("renamed.gif")).unwrap();
        std::fs::remove_file(dir.path().join("delete_me.gif")).unwrap();

        let missing = Collection::find_missing(collection.media_for_source(&source));
        let missing_set: HashSet<_> = missing.iter().cloned().collect();
        assert_eq!(HashSet::from([renamed_old.clone(), deleted.clone()]), missing_set);

        assert!(collection.remove_all(&source, &missing));
        assert!(!collection.is_error(&deleted));
        assert_eq!(vec![kept], collection.media_for_source(&source));
    }

    #[test]
    fn random_glob_shuffles_results_and_matches_sequential() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..20 {
            write_gif(&dir, &format!("dir_{i:02}/a.gif"));
        }

        let pattern = format!("{}/**/*.gif", StrictPath::from(dir.path()).render());
        let random_source = Source::new_glob(pattern.clone());
        let mut seq_source = Source::new_glob(pattern);
        seq_source.set_order(SourceOrder::Sequential);

        let mut first_scans = HashSet::new();
        let mut random_complete = HashSet::new();

        for trial in 0..20 {
            let scans = scan_source(random_source.clone());

            if let Some(first) = scans.first() {
                first_scans.insert(first.clone());
            }

            if trial == 0 {
                random_complete = drain_scans(scans);
            }
        }

        assert!(first_scans.len() > 1, "expected random glob scans to shuffle matches");

        let seq_complete = drain_scans(scan_source(seq_source));

        assert_eq!(20, seq_complete.len());
        assert_eq!(seq_complete, random_complete);
    }

    #[test]
    fn order_sources_for_scan_preserves_sequential_and_shuffles_random() {
        let mut seq1 = Source::new_path(StrictPath::new("/seq1"));
        seq1.set_order(SourceOrder::Sequential);
        let mut seq2 = Source::new_path(StrictPath::new("/seq2"));
        seq2.set_order(SourceOrder::Sequential);

        let mut sources = vec![seq1.clone()];
        for i in 0..10 {
            sources.push(Source::new_path(StrictPath::new(format!("/rnd{i}"))));
        }
        sources.push(seq2.clone());

        let mut first_randoms = HashSet::new();
        for _ in 0..20 {
            let ordered = order_sources_for_scan(sources.clone());
            assert_eq!(sources.len(), ordered.len());
            assert_eq!(seq1, ordered[0]);
            assert_eq!(seq2, ordered[ordered.len() - 1]);
            first_randoms.insert(ordered[1].clone());
        }

        assert!(first_randoms.len() > 1);
    }

    fn encode_image(img: &image::DynamicImage, format: image::ImageFormat) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, format).unwrap();
        buf.into_inner()
    }

    #[test]
    fn identifies_extra_static_image_formats() {
        let dir = tempfile::tempdir().unwrap();
        let rgba = image::DynamicImage::new_rgba8(2, 2);
        let rgba16 = image::DynamicImage::new_rgba16(2, 2);
        let rgb = image::DynamicImage::new_rgb8(2, 2);
        let rgb32f = image::DynamicImage::new_rgb32f(2, 2);
        let rgba32f = image::DynamicImage::new_rgba32f(2, 2);

        write_file(&dir, "sample.qoi", &encode_image(&rgba, image::ImageFormat::Qoi));
        write_file(&dir, "sample.exr", &encode_image(&rgba32f, image::ImageFormat::OpenExr));
        write_file(&dir, "sample.hdr", &encode_image(&rgb32f, image::ImageFormat::Hdr));
        write_file(&dir, "sample.ff", &encode_image(&rgba16, image::ImageFormat::Farbfeld));
        write_file(&dir, "sample.ppm", &encode_image(&rgb, image::ImageFormat::Pnm));
        write_file(&dir, "sample.tga", &encode_image(&rgba, image::ImageFormat::Tga));

        // Minimal valid static JXL codestream.
        write_file(
            &dir,
            "static.jxl",
            &[
                0xff, 0x0a, 0x30, 0x54, 0x10, 0x09, 0x08, 0x06, 0x01, 0x00, 0x78, 0x00, 0x4b, 0x38, 0x41, 0x3c, 0xb6,
                0x3a, 0x51, 0xfe, 0x00, 0x47, 0x1e, 0xa0, 0x85, 0xb8, 0x27, 0x1a, 0x48, 0x45, 0x84, 0x1b, 0x71, 0x4f,
                0xa8, 0x3e, 0x8e, 0x30, 0x03, 0x92, 0x84, 0x01,
            ],
        );

        // Minimal valid 1x1 static AVIF.
        write_file(
            &dir,
            "static.avif",
            &[
                0x00, 0x00, 0x00, 0x20, 0x66, 0x74, 0x79, 0x70, 0x61, 0x76, 0x69, 0x66, 0x00, 0x00, 0x00, 0x00, 0x61,
                0x76, 0x69, 0x66, 0x6d, 0x69, 0x66, 0x31, 0x6d, 0x69, 0x61, 0x66, 0x4d, 0x41, 0x31, 0x41, 0x00, 0x00,
                0x00, 0xf2, 0x6d, 0x65, 0x74, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x28, 0x68, 0x64, 0x6c,
                0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x70, 0x69, 0x63, 0x74, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6c, 0x69, 0x62, 0x61, 0x76, 0x69, 0x66, 0x00, 0x00,
                0x00, 0x00, 0x0e, 0x70, 0x69, 0x74, 0x6d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x1e,
                0x69, 0x6c, 0x6f, 0x63, 0x00, 0x00, 0x00, 0x00, 0x44, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00,
                0x01, 0x00, 0x00, 0x01, 0x1a, 0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x28, 0x69, 0x69, 0x6e, 0x66,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x1a, 0x69, 0x6e, 0x66, 0x65, 0x02, 0x00, 0x00,
                0x00, 0x00, 0x01, 0x00, 0x00, 0x61, 0x76, 0x30, 0x31, 0x43, 0x6f, 0x6c, 0x6f, 0x72, 0x00, 0x00, 0x00,
                0x00, 0x6a, 0x69, 0x70, 0x72, 0x70, 0x00, 0x00, 0x00, 0x4b, 0x69, 0x70, 0x63, 0x6f, 0x00, 0x00, 0x00,
                0x14, 0x69, 0x73, 0x70, 0x65, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
                0x00, 0x00, 0x00, 0x10, 0x70, 0x69, 0x78, 0x69, 0x00, 0x00, 0x00, 0x00, 0x03, 0x08, 0x08, 0x08, 0x00,
                0x00, 0x00, 0x0c, 0x61, 0x76, 0x31, 0x43, 0x81, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x13, 0x63, 0x6f,
                0x6c, 0x72, 0x6e, 0x63, 0x6c, 0x78, 0x00, 0x01, 0x00, 0x0d, 0x00, 0x06, 0x80, 0x00, 0x00, 0x00, 0x17,
                0x69, 0x70, 0x6d, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x04, 0x01, 0x02,
                0x83, 0x04, 0x00, 0x00, 0x00, 0x1f, 0x6d, 0x64, 0x61, 0x74, 0x12, 0x00, 0x0a, 0x07, 0x38, 0x00, 0x06,
                0x10, 0x10, 0xd0, 0x69, 0x32, 0x0a, 0x1f, 0xf0, 0x3f, 0xff, 0xff, 0xc4, 0x00, 0x00, 0xaf, 0x70,
            ],
        );

        // Plain text starting with "P1" must not be misidentified as PNM.
        write_file(&dir, "notes.txt", b"P1: fix bug\n");

        for name in [
            "static.jxl",
            "static.avif",
            "sample.qoi",
            "sample.exr",
            "sample.hdr",
            "sample.ff",
            "sample.ppm",
            "sample.tga",
        ] {
            let path = StrictPath::from(dir.path().join(name));
            assert!(
                matches!(Media::identify(&path), Some(Media::Image { .. })),
                "expected {name} to be identified as Media::Image"
            );
        }

        let text_path = StrictPath::from(dir.path().join("notes.txt"));
        assert_eq!(None, Media::identify(&text_path));
    }

    #[test]
    fn identifies_svg() {
        let dir = tempfile::tempdir().unwrap();
        write_file(&dir, "icon.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>");
        let path = StrictPath::from(dir.path().join("icon.svg"));
        assert!(matches!(Media::identify(&path), Some(Media::Svg { .. })));
    }

    #[cfg(feature = "audio")]
    fn ebml_bytes(header: &[u8]) -> Vec<u8> {
        let mut buf = vec![0; 260];
        buf[..header.len()].copy_from_slice(header);
        buf
    }

    #[cfg(feature = "audio")]
    #[test_case("sample.aac", vec![0xFF, 0xF1, 0x50, 0x80, 0x00, 0x1F, 0xFC], true ; "aac")]
    #[test_case("sample.aiff", b"FORM\x00\x00\x00\x04AIFF".to_vec(), true ; "aiff")]
    #[test_case("sample.aifc", b"FORM\x00\x00\x00\x04AIFC".to_vec(), true ; "aifc")]
    #[test_case("sample.caf", b"caff\x00\x01\x00\x00".to_vec(), true ; "caf")]
    #[test_case("book.m4b", b"\x00\x00\x00\x14ftypisom\x00\x00\x02\x00isom".to_vec(), true ; "m4b")]
    #[test_case("ring.m4r", b"\x00\x00\x00\x14ftypisom\x00\x00\x02\x00isom".to_vec(), true ; "m4r")]
    #[test_case("track.mka", ebml_bytes(b"\x1A\x45\xDF\xA3\x93\x42\x82\x88matroska"), true ; "mka")]
    #[test_case("track.weba", ebml_bytes(b"\x1A\x45\xDF\xA3\x93\x42\x82\x84webm"), true ; "weba")]
    #[test_case("sample.mp2", vec![0xFF, 0xFD, 0x00, 0x00], true ; "mp2")]
    #[test_case("sample.ogg", b"OggS\x00\x02\x00\x00".to_vec(), true ; "ogg")]
    #[test_case("sample.oga", b"OggS\x00\x02\x00\x00".to_vec(), true ; "oga")]
    #[test_case("video.ogv", b"OggS\x00\x02\x00\x00".to_vec(), false ; "ogv_not_audio")]
    fn identifies_extra_audio_formats(name: &str, bytes: Vec<u8>, expected: bool) {
        let dir = tempfile::tempdir().unwrap();
        write_file(&dir, name, &bytes);
        let path = StrictPath::from(dir.path().join(name));
        assert_eq!(expected, matches!(Media::identify(&path), Some(Media::Audio { .. })));
    }

    #[cfg(feature = "video")]
    fn mpeg_ts_bytes(offset: usize, stride: usize) -> Vec<u8> {
        let mut buf = vec![0; offset + stride * 3];
        for i in 0..3 {
            buf[offset + i * stride] = 0x47;
        }
        buf
    }

    #[cfg(feature = "video")]
    #[test_case("sample.ts", mpeg_ts_bytes(0, 188), true ; "mpeg_ts")]
    #[test_case("sample.m2ts", mpeg_ts_bytes(4, 192), true ; "bdav_m2ts")]
    #[test_case("not-a-video.ts", b"export const answer: number = 42;".to_vec(), false ; "typescript_not_video")]
    #[test_case("sample.ogv", b"OggS\x00\x02\x00\x00".to_vec(), true ; "ogv")]
    #[test_case("theora.ogg", b"OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x2a\x80theora".to_vec(), true ; "ogg_theora")]
    #[test_case("sample.mxf", vec![0x06, 0x0E, 0x2B, 0x34, 0x02, 0x05, 0x01, 0x01, 0x0D, 0x01, 0x02, 0x01, 0x01, 0x02, 0x04, 0x00], true ; "mxf")]
    #[test_case("sample.rm", b".RMF\x00\x00\x00\x12".to_vec(), true ; "rm")]
    #[test_case("sample.rmvb", b".RMF\x00\x00\x00\x12".to_vec(), true ; "rmvb")]
    #[test_case("sample.3gp", b"\x00\x00\x00\x14ftyp3gp6\x00\x00\x01\x00".to_vec(), true ; "3gp")]
    #[test_case("sample.3g2", b"\x00\x00\x00\x14ftyp3g2a\x00\x00\x01\x00".to_vec(), true ; "3g2")]
    #[test_case("sample.ivf", b"DKIF\x00\x00\x20\x00VP80".to_vec(), true ; "ivf")]
    fn identifies_extra_video_formats(name: &str, bytes: Vec<u8>, expected: bool) {
        let dir = tempfile::tempdir().unwrap();
        write_file(&dir, name, &bytes);
        let path = StrictPath::from(dir.path().join(name));
        let expected_video = expected && crate::prelude::video_available();
        assert_eq!(
            expected_video,
            matches!(Media::identify(&path), Some(Media::Video { .. }))
        );
    }

    #[test]
    fn source_filter_is_preserved_across_kind_and_placeholder_changes() {
        let filter = SourceFilter {
            audio: false,
            video: true,
            image: false,
        };
        let mut source = Source::new_path(StrictPath::new(format!("{}/foo", placeholder::PLAYLIST)));
        source.set_filter(filter);

        let filled = source.fill_placeholders(&StrictPath::new("/tmp"));
        assert_eq!(filter, filled.filter());

        source.set_kind(SourceKind::Glob);
        assert_eq!(filter, source.filter());

        let filled_glob = source.fill_placeholders(&StrictPath::new("/tmp"));
        assert_eq!(filter, filled_glob.filter());
    }

    #[cfg(all(feature = "audio", feature = "video"))]
    #[test]
    fn source_filter_controls_pick_one_all_for_sources_and_is_outdated() {
        let path = StrictPath::new("/mixed");
        let img = Media::Image {
            path: StrictPath::new("/mixed/01.png"),
        };
        let aud = Media::Audio {
            path: StrictPath::new("/mixed/02.mp3"),
        };
        let vid = Media::Video {
            path: StrictPath::new("/mixed/03.mp4"),
        };

        let mut collection = Collection::default();
        let base = Source::new_path(path.clone());
        collection.insert(base.clone(), img.clone());
        collection.insert(base.clone(), aud.clone());
        collection.insert(base.clone(), vid.clone());

        let mut audio_only = Source::new_path(path.clone());
        audio_only.set_filter(SourceFilter {
            audio: true,
            video: false,
            image: false,
        });

        let mut seq_video_only = Source::new_path(path.clone());
        seq_video_only.set_order(SourceOrder::Sequential);
        seq_video_only.set_filter(SourceFilter {
            audio: false,
            video: true,
            image: false,
        });

        // Random source with audio-only filter only picks audio.
        let audio_sources = vec![audio_only.clone()];
        assert_eq!(
            Some(aud.clone()),
            collection.pick_one(&audio_sources, HashSet::new(), None)
        );
        assert_eq!(BTreeSet::from([&aud]), collection.all_for_sources(&audio_sources));
        assert!(!collection.is_outdated(&aud, &audio_sources));
        assert!(collection.is_outdated(&img, &audio_sources));
        assert!(collection.is_outdated(&vid, &audio_sources));

        // Sequential source with video-only filter only picks video.
        let video_sources = vec![seq_video_only.clone()];
        assert_eq!(
            Some(vid.clone()),
            collection.pick_one(&video_sources, HashSet::new(), None)
        );
        assert_eq!(BTreeSet::from([&vid]), collection.all_for_sources(&video_sources));
        assert!(!collection.is_outdated(&vid, &video_sources));
        assert!(collection.is_outdated(&aud, &video_sources));
        assert!(collection.is_outdated(&img, &video_sources));

        // Same path in two sources with different filters combines both allowed sets.
        let combined = vec![audio_only, seq_video_only];
        assert_eq!(BTreeSet::from([&aud, &vid]), collection.all_for_sources(&combined));
        assert!(!collection.is_outdated(&aud, &combined));
        assert!(!collection.is_outdated(&vid, &combined));
        assert!(collection.is_outdated(&img, &combined));

        // All types disabled yields nothing.
        let mut none_allowed = Source::new_path(path);
        none_allowed.set_filter(SourceFilter {
            audio: false,
            video: false,
            image: false,
        });
        let none_sources = vec![none_allowed];
        assert_eq!(None, collection.pick_one(&none_sources, HashSet::new(), None));
        assert!(collection.all_for_sources(&none_sources).is_empty());
        assert!(collection.is_outdated(&img, &none_sources));
        assert!(collection.is_outdated(&aud, &none_sources));
        assert!(collection.is_outdated(&vid, &none_sources));
    }

    #[test]
    fn recursive_path_source_scans_subfolders_and_uses_distinct_key() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().join("top.svg");
        let nested_dir = dir.path().join("sub").join("deep");
        std::fs::create_dir_all(&nested_dir).unwrap();
        let nested = nested_dir.join("nested.svg");

        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        std::fs::write(&top, svg).unwrap();
        std::fs::write(&nested, svg).unwrap();

        let scan_all = |source: &Source| -> Vec<StrictPath> {
            let mut pending = vec![Scan::Source {
                source: source.clone(),
                original_source: None,
                playlist: None,
                context: RefreshContext::Manual,
            }];
            let mut found = Vec::new();
            while let Some(scan) = pending.pop() {
                for next in Collection::find(scan) {
                    match next {
                        Scan::Found { media, .. } => found.push(media.path().clone()),
                        other => pending.push(other),
                    }
                }
            }
            found.sort();
            found
        };

        let non_recursive = Source::new_path(StrictPath::from(dir.path()));
        let mut recursive = Source::new_path(StrictPath::from(dir.path()));
        recursive.set_recursive(true);

        assert_ne!(non_recursive.key(), recursive.key());

        let non_recursive_found = scan_all(&non_recursive);
        assert_eq!(1, non_recursive_found.len());
        assert_eq!(StrictPath::from(top.as_path()).normalized(), non_recursive_found[0]);

        let recursive_found = scan_all(&recursive);
        assert_eq!(2, recursive_found.len());
        assert!(recursive_found.contains(&StrictPath::from(top.as_path()).normalized()));
        assert!(recursive_found.contains(&StrictPath::from(nested.as_path()).normalized()));

        // Re-selecting Path keeps the recursive flag intact.
        recursive.set_kind(SourceKind::Path);
        assert!(recursive.recursive());

        // fill_placeholders preserves recursive flag.
        let mut placeholder_source = Source::new_path(StrictPath::new(format!("{}/foo", placeholder::PLAYLIST)));
        placeholder_source.set_recursive(true);
        assert!(
            placeholder_source
                .fill_placeholders(&StrictPath::new("/tmp"))
                .recursive()
        );
    }

    #[test]
    fn sequential_order_uses_case_insensitive_natural_sorting() {
        let mut paths = vec![
            StrictPath::new("/show/Season 10/ep1.png"),
            StrictPath::new("/show/Season 2/ep10.png"),
            StrictPath::new("/show/Season 2/ep2.png"),
            StrictPath::new("/show/Season 2/ep02.png"),
            StrictPath::new("/show/season 2/ep1.png"),
            StrictPath::new("/show-2/ep1.png"),
            StrictPath::new("/show/a_999999999999999999999999999999.png"),
            StrictPath::new("/show/a_1000000000000000000000000000000.png"),
            StrictPath::new("/show/B.png"),
            StrictPath::new("/show/a.png"),
        ];

        paths.sort_by(natural_cmp_path);

        let raw: Vec<_> = paths.iter().map(StrictPath::raw_ref).collect();
        assert_eq!(
            vec![
                "/show/a.png",
                "/show/a_999999999999999999999999999999.png",
                "/show/a_1000000000000000000000000000000.png",
                "/show/B.png",
                "/show/season 2/ep1.png",
                "/show/Season 2/ep02.png",
                "/show/Season 2/ep2.png",
                "/show/Season 2/ep10.png",
                "/show/Season 10/ep1.png",
                "/show-2/ep1.png",
            ],
            raw
        );
    }

    #[test]
    fn disabled_source_is_excluded_from_playback_and_preserved_across_changes() {
        let path_a = StrictPath::new("/a");
        let path_b = StrictPath::new("/b");
        let img_a = Media::Image {
            path: StrictPath::new("/a/1.png"),
        };
        let img_b = Media::Image {
            path: StrictPath::new("/b/1.png"),
        };

        let mut source_a = Source::new_path(path_a);
        let mut source_b = Source::new_path(path_b);
        source_b.set_order(SourceOrder::Sequential);

        let mut collection = Collection::default();
        collection.insert(source_a.clone(), img_a.clone());
        collection.insert(source_b.clone(), img_b.clone());

        source_a.set_enabled(false);
        let sources = vec![source_a.clone(), source_b];

        assert_eq!(Some(img_b.clone()), collection.pick_one(&sources, HashSet::new(), None));
        assert_eq!(BTreeSet::from([&img_b]), collection.all_for_sources(&sources));
        assert!(collection.is_outdated(&img_a, &sources));
        assert!(!collection.is_outdated(&img_b, &sources));

        // Disabled state is preserved across kind and placeholder updates.
        let mut placeholder = Source::new_path(StrictPath::new(format!("{}/foo", placeholder::PLAYLIST)));
        placeholder.set_enabled(false);
        assert!(!placeholder.fill_placeholders(&StrictPath::new("/tmp")).enabled());
        placeholder.set_kind(SourceKind::Glob);
        assert!(!placeholder.enabled());
        assert!(!placeholder.fill_placeholders(&StrictPath::new("/tmp")).enabled());
    }

    #[test]
    fn scan_source_key_uses_original_source_when_present() {
        let glob = Source::new_glob("/media/*.png".to_string());
        let file = Source::new_path(StrictPath::new("/media/01.png"));
        let media = Media::Image {
            path: StrictPath::new("/media/01.png"),
        };

        let plain = Scan::Source {
            source: file.clone(),
            original_source: None,
            playlist: None,
            context: RefreshContext::Launch,
        };
        assert_eq!(file.key(), plain.source_key());

        let from_glob = Scan::Source {
            source: file.clone(),
            original_source: Some(glob.clone()),
            playlist: None,
            context: RefreshContext::Launch,
        };
        assert_eq!(glob.key(), from_glob.source_key());

        let identify = Scan::Identify {
            source: glob.clone(),
            path: StrictPath::new("/media/01.png"),
            context: RefreshContext::Launch,
        };
        assert_eq!(glob.key(), identify.source_key());

        let identify_seq = Scan::IdentifySequential {
            source: glob.clone(),
            paths: VecDeque::from([StrictPath::new("/media/01.png")]),
            context: RefreshContext::Launch,
        };
        assert_eq!(glob.key(), identify_seq.source_key());

        let found = Scan::Found {
            source: glob.clone(),
            media: media.clone(),
            context: RefreshContext::Launch,
        };
        assert_eq!(glob.key(), found.source_key());

        let prune = Scan::Prune {
            source: glob.clone(),
            missing: vec![media],
            context: RefreshContext::Automatic,
        };
        assert_eq!(glob.key(), prune.source_key());
    }

    #[cfg(unix)]
    #[test]
    fn scanning_broken_and_cyclic_symlinks_terminates_while_valid_symlinks_work() {
        let dir = tempfile::tempdir().unwrap();
        write_gif(&dir, "real.gif");
        write_gif(&dir, "nested/inside.gif");

        let broken = dir.path().join("broken.gif");
        std::os::unix::fs::symlink(dir.path().join("missing.gif"), &broken).unwrap();
        assert!(scan_source(Source::new_path(StrictPath::from(broken.as_path()))).is_empty());

        let cycle_a = dir.path().join("cycle_a");
        let cycle_b = dir.path().join("cycle_b");
        std::os::unix::fs::symlink(&cycle_b, &cycle_a).unwrap();
        std::os::unix::fs::symlink(&cycle_a, &cycle_b).unwrap();
        assert!(scan_source(Source::new_path(StrictPath::from(cycle_a.as_path()))).is_empty());

        let file_link = dir.path().join("file_link.gif");
        std::os::unix::fs::symlink(dir.path().join("real.gif"), &file_link).unwrap();
        assert_eq!(
            1,
            drain_scans(scan_source(Source::new_path(StrictPath::from(file_link.as_path())))).len()
        );

        let dir_link = dir.path().join("dir_link");
        std::os::unix::fs::symlink(dir.path().join("nested"), &dir_link).unwrap();
        assert_eq!(
            1,
            drain_scans(scan_source(Source::new_path(StrictPath::from(dir_link.as_path())))).len()
        );
    }

    #[test]
    fn sequential_directory_chunks_inline_identification_without_losing_first_match() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..(MAX_INLINE_IDENTIFY + 4) {
            write_file(&dir, &format!("{i:02}_note.txt"), b"not media");
        }
        write_gif(&dir, "90_first.gif");
        write_gif(&dir, "91_second.gif");

        let mut source = Source::new_path(StrictPath::from(dir.path()));
        source.set_order(SourceOrder::Sequential);

        // First scan step stops after MAX_INLINE_IDENTIFY non-media files and yields one continuation.
        let first_step = scan_source(source);
        assert_eq!(1, first_step.len());
        let next = match first_step.into_iter().next() {
            Some(scan @ Scan::IdentifySequential { .. }) => scan,
            other => panic!("expected Scan::IdentifySequential, got {other:?}"),
        };

        // Second step finds the first media item in order and queues the remaining file for identification.
        let second_step = Collection::find(next);
        match second_step.first() {
            Some(Scan::Found { media, .. }) => {
                assert_eq!(Some("90_first.gif".to_string()), media.path().leaf());
            }
            other => panic!("expected first scan to be Scan::Found, got {other:?}"),
        }
        assert_eq!(2, drain_scans(second_step).len());
    }
}
