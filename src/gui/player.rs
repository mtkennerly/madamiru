#[cfg(feature = "audio")]
mod audio;
mod image;

use std::{sync::Arc, time::Duration};

#[cfg(feature = "audio")]
use iced::widget::{Scrollable, rule};
use iced::{
    Alignment, Length, alignment, padding,
    widget::{Image, Responsive, Svg, mouse_area, space},
};
use iced_moving_picture::{self as moving_picture, moving_picture};

#[cfg(feature = "video")]
use gstreamer::prelude::ElementExtManual;

use crate::{
    gui::{
        button,
        common::{EditDirection, Message, Step},
        grid,
        icon::Icon,
        style,
        widget::{Column, Container, Element, Row, Stack, text},
    },
    lang,
    media::Media,
    path::StrictPath,
    prelude::{timestamp_hhmmss, timestamp_mmss},
    resource::{
        config::{self, Playback, VisualizerEffect},
        playlist::{ContentFit, Orientation, OrientationLimit},
        visualizer::CustomVisualizers,
    },
};

#[cfg(feature = "audio")]
use crate::gui::widget::{DropDown, checkbox};

const IMAGE_STEP: Duration = Duration::from_secs(2);
#[cfg(feature = "audio")]
const AUDIO_STEP: Duration = Duration::from_secs(10);
#[cfg(feature = "video")]
const VIDEO_STEP: Duration = Duration::from_secs(10);
#[cfg(feature = "video")]
const VIDEO_SEEK_ACCURATE: bool = false;

fn timestamps<'a>(current: Duration, total: Duration, compact: bool) -> Element<'a> {
    let current = current.as_secs();
    let total = total.as_secs();

    let (current, total) = if total > 60 * 60 {
        (timestamp_hhmmss(current), timestamp_hhmmss(total))
    } else {
        (timestamp_mmss(current), timestamp_mmss(total))
    };

    let size = if compact { 12 } else { 14 };

    Row::new()
        .push(text(current).size(size))
        .push(space::horizontal())
        .push(text(total).size(size))
        .into()
}

fn wrapping_seek(position: Duration, total: Duration) -> Duration {
    Duration::new(
        position.as_secs().checked_rem(total.as_secs()).unwrap_or(0),
        position.subsec_nanos().checked_rem(total.subsec_nanos()).unwrap_or(0),
    )
}

fn wrapping_seek_relative(position: Duration, total: Duration, offset: f64) -> Duration {
    let target = wrapping_seek(position, total);
    Duration::from_secs_f64(target.as_secs_f64() * offset)
}

