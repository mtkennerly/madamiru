use std::collections::{BTreeSet, HashMap, HashSet};

use itertools::Itertools;

use crate::{lang, path::StrictPath};

mod placeholder {
    pub const PLAYLIST: &str = "<playlist>";
}

pub fn fill_placeholders_in_path(path: &StrictPath, playlist: Option<&StrictPath>) -> StrictPath {
    let playlist = playlist
        .and_then(|x| x.parent_if_file().ok())
        .unwrap_or_else(StrictPath::cwd);
    path.replace_raw_prefix(placeholder::PLAYLIST, playlist.raw_ref())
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
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn next(&self) -> Self {
        match self {
            Self::Random => Self::Sequential,
            Self::Sequential => Self::Random,
        }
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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceKey {
    Path(StrictPath),
    Glob(String),
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Path {
        path: StrictPath,
        #[serde(default, skip_serializing_if = "SourceOrder::is_default")]
        order: SourceOrder,
    },
    Glob {
        pattern: String,
        #[serde(default, skip_serializing_if = "SourceOrder::is_default")]
        order: SourceOrder,
    },
}

impl Source {
    pub fn new_path(path: StrictPath) -> Self {
        Self::Path {
            path,
            order: SourceOrder::default(),
        }
    }

    pub fn new_glob(pattern: String) -> Self {
        Self::Glob {
            pattern,
            order: SourceOrder::default(),
        }
    }

    pub fn key(&self) -> SourceKey {
        match self {
            Self::Path { path, .. } => SourceKey::Path(path.clone()),
            Self::Glob { pattern, .. } => SourceKey::Glob(pattern.clone()),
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

    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Path { .. } => SourceKind::Path,
            Self::Glob { .. } => SourceKind::Glob,
        }
    }

    pub fn set_kind(&mut self, kind: SourceKind) {
        let raw = self.raw().to_string();
        let order = self.order();

        match kind {
            SourceKind::Path => {
                *self = Self::Path {
                    path: StrictPath::new(raw),
                    order,
                };
            }
            SourceKind::Glob => {
                *self = Self::Glob { pattern: raw, order };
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
            Self::Path { path, order } => Self::Path {
                path: fill_placeholders_in_path(path, Some(playlist)),
                order: *order,
            },
            Self::Glob { pattern, order } => Self::Glob {
                pattern: match pattern.strip_prefix(placeholder::PLAYLIST) {
                    Some(suffix) => format!("{}{}", playlist.render(), suffix),
                    None => pattern.clone(),
                },
                order: *order,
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
            order: SourceOrder::default(),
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
    Found {
        source: Source,
        media: Media,
        context: RefreshContext,
    },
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
pub enum AnimatedImage {
    Apng,
    Gif,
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
        kind: AnimatedImage,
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
            Self::AnimatedImage { path, .. } => path,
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

        #[allow(clippy::unnecessary_lazy_evaluations)]
        let mime = infer::get_from_path(&inferrable)
            .map_err(|e| {
                log::error!("Error inferring file type: {path:?} | {e:?}");
                e
            })
            .ok()
            .flatten()
            .map(|x| Mime::Pure(x.mime_type()))
            .or_else(|| {
                #[cfg(target_os = "windows")]
                {
                    None
                }
                #[cfg(not(target_os = "windows"))]
                {
                    tree_magic_mini::from_filepath(&inferrable).map(Mime::Database)
                }
            })
            .or_else(|| mime_guess::from_path(&inferrable).first().map(Mime::Extension));

        log::debug!("Inferred file type '{mime:?}': {path:?}");

        mime.and_then(|mime| {
            let mime = mime.essence();

            let extension = path.file_extension().map(|x| x.to_lowercase());

            #[cfg(feature = "video")]
            if mime.starts_with("video/") && extension.as_ref().is_none_or(|ext| ext != "m4a") {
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

            match mime {
                #[cfg(feature = "audio")]
                "audio/mpeg" | "audio/m4a" | "audio/opus" | "audio/x-flac" | "audio/x-wav" => Some(Self::Audio {
                    path: path.normalized(),
                }),
                #[cfg(feature = "audio")]
                "video/mp4" if extension.as_ref().is_some_and(|ext| ext == "m4a") => Some(Self::Audio {
                    path: path.normalized(),
                }),
                "image/bmp" | "image/jpeg" | "image/tiff" | "image/vnd.microsoft.icon" | "image/webp" => {
                    Some(Self::Image {
                        path: path.normalized(),
                    })
                }
                "image/png" => {
                    if is_animated_png(path) {
                        Some(Self::AnimatedImage {
                            path: path.normalized(),
                            kind: AnimatedImage::Apng,
                        })
                    } else {
                        Some(Self::Image {
                            path: path.normalized(),
                        })
                    }
                }
                "image/gif" => Some(Self::AnimatedImage {
                    path: path.normalized(),
                    kind: AnimatedImage::Gif,
                }),
                "image/svg+xml" => Some(Self::Svg {
                    path: path.normalized(),
                }),
                "text/xml" if extension.as_ref().is_some_and(|ext| ext == "svg") => Some(Self::Svg {
                    path: path.normalized(),
                }),
                _ => None,
            }
        })
    }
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
    }

    pub fn prune(&mut self, sources: &[Source]) {
        let keys: HashSet<_> = sources.iter().map(Source::key).collect();
        self.media.retain(|k, _| keys.contains(k));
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
                    .unwrap_or_else(StrictPath::cwd);

                let filled = source.fill_placeholders(&basis);
                let original_source = original_source.unwrap_or(source);

                match filled {
                    Source::Path { path, .. } => {
                        if path.is_file() {
                            log::debug!("Source is file: {path:?}");
                            vec![Scan::Identify {
                                path,
                                source: original_source,
                                context,
                            }]
                        } else if path.is_dir() {
                            log::debug!("Source is directory: {path:?}");
                            let mut files: Vec<_> =
                                path.joined("*").glob().into_iter().filter(|x| x.is_file()).collect();
                            match original_source.order() {
                                SourceOrder::Random => files
                                    .into_iter()
                                    .map(|file| {
                                        log::debug!("Found file from directory: {file:?} <- {path:?}");
                                        Scan::Identify {
                                            path: file,
                                            source: original_source.clone(),
                                            context,
                                        }
                                    })
                                    .collect(),
                                SourceOrder::Sequential => {
                                    files.sort();
                                    let mut scans = Vec::with_capacity(files.len());
                                    let mut found_first = false;
                                    for file in files {
                                        log::debug!("Found file from directory: {file:?} <- {path:?}");
                                        if !found_first {
                                            if let Some(media) = Media::identify(&file) {
                                                scans.push(Scan::Found {
                                                    media,
                                                    source: original_source.clone(),
                                                    context,
                                                });
                                                found_first = true;
                                            }
                                        } else {
                                            scans.push(Scan::Identify {
                                                path: file,
                                                source: original_source.clone(),
                                                context,
                                            });
                                        }
                                    }
                                    scans
                                }
                            }
                        } else if path.is_symlink() {
                            log::debug!("Source is symlink: {path:?}");
                            match path.interpreted() {
                                Ok(target) => {
                                    log::debug!("Found target from symlink: {target:?} <- {path:?}");
                                    vec![Scan::Source {
                                        source: Source::new_path(target),
                                        original_source: Some(original_source),
                                        playlist,
                                        context,
                                    }]
                                }
                                Err(error) => {
                                    log::error!("Failed to traverse symlink: {path:?} | {error:?}");
                                    vec![]
                                }
                            }
                        } else {
                            log::debug!("Source is unknown path: {path:?}");
                            vec![]
                        }
                    }
                    Source::Glob { pattern, .. } => StrictPath::new(pattern.clone())
                        .glob()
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
                        .collect(),
                }
            }
            Scan::Identify { path, source, context } => match Media::identify(&path) {
                Some(media) => vec![Scan::Found { media, source, context }],
                None => vec![],
            },
            Scan::Found { media, source, context } => vec![Scan::Found { media, source, context }],
        }
    }

    pub fn insert(&mut self, source: Source, media: Media) {
        self.media.entry(source.key()).or_default().insert(media);
    }

    fn ordered_media(&self, source: &Source) -> Vec<&Media> {
        let Some(media) = self.media.get(&source.key()) else {
            return vec![];
        };
        let mut items: Vec<_> = media.iter().collect();
        items.sort_by_key(|m| m.path());
        items
    }

    pub fn one_new(&self, sources: &[Source], old: HashSet<&Media>, current: Option<&Media>) -> Option<Media> {
        use rand::seq::SliceRandom;

        let is_eligible = |media: &&Media| !self.errored.contains(*media) && !old.contains(*media);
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
                        candidates.extend(media.iter().filter(|m| is_eligible(m)));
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
            .filter_map(|source| self.media.get(&source.key()))
            .flatten()
            .unique()
            .collect()
    }
}

fn is_animated_png(path: &StrictPath) -> bool {
    let reader = match path.open_buffered() {
        Ok(handle) => handle,
        Err(e) => {
            log::error!("Unable to open PNG: {e:?}");
            return false;
        }
    };

    let decoder = png::Decoder::new(reader);

    let reader = match decoder.read_info() {
        Ok(reader) => reader,
        Err(e) => {
            log::error!("Unable to decode PNG: {e:?}");
            return false;
        }
    };

    let info = reader.info();

    info.is_animated()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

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

        assert_eq!(Some(m1.clone()), collection.one_new(&sources, HashSet::new(), None));
        assert_eq!(
            Some(m2.clone()),
            collection.one_new(&sources, HashSet::from([&m1]), Some(&m1))
        );
        assert_eq!(
            Some(m3.clone()),
            collection.one_new(&sources, HashSet::from([&m2]), Some(&m2))
        );
        assert_eq!(
            Some(m1.clone()),
            collection.one_new(&sources, HashSet::from([&m3]), Some(&m3))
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

        assert_eq!(Some(a1.clone()), collection.one_new(&sources, HashSet::new(), None));
        assert_eq!(
            Some(a2.clone()),
            collection.one_new(&sources, HashSet::from([&a1]), Some(&a1))
        );
        assert_eq!(
            Some(b1.clone()),
            collection.one_new(&sources, HashSet::from([&a2]), Some(&a2))
        );
        assert_eq!(
            Some(a1.clone()),
            collection.one_new(&sources, HashSet::from([&b1]), Some(&b1))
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
            collection.one_new(&sources, HashSet::from([&a1]), Some(&a1))
        );
    }
}