#[cfg(feature = "video")]
fn build_video(uri: &url::Url) -> Result<iced_video_player::Video, iced_video_player::Error> {
    // Based on `iced_video_player::Video::new`,
    // but without a text sink so that the built-in subtitle functionality triggers.

    use gstreamer as gst;
    use gstreamer_app as gst_app;
    use gstreamer_app::prelude::*;

    if !crate::prelude::video_available() {
        return Err(iced_video_player::Error::Bus);
    }

    gst::init()?;

    let pipeline = format!(
        r#"playbin uri="{}" video-sink="videoscale ! videoconvert ! appsink name=iced_video drop=true caps=video/x-raw,format=NV12,pixel-aspect-ratio=1/1""#,
        uri.as_str()
    );
    let pipeline = gst::parse::launch(pipeline.as_ref())?
        .downcast::<gstreamer::Pipeline>()
        .map_err(|_| iced_video_player::Error::Cast)?;

    let video_sink: gst::Element = pipeline.property("video-sink");
    let pad = video_sink.pads().first().cloned().unwrap();
    let pad = pad.dynamic_cast::<gst::GhostPad>().unwrap();
    let bin = pad.parent_element().unwrap().downcast::<gst::Bin>().unwrap();
    let video_sink = bin.by_name("iced_video").unwrap();
    let video_sink = video_sink.downcast::<gst_app::AppSink>().unwrap();

    iced_video_player::Video::from_gst_pipeline(pipeline, video_sink, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(pub usize);

pub type LoadId = u64;

pub fn next_load_id() -> LoadId {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub enum PreparedMedia {
    Image(iced::widget::image::Handle),
    Svg(iced::widget::svg::Handle),
    AnimatedImage(moving_picture::Frames),
    #[cfg(feature = "audio")]
    Audio {
        source: audio::CustomSymphoniaSource,
        duration: Duration,
    },
    #[cfg(feature = "video")]
    Video(iced_video_player::Video),
}

pub enum LoadOutcome {
    Ready(PreparedMedia),
    Missing,
    Error(String),
}

#[derive(Clone)]
pub struct LoadedMedia(Arc<std::sync::Mutex<Option<LoadOutcome>>>);

impl std::fmt::Debug for LoadedMedia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoadedMedia(..)")
    }
}

impl LoadedMedia {
    pub fn new(outcome: LoadOutcome) -> Self {
        Self(Arc::new(std::sync::Mutex::new(Some(outcome))))
    }

    pub fn take(&self) -> Option<LoadOutcome> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Performs blocking file I/O, image decoding, audio probing, or GStreamer pipeline
/// initialization on a worker thread so the GUI thread stays responsive.
pub fn prepare_media(media: &Media) -> LoadOutcome {
    if !media.path().is_file() {
        return LoadOutcome::Missing;
    }

    match media {
        Media::Image { path } => match Player::load_image(path) {
            Ok(handle) => LoadOutcome::Ready(PreparedMedia::Image(handle)),
            Err(e) => LoadOutcome::Error(e.message()),
        },
        Media::Svg { path } => match Player::load_svg(path) {
            Ok(handle) => LoadOutcome::Ready(PreparedMedia::Svg(handle)),
            Err(e) => LoadOutcome::Error(e.message()),
        },
        Media::AnimatedImage { path } => match Player::load_moving_picture(path) {
            Ok(frames) => LoadOutcome::Ready(PreparedMedia::AnimatedImage(frames)),
            Err(e) => LoadOutcome::Error(e.message()),
        },
        #[cfg(feature = "audio")]
        Media::Audio { path } => match Player::open_audio_source(path) {
            Ok((source, duration)) => LoadOutcome::Ready(PreparedMedia::Audio { source, duration }),
            Err(e) => LoadOutcome::Error(e.message()),
        },
        #[cfg(feature = "video")]
        Media::Video { path } => match Player::load_video(path) {
            Ok(video) => LoadOutcome::Ready(PreparedMedia::Video(video)),
            Err(e) => LoadOutcome::Error(e.message()),
        },
    }
}

#[derive(Debug)]
pub enum Error {
    #[cfg(feature = "audio")]
    Audio(String),
    Image(String),
    Io(Arc<std::io::Error>),
    Path(crate::path::StrictPathError),
    #[cfg(feature = "video")]
    Url,
    #[cfg(feature = "video")]
    Video(iced_video_player::Error),
}

impl Error {
    pub fn message(&self) -> String {
        match self {
            #[cfg(feature = "audio")]
            Self::Audio(error) => error.to_string(),
            Self::Image(error) => error.to_string(),
            Self::Io(error) => error.to_string(),
            Self::Path(error) => format!("{error:?}"),
            #[cfg(feature = "video")]
            Self::Url => "URL".to_string(),
            #[cfg(feature = "video")]
            Self::Video(error) => error.to_string(),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(value: std::io::Error) -> Self {
        Self::Io(Arc::new(value))
    }
}

impl From<Arc<std::io::Error>> for Error {
    fn from(value: Arc<std::io::Error>) -> Self {
        Self::Io(value)
    }
}

impl From<crate::path::StrictPathError> for Error {
    fn from(value: crate::path::StrictPathError) -> Self {
        Self::Path(value)
    }
}

#[cfg(feature = "video")]
impl From<iced_video_player::Error> for Error {
    fn from(value: iced_video_player::Error) -> Self {
        Self::Video(value)
    }
}

impl From<moving_picture::Error> for Error {
    fn from(value: moving_picture::Error) -> Self {
        match value {
            moving_picture::Error::Image(error) => Self::Image(error.to_string()),
            moving_picture::Error::Io(error) => Self::Io(error),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    SetPause(bool),
    SetLoop(bool),
    SetMute(bool),
    SetVolume(f32),
    SetVisualizerOverride(Option<VisualizerEffect>),
    AddRandomVisualizerOverride,
    RemoveRandomVisualizerOverride,
    MoveVisualizerOverride(usize, EditDirection),
    ShowVisualizerMenu(Option<bool>),
    Seek(Duration),
    SeekRelative(f64),
    SeekStop,
    SeekRandom,
    SeekRandomRelative(f64),
    Step(Step),
    EndOfStream,
    NewFrame,
    MouseEnter,
    MouseExit,
    Refresh,
    Close,
    WindowFocused,
    WindowUnfocused,
}

impl Event {
    pub fn seek_random_relative() -> Self {
        use rand::RngExt;
        let position = rand::rng().random_range(0.0..0.95);
        Self::SeekRandomRelative(position)
    }
}

#[derive(Debug, Clone)]
pub enum Update {
    PauseChanged(bool),
    #[cfg_attr(not(any(feature = "audio", feature = "video")), allow(unused))]
    MuteChanged,
    RelativePositionChanged(f64),
    Step(Step),
    EndOfStream,
    Refresh,
    Close,
    #[cfg(feature = "audio")]
    VisualizerOverrideCleared,
}

impl Update {
    fn relative_position_changed(absolute_position: Duration, duration: Duration) -> Option<Self> {
        let relative = absolute_position.as_secs_f64() / duration.as_secs_f64();
        relative.is_finite().then_some(Self::RelativePositionChanged(relative))
    }
}

#[derive(Default, Clone, Copy)]
struct Overlay {
    #[cfg_attr(not(feature = "audio"), allow(unused))]
    show: bool,
    compact_center: bool,
    mini_top: bool,
    edge_fade: u32,
    center_controls: bool,
    top_controls: bool,
    bottom_controls: bool,
    timestamps: bool,
}

impl Overlay {
    fn top_icon<'a>(self, icon: Icon) -> button::CustomButton<'a> {
        let btn = if self.mini_top {
            button::mini_icon(icon).padding([3, 5])
        } else {
            button::icon(icon)
        };
        btn.class(style::Button::OverlayIcon)
    }

    fn center_icon<'a>(self, icon: Icon) -> button::CustomButton<'a> {
        let btn = if self.compact_center {
            button::icon(icon).padding([3, 6])
        } else {
            button::icon(icon)
        };
        btn.class(style::Button::OverlayIcon)
    }

    fn center_big_icon<'a>(self, icon: Icon) -> button::CustomButton<'a> {
        let btn = if self.compact_center {
            button::icon(icon).padding([3, 6])
        } else {
            button::big_icon(icon)
        };
        btn.class(style::Button::OverlayIcon)
    }

    fn media_top_right<'a>(self, grid_id: grid::Id, player_id: Id) -> Vec<Element<'a>> {
        vec![
            self.top_icon(Icon::Refresh)
                .on_press(Message::Player {
                    grid_id,
                    player_id,
                    event: Event::Refresh,
                })
                .tooltip(lang::action::shuffle())
                .into(),
            self.top_icon(Icon::Close)
                .on_press(Message::Player {
                    grid_id,
                    player_id,
                    event: Event::Close,
                })
                .tooltip(lang::action::close())
                .into(),
        ]
    }

    fn top<'a>(self, left: Vec<Element<'a>>, right: Vec<Element<'a>>) -> Option<Container<'a>> {
        if !self.top_controls {
            return None;
        }

        let row = Row::from_vec(left)
            .align_y(alignment::Vertical::Center)
            .push(space::horizontal())
            .extend(right);

        Some(
            Container::new(
                Container::new(row)
                    .padding(padding::bottom(self.edge_fade))
                    .width(Length::Fill)
                    .class(style::Container::PlayerOverlayTop),
            )
            .align_top(Length::Fill)
            .width(Length::Fill),
        )
    }

    fn center<'a>(self, items: Vec<Element<'a>>) -> Option<Container<'a>> {
        if !self.center_controls {
            return None;
        }

        let pad = match (self.compact_center, items.len()) {
            (true, 1) => [2, 4],
            (true, _) => [2, 6],
            (false, 1) => [4, 8],
            (false, _) => [4, 12],
        };

        let row = Row::from_vec(items)
            .spacing(5)
            .align_y(alignment::Vertical::Center)
            .padding(pad);

        Some(Container::new(Container::new(row).class(style::Container::PlayerOverlayCenter)).center(Length::Fill))
    }

    fn playback_center<'a>(
        self,
        grid_id: grid::Id,
        player_id: Id,
        paused: bool,
        muted: bool,
        looping: bool,
    ) -> Option<Container<'a>> {
        self.center(vec![
            self.center_icon(if muted { Icon::Mute } else { Icon::VolumeHigh })
                .on_press(Message::Player {
                    grid_id,
                    player_id,
                    event: Event::SetMute(!muted),
                })
                .tooltip(if muted {
                    lang::action::unmute()
                } else {
                    lang::action::mute()
                })
                .into(),
            self.center_big_icon(if paused { Icon::Play } else { Icon::Pause })
                .on_press(Message::Player {
                    grid_id,
                    player_id,
                    event: Event::SetPause(!paused),
                })
                .tooltip(if paused {
                    lang::action::play()
                } else {
                    lang::action::pause()
                })
                .into(),
            self.center_icon(if looping { Icon::Loop } else { Icon::Shuffle })
                .on_press(Message::Player {
                    grid_id,
                    player_id,
                    event: Event::SetLoop(!looping),
                })
                .tooltip(if looping {
                    lang::tell::player_will_loop()
                } else {
                    lang::tell::player_will_shuffle()
                })
                .into(),
        ])
    }

    fn bottom<'a>(
        self,
        grid_id: grid::Id,
        player_id: Id,
        position: Duration,
        duration: Duration,
    ) -> Option<Container<'a>> {
        if !self.bottom_controls {
            return None;
        }

        Some(
            Container::new(
                Container::new(
                    Column::new()
                        .padding(padding::top(self.edge_fade).left(10).right(10).bottom(5))
                        .push(
                            self.timestamps
                                .then_some(timestamps(position, duration, self.compact_center)),
                        )
                        .push(Container::new(
                            iced::widget::slider(0.0..=duration.as_secs_f64(), position.as_secs_f64(), move |x| {
                                Message::Player {
                                    grid_id,
                                    player_id,
                                    event: Event::Seek(Duration::from_secs_f64(x)),
                                }
                            })
                            .class(style::Slider::Overlay)
                            .step(0.1)
                            .on_release(Message::Player {
                                grid_id,
                                player_id,
                                event: Event::SeekStop,
                            }),
                        )),
                )
                .width(Length::Fill)
                .class(style::Container::PlayerOverlayBottom),
            )
            .align_bottom(Length::Fill)
            .center_x(Length::Fill),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Other,
    Image,
    #[cfg(feature = "audio")]
    Audio,
    #[cfg(feature = "video")]
    Video,
}

#[derive(Default)]
pub struct Player {
    state: State,
    hovered: bool,
    #[cfg(feature = "audio")]
    visualizer_overrides: Vec<VisualizerEffect>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Loading {
        media: Media,
        load_id: LoadId,
        paused: bool,
        muted: bool,
        need_play_on_focus: bool,
    },
    Error {
        media: Media,
        message: String,
    },
    Image {
        media: Media,
        handle: iced::widget::image::Handle,
        position: Duration,
        duration: Duration,
        paused: bool,
        muted: bool,
        looping: bool,
        dragging: bool,
        need_play_on_focus: bool,
    },
    Svg {
        media: Media,
        handle: iced::widget::svg::Handle,
        position: Duration,
        duration: Duration,
        paused: bool,
        muted: bool,
        looping: bool,
        dragging: bool,
        need_play_on_focus: bool,
    },
    AnimatedImage {
        media: Media,
        frames: moving_picture::Frames,
        position: Duration,
        duration: Duration,
        paused: bool,
        muted: bool,
        looping: bool,
        dragging: bool,
        need_play_on_focus: bool,
    },
    #[cfg(feature = "audio")]
    Audio {
        media: Media,
        // We must hold the stream for as long as the sink.
        #[allow(unused)]
        stream: rodio::MixerDeviceSink,
        sink: rodio::Player,
        duration: Duration,
        paused: bool,
        looping: bool,
        dragging: bool,
        need_play_on_focus: bool,
        finished: std::sync::Arc<std::sync::atomic::AtomicBool>,
        sample_buffer: Arc<std::sync::Mutex<audio::FftSampleBuffers>>,
        spectrum: audio::fft::Spectrum,
        fft_engine: Arc<std::sync::Mutex<audio::fft::FftEngine>>,
        visualizer_effect: Option<VisualizerEffect>,
        selecting_visualizer: bool,
        visualizer_time: f32,
        visualizer_dt: f32,
    },
    #[cfg(feature = "video")]
    Video {
        media: Media,
        video: iced_video_player::Video,
        pipeline: gstreamer::Pipeline,
        position: Duration,
        duration: Duration,
        paused: bool,
        dragging: bool,
        need_play_on_focus: bool,
    },
}

impl Player {
    pub fn loading(media: Media, load_id: LoadId, playback: &Playback) -> Self {
        Self {
            state: State::Loading {
                media,
                load_id,
                paused: playback.paused,
                muted: playback.muted,
                need_play_on_focus: false,
            },
            hovered: false,
            #[cfg(feature = "audio")]
            visualizer_overrides: Vec::new(),
        }
    }

    pub fn load_id(&self) -> Option<LoadId> {
        match &self.state {
            State::Loading { load_id, .. } => Some(*load_id),
            _ => None,
        }
    }

    pub fn start_loading(&mut self, media: Media, load_id: LoadId, playback: &Playback) {
        let muted = self.is_muted().unwrap_or(playback.muted);
        let paused = playback.paused;

        self.state = State::Loading {
            media,
            load_id,
            paused,
            muted,
            need_play_on_focus: false,
        };
    }

    pub fn finish_loading(
        &mut self,
        media: Media,
        prepared: Result<PreparedMedia, String>,
        playback: &Playback,
        custom_visualizers: &CustomVisualizers,
    ) -> Result<(), ()> {
        #[cfg(not(feature = "audio"))]
        let _ = custom_visualizers;

        let State::Loading {
            paused,
            muted,
            need_play_on_focus,
            ..
        } = std::mem::take(&mut self.state)
        else {
            return Ok(());
        };

        let effective_playback = playback.with_paused(paused).with_muted(muted);

        self.state = match prepared {
            Ok(PreparedMedia::Image(handle)) => State::Image {
                media,
                handle,
                position: Duration::ZERO,
                duration: Duration::from_secs(effective_playback.image_duration.get() as u64),
                paused,
                muted,
                looping: false,
                dragging: false,
                need_play_on_focus,
            },
            Ok(PreparedMedia::Svg(handle)) => State::Svg {
                media,
                handle,
                position: Duration::ZERO,
                duration: Duration::from_secs(effective_playback.image_duration.get() as u64),
                paused,
                muted,
                looping: false,
                dragging: false,
                need_play_on_focus,
            },
            Ok(PreparedMedia::AnimatedImage(frames)) => {
                let configured = Duration::from_secs(effective_playback.image_duration.get() as u64);
                let looped =
                    frames.duration(moving_picture::DEFAULT_SPEED) * effective_playback.minimum_animation_loops as u32;

                State::AnimatedImage {
                    media,
                    frames,
                    position: Duration::ZERO,
                    duration: configured.max(looped),
                    paused,
                    muted,
                    looping: false,
                    dragging: false,
                    need_play_on_focus,
                }
            }
            #[cfg(feature = "audio")]
            Ok(PreparedMedia::Audio { source, duration }) => {
                match Self::attach_audio_source(source, duration, &effective_playback, Duration::ZERO) {
                    Ok((stream, sink, duration, finished, sample_buffer, spectrum, fft_engine)) => {
                        let visualizer_effect = effective_playback
                            .visualizer
                            .pick_effect(&effective_playback.visualizer.mode, custom_visualizers);

                        State::Audio {
                            media,
                            stream,
                            sink,
                            duration,
                            paused,
                            looping: false,
                            dragging: false,
                            need_play_on_focus,
                            finished,
                            sample_buffer,
                            spectrum,
                            fft_engine,
                            visualizer_effect,
                            selecting_visualizer: false,
                            visualizer_time: 0.0,
                            visualizer_dt: 0.0,
                        }
                    }
                    Err(e) => State::Error {
                        media,
                        message: e.message(),
                    },
                }
            }
            #[cfg(feature = "video")]
            Ok(PreparedMedia::Video(mut video)) => {
                // Set volume before unmuting (and before unpausing) to avoid GStreamer's unmute race
                // and a brief burst at default volume.
                if !muted {
                    video.set_volume(effective_playback.volume as f64);
                }
                video.set_muted(muted);
                video.set_paused(paused);

                State::Video {
                    media,
                    duration: video.duration(),
                    pipeline: video.pipeline(),
                    video,
                    position: Duration::ZERO,
                    paused,
                    dragging: false,
                    need_play_on_focus,
                }
            }
            Err(message) => State::Error { media, message },
        };

        if self.is_error() { Err(()) } else { Ok(()) }
    }

    #[cfg(feature = "video")]
    fn load_video(source: &StrictPath) -> Result<iced_video_player::Video, Error> {
        let mut video = build_video(&url::Url::from_file_path(source.as_std_path_buf()?).map_err(|_| Error::Url)?)?;

        // Keep the pipeline paused and muted until `finish_loading` accepts this load on the UI thread.
        video.set_paused(true);
        video.set_muted(true);

        Ok(video)
    }

    fn load_image(source: &StrictPath) -> Result<iced::widget::image::Handle, Error> {
        image::load(source)
    }

    fn load_svg(source: &StrictPath) -> Result<iced::widget::svg::Handle, Error> {
        let bytes = source.try_read_bytes()?;
        Ok(iced::widget::svg::Handle::from_memory(bytes))
    }

    fn load_moving_picture(source: &StrictPath) -> Result<moving_picture::Frames, Error> {
        let bytes = source.try_read_bytes()?;
        let frames = moving_picture::Frames::from_bytes(bytes)?;
        Ok(frames)
    }

    #[cfg(feature = "audio")]
    fn open_audio_source(source: &StrictPath) -> Result<(audio::CustomSymphoniaSource, Duration), Error> {
        use rodio::Source;

        let file = source.as_std_path_buf().map_err(|e| Error::Audio(e.to_string()))?;
        let symphonia = audio::CustomSymphoniaSource::open(file.as_path())?;
        let Some(duration) = symphonia.total_duration() else {
            return Err(Error::Audio(lang::tell::unable_to_determine_media_duration()));
        };
        Ok((symphonia, duration))
    }

    #[cfg(feature = "audio")]
    fn attach_audio_source(
        symphonia: audio::CustomSymphoniaSource,
        duration: Duration,
        playback: &Playback,
        position: Duration,
    ) -> Result<
        (
            rodio::MixerDeviceSink,
            rodio::Player,
            Duration,
            std::sync::Arc<std::sync::atomic::AtomicBool>,
            Arc<std::sync::Mutex<audio::FftSampleBuffers>>,
            audio::fft::Spectrum,
            Arc<std::sync::Mutex<audio::fft::FftEngine>>,
        ),
        Error,
    > {
        use rodio::Source;

        let mut stream = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| Error::Audio(e.to_string()))?;
        stream.log_on_drop(false);
        let sink = rodio::Player::connect_new(stream.mixer());

        if playback.paused {
            sink.pause();
        } else {
            sink.play();
        }

        if playback.muted {
            sink.set_volume(0.0);
        } else {
            sink.set_volume(playback.volume);
        }

        let _ = sink.try_seek(position);

        let (source, finished) = audio::KeepAlive::new(symphonia);
        let sample_rate = source.sample_rate().get();

        let sample_buffer = Arc::new(std::sync::Mutex::new(audio::FftSampleBuffers::new()));
        let capture_source = audio::FftCaptureSource::new(source, sample_buffer.clone());

        let seed = audio::calculate_seed();
        let spectrum = audio::fft::Spectrum::new(seed, sample_rate);
        let fft_engine = Arc::new(std::sync::Mutex::new(audio::fft::FftEngine::new(1024, sample_rate)));

        sink.append(capture_source);

        Ok((stream, sink, duration, finished, sample_buffer, spectrum, fft_engine))
    }

    #[cfg(feature = "audio")]
    fn load_audio(
        source: &StrictPath,
        playback: &Playback,
        position: Duration,
    ) -> Result<
        (
            rodio::MixerDeviceSink,
            rodio::Player,
            Duration,
            std::sync::Arc<std::sync::atomic::AtomicBool>,
            Arc<std::sync::Mutex<audio::FftSampleBuffers>>,
            audio::fft::Spectrum,
            Arc<std::sync::Mutex<audio::fft::FftEngine>>,
        ),
        Error,
    > {
        let (symphonia, duration) = Self::open_audio_source(source)?;
        Self::attach_audio_source(symphonia, duration, playback, position)
    }

    pub fn current_visualizer_effect(&self) -> Option<&VisualizerEffect> {
        match &self.state {
            #[cfg(feature = "audio")]
            State::Audio { visualizer_effect, .. } => visualizer_effect.as_ref(),
            _ => None,
        }
    }

    pub fn set_visualizer_effect(&mut self, next: Option<VisualizerEffect>) {
        #[cfg(feature = "audio")]
        if let State::Audio { visualizer_effect, .. } = &mut self.state {
            *visualizer_effect = next;
        }
        #[cfg(not(feature = "audio"))]
        let _ = next;
    }

    pub fn prune_visualizer_overrides(&mut self, custom_visualizers: &CustomVisualizers) {
        #[cfg(feature = "audio")]
        self.visualizer_overrides
            .retain(|effect| custom_visualizers.is_available(effect));
        #[cfg(not(feature = "audio"))]
        let _ = custom_visualizers;
    }

    pub fn go_idle(&mut self) {
        self.state = State::Idle;
    }

    pub fn restart(&mut self) {
        match &mut self.state {
            State::Idle => {}
            State::Loading { .. } => {}
            State::Error { .. } => {}
            State::Image { position, .. } => {
                *position = Duration::ZERO;
            }
            State::Svg { position, .. } => {
                *position = Duration::ZERO;
            }
            State::AnimatedImage { position, .. } => {
                *position = Duration::ZERO;
            }
            #[cfg(feature = "audio")]
            State::Audio {
                sink, paused, spectrum, ..
            } => {
                let _ = sink.try_seek(Duration::ZERO);
                *paused = false;
                sink.play();
                spectrum.set_seed(audio::calculate_seed());
            }
            #[cfg(feature = "video")]
            State::Video {
                video,
                position,
                paused,
                ..
            } => {
                *position = Duration::ZERO;
                let _ = video.seek(*position, VIDEO_SEEK_ACCURATE);
                *paused = false;
                video.set_paused(false);
            }
        }
    }

    pub fn media(&self) -> Option<&Media> {
        match &self.state {
            State::Idle => None,
            State::Loading { media, .. } => Some(media),
            State::Error { media, .. } => Some(media),
            State::Image { media, .. } => Some(media),
            State::Svg { media, .. } => Some(media),
            State::AnimatedImage { media, .. } => Some(media),
            #[cfg(feature = "audio")]
            State::Audio { media, .. } => Some(media),
            #[cfg(feature = "video")]
            State::Video { media, .. } => Some(media),
        }
    }

    pub fn category(&self) -> Category {
        match &self.state {
            State::Idle => Category::Other,
            State::Loading { .. } => Category::Other,
            State::Error { .. } => Category::Other,
            State::Image { .. } => Category::Image,
            State::Svg { .. } => Category::Image,
            State::AnimatedImage { .. } => Category::Image,
            #[cfg(feature = "audio")]
            State::Audio { .. } => Category::Audio,
            #[cfg(feature = "video")]
            State::Video { .. } => Category::Video,
        }
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.state, State::Idle)
    }

    pub fn is_error(&self) -> bool {
        match &self.state {
            State::Idle => false,
            State::Loading { .. } => false,
            State::Error { .. } => true,
            State::Image { .. } => false,
            State::Svg { .. } => false,
            State::AnimatedImage { .. } => false,
            #[cfg(feature = "audio")]
            State::Audio { .. } => false,
            #[cfg(feature = "video")]
            State::Video { .. } => false,
        }
    }

    pub fn is_paused(&self) -> Option<bool> {
        match &self.state {
            State::Idle => None,
            State::Loading { paused, .. } => Some(*paused),
            State::Error { .. } => None,
            State::Image { paused, .. } => Some(*paused),
            State::Svg { paused, .. } => Some(*paused),
            State::AnimatedImage { paused, .. } => Some(*paused),
            #[cfg(feature = "audio")]
            State::Audio { paused, .. } => Some(*paused),
            #[cfg(feature = "video")]
            State::Video { paused, .. } => Some(*paused),
        }
    }

    pub fn is_muted(&self) -> Option<bool> {
        match &self.state {
            State::Idle => None,
            State::Loading { muted, .. } => Some(*muted),
            State::Error { .. } => None,
            State::Image { muted, .. } => Some(*muted),
            State::Svg { muted, .. } => Some(*muted),
            State::AnimatedImage { muted, .. } => Some(*muted),
            #[cfg(feature = "audio")]
            State::Audio { sink, .. } => Some(sink.volume() == 0.0),
            #[cfg(feature = "video")]
            State::Video { video, .. } => Some(video.muted()),
        }
    }

    pub fn can_jump(&self) -> bool {
        match &self.state {
            State::Idle => false,
            State::Loading { .. } => false,
            State::Error { .. } => false,
            State::Image { .. } => false,
            State::Svg { .. } => false,
            State::AnimatedImage { .. } => false,
            #[cfg(feature = "audio")]
            State::Audio { .. } => true,
            #[cfg(feature = "video")]
            State::Video { .. } => true,
        }
    }

    pub fn tick(&mut self, elapsed: Duration) -> Option<Update> {
        match &mut self.state {
            State::Idle => None,
            State::Loading { .. } => None,
            State::Error { .. } => None,
            State::Image {
                position,
                duration,
                paused,
                looping,
                dragging,
                ..
            } => {
                if !*paused && !*dragging {
                    *position += elapsed;
                }

                if *position >= *duration {
                    if *looping {
                        *position = Duration::ZERO;
                        None
                    } else {
                        Some(Update::EndOfStream)
                    }
                } else {
                    None
                }
            }
            State::Svg {
                position,
                duration,
                paused,
                looping,
                dragging,
                ..
            } => {
                if !*paused && !*dragging {
                    *position += elapsed;
                }

                if *position >= *duration {
                    if *looping {
                        *position = Duration::ZERO;
                        None
                    } else {
                        Some(Update::EndOfStream)
                    }
                } else {
                    None
                }
            }
            State::AnimatedImage {
                position,
                duration,
                paused,
                looping,
                dragging,
                ..
            } => {
                if !*paused && !*dragging {
                    *position += elapsed;
                }

                if *position >= *duration {
                    if *looping {
                        *position = Duration::ZERO;
                        None
                    } else {
                        Some(Update::EndOfStream)
                    }
                } else {
                    None
                }
            }
            #[cfg(feature = "audio")]
            State::Audio {
                sink,
                duration,
                looping,
                paused,
                finished,
                sample_buffer,
                spectrum,
                fft_engine,
                visualizer_time,
                visualizer_dt,
                ..
            } => {
                use std::sync::atomic;

                if !*paused {
                    *visualizer_dt = elapsed.as_secs_f32();
                    *visualizer_time += *visualizer_dt;
                } else {
                    *visualizer_dt = 0.0;
                }

                if sink.get_pos() >= *duration
                    || (!*paused && sink.empty())
                    || (finished.load(atomic::Ordering::Relaxed))
                {
                    if *looping {
                        let _ = sink.try_seek(Duration::from_millis(0));
                        sink.play();
                        spectrum.set_seed(audio::calculate_seed());
                    } else {
                        return Some(Update::EndOfStream);
                    }
                }

                if !*paused {
                    let mut engine = match fft_engine.lock() {
                        Ok(guard) => guard,
                        Err(_) => return None,
                    };
                    let (left_samples, right_samples) = match sample_buffer.lock() {
                        Ok(guard) => (guard.left.clone(), guard.right.clone()),
                        Err(_) => (Vec::new(), Vec::new()),
                    };
                    if left_samples.len() >= engine.fft_size() && right_samples.len() >= engine.fft_size() {
                        let bins = engine.compute(&left_samples);
                        spectrum.update(&bins, &left_samples, &right_samples, *visualizer_dt);
                    }
                }

                None
            }
            #[cfg(feature = "video")]
            State::Video { pipeline, duration, .. } => {
                // If the video is still being downloaded/written,
                // then we want to get the latest total duration.
                if let Some(clock_time) = pipeline.query_duration::<gstreamer::ClockTime>() {
                    *duration = Duration::from_nanos(clock_time.nseconds());
                }

                None
            }
        }
    }

    #[cfg(feature = "audio")]
    pub fn reload_audio(&mut self, playback: &Playback) {
        if let State::Audio {
            media,
            stream: _,
            sink,
            duration: _,
            paused,
            looping,
            dragging,
            need_play_on_focus,
            finished: _,
            sample_buffer: _,
            spectrum: _,
            fft_engine: _,
            visualizer_effect,
            selecting_visualizer,
            visualizer_time,
            visualizer_dt,
        } = &self.state
        {
            let playback = playback.with_paused(*paused).with_muted(sink.volume() == 0.0);
            let position = sink.get_pos();
            let current_effect = visualizer_effect.clone();

            self.state = match Self::load_audio(media.path(), &playback, position) {
                Ok((stream, sink, duration, finished, sample_buffer, spectrum, fft_engine)) => State::Audio {
                    media: media.clone(),
                    stream,
                    sink,
                    duration,
                    paused: *paused,
                    looping: *looping,
                    dragging: *dragging,
                    need_play_on_focus: *need_play_on_focus,
                    finished,
                    sample_buffer,
                    spectrum,
                    fft_engine,
                    visualizer_effect: current_effect,
                    selecting_visualizer: *selecting_visualizer,
                    visualizer_time: *visualizer_time,
                    visualizer_dt: *visualizer_dt,
                },
                Err(e) => State::Error {
                    media: media.clone(),
                    message: e.message(),
                },
            };
        }
    }

    fn overlay(&self, viewport: iced::Size, obscured: bool, hovered: bool) -> Overlay {
        let show = !obscured && hovered;
        let compact_center = viewport.height < 180.0 || viewport.width < 260.0;
        let mini_top = viewport.width < 180.0;
        let edge_fade = (viewport.height * 0.12).clamp(6.0, 18.0) as u32;

        match &self.state {
            State::Idle | State::Loading { .. } => Overlay {
                show,
                compact_center,
                mini_top,
                edge_fade,
                center_controls: false,
                top_controls: show && viewport.width > 80.0,
                bottom_controls: false,
                timestamps: false,
            },
            State::Error { .. } => Overlay {
                show,
                compact_center,
                mini_top,
                edge_fade,
                center_controls: show && viewport.height > 40.0 && viewport.width > 80.0,
                top_controls: show && viewport.width > 80.0,
                bottom_controls: false,
                timestamps: false,
            },
            State::Image { .. } | State::Svg { .. } | State::AnimatedImage { .. } => Overlay {
                show,
                compact_center,
                mini_top,
                edge_fade,
                center_controls: show && viewport.height > 100.0 && viewport.width > 150.0,
                top_controls: show && viewport.width > 100.0,
                bottom_controls: show && viewport.height > 40.0,
                timestamps: show && viewport.height > 60.0 && viewport.width > 150.0,
            },
            #[cfg(feature = "audio")]
            State::Audio { .. } => Overlay {
                show,
                compact_center,
                mini_top,
                edge_fade,
                center_controls: show && viewport.height > 100.0 && viewport.width > 150.0,
                top_controls: show && viewport.width > 100.0,
                bottom_controls: show && viewport.height > 40.0,
                timestamps: show && viewport.height > 60.0 && viewport.width > 150.0,
            },
            #[cfg(feature = "video")]
            State::Video { .. } => Overlay {
                show,
                compact_center,
                mini_top,
                edge_fade,
                center_controls: show && viewport.height > 100.0 && viewport.width > 150.0,
                top_controls: show && viewport.width > 100.0,
                bottom_controls: show && viewport.height > 40.0,
                timestamps: show && viewport.height > 60.0 && viewport.width > 150.0,
            },
        }
    }

    #[must_use]
    pub fn update(
        &mut self,
        event: Event,
        playback: &Playback,
        custom_visualizers: &CustomVisualizers,
    ) -> Option<Update> {
        #[cfg(not(feature = "audio"))]
        let _ = custom_visualizers;

        match event {
            Event::MouseEnter => {
                self.hovered = true;
                return None;
            }
            Event::MouseExit => {
                self.hovered = false;
                return None;
            }
            _ => {}
        }

        match &mut self.state {
            State::Idle => match event {
                Event::SetPause(_) => None,
                Event::SetLoop(_) => None,
                Event::SetMute(_) => None,
                Event::SetVolume(_) => None,
                Event::SetVisualizerOverride(_) => None,
                Event::AddRandomVisualizerOverride => None,
                Event::RemoveRandomVisualizerOverride => None,
                Event::MoveVisualizerOverride(..) => None,
                Event::ShowVisualizerMenu(_) => None,
                Event::Seek(_) => None,
                Event::SeekRelative(_) => None,
                Event::SeekStop => None,
                Event::SeekRandom => None,
                Event::SeekRandomRelative(_) => None,
                Event::Step { .. } => None,
                Event::EndOfStream => None,
                Event::NewFrame => None,
                Event::MouseEnter | Event::MouseExit => None,
                Event::Refresh => None,
                Event::Close => Some(Update::Close),
                Event::WindowFocused => None,
                Event::WindowUnfocused => None,
            },
            State::Loading {
                paused,
                muted,
                need_play_on_focus,
                ..
            } => match event {
                Event::SetPause(flag) => {
                    *paused = flag;
                    *need_play_on_focus = false;
                    Some(Update::PauseChanged(flag))
                }
                Event::SetMute(flag) => {
                    *muted = flag;
                    Some(Update::MuteChanged)
                }
                Event::Refresh => Some(Update::Refresh),
                Event::Close => Some(Update::Close),
                Event::WindowFocused => {
                    if *need_play_on_focus {
                        *need_play_on_focus = false;
                        *paused = false;
                    }
                    None
                }
                Event::WindowUnfocused => {
                    if playback.pause_on_unfocus && !*paused {
                        *paused = true;
                        *need_play_on_focus = true;
                    }
                    None
                }
                _ => None,
            },
            State::Error { .. } => match event {
                Event::SetPause(_) => None,
                Event::SetLoop(_) => None,
                Event::SetMute(_) => None,
                Event::SetVolume(_) => None,
                Event::SetVisualizerOverride(_) => None,
                Event::AddRandomVisualizerOverride => None,
                Event::RemoveRandomVisualizerOverride => None,
                Event::MoveVisualizerOverride(..) => None,
                Event::ShowVisualizerMenu(_) => None,
                Event::Seek(_) => None,
                Event::SeekRelative(_) => None,
                Event::SeekStop => None,
                Event::SeekRandom => None,
                Event::SeekRandomRelative(_) => None,
                Event::Step { .. } => None,
                Event::EndOfStream => None,
                Event::NewFrame => None,
                Event::MouseEnter | Event::MouseExit => None,
                Event::Refresh => Some(Update::Refresh),
                Event::Close => Some(Update::Close),
                Event::WindowFocused => None,
                Event::WindowUnfocused => None,
            },
            State::Image {
                position,
                duration,
                paused,
                muted,
                looping,
                dragging,
                need_play_on_focus,
                ..
            } => match event {
                Event::SetPause(flag) => {
                    *paused = flag;
                    Some(Update::PauseChanged(flag))
                }
                Event::SetLoop(flag) => {
                    *looping = flag;
                    None
                }
                Event::SetMute(flag) => {
                    *muted = flag;
                    Some(Update::MuteChanged)
                }
                Event::SetVolume(_) => None,
                Event::SetVisualizerOverride(_) => None,
                Event::AddRandomVisualizerOverride => None,
                Event::RemoveRandomVisualizerOverride => None,
                Event::MoveVisualizerOverride(..) => None,
                Event::ShowVisualizerMenu(_) => None,
                Event::Seek(offset) => {
                    *dragging = true;
                    *position = offset.min(*duration);
                    Update::relative_position_changed(*position, *duration)
                }
                Event::SeekRelative(offset) => {
                    *position = Duration::from_secs_f64(duration.as_secs_f64() * offset);
                    None
                }
                Event::SeekStop => {
                    *dragging = false;
                    None
                }
                Event::SeekRandom => None,
                Event::SeekRandomRelative(_) => None,
                Event::Step(step) => {
                    *position = step.compute(*position, *duration, IMAGE_STEP);
                    Some(Update::Step(step))
                }
                Event::EndOfStream => Some(Update::EndOfStream),
                Event::NewFrame => None,
                Event::MouseEnter | Event::MouseExit => None,
                Event::Refresh => Some(Update::Refresh),
                Event::Close => Some(Update::Close),
                Event::WindowFocused => {
                    if *need_play_on_focus {
                        *paused = false;
                        *need_play_on_focus = false;
                    }
                    None
                }
                Event::WindowUnfocused => {
                    if playback.pause_on_unfocus {
                        *paused = true;
                        *need_play_on_focus = true;
                    }
                    None
                }
            },
            State::Svg {
                position,
                duration,
                paused,
                muted,
                looping,
                dragging,
                need_play_on_focus,
                ..
            } => match event {
                Event::SetPause(flag) => {
                    *paused = flag;
                    Some(Update::PauseChanged(flag))
                }
                Event::SetLoop(flag) => {
                    *looping = flag;
                    None
                }
                Event::SetMute(flag) => {
                    *muted = flag;
                    Some(Update::MuteChanged)
                }
                Event::SetVolume(_) => None,
                Event::SetVisualizerOverride(_) => None,
                Event::AddRandomVisualizerOverride => None,
                Event::RemoveRandomVisualizerOverride => None,
                Event::MoveVisualizerOverride(..) => None,
                Event::ShowVisualizerMenu(_) => None,
                Event::Seek(offset) => {
                    *dragging = true;
                    *position = offset.min(*duration);
                    Update::relative_position_changed(*position, *duration)
                }
                Event::SeekRelative(offset) => {
                    *position = Duration::from_secs_f64(duration.as_secs_f64() * offset);
                    None
                }
                Event::SeekStop => {
                    *dragging = false;
                    None
                }
                Event::SeekRandom => None,
                Event::SeekRandomRelative(_) => None,
                Event::Step(step) => {
                    *position = step.compute(*position, *duration, IMAGE_STEP);
                    Some(Update::Step(step))
                }
                Event::EndOfStream => Some(Update::EndOfStream),
                Event::NewFrame => None,
                Event::MouseEnter | Event::MouseExit => None,
                Event::Refresh => Some(Update::Refresh),
                Event::Close => Some(Update::Close),
                Event::WindowFocused => {
                    if *need_play_on_focus {
                        *paused = false;
                        *need_play_on_focus = false;
                    }
                    None
                }
                Event::WindowUnfocused => {
                    if playback.pause_on_unfocus {
                        *paused = true;
                        *need_play_on_focus = true;
                    }
                    None
                }
            },
            State::AnimatedImage {
                frames,
                position,
                duration,
                paused,
                muted,
                looping,
                dragging,
                need_play_on_focus,
                ..
            } => match event {
                Event::SetPause(flag) => {
                    *paused = flag;
                    Some(Update::PauseChanged(flag))
                }
                Event::SetLoop(flag) => {
                    *looping = flag;
                    None
                }
                Event::SetMute(flag) => {
                    *muted = flag;
                    Some(Update::MuteChanged)
                }
                Event::SetVolume(_) => None,
                Event::SetVisualizerOverride(_) => None,
                Event::AddRandomVisualizerOverride => None,
                Event::RemoveRandomVisualizerOverride => None,
                Event::MoveVisualizerOverride(..) => None,
                Event::ShowVisualizerMenu(_) => None,
                Event::Seek(offset) => {
                    *dragging = true;
                    *position = offset.min(*duration);

                    let target = wrapping_seek(*position, frames.duration(moving_picture::DEFAULT_SPEED));
                    frames.seek(moving_picture::Position::Time(target));

                    Update::relative_position_changed(*position, *duration)
                }
                Event::SeekRelative(offset) | Event::SeekRandomRelative(offset) => {
                    *position = Duration::from_secs_f64(duration.as_secs_f64() * offset);

                    let target =
                        wrapping_seek_relative(*position, frames.duration(moving_picture::DEFAULT_SPEED), offset);
                    frames.seek(moving_picture::Position::Time(target));

                    None
                }
                Event::SeekStop => {
                    *dragging = false;
                    None
                }
                Event::SeekRandom => {
                    use rand::RngExt;
                    *position = Duration::from_secs_f64(rand::rng().random_range(0.0..duration.as_secs_f64()));

                    let target = wrapping_seek(*position, frames.duration(moving_picture::DEFAULT_SPEED));
                    frames.seek(moving_picture::Position::Time(target));

                    Update::relative_position_changed(*position, *duration)
                }
                Event::Step(step) => {
                    *position = step.compute(*position, *duration, IMAGE_STEP);

                    let target = wrapping_seek(*position, frames.duration(moving_picture::DEFAULT_SPEED));
                    frames.seek(moving_picture::Position::Time(target));

                    Some(Update::Step(step))
                }
                Event::EndOfStream => Some(Update::EndOfStream),
                Event::NewFrame => None,
                Event::MouseEnter | Event::MouseExit => None,
                Event::Refresh => Some(Update::Refresh),
                Event::Close => Some(Update::Close),
                Event::WindowFocused => {
                    if *need_play_on_focus {
                        *paused = false;
                        *need_play_on_focus = false;
                    }
                    None
                }
                Event::WindowUnfocused => {
                    if playback.pause_on_unfocus {
                        *paused = true;
                        *need_play_on_focus = true;
                    }
                    None
                }
            },
            #[cfg(feature = "audio")]
            State::Audio {
                sink,
                duration,
                paused,
                looping,
                dragging,
                need_play_on_focus,
                visualizer_effect,
                selecting_visualizer,
                ..
            } => {
                let visualizer_overrides = &mut self.visualizer_overrides;
                match event {
                    Event::SetPause(flag) => {
                        *paused = flag;
                        if flag {
                            sink.pause();
                        } else {
                            sink.play();
                        }
                        Some(Update::PauseChanged(flag))
                    }
                    Event::SetLoop(flag) => {
                        *looping = flag;
                        None
                    }
                    Event::SetMute(flag) => {
                        if flag {
                            sink.set_volume(0.0);
                        } else {
                            sink.set_volume(playback.volume);
                        }
                        Some(Update::MuteChanged)
                    }
                    Event::SetVolume(volume) => {
                        if !playback.muted {
                            sink.set_volume(volume);
                        }
                        None
                    }
                    Event::SetVisualizerOverride(next) => match next {
                        None => {
                            if let Some(first) = visualizer_overrides.first().cloned() {
                                *visualizer_effect = Some(first);
                            }
                            visualizer_overrides.clear();
                            Some(Update::VisualizerOverrideCleared)
                        }
                        Some(target) => {
                            if let Some(pos) = visualizer_overrides.iter().position(|e| e == &target) {
                                let removed = visualizer_overrides.remove(pos);
                                if visualizer_overrides.is_empty() {
                                    *visualizer_effect = Some(removed);
                                    Some(Update::VisualizerOverrideCleared)
                                } else {
                                    None
                                }
                            } else {
                                visualizer_overrides.push(target);
                                None
                            }
                        }
                    },
                    Event::AddRandomVisualizerOverride => {
                        use rand::RngExt;

                        if visualizer_overrides.is_empty()
                            && let Some(current) = visualizer_effect.clone()
                        {
                            visualizer_overrides.push(current);
                        }

                        let mut candidates: Vec<_> = custom_visualizers
                            .all_effects()
                            .into_iter()
                            .filter(|e| !visualizer_overrides.contains(e))
                            .collect();

                        if !candidates.is_empty() {
                            let idx = rand::rng().random_range(0..candidates.len());
                            visualizer_overrides.push(candidates.swap_remove(idx));
                        }
                        None
                    }
                    Event::RemoveRandomVisualizerOverride => {
                        use rand::RngExt;

                        if !visualizer_overrides.is_empty() {
                            let idx = rand::rng().random_range(0..visualizer_overrides.len());
                            let removed = visualizer_overrides.remove(idx);
                            if visualizer_overrides.is_empty() {
                                *visualizer_effect = Some(removed);
                                return Some(Update::VisualizerOverrideCleared);
                            }
                        }
                        None
                    }
                    Event::MoveVisualizerOverride(index, direction) => {
                        visualizer_overrides.swap(index, direction.shift(index));
                        None
                    }
                    Event::ShowVisualizerMenu(show) => {
                        *selecting_visualizer = show.unwrap_or(!*selecting_visualizer);
                        None
                    }
                    Event::Seek(offset) => {
                        *dragging = true;
                        let _ = sink.try_seek(offset);
                        Update::relative_position_changed(offset, *duration)
                    }
                    Event::SeekRelative(offset) | Event::SeekRandomRelative(offset) => {
                        let _ = sink.try_seek(Duration::from_secs_f64(duration.as_secs_f64() * offset));
                        None
                    }
                    Event::SeekStop => {
                        *dragging = false;
                        None
                    }
                    Event::SeekRandom => {
                        use rand::RngExt;
                        let position = Duration::from_secs_f64(rand::rng().random_range(0.0..duration.as_secs_f64()));
                        let _ = sink.try_seek(position);
                        Update::relative_position_changed(position, *duration)
                    }
                    Event::Step(step) => {
                        let position = step.compute(sink.get_pos(), *duration, AUDIO_STEP);
                        let _ = sink.try_seek(position);
                        Some(Update::Step(step))
                    }
                    Event::EndOfStream => (!*looping).then_some(Update::EndOfStream),
                    Event::NewFrame => None,
                    Event::MouseEnter | Event::MouseExit => None,
                    Event::Refresh => Some(Update::Refresh),
                    Event::Close => Some(Update::Close),
                    Event::WindowFocused => {
                        if *need_play_on_focus {
                            *paused = false;
                            sink.play();
                            *need_play_on_focus = false;
                        }
                        None
                    }
                    Event::WindowUnfocused => {
                        if playback.pause_on_unfocus {
                            *paused = true;
                            sink.pause();
                            *need_play_on_focus = true;
                        }
                        None
                    }
                }
            }
            #[cfg(feature = "video")]
            State::Video {
                video,
                pipeline,
                position,
                duration,
                paused,
                dragging,
                need_play_on_focus,
                ..
            } => match event {
                Event::SetPause(flag) => {
                    *paused = flag;
                    video.set_paused(flag);
                    Some(Update::PauseChanged(flag))
                }
                Event::SetLoop(flag) => {
                    video.set_looping(flag);
                    None
                }
                Event::SetMute(flag) => {
                    if !flag {
                        video.set_volume(playback.volume as f64);
                    }
                    video.set_muted(flag);
                    Some(Update::MuteChanged)
                }
                Event::SetVolume(volume) => {
                    if !playback.muted {
                        video.set_volume(volume as f64);
                    }
                    None
                }
                Event::SetVisualizerOverride(_) => None,
                Event::AddRandomVisualizerOverride => None,
                Event::RemoveRandomVisualizerOverride => None,
                Event::MoveVisualizerOverride(..) => None,
                Event::ShowVisualizerMenu(_) => None,
                Event::Seek(offset) => {
                    *dragging = true;
                    *position = offset;
                    let _ = video.seek(*position, VIDEO_SEEK_ACCURATE);
                    Update::relative_position_changed(offset, *duration)
                }
                Event::SeekRelative(offset) | Event::SeekRandomRelative(offset) => {
                    *position = Duration::from_secs_f64(duration.as_secs_f64() * offset);
                    let _ = video.seek(*position, VIDEO_SEEK_ACCURATE);
                    None
                }
                Event::SeekStop => {
                    *dragging = false;
                    None
                }
                Event::SeekRandom => {
                    use rand::RngExt;
                    *position = Duration::from_secs_f64(rand::rng().random_range(0.0..duration.as_secs_f64()));
                    let _ = video.seek(*position, VIDEO_SEEK_ACCURATE);
                    Update::relative_position_changed(*position, *duration)
                }
                Event::Step(step) => {
                    *position = step.compute(*position, *duration, VIDEO_STEP);
                    let _ = video.seek(*position, VIDEO_SEEK_ACCURATE);
                    Some(Update::Step(step))
                }
                Event::EndOfStream => (!video.looping()).then_some(Update::EndOfStream),
                Event::NewFrame => {
                    if let Some(clock_time) = pipeline.query_position::<gstreamer::ClockTime>() {
                        *position = Duration::from_nanos(clock_time.nseconds());
                    }
                    None
                }
                Event::MouseEnter | Event::MouseExit => None,
                Event::Refresh => Some(Update::Refresh),
                Event::Close => Some(Update::Close),
                Event::WindowFocused => {
                    if *need_play_on_focus {
                        *paused = false;
                        video.set_paused(false);
                        *need_play_on_focus = false;
                    }
                    None
                }
                Event::WindowUnfocused => {
                    if playback.pause_on_unfocus {
                        *paused = true;
                        video.set_paused(true);
                        *need_play_on_focus = true;
                    }
                    None
                }
            },
        }
    }

    pub fn view(
        &self,
        grid_id: grid::Id,
        player_id: Id,
        selected: bool,
        obscured: bool,
        content_fit: ContentFit,
        orientation: Orientation,
        orientation_limit: OrientationLimit,
        spacing: u32,
        theme: &style::Theme,
        vis_theme: Option<config::Theme>,
        custom_visualizers: &CustomVisualizers,
    ) -> Element {
        let theme = *theme;
        let custom_visualizers = custom_visualizers.clone();
        Responsive::new(move |viewport| {
            mouse_area(self.view_inner(
                grid_id,
                player_id,
                selected,
                obscured,
                content_fit,
                orientation,
                orientation_limit,
                spacing,
                viewport,
                &theme,
                vis_theme,
                &custom_visualizers,
            ))
            .on_enter(if obscured {
                Message::Ignore
            } else {
                Message::Player {
                    grid_id,
                    player_id,
                    event: Event::MouseEnter,
                }
            })
            .on_move(move |_| {
                if obscured {
                    Message::Ignore
                } else {
                    Message::Player {
                        grid_id,
                        player_id,
                        event: Event::MouseEnter,
                    }
                }
            })
            .on_exit(if obscured {
                Message::Ignore
            } else {
                Message::Player {
                    grid_id,
                    player_id,
                    event: Event::MouseExit,
                }
            })
            .into()
        })
        .into()
    }

    fn view_inner(
        &self,
        grid_id: grid::Id,
        player_id: Id,
        selected: bool,
        obscured: bool,
        content_fit: ContentFit,
        orientation: Orientation,
        orientation_limit: OrientationLimit,
        spacing: u32,
        viewport: iced::Size,
        theme: &style::Theme,
        vis_theme: Option<config::Theme>,
        custom_visualizers: &CustomVisualizers,
    ) -> Element {
        #[cfg(not(feature = "audio"))]
        let _ = (
            orientation,
            orientation_limit,
            spacing,
            theme,
            vis_theme,
            custom_visualizers,
        );

        match &self.state {
            State::Idle | State::Loading { .. } => {
                let overlay = self.overlay(viewport, obscured, self.hovered || selected);

                let body = Container::new("")
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .width(Length::Fill)
                    .height(Length::Fill);

                let top_controls = overlay.top(
                    Vec::new(),
                    vec![
                        overlay
                            .top_icon(Icon::Close)
                            .on_press(Message::Player {
                                grid_id,
                                player_id,
                                event: Event::Close,
                            })
                            .tooltip(lang::action::close())
                            .into(),
                    ],
                );

                Stack::new().push(body).push(top_controls).into()
            }
            State::Error { media, message } => {
                let overlay = self.overlay(viewport, obscured, self.hovered || selected);

                let body = Container::new(text(message))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .width(Length::Fill)
                    .height(Length::Fill);

                let top_controls = overlay.top(
                    vec![
                        overlay
                            .top_icon(Icon::OpenInNew)
                            .on_press(Message::OpenDir {
                                path: media.path().clone(),
                            })
                            .tooltip(media.path().render())
                            .into(),
                    ],
                    vec![
                        overlay
                            .top_icon(Icon::Close)
                            .on_press(Message::Player {
                                grid_id,
                                player_id,
                                event: Event::Close,
                            })
                            .tooltip(lang::action::close())
                            .into(),
                    ],
                );

                let center_controls = overlay.center(vec![
                    overlay
                        .center_big_icon(Icon::Refresh)
                        .on_press(Message::Player {
                            grid_id,
                            player_id,
                            event: Event::Refresh,
                        })
                        .tooltip(lang::action::shuffle())
                        .into(),
                ]);

                Stack::new().push(body).push(top_controls).push(center_controls).into()
            }
            State::Image {
                media,
                handle,
                position,
                duration,
                paused,
                muted,
                looping,
                dragging,
                ..
            } => {
                let overlay = self.overlay(viewport, obscured, self.hovered || selected || *dragging);

                let body = Container::new(
                    Image::new(handle)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(content_fit.into()),
                )
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fill);

                let top_controls = overlay.top(
                    vec![
                        overlay
                            .top_icon(Icon::Image)
                            .on_press(Message::OpenDir {
                                path: media.path().clone(),
                            })
                            .tooltip(media.path().render())
                            .into(),
                    ],
                    overlay.media_top_right(grid_id, player_id),
                );
                let center_controls = overlay.playback_center(grid_id, player_id, *paused, *muted, *looping);
                let bottom_controls = overlay.bottom(grid_id, player_id, *position, *duration);

                Stack::new()
                    .push(body)
                    .push(top_controls)
                    .push(center_controls)
                    .push(bottom_controls)
                    .into()
            }
            State::Svg {
                media,
                handle,
                position,
                duration,
                paused,
                muted,
                looping,
                dragging,
                ..
            } => {
                let overlay = self.overlay(viewport, obscured, self.hovered || selected || *dragging);

                let body = Container::new(
                    Svg::new(handle.clone())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(content_fit.into()),
                )
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fill);

                let top_controls = overlay.top(
                    vec![
                        overlay
                            .top_icon(Icon::Image)
                            .on_press(Message::OpenDir {
                                path: media.path().clone(),
                            })
                            .tooltip(media.path().render())
                            .into(),
                    ],
                    overlay.media_top_right(grid_id, player_id),
                );
                let center_controls = overlay.playback_center(grid_id, player_id, *paused, *muted, *looping);
                let bottom_controls = overlay.bottom(grid_id, player_id, *position, *duration);

                Stack::new()
                    .push(body)
                    .push(top_controls)
                    .push(center_controls)
                    .push(bottom_controls)
                    .into()
            }
            State::AnimatedImage {
                media,
                frames,
                position,
                duration,
                paused,
                muted,
                looping,
                dragging,
                ..
            } => {
                let overlay = self.overlay(viewport, obscured, self.hovered || selected || *dragging);

                let body = {
                    let media = moving_picture(frames)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .content_fit(content_fit.into())
                        .paused(*paused);

                    Container::new(media)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .width(Length::Fill)
                        .height(Length::Fill)
                };

                let top_controls = overlay.top(
                    vec![
                        overlay
                            .top_icon(Icon::Image)
                            .on_press(Message::OpenDir {
                                path: media.path().clone(),
                            })
                            .tooltip(media.path().render())
                            .into(),
                    ],
                    overlay.media_top_right(grid_id, player_id),
                );
                let center_controls = overlay.playback_center(grid_id, player_id, *paused, *muted, *looping);
                let bottom_controls = overlay.bottom(grid_id, player_id, *position, *duration);

                Stack::new()
                    .push(body)
                    .push(top_controls)
                    .push(center_controls)
                    .push(bottom_controls)
                    .into()
            }
            #[cfg(feature = "audio")]
            State::Audio {
                media,
                sink,
                duration,
                paused,
                looping,
                dragging,
                spectrum,
                visualizer_effect,
                selecting_visualizer,
                visualizer_time,
                visualizer_dt,
                ..
            } => {
                let visualizer_overrides = &self.visualizer_overrides;
                let overlay = self.overlay(
                    viewport,
                    obscured,
                    self.hovered || selected || *dragging || *selecting_visualizer,
                );

                let active_effects: Vec<&VisualizerEffect> = if !visualizer_overrides.is_empty() {
                    visualizer_overrides.iter().collect()
                } else {
                    visualizer_effect.iter().collect()
                };

                let visualizer_menu = {
                    const MENU_ROW_HEIGHT: f32 = 28.0;

                    let make_checkbox = |label: String, checked: bool, effect: VisualizerEffect| {
                        checkbox(label, checked, move |_| Message::Player {
                            grid_id,
                            player_id,
                            event: Event::SetVisualizerOverride(Some(effect.clone())),
                        })
                        .size(16)
                        .width(Length::Fill)
                    };

                    fn make_row<'a>(content: Element<'a>) -> Container<'a> {
                        Container::new(content)
                            .height(MENU_ROW_HEIGHT)
                            .align_y(alignment::Vertical::Center)
                            .padding([0, 8])
                    }

                    let unselected_builtin: Vec<_> = VisualizerEffect::ALL
                        .iter()
                        .filter(|e| !visualizer_overrides.contains(e))
                        .collect();
                    let unselected_custom: Vec<_> = custom_visualizers
                        .effects()
                        .into_iter()
                        .filter(|e| !visualizer_overrides.contains(e))
                        .collect();

                    let can_add_random = unselected_builtin.iter().any(|e| !active_effects.contains(e))
                        || unselected_custom.iter().any(|e| !active_effects.contains(&e));

                    let header = Row::new()
                        .spacing(4)
                        .padding(padding::top(4).bottom(4).left(8).right(8))
                        .align_y(alignment::Vertical::Center)
                        .push(
                            button::bare(lang::action::reset())
                                .width(Length::Fill)
                                .on_press_maybe((!visualizer_overrides.is_empty()).then(|| Message::Player {
                                    grid_id,
                                    player_id,
                                    event: Event::SetVisualizerOverride(None),
                                }))
                                .padding([4, 8]),
                        )
                        .push(
                            button::icon(Icon::Add)
                                .padding([2, 4])
                                .on_press_maybe(can_add_random.then(|| Message::Player {
                                    grid_id,
                                    player_id,
                                    event: Event::AddRandomVisualizerOverride,
                                })),
                        )
                        .push(button::icon(Icon::Remove).padding([2, 4]).on_press_maybe(
                            (!visualizer_overrides.is_empty()).then(|| Message::Player {
                                grid_id,
                                player_id,
                                event: Event::RemoveRandomVisualizerOverride,
                            }),
                        ));

                    let mut items = Column::new()
                        .spacing(2)
                        .padding(padding::top(4).bottom(4).left(4).right(12));

                    if !visualizer_overrides.is_empty() {
                        let can_reorder = visualizer_overrides.len() > 1;
                        let mut selected_items = Column::new().spacing(2);
                        for (index, e) in visualizer_overrides.iter().enumerate() {
                            let mut row =
                                Row::new()
                                    .spacing(4)
                                    .align_y(alignment::Vertical::Center)
                                    .push(make_checkbox(
                                        custom_visualizers.display_name_tagged(e),
                                        true,
                                        e.clone(),
                                    ));

                            if can_reorder {
                                row = row
                                    .push(button::mini_icon(Icon::ArrowUpward).padding([2, 4]).on_press_maybe(
                                        (index > 0).then(|| Message::Player {
                                            grid_id,
                                            player_id,
                                            event: Event::MoveVisualizerOverride(index, EditDirection::Up),
                                        }),
                                    ))
                                    .push(button::mini_icon(Icon::ArrowDownward).padding([2, 4]).on_press_maybe(
                                        (index + 1 < visualizer_overrides.len()).then(|| Message::Player {
                                            grid_id,
                                            player_id,
                                            event: Event::MoveVisualizerOverride(index, EditDirection::Down),
                                        }),
                                    ));
                            }

                            selected_items = selected_items.push(make_row(row.into()));
                        }
                        items = items.push(Container::new(selected_items).class(style::Container::VisualizerSelected));
                    }

                    for e in unselected_builtin {
                        items = items.push(make_row(
                            make_checkbox(custom_visualizers.display_name(e), false, e.clone()).into(),
                        ));
                    }

                    if !unselected_custom.is_empty() {
                        items = items.push(Container::new(rule::horizontal(1)).padding([4, 4]));
                        for e in unselected_custom {
                            items = items.push(make_row(
                                make_checkbox(custom_visualizers.display_name(&e), false, e).into(),
                            ));
                        }
                    }

                    let menu_content = Column::new()
                        .push(header)
                        .push(Container::new(rule::horizontal(1)).padding([0, 8]))
                        .push(
                            Container::new(Scrollable::new(items).height(Length::Shrink))
                                .padding(padding::bottom(10).right(6)),
                        );

                    DropDown::new(
                        overlay
                            .top_icon(Icon::Gradient)
                            .on_press(Message::Player {
                                grid_id,
                                player_id,
                                event: Event::ShowVisualizerMenu(None),
                            })
                            .tooltip(lang::thing::visualizer()),
                        Container::new(menu_content)
                            .width(Length::Fixed(300.0))
                            .max_height(280.0)
                            .class(style::Container::Tooltip),
                        *selecting_visualizer,
                    )
                    .on_dismiss(Message::Player {
                        grid_id,
                        player_id,
                        event: Event::ShowVisualizerMenu(Some(false)),
                    })
                };

                let top_controls = overlay.top(
                    vec![
                        overlay
                            .top_icon(Icon::Music)
                            .on_press(Message::OpenDir {
                                path: media.path().clone(),
                            })
                            .tooltip(media.path().render())
                            .into(),
                        visualizer_menu.into(),
                    ],
                    overlay.media_top_right(grid_id, player_id),
                );
                let muted = sink.volume() == 0.0;
                let center_controls = overlay.playback_center(grid_id, player_id, *paused, muted, *looping);
                let bottom_controls = overlay.bottom(grid_id, player_id, sink.get_pos(), *duration);

                let duration_secs = duration.as_secs_f64();
                let position_secs = sink.get_pos().as_secs_f64();
                let progress = if duration.is_zero() {
                    0.0
                } else {
                    (position_secs / duration_secs).clamp(0.0, 1.0)
                };
                let duration_f32 = duration_secs as f32;
                let position_f32 = if duration.is_zero() {
                    position_secs.max(0.0) as f32
                } else {
                    position_secs.clamp(0.0, duration_secs) as f32
                };

                let body: Option<Container> = match active_effects.as_slice() {
                    [] => (!overlay.show).then_some(
                        Container::new(Icon::Music.max_control())
                            .align_x(Alignment::Center)
                            .align_y(Alignment::Center)
                            .width(Length::Fill)
                            .height(Length::Fill),
                    ),
                    [active_effect] => Some(
                        Container::new(audio::visualizer::new(
                            (*active_effect).clone(),
                            custom_visualizers,
                            spectrum,
                            *visualizer_time,
                            *visualizer_dt,
                            progress as f32,
                            duration_f32,
                            position_f32,
                            *paused,
                            theme,
                            vis_theme,
                        ))
                        .width(Length::Fill)
                        .height(Length::Fill),
                    ),
                    effects => {
                        let items = effects
                            .iter()
                            .map(|active_effect| {
                                Container::new(audio::visualizer::new(
                                    (*active_effect).clone(),
                                    custom_visualizers,
                                    spectrum,
                                    *visualizer_time,
                                    *visualizer_dt,
                                    progress as f32,
                                    duration_f32,
                                    position_f32,
                                    *paused,
                                    theme,
                                    vis_theme,
                                ))
                                .width(Length::Fill)
                                .height(Length::Fill)
                                .into()
                            })
                            .collect();

                        Some(
                            grid::arrange(items, orientation, orientation_limit, spacing)
                                .width(Length::Fill)
                                .height(Length::Fill),
                        )
                    }
                };

                Stack::new()
                    .push(body)
                    .push(top_controls)
                    .push(center_controls)
                    .push(bottom_controls)
                    .into()
            }
            #[cfg(feature = "video")]
            State::Video {
                media,
                video,
                position,
                duration,
                paused,
                dragging,
                ..
            } => {
                let overlay = self.overlay(viewport, obscured, self.hovered || selected || *dragging);

                let player = iced_video_player::VideoPlayer::new(video)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .content_fit(content_fit.into())
                    .on_end_of_stream(Message::Player {
                        grid_id,
                        player_id,
                        event: Event::EndOfStream,
                    })
                    .on_new_frame(Message::Player {
                        grid_id,
                        player_id,
                        event: Event::NewFrame,
                    });

                let body = Container::new(player)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .width(Length::Fill)
                    .height(Length::Fill);

                let top_controls = overlay.top(
                    vec![
                        overlay
                            .top_icon(Icon::Movie)
                            .on_press(Message::OpenDir {
                                path: media.path().clone(),
                            })
                            .tooltip(media.path().render())
                            .into(),
                    ],
                    overlay.media_top_right(grid_id, player_id),
                );
                let center_controls =
                    overlay.playback_center(grid_id, player_id, *paused, video.muted(), video.looping());
                let bottom_controls = overlay.bottom(grid_id, player_id, *position, *duration);

                Stack::new()
                    .push(body)
                    .push(top_controls)
                    .push(center_controls)
                    .push(bottom_controls)
                    .into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_svg_media(name: &str) -> Media {
        Media::Svg {
            path: StrictPath::new(name),
        }
    }

    fn sample_svg_prepared() -> PreparedMedia {
        PreparedMedia::Svg(iced::widget::svg::Handle::from_memory(
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_vec(),
        ))
    }

    #[cfg(feature = "audio")]
    #[test]
    fn visualizer_overrides_survive_media_and_state_transitions() {
        let playback = Playback::default();
        let custom_visualizers = CustomVisualizers::default();
        let expected = vec![VisualizerEffect::WavePool, VisualizerEffect::LiquidMarbling];

        let mut player = Player {
            visualizer_overrides: expected.clone(),
            ..Player::default()
        };

        let media = sample_svg_media("01.svg");
        let load_id = next_load_id();
        player.start_loading(media.clone(), load_id, &playback);
        assert_eq!(expected, player.visualizer_overrides);

        assert!(
            player
                .finish_loading(media, Ok(sample_svg_prepared()), &playback, &custom_visualizers)
                .is_ok()
        );
        assert_eq!(Category::Image, player.category());
        assert_eq!(expected, player.visualizer_overrides);

        let err_media = sample_svg_media("02.svg");
        player.start_loading(err_media.clone(), next_load_id(), &playback);
        assert!(
            player
                .finish_loading(err_media, Err("failed".to_string()), &playback, &custom_visualizers)
                .is_err()
        );
        assert!(player.is_error());
        assert_eq!(expected, player.visualizer_overrides);

        player.go_idle();
        assert!(player.is_idle());
        assert_eq!(expected, player.visualizer_overrides);

        player.start_loading(sample_svg_media("03.svg"), next_load_id(), &playback);
        assert_eq!(expected, player.visualizer_overrides);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn prune_visualizer_overrides_works_in_non_audio_states() {
        let playback = Playback::default();
        let custom_visualizers = CustomVisualizers::default();

        let mut player = Player {
            visualizer_overrides: vec![
                VisualizerEffect::WavePool,
                VisualizerEffect::Custom("missing.wgsl".to_string()),
            ],
            ..Player::default()
        };

        let media = sample_svg_media("01.svg");
        player.start_loading(media.clone(), next_load_id(), &playback);
        assert!(
            player
                .finish_loading(media, Ok(sample_svg_prepared()), &playback, &custom_visualizers)
                .is_ok()
        );
        assert_eq!(Category::Image, player.category());

        player.prune_visualizer_overrides(&custom_visualizers);
        assert_eq!(vec![VisualizerEffect::WavePool], player.visualizer_overrides);
    }

    #[test]
    fn hover_state_survives_transitions_and_updates_on_mouse_events() {
        let playback = Playback::default();
        let custom_visualizers = CustomVisualizers::default();
        let mut player = Player::default();

        assert!(!player.hovered);
        assert!(
            player
                .update(Event::MouseEnter, &playback, &custom_visualizers)
                .is_none()
        );
        assert!(player.hovered);

        let media = sample_svg_media("01.svg");
        player.start_loading(media.clone(), next_load_id(), &playback);
        assert!(player.hovered);
        assert!(
            player
                .finish_loading(media, Ok(sample_svg_prepared()), &playback, &custom_visualizers)
                .is_ok()
        );
        assert!(player.hovered);

        let err_media = sample_svg_media("02.svg");
        player.start_loading(err_media.clone(), next_load_id(), &playback);
        assert!(
            player
                .finish_loading(err_media, Err("failed".to_string()), &playback, &custom_visualizers)
                .is_err()
        );
        assert!(player.hovered);

        player.go_idle();
        assert!(player.hovered);

        assert!(
            player
                .update(Event::MouseExit, &playback, &custom_visualizers)
                .is_none()
        );
        assert!(!player.hovered);
    }
}
