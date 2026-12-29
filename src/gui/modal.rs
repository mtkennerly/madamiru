use std::{collections::HashSet, num::NonZeroUsize, sync::LazyLock};

use iced::{
    Alignment, Length, Task, alignment,
    keyboard::Modifiers,
    padding,
    widget::{self, mouse_area, opaque, rule, scrollable},
};
use itertools::Itertools;

use crate::{
    gui::{
        button,
        common::{BrowseFileSubject, BrowseSubject, EditAction, Message, UndoSubject},
        grid,
        icon::Icon,
        shortcuts::{Shortcut, TextHistory},
        style,
        widget::{
            AlignedRows, Checkbox, Column, Container, Element, Row, Scrollable, Space, Stack, checkbox, number_input,
            pick_list, text, tri_checkbox,
        },
    },
    lang::{self, Language},
    media::{self, Media},
    path::StrictPath,
    prelude::Error,
    resource::{
        config::{self, Config, Theme, VisualizerEffect, VisualizerMode},
        playlist,
        visualizer::CustomVisualizers,
    },
};

const RELEASE_URL: &str = "https://github.com/mtkennerly/madamiru/releases";
const GSTREAMER_DOWNLOAD_URL: &str = "https://gstreamer.freedesktop.org/download";
static SCROLLABLE: LazyLock<widget::Id> = LazyLock::new(widget::Id::unique);

pub fn scroll_down() -> Task<Message> {
    widget::operation::scroll_by(
        (*SCROLLABLE).clone(),
        scrollable::AbsoluteOffset { x: 0.0, y: f32::MAX },
    )
}

fn aligned_rows<'a>(rows: Vec<(Element<'a>, Option<Element<'a>>)>) -> AlignedRows<'a> {
    let mut aligned = AlignedRows::new()
        .col_spacing(10.0)
        .row_spacing(10.0)
        .min_label_width(80.0)
        .max_label_width(350.0);

    for (label, control) in rows {
        aligned = aligned.push(label, control);
    }

    aligned
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OverrideChoice<T>(Option<T>);

impl<T: Clone> OverrideChoice<T> {
    fn all(items: &[T]) -> Vec<Self> {
        std::iter::once(Self(None))
            .chain(items.iter().cloned().map(|x| Self(Some(x))))
            .collect()
    }
}

impl<T: ToString> ToString for OverrideChoice<T> {
    fn to_string(&self) -> String {
        match &self.0 {
            Some(value) => value.to_string(),
            None => lang::state::auto(),
        }
    }
}

#[derive(Debug, Clone)]
struct VisualizerEffectChoice {
    effect: VisualizerEffect,
    label: String,
}

impl PartialEq for VisualizerEffectChoice {
    fn eq(&self, other: &Self) -> bool {
        self.effect == other.effect
    }
}

impl Eq for VisualizerEffectChoice {}

impl ToString for VisualizerEffectChoice {
    fn to_string(&self) -> String {
        self.label.clone()
    }
}

impl VisualizerEffectChoice {
    fn new(effect: VisualizerEffect, custom_visualizers: &CustomVisualizers) -> Self {
        let label = custom_visualizers.display_name_tagged(&effect);
        Self { effect, label }
    }

    fn all(custom_visualizers: &CustomVisualizers) -> Vec<Self> {
        custom_visualizers
            .all_effects()
            .into_iter()
            .map(|e| Self::new(e, custom_visualizers))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    EditedSource {
        action: EditAction,
    },
    EditedSourceKind {
        index: usize,
        kind: media::SourceKind,
    },
    EditedSourceEnabled {
        index: usize,
        enabled: bool,
    },
    EditedSourceRecursive {
        index: usize,
        recursive: bool,
    },
    EditedSourceOrder {
        index: usize,
        order: media::SourceOrder,
    },
    EditedSourceFilter {
        index: usize,
        filter: media::SourceFilter,
    },
    EditedAllSourceFilters {
        audio: Option<bool>,
        video: Option<bool>,
        image: Option<bool>,
    },
    ToggleSourceOptions {
        index: usize,
    },
    SelectedGridTab {
        tab: GridTab,
    },
    EditedGridContentFit {
        content_fit: playlist::ContentFit,
    },
    EditedGridOrientation {
        orientation: playlist::Orientation,
    },
    EditedGridOrientationLimitKind {
        fixed: bool,
    },
    EditedGridOrientationLimit {
        limit: NonZeroUsize,
    },
    EditedGridVisualizerMode {
        mode: Option<VisualizerMode>,
    },
    EditedGridVisualizerTheme {
        theme: Option<Theme>,
    },
    Save,
    PlayMedia(Media),
}

pub enum Update {
    SavedGridSettings {
        grid_id: grid::Id,
        settings: grid::Settings,
    },
    PlayMedia {
        grid_id: grid::Id,
        media: Media,
    },
    Task(Task<Message>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalVariant {
    Info,
    Confirm,
    Editor,
    GetApp { app: &'static str, url: &'static str },
}

#[derive(Debug, Clone)]
pub enum Modal {
    Settings,
    GridSettings {
        grid_id: grid::Id,
        tab: GridTab,
        settings: grid::Settings,
        fixed_orientation_limit: NonZeroUsize,
        histories: GridHistories,
        expanded_source: Option<usize>,
    },
    GridMedia {
        grid_id: grid::Id,
        sources: Vec<media::Source>,
    },
    Error {
        variant: Error,
    },
    Errors {
        errors: Vec<Error>,
    },
    AppUpdate {
        release: crate::metadata::Release,
    },
    ConfirmLoadPlaylist {
        path: Option<StrictPath>,
    },
    ConfirmDiscardPlaylist {
        exit: bool,
    },
}

impl Modal {
    pub fn new_grid_settings(grid_id: grid::Id, mut settings: grid::Settings) -> Self {
        let mut histories = GridHistories::default();

        if settings.sources.is_empty() {
            settings.sources.push(media::Source::default());
            histories.sources.push(TextHistory::default())
        } else {
            for source in &settings.sources {
                histories.sources.push(TextHistory::raw(source.raw()));
            }
        }

        let fixed_orientation_limit = match settings.orientation_limit {
            playlist::OrientationLimit::Automatic => playlist::OrientationLimit::default_fixed(),
            playlist::OrientationLimit::Fixed(limit) => limit,
        };

        Self::GridSettings {
            grid_id,
            tab: GridTab::default(),
            settings,
            fixed_orientation_limit,
            histories,
            expanded_source: None,
        }
    }

    pub fn grid_id(&self) -> Option<grid::Id> {
        match self {
            Self::Settings => None,
            Self::GridSettings { grid_id, .. } => Some(*grid_id),
            Self::GridMedia { grid_id, .. } => Some(*grid_id),
            Self::Error { .. } => None,
            Self::Errors { .. } => None,
            Self::AppUpdate { .. } => None,
            Self::ConfirmLoadPlaylist { .. } => None,
            Self::ConfirmDiscardPlaylist { .. } => None,
        }
    }

    pub fn variant(&self) -> ModalVariant {
        match self {
            Self::Error {
                variant: Error::VideosDisabled,
            } => ModalVariant::GetApp {
                app: "GStreamer",
                url: GSTREAMER_DOWNLOAD_URL,
            },
            Self::Errors { errors } if errors.contains(&Error::VideosDisabled) => ModalVariant::GetApp {
                app: "GStreamer",
                url: GSTREAMER_DOWNLOAD_URL,
            },
            Self::Error { .. } | Self::Errors { .. } | Self::GridMedia { .. } => ModalVariant::Info,
            Self::GridSettings { .. }
            | Self::AppUpdate { .. }
            | Self::ConfirmLoadPlaylist { .. }
            | Self::ConfirmDiscardPlaylist { .. } => ModalVariant::Confirm,
            Self::Settings => ModalVariant::Editor,
        }
    }

    pub fn title(&self, _config: &Config) -> Option<Element> {
        match self {
            Self::Settings => None,
            Self::GridSettings { tab, .. } => Some(
                Row::new()
                    .spacing(20)
                    .push(GridTab::Sources.view(*tab))
                    .push(GridTab::Layout.view(*tab))
                    .push(GridTab::Visualizer.view(*tab))
                    .into(),
            ),
            Self::GridMedia { .. } => None,
            Self::Error { .. } => None,
            Self::Errors { .. } => None,
            Self::AppUpdate { .. } => None,
            Self::ConfirmLoadPlaylist { .. } => None,
            Self::ConfirmDiscardPlaylist { .. } => None,
        }
    }

    pub fn message(&self) -> Option<Message> {
        match self {
            Self::Settings => Some(Message::CloseModal),
            Self::GridSettings { .. } => Some(Message::Modal { event: Event::Save }),
            Self::GridMedia { .. } => Some(Message::CloseModal),
            Self::Error { .. } => Some(Message::CloseModal),
            Self::Errors { .. } => Some(Message::CloseModal),
            Self::AppUpdate { release } => Some(Message::OpenUrlAndCloseModal(release.url.clone())),
            Self::ConfirmLoadPlaylist { path } => match path {
                Some(path) => Some(Message::PlaylistLoad { path: path.clone() }),
                None => Some(Message::PlaylistSelect { force: true }),
            },
            Self::ConfirmDiscardPlaylist { exit } => {
                if *exit {
                    Some(Message::Exit { force: true })
                } else {
                    Some(Message::PlaylistReset { force: true })
                }
            }
        }
    }

    pub fn body(
        &self,
        config: &Config,
        modifiers: &Modifiers,
        playlist: Option<&StrictPath>,
        collection: &media::Collection,
        active_media: HashSet<&Media>,
        custom_visualizers: &CustomVisualizers,
    ) -> Option<Column> {
        let mut col = Column::new().spacing(15);

        match self {
            Self::Settings => {
                let vis_mode = config.playback.visualizer.mode.clone();
                let mut mode_controls = Row::new().align_y(Alignment::Center).spacing(10).push(pick_list(
                    VisualizerMode::ALL,
                    Some(vis_mode.normalized()),
                    |value| Message::Config {
                        event: config::Event::VisualizerMode(value),
                    },
                ));

                if let VisualizerMode::Fixed(fixed) = &vis_mode {
                    mode_controls = mode_controls.push(pick_list(
                        VisualizerEffectChoice::all(custom_visualizers),
                        Some(VisualizerEffectChoice::new(fixed.clone(), custom_visualizers)),
                        |choice| Message::Config {
                            event: config::Event::VisualizerMode(VisualizerMode::Fixed(choice.effect)),
                        },
                    ));
                }

                let mut vis_rows = vec![(
                    text(lang::field(&lang::thing::mode())).into(),
                    Some(mode_controls.wrap().vertical_spacing(8).into()),
                )];
                if vis_mode != VisualizerMode::Off {
                    vis_rows.push((
                        text(lang::field(&lang::thing::theme())).into(),
                        Some(
                            pick_list(
                                OverrideChoice::all(Theme::EXPLICIT),
                                Some(OverrideChoice(config.playback.visualizer.theme)),
                                |choice| Message::Config {
                                    event: config::Event::VisualizerTheme(choice.0),
                                },
                            )
                            .into(),
                        ),
                    ));
                }

                let mut vis_col = Column::new()
                    .spacing(10)
                    .width(Length::Fill)
                    .push(
                        Row::new()
                            .align_y(Alignment::Center)
                            .spacing(10)
                            .push(text(lang::field(&lang::thing::visualizer())))
                            .push(
                                Row::new()
                                    .align_y(Alignment::Center)
                                    .spacing(4)
                                    .push(
                                        button::icon(Icon::FolderOpen)
                                            .padding(4)
                                            .on_press(Message::OpenCustomVisualizersDir)
                                            .tooltip(lang::action::open_visualizer_folder()),
                                    )
                                    .push(
                                        button::icon(Icon::Refresh)
                                            .padding(4)
                                            .on_press(Message::ReloadCustomVisualizers)
                                            .tooltip(lang::action::reload_custom_visualizers()),
                                    ),
                            ),
                    )
                    .push(aligned_rows(vis_rows));

                if vis_mode == VisualizerMode::Random {
                    vis_col = vis_col.push(text(lang::field(&lang::state::built_in())));

                    for effect in VisualizerEffect::ALL {
                        let e = effect.clone();
                        vis_col = vis_col.push(checkbox(
                            e.to_string(),
                            config.playback.visualizer.is_effect_enabled(&e),
                            move |enabled| Message::Config {
                                event: config::Event::VisualizerEffectEnabled(e.clone(), enabled),
                            },
                        ));
                    }

                    if !custom_visualizers.is_empty() {
                        vis_col = vis_col
                            .push(rule::horizontal(1))
                            .push(text(lang::field(&lang::state::custom())));

                        for effect in custom_visualizers.effects() {
                            let e = effect.clone();
                            vis_col = vis_col.push(checkbox(
                                custom_visualizers.display_name(&e),
                                config.playback.visualizer.is_effect_enabled(&e),
                                move |enabled| Message::Config {
                                    event: config::Event::VisualizerEffectEnabled(e.clone(), enabled),
                                },
                            ));
                        }
                    }
                }

                let app_card = Container::new(
                    Column::new()
                        .spacing(10)
                        .padding(10)
                        .width(Length::Fill)
                        .push(aligned_rows(vec![
                            (
                                text(lang::field(&lang::thing::language())).into(),
                                Some(
                                    pick_list(Language::ALL, Some(config.view.language), |value| Message::Config {
                                        event: config::Event::Language(value),
                                    })
                                    .into(),
                                ),
                            ),
                            (
                                text(lang::field(&lang::thing::theme())).into(),
                                Some(
                                    pick_list(Theme::ALL, Some(config.view.theme), |value| Message::Config {
                                        event: config::Event::Theme(value),
                                    })
                                    .into(),
                                ),
                            ),
                        ]))
                        .push(
                            Row::new()
                                .align_y(Alignment::Center)
                                .spacing(10)
                                .push(checkbox(
                                    lang::action::check_for_updates(),
                                    config.release.check,
                                    |value| Message::Config {
                                        event: config::Event::CheckRelease(value),
                                    },
                                ))
                                .push(
                                    button::icon(Icon::OpenInBrowser)
                                        .padding(4)
                                        .on_press(Message::OpenUrl(RELEASE_URL.to_string()))
                                        .tooltip(lang::action::view_releases()),
                                ),
                        )
                        .push(checkbox(
                            lang::action::pause_when_window_loses_focus(),
                            config.playback.pause_on_unfocus,
                            |value| Message::Config {
                                event: config::Event::PauseWhenWindowLosesFocus(value),
                            },
                        ))
                        .push(checkbox(
                            lang::action::confirm_when_discarding_unsaved_playlist(),
                            config.view.confirm_discard_playlist,
                            |value| Message::Config {
                                event: config::Event::ConfirmWhenDiscardingUnsavedPlaylist(value),
                            },
                        ))
                        .push(checkbox(
                            lang::action::show_fullscreen_controls(),
                            config.view.show_fullscreen_controls,
                            |value| Message::Config {
                                event: config::Event::ShowFullscreenControls(value),
                            },
                        ))
                        .push(checkbox(
                            lang::action::show_media_borders(),
                            config.view.show_media_borders,
                            |value| Message::Config {
                                event: config::Event::ShowMediaBorders(value),
                            },
                        ))
                        .push(aligned_rows(vec![
                            (
                                text(lang::field(&lang::thing::media_padding())).into(),
                                Some(
                                    Row::new()
                                        .spacing(10)
                                        .align_y(Alignment::Center)
                                        .push(
                                            iced::widget::slider(0..=10, config.view.media_padding, |value| {
                                                Message::Config {
                                                    event: config::Event::MediaPadding(value),
                                                }
                                            })
                                            .step(1)
                                            .width(150),
                                        )
                                        .push(text(config.view.media_padding))
                                        .into(),
                                ),
                            ),
                            (
                                text(lang::field(&lang::thing::grid_padding())).into(),
                                Some(
                                    Row::new()
                                        .spacing(10)
                                        .align_y(Alignment::Center)
                                        .push(
                                            iced::widget::slider(0..=10, config.view.grid_padding, |value| {
                                                Message::Config {
                                                    event: config::Event::GridPadding(value),
                                                }
                                            })
                                            .step(1)
                                            .width(150),
                                        )
                                        .push(text(config.view.grid_padding))
                                        .into(),
                                ),
                            ),
                            (
                                text(lang::field(&lang::thing::group_padding())).into(),
                                Some(
                                    Row::new()
                                        .spacing(10)
                                        .align_y(Alignment::Center)
                                        .push(
                                            iced::widget::slider(0..=10, config.view.group_padding, |value| {
                                                Message::Config {
                                                    event: config::Event::GroupPadding(value),
                                                }
                                            })
                                            .step(1)
                                            .width(150),
                                        )
                                        .push(text(config.view.group_padding))
                                        .into(),
                                ),
                            ),
                        ])),
                );

                let audio_card = Container::new(
                    Column::new()
                        .spacing(10)
                        .padding(10)
                        .width(Length::Fill)
                        .push(
                            Row::new()
                                .spacing(10)
                                .align_y(alignment::Vertical::Center)
                                .push(
                                    button::icon(if config.playback.muted {
                                        Icon::Mute
                                    } else {
                                        Icon::VolumeHigh
                                    })
                                    .on_press(Message::SetMute(!config.playback.muted))
                                    .tooltip(if config.playback.muted {
                                        lang::action::unmute()
                                    } else {
                                        lang::action::mute()
                                    }),
                                )
                                .push(
                                    iced::widget::slider(0.01..=1.0, config.playback.volume, |volume| {
                                        Message::SetVolume { volume }
                                    })
                                    .step(0.01_f32)
                                    .width(150),
                                )
                                .push(
                                    text(format!("{:.0}%", config.playback.volume * 100.0))
                                        .width(50)
                                        .align_x(alignment::Horizontal::Center),
                                ),
                        )
                        .push(rule::horizontal(1))
                        .push(vis_col),
                );

                let image_card = Container::new(
                    aligned_rows(vec![
                        (
                            text(lang::field(&lang::action::play_for_this_many_seconds())).into(),
                            Some(number_input(
                                config.playback.image_duration.get().min(i32::MAX as usize) as i32,
                                1..=86400,
                                |value| Message::Config {
                                    event: config::Event::ImageDuration(
                                        NonZeroUsize::new(value as usize).unwrap_or(NonZeroUsize::MIN),
                                    ),
                                },
                            )),
                        ),
                        (
                            text(lang::field(&lang::thing::minimum_animation_loops())).into(),
                            Some(number_input(
                                config.playback.minimum_animation_loops.min(i32::MAX as usize) as i32,
                                0..=1000,
                                |value| Message::Config {
                                    event: config::Event::MinimumAnimationLoops(value.max(0) as usize),
                                },
                            )),
                        ),
                    ])
                    .padding(10),
                );

                col = col
                    .width(Length::Fill)
                    .push(settings_section(lang::field(&lang::thing::application()), app_card))
                    .push(settings_section(lang::field(&lang::thing::audio()), audio_card))
                    .push(settings_section(lang::field(&lang::thing::image()), image_card));
            }
            Self::GridSettings {
                tab: GridTab::Sources,
                settings,
                histories,
                expanded_source,
                ..
            } => {
                let aggregate = (settings.sources.len() > 1).then(|| settings.aggregate_source_filter_state());
                if let Some(aggregate) = aggregate {
                    let mut bulk_checks = Row::new().spacing(15).align_y(alignment::Vertical::Center);
                    #[cfg(feature = "audio")]
                    {
                        bulk_checks = bulk_checks.push(tri_checkbox(lang::thing::audio(), aggregate.audio, |audio| {
                            Message::Modal {
                                event: Event::EditedAllSourceFilters {
                                    audio: Some(audio),
                                    video: None,
                                    image: None,
                                },
                            }
                        }));
                    }
                    #[cfg(feature = "video")]
                    {
                        bulk_checks = bulk_checks.push(tri_checkbox(lang::thing::video(), aggregate.video, |video| {
                            Message::Modal {
                                event: Event::EditedAllSourceFilters {
                                    audio: None,
                                    video: Some(video),
                                    image: None,
                                },
                            }
                        }));
                    }
                    bulk_checks = bulk_checks.push(tri_checkbox(lang::thing::image(), aggregate.image, |image| {
                        Message::Modal {
                            event: Event::EditedAllSourceFilters {
                                audio: None,
                                video: None,
                                image: Some(image),
                            },
                        }
                    }));

                    col = col
                        .push(aligned_rows(vec![(
                            text(lang::field(&lang::thing::media())).into(),
                            Some(bulk_checks.wrap().vertical_spacing(8).into()),
                        )]))
                        .push(rule::horizontal(1));
                }

                for (index, source) in settings.sources.iter().enumerate() {
                    let is_expanded = *expanded_source == Some(index);
                    let row = Row::new()
                        .spacing(10)
                        .align_y(alignment::Vertical::Center)
                        .push(
                            Row::new()
                                .spacing(4)
                                .align_y(alignment::Vertical::Center)
                                .push(
                                    Checkbox::new(source.enabled())
                                        .on_toggle(move |enabled| Message::Modal {
                                            event: Event::EditedSourceEnabled { index, enabled },
                                        })
                                        .size(20),
                                )
                                .push(
                                    button::move_up(
                                        |action| Message::Modal {
                                            event: Event::EditedSource { action },
                                        },
                                        index,
                                    )
                                    .padding(4),
                                )
                                .push(
                                    button::move_down(
                                        |action| Message::Modal {
                                            event: Event::EditedSource { action },
                                        },
                                        index,
                                        settings.sources.len(),
                                    )
                                    .padding(4),
                                )
                                .push(pick_list(media::SourceKind::ALL, Some(source.kind()), move |kind| {
                                    Message::Modal {
                                        event: Event::EditedSourceKind { index, kind },
                                    }
                                })),
                        )
                        .push(UndoSubject::Source { index }.view(&histories.sources[index].current()))
                        .push({
                            let mut actions = Row::new().spacing(4).align_y(alignment::Vertical::Center);
                            match source {
                                media::Source::Path { path, .. } => {
                                    actions = actions
                                        .push(
                                            button::choose_folder(
                                                BrowseSubject::Source { index },
                                                media::fill_placeholders_in_path(path, playlist),
                                                modifiers,
                                            )
                                            .padding(4),
                                        )
                                        .push(
                                            button::choose_file(
                                                BrowseFileSubject::Source { index },
                                                media::fill_placeholders_in_path(path, playlist),
                                                modifiers,
                                            )
                                            .padding(4),
                                        );
                                }
                                media::Source::Glob { .. } => {}
                            }
                            actions
                                .push(
                                    button::icon(Icon::Tune)
                                        .class(style::Button::IconToggle {
                                            open: is_expanded,
                                            active: source_has_indicator(source, aggregate),
                                        })
                                        .padding(4)
                                        .tooltip(source_options_tooltip(source))
                                        .on_press(Message::Modal {
                                            event: Event::ToggleSourceOptions { index },
                                        }),
                                )
                                .push(
                                    button::icon(Icon::Close)
                                        .padding(4)
                                        .on_press(Message::Modal {
                                            event: Event::EditedSource {
                                                action: EditAction::Remove(index),
                                            },
                                        })
                                        .enabled(settings.sources.len() > 1),
                                )
                        });

                    if is_expanded {
                        let filter = source.filter();
                        let mut media_checks = Row::new().spacing(15).align_y(alignment::Vertical::Center);
                        #[cfg(feature = "audio")]
                        {
                            media_checks =
                                media_checks.push(checkbox(lang::thing::audio(), filter.audio, move |audio| {
                                    Message::Modal {
                                        event: Event::EditedSourceFilter {
                                            index,
                                            filter: media::SourceFilter { audio, ..filter },
                                        },
                                    }
                                }));
                        }
                        #[cfg(feature = "video")]
                        {
                            media_checks =
                                media_checks.push(checkbox(lang::thing::video(), filter.video, move |video| {
                                    Message::Modal {
                                        event: Event::EditedSourceFilter {
                                            index,
                                            filter: media::SourceFilter { video, ..filter },
                                        },
                                    }
                                }));
                        }
                        media_checks = media_checks.push(checkbox(lang::thing::image(), filter.image, move |image| {
                            Message::Modal {
                                event: Event::EditedSourceFilter {
                                    index,
                                    filter: media::SourceFilter { image, ..filter },
                                },
                            }
                        }));

                        let mut options_col =
                            Column::new()
                                .spacing(10)
                                .padding(10)
                                .width(Length::Fill)
                                .push(aligned_rows(vec![
                                    (
                                        text(lang::field(&lang::thing::order())).into(),
                                        Some(
                                            pick_list(media::SourceOrder::ALL, Some(source.order()), move |order| {
                                                Message::Modal {
                                                    event: Event::EditedSourceOrder { index, order },
                                                }
                                            })
                                            .into(),
                                        ),
                                    ),
                                    (
                                        text(lang::field(&lang::thing::media())).into(),
                                        Some(media_checks.wrap().vertical_spacing(8).into()),
                                    ),
                                ]));

                        if let media::Source::Path { recursive, .. } = source {
                            options_col = options_col.push(checkbox(
                                lang::action::include_subfolders(),
                                *recursive,
                                move |recursive| Message::Modal {
                                    event: Event::EditedSourceRecursive { index, recursive },
                                },
                            ));
                        }

                        let options_panel = Container::new(options_col)
                            .width(Length::Fill)
                            .class(style::Container::Control);

                        col = col.push(Column::new().spacing(6).push(row).push(options_panel));
                    } else {
                        col = col.push(row);
                    }
                }

                col = col.push(button::icon(Icon::Add).padding(4).on_press(Message::Modal {
                    event: Event::EditedSource {
                        action: EditAction::Add,
                    },
                }));
            }
            Self::GridSettings {
                tab: GridTab::Layout,
                settings,
                ..
            } => {
                let fixed_limit = settings.orientation_limit.fixed();

                col = col.push(aligned_rows(vec![
                    (
                        text(lang::field(&lang::thing::orientation())).into(),
                        Some(
                            pick_list(playlist::Orientation::ALL, Some(settings.orientation), |orientation| {
                                Message::Modal {
                                    event: Event::EditedGridOrientation { orientation },
                                }
                            })
                            .into(),
                        ),
                    ),
                    (
                        checkbox(
                            if fixed_limit.is_some() {
                                lang::field(&lang::thing::items_per_line())
                            } else {
                                lang::thing::items_per_line()
                            },
                            fixed_limit.is_some(),
                            |fixed| Message::Modal {
                                event: Event::EditedGridOrientationLimitKind { fixed },
                            },
                        )
                        .into(),
                        fixed_limit.map(|limit| {
                            number_input(limit.get().min(i32::MAX as usize) as i32, 1..=100, |value| {
                                Message::Modal {
                                    event: Event::EditedGridOrientationLimit {
                                        limit: NonZeroUsize::new(value as usize).unwrap_or(NonZeroUsize::MIN),
                                    },
                                }
                            })
                        }),
                    ),
                    (
                        text(lang::field(&lang::thing::content_fit())).into(),
                        Some(
                            pick_list(playlist::ContentFit::ALL, Some(settings.content_fit), |content_fit| {
                                Message::Modal {
                                    event: Event::EditedGridContentFit { content_fit },
                                }
                            })
                            .into(),
                        ),
                    ),
                ]));
            }
            Self::GridSettings {
                tab: GridTab::Visualizer,
                settings,
                ..
            } => {
                let effective_mode = settings.visualizer.effective_mode(&config.playback.visualizer);

                let mut mode_controls = Row::new().align_y(Alignment::Center).spacing(10).push(pick_list(
                    OverrideChoice::all(VisualizerMode::ALL),
                    Some(OverrideChoice(
                        settings.visualizer.mode.as_ref().map(VisualizerMode::normalized),
                    )),
                    |choice| Message::Modal {
                        event: Event::EditedGridVisualizerMode { mode: choice.0 },
                    },
                ));

                if let Some(VisualizerMode::Fixed(fixed)) = &settings.visualizer.mode {
                    mode_controls = mode_controls.push(pick_list(
                        VisualizerEffectChoice::all(custom_visualizers),
                        Some(VisualizerEffectChoice::new(fixed.clone(), custom_visualizers)),
                        |choice| Message::Modal {
                            event: Event::EditedGridVisualizerMode {
                                mode: Some(VisualizerMode::Fixed(choice.effect)),
                            },
                        },
                    ));
                }

                let mut rows = vec![(
                    text(lang::field(&lang::thing::mode())).into(),
                    Some(mode_controls.wrap().vertical_spacing(8).into()),
                )];

                if effective_mode != VisualizerMode::Off {
                    rows.push((
                        text(lang::field(&lang::thing::theme())).into(),
                        Some(
                            pick_list(
                                OverrideChoice::all(Theme::EXPLICIT),
                                Some(OverrideChoice(settings.visualizer.theme)),
                                |choice| Message::Modal {
                                    event: Event::EditedGridVisualizerTheme { theme: choice.0 },
                                },
                            )
                            .into(),
                        ),
                    ));
                }

                col = col.push(aligned_rows(rows));
            }
            Self::GridMedia { sources, .. } => {
                col = col.spacing(0);

                let all_media = collection.all_for_sources(sources);

                if all_media.is_empty() {
                    col = col.push(text(lang::tell::no_media_found_in_sources()));
                }

                for media in all_media {
                    col = col.push(
                        Row::new()
                            .spacing(6)
                            .align_y(Alignment::Start)
                            .push(
                                Row::new()
                                    .spacing(6)
                                    .align_y(Alignment::Center)
                                    .push(if collection.is_error(media) {
                                        button::icon(Icon::Error).padding(4)
                                    } else {
                                        button::icon(Icon::Play).padding(4).on_press_maybe(
                                            (!active_media.contains(media)).then(|| Message::Modal {
                                                event: Event::PlayMedia(media.clone()),
                                            }),
                                        )
                                    })
                                    .push(
                                        match media.category() {
                                            media::Category::Image => Icon::Image,
                                            #[cfg(feature = "audio")]
                                            media::Category::Audio => Icon::Music,
                                            #[cfg(feature = "video")]
                                            media::Category::Video => Icon::Movie,
                                        }
                                        .small_control(),
                                    )
                                    .push(button::open_path(media.path().clone(), modifiers).padding(4)),
                            )
                            .push(
                                Container::new(text(media.path().raw()).wrapping(widget::text::Wrapping::WordOrGlyph))
                                    .padding(padding::top(3)),
                            ),
                    );
                }
            }
            Self::Error { variant } => {
                col = col.push(text(lang::handle_error(variant)));
            }
            Self::Errors { errors } => {
                col = col.push(text(errors.iter().map(lang::handle_error).join("\n\n")));
            }
            Self::AppUpdate { release } => {
                col = col
                    .push(text(lang::tell::new_version_available(
                        release.version.to_string().as_str(),
                    )))
                    .push(text(lang::ask::view_release_notes()));
            }
            Self::ConfirmLoadPlaylist { .. } => {
                col = col.push(text(lang::join!(
                    lang::tell::playlist_has_unsaved_changes(),
                    lang::ask::load_new_playlist_anyway()
                )));
            }
            Self::ConfirmDiscardPlaylist { .. } => {
                col = col.push(text(lang::join!(
                    lang::tell::playlist_has_unsaved_changes(),
                    lang::ask::discard_changes()
                )));
            }
        }

        Some(col)
    }

    pub fn controls(&self) -> Element {
        let row = match self.variant() {
            ModalVariant::Info | ModalVariant::Editor => {
                Row::new().push(button::primary(lang::action::close()).on_press_maybe(self.message()))
            }
            ModalVariant::Confirm => Row::new()
                .push(button::primary(lang::action::confirm()).on_press_maybe(self.message()))
                .push(button::negative(lang::action::cancel()).on_press(Message::CloseModal)),
            ModalVariant::GetApp { app, url } => Row::new()
                .push(
                    button::primary(lang::action::get_app(app))
                        .on_press(Message::OpenUrl(url.to_string()))
                        .tooltip(url.to_string()),
                )
                .push(button::secondary(lang::action::close()).on_press_maybe(self.message())),
        };

        row.spacing(16).padding([0, 20]).into()
    }

    fn content<'a>(
        &'a self,
        title: Option<Element<'a>>,
        max_body_height: f32,
        config: &Config,
        modifiers: &Modifiers,
        playlist: Option<&StrictPath>,
        collection: &media::Collection,
        active_media: HashSet<&Media>,
        custom_visualizers: &CustomVisualizers,
    ) -> Container<'a> {
        let mut container = Container::new(
            Column::new()
                .spacing(20)
                .padding(padding::top(20).bottom(20))
                .align_x(Alignment::Center)
                .push(title.map(|title| Container::new(title).padding([0, 20])))
                .push(
                    self.body(
                        config,
                        modifiers,
                        playlist,
                        collection,
                        active_media,
                        custom_visualizers,
                    )
                    .map(|body| {
                        Container::new(Scrollable::new(body.padding([0, 20])).id((*SCROLLABLE).clone()))
                            .padding(padding::right(5))
                            .max_height(max_body_height)
                    }),
                )
                .push(Container::new(self.controls())),
        )
        .class(style::Container::ModalForeground);

        if matches!(self, Self::Settings) {
            container = container.max_width(525);
        }

        container
    }

    pub fn apply_shortcut(&mut self, subject: UndoSubject, shortcut: Shortcut) -> bool {
        match self {
            Self::Settings
            | Self::GridMedia { .. }
            | Self::Error { .. }
            | Self::Errors { .. }
            | Self::AppUpdate { .. }
            | Self::ConfirmLoadPlaylist { .. }
            | Self::ConfirmDiscardPlaylist { .. } => false,
            Self::GridSettings {
                settings, histories, ..
            } => match subject {
                UndoSubject::Source { index } => {
                    if let (Some(history), Some(source)) =
                        (histories.sources.get_mut(index), settings.sources.get_mut(index))
                    {
                        source.reset(history.apply(shortcut));
                        true
                    } else {
                        false
                    }
                }
            },
        }
    }

    #[must_use]
    pub fn update(&mut self, event: Event) -> Option<Update> {
        match self {
            Self::Settings
            | Self::Error { .. }
            | Self::Errors { .. }
            | Self::AppUpdate { .. }
            | Self::ConfirmLoadPlaylist { .. }
            | Self::ConfirmDiscardPlaylist { .. } => None,
            Self::GridSettings {
                grid_id,
                tab,
                settings,
                fixed_orientation_limit,
                histories,
                expanded_source,
            } => match event {
                Event::EditedSource { action } => {
                    match action {
                        EditAction::Add => {
                            let value = StrictPath::default();
                            histories.sources.push(TextHistory::path(&value));
                            settings.push_source(media::Source::new_path(value));
                            return Some(Update::Task(scroll_down()));
                        }
                        EditAction::Change(index, value) => {
                            if let (Some(history), Some(source)) =
                                (histories.sources.get_mut(index), settings.sources.get_mut(index))
                            {
                                history.push(&value);
                                source.reset(value);
                            }
                        }
                        EditAction::Remove(index) => {
                            if index < histories.sources.len() && index < settings.sources.len() {
                                histories.sources.remove(index);
                                settings.sources.remove(index);
                                *expanded_source = expanded_source.and_then(|expanded| {
                                    if expanded == index {
                                        None
                                    } else if expanded > index {
                                        Some(expanded - 1)
                                    } else {
                                        Some(expanded)
                                    }
                                });
                            }
                        }
                        EditAction::Move(index, direction) => {
                            let offset = direction.shift(index);
                            if index < histories.sources.len()
                                && offset < histories.sources.len()
                                && index < settings.sources.len()
                                && offset < settings.sources.len()
                            {
                                histories.sources.swap(index, offset);
                                settings.sources.swap(index, offset);
                                *expanded_source = expanded_source.map(|expanded| {
                                    if expanded == index {
                                        offset
                                    } else if expanded == offset {
                                        index
                                    } else {
                                        expanded
                                    }
                                });
                            }
                        }
                    }
                    None
                }
                Event::EditedSourceKind { index, kind } => {
                    if let Some(source) = settings.sources.get_mut(index) {
                        source.set_kind(kind);
                    }
                    None
                }
                Event::EditedSourceEnabled { index, enabled } => {
                    if let Some(source) = settings.sources.get_mut(index) {
                        source.set_enabled(enabled);
                    }
                    None
                }
                Event::EditedSourceRecursive { index, recursive } => {
                    if let Some(source) = settings.sources.get_mut(index) {
                        source.set_recursive(recursive);
                    }
                    None
                }
                Event::EditedSourceOrder { index, order } => {
                    if let Some(source) = settings.sources.get_mut(index) {
                        source.set_order(order);
                    }
                    None
                }
                Event::EditedSourceFilter { index, filter } => {
                    if let Some(source) = settings.sources.get_mut(index) {
                        source.set_filter(filter);
                    }
                    None
                }
                Event::EditedAllSourceFilters { audio, video, image } => {
                    for source in &mut settings.sources {
                        let mut filter = source.filter();
                        if let Some(audio) = audio {
                            filter.audio = audio;
                        }
                        if let Some(video) = video {
                            filter.video = video;
                        }
                        if let Some(image) = image {
                            filter.image = image;
                        }
                        source.set_filter(filter);
                    }
                    None
                }
                Event::ToggleSourceOptions { index } => {
                    if index >= settings.sources.len() || *expanded_source == Some(index) {
                        *expanded_source = None;
                    } else {
                        *expanded_source = Some(index);
                    }
                    None
                }
                Event::SelectedGridTab { tab: new_tab } => {
                    *expanded_source = None;
                    *tab = new_tab;
                    None
                }
                Event::EditedGridContentFit { content_fit } => {
                    settings.content_fit = content_fit;
                    None
                }
                Event::EditedGridOrientation { orientation } => {
                    settings.orientation = orientation;
                    None
                }
                Event::EditedGridOrientationLimitKind { fixed } => {
                    if fixed {
                        settings.orientation_limit = playlist::OrientationLimit::Fixed(*fixed_orientation_limit);
                    } else {
                        settings.orientation_limit = playlist::OrientationLimit::Automatic;
                    }
                    None
                }
                Event::EditedGridOrientationLimit { limit } => {
                    *fixed_orientation_limit = limit;
                    settings.orientation_limit = playlist::OrientationLimit::Fixed(limit);
                    None
                }
                Event::EditedGridVisualizerMode { mode } => {
                    settings.visualizer.mode = mode;
                    None
                }
                Event::EditedGridVisualizerTheme { theme } => {
                    settings.visualizer.theme = theme;
                    None
                }
                Event::Save => {
                    for index in (0..settings.sources.len()).rev() {
                        if settings.sources[index].is_empty() {
                            settings.sources.remove(index);
                        }
                    }

                    Some(Update::SavedGridSettings {
                        grid_id: *grid_id,
                        settings: settings.clone(),
                    })
                }
                Event::PlayMedia(_) => None,
            },
            Self::GridMedia { grid_id, .. } => match event {
                Event::PlayMedia(media) => Some(Update::PlayMedia {
                    grid_id: *grid_id,
                    media,
                }),
                _ => None,
            },
        }
    }

    pub fn view(
        &self,
        viewport: iced::Size,
        config: &Config,
        modifiers: &Modifiers,
        playlist: Option<&StrictPath>,
        collection: &media::Collection,
        active_media: HashSet<&Media>,
        custom_visualizers: &CustomVisualizers,
    ) -> Element {
        let title = self.title(config);
        let layout = modal_layout(viewport, title.is_some());

        Stack::new()
            .push({
                let mut area = mouse_area(
                    Container::new(Space::new().width(Length::Fill).height(Length::Fill))
                        .class(style::Container::ModalBackground),
                );

                match self.variant() {
                    ModalVariant::Info | ModalVariant::Confirm | ModalVariant::Editor | ModalVariant::GetApp { .. } => {
                        area = area.on_press(Message::CloseModal);
                    }
                }

                area
            })
            .push(
                Container::new(opaque(self.content(
                    title,
                    layout.max_body_height,
                    config,
                    modifiers,
                    playlist,
                    collection,
                    active_media,
                    custom_visualizers,
                )))
                .center(Length::Fill)
                .padding([layout.vertical_padding, layout.horizontal_padding]),
            )
            .into()
    }
}

fn source_has_indicator(source: &media::Source, aggregate: Option<grid::AggregateFilterState>) -> bool {
    if !source.order().is_default() || source.recursive() {
        return true;
    }

    let filter = source.filter();
    let differs = |enabled: bool, group: Option<grid::FilterState>| match group {
        None | Some(grid::FilterState::Some) => !enabled,
        Some(grid::FilterState::All | grid::FilterState::None) => false,
    };

    #[cfg(feature = "audio")]
    if differs(filter.audio, aggregate.map(|a| a.audio)) {
        return true;
    }
    #[cfg(feature = "video")]
    if differs(filter.video, aggregate.map(|a| a.video)) {
        return true;
    }
    differs(filter.image, aggregate.map(|a| a.image))
}

fn source_options_tooltip(source: &media::Source) -> String {
    let filter = source.filter();
    let mut media_types = Vec::new();
    #[cfg(feature = "audio")]
    if filter.audio {
        media_types.push(lang::thing::audio());
    }
    #[cfg(feature = "video")]
    if filter.video {
        media_types.push(lang::thing::video());
    }
    if filter.image {
        media_types.push(lang::thing::image());
    }

    let media_summary = if media_types.is_empty() {
        lang::state::off()
    } else {
        media_types.join(", ")
    };

    let mut summary = format!(
        "{} {}\n{} {}",
        lang::field(&lang::thing::order()),
        source.order().to_string(),
        lang::field(&lang::thing::media()),
        media_summary,
    );
    if source.recursive() {
        summary.push('\n');
        summary.push_str(&lang::action::include_subfolders());
    }
    summary
}

fn settings_section<'a>(title: String, content: Container<'a>) -> Column<'a> {
    Column::new()
        .spacing(6)
        .width(Length::Fill)
        .push(text(title))
        .push(content.width(Length::Fill).class(style::Container::Control))
}

struct ModalLayout {
    horizontal_padding: f32,
    vertical_padding: f32,
    max_body_height: f32,
}

fn modal_layout(viewport: iced::Size, has_title: bool) -> ModalLayout {
    let horizontal_padding = ((viewport.width - 600.0) / 2.0).clamp(20.0, 100.0);
    let vertical_padding = ((viewport.height - 440.0) / 2.0).clamp(20.0, 60.0);
    let chrome_height = if has_title { 150.0 } else { 100.0 };
    let max_body_height = (viewport.height - 2.0 * vertical_padding - chrome_height).max(50.0);

    ModalLayout {
        horizontal_padding,
        vertical_padding,
        max_body_height,
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum GridTab {
    #[default]
    Sources,
    Layout,
    Visualizer,
}

impl GridTab {
    fn view(&self, selected: Self) -> Element {
        let label = match self {
            GridTab::Sources => lang::thing::sources(),
            GridTab::Layout => lang::thing::layout(),
            GridTab::Visualizer => lang::thing::visualizer(),
        };

        Column::new()
            .width(80)
            .spacing(2)
            .align_x(alignment::Horizontal::Center)
            .push(button::bare(label).on_press(Message::Modal {
                event: Event::SelectedGridTab { tab: *self },
            }))
            .push((*self == selected).then_some(rule::horizontal(2)))
            .into()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GridHistories {
    pub sources: Vec<TextHistory>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_source_edit_indices_do_not_panic() {
        let mut settings = grid::Settings::default();
        settings.sources.push(media::Source::new_path(StrictPath::new("/keep")));
        let mut modal = Modal::new_grid_settings(iced::widget::pane_grid::State::new(()).1, settings);

        let _ = modal.update(Event::EditedSource {
            action: EditAction::Change(5, "/picked".to_string()),
        });
        let _ = modal.update(Event::EditedSource {
            action: EditAction::Remove(5),
        });
        let _ = modal.update(Event::EditedSourceKind {
            index: 5,
            kind: media::SourceKind::Glob,
        });
        let _ = modal.update(Event::EditedSourceOrder {
            index: 5,
            order: media::SourceOrder::Sequential,
        });
        let _ = modal.update(Event::EditedSourceRecursive {
            index: 5,
            recursive: true,
        });
        let _ = modal.update(Event::EditedSourceEnabled {
            index: 5,
            enabled: false,
        });
        let _ = modal.update(Event::EditedSourceFilter {
            index: 5,
            filter: media::SourceFilter {
                audio: false,
                video: false,
                image: true,
            },
        });
        let _ = modal.update(Event::ToggleSourceOptions { index: 5 });
        assert!(!modal.apply_shortcut(UndoSubject::Source { index: 5 }, Shortcut::Undo));

        match modal {
            Modal::GridSettings {
                settings,
                expanded_source,
                ..
            } => {
                assert_eq!(1, settings.sources.len());
                assert_eq!("/keep", settings.sources[0].raw());
                assert_eq!(None, expanded_source);
            }
            _ => panic!("expected GridSettings modal"),
        }
    }

    #[test]
    fn expanded_source_tracks_moves_removals_and_bulk_filters() {
        let mut settings = grid::Settings::default();
        settings.sources.push(media::Source::new_path(StrictPath::new("/a")));
        settings.sources.push(media::Source::new_path(StrictPath::new("/b")));
        let mut modal = Modal::new_grid_settings(iced::widget::pane_grid::State::new(()).1, settings);

        let _ = modal.update(Event::ToggleSourceOptions { index: 0 });
        assert!(matches!(
            modal,
            Modal::GridSettings {
                expanded_source: Some(0),
                ..
            }
        ));

        // Moving the expanded source down keeps it expanded at its new index.
        let _ = modal.update(Event::EditedSource {
            action: EditAction::Move(0, crate::gui::common::EditDirection::Down),
        });
        assert!(matches!(
            modal,
            Modal::GridSettings {
                expanded_source: Some(1),
                ..
            }
        ));

        // Editing one source's filter produces a mixed aggregate state.
        let _ = modal.update(Event::EditedSourceFilter {
            index: 1,
            filter: media::SourceFilter {
                audio: false,
                video: true,
                image: true,
            },
        });
        if let Modal::GridSettings { settings, .. } = &modal {
            assert_eq!(
                grid::AggregateFilterState {
                    audio: grid::FilterState::Some,
                    video: grid::FilterState::All,
                    image: grid::FilterState::All,
                },
                settings.aggregate_source_filter_state()
            );
        } else {
            panic!("expected GridSettings modal");
        }

        // Bulk edit applies to every source.
        let _ = modal.update(Event::EditedAllSourceFilters {
            audio: Some(false),
            video: None,
            image: None,
        });
        if let Modal::GridSettings { settings, .. } = &modal {
            assert_eq!(grid::FilterState::None, settings.aggregate_source_filter_state().audio);
            assert!(settings.sources.iter().all(|s| !s.filter().audio));
        } else {
            panic!("expected GridSettings modal");
        }

        // Removing the expanded source collapses it.
        let _ = modal.update(Event::EditedSource {
            action: EditAction::Remove(1),
        });
        assert!(matches!(
            modal,
            Modal::GridSettings {
                expanded_source: None,
                ..
            }
        ));
    }

    #[test]
    fn source_indicator_hides_unanimous_group_filters_and_flags_differences() {
        let mut no_image = media::Source::new_path(StrictPath::new("/a"));
        no_image.set_filter(media::SourceFilter {
            audio: true,
            video: true,
            image: false,
        });
        let default_source = media::Source::new_path(StrictPath::new("/b"));

        // Single source (no top bar): disabled media type shows indicator.
        assert!(source_has_indicator(&no_image, None));
        assert!(!source_has_indicator(&default_source, None));

        // Multiple sources with unanimous filter: no dots for the unanimous filter.
        let unanimous = grid::Settings {
            sources: vec![no_image.clone(), no_image.clone()],
            ..Default::default()
        }
        .aggregate_source_filter_state();
        assert!(!source_has_indicator(&no_image, Some(unanimous)));

        // Non-default order or recursive still shows indicator even when filters are unanimous.
        let mut seq_no_image = no_image.clone();
        seq_no_image.set_order(media::SourceOrder::Sequential);
        assert!(source_has_indicator(&seq_no_image, Some(unanimous)));

        let mut rec_no_image = no_image.clone();
        rec_no_image.set_recursive(true);
        assert!(source_has_indicator(&rec_no_image, Some(unanimous)));

        // Enabled/disabled is shown directly on the row, so it does not trigger the tune indicator.
        let mut disabled_no_image = no_image.clone();
        disabled_no_image.set_enabled(false);
        assert!(!source_has_indicator(&disabled_no_image, Some(unanimous)));

        // Multiple sources with mixed filter: only the restricted source gets a dot.
        let mixed = grid::Settings {
            sources: vec![no_image.clone(), default_source.clone()],
            ..Default::default()
        }
        .aggregate_source_filter_state();
        assert!(source_has_indicator(&no_image, Some(mixed)));
        assert!(!source_has_indicator(&default_source, Some(mixed)));
    }

    #[test]
    fn modal_layout_scales_monotonically_with_viewport() {
        let mut prev_available_width = 0.0;
        for width in (480..=1200).step_by(10) {
            let w = width as f32;
            let layout = modal_layout(iced::Size::new(w, 600.0), false);
            assert!((20.0..=100.0).contains(&layout.horizontal_padding));
            let available_width = w - 2.0 * layout.horizontal_padding;
            assert!(
                available_width >= prev_available_width,
                "available width decreased at width={w}: {available_width} < {prev_available_width}"
            );
            prev_available_width = available_width;
        }

        for has_title in [false, true] {
            let mut prev_body_height = 0.0;
            for height in (360..=900).step_by(10) {
                let h = height as f32;
                let layout = modal_layout(iced::Size::new(930.0, h), has_title);
                assert!((20.0..=60.0).contains(&layout.vertical_padding));
                assert!(
                    layout.max_body_height >= prev_body_height,
                    "max body height decreased at height={h} (has_title={has_title}): {} < {prev_body_height}",
                    layout.max_body_height
                );
                prev_body_height = layout.max_body_height;
            }
        }
    }

    #[test]
    fn videos_disabled_error_modals_use_get_app_variant() {
        let expected = ModalVariant::GetApp {
            app: "GStreamer",
            url: GSTREAMER_DOWNLOAD_URL,
        };
        assert_eq!(
            expected,
            Modal::Error {
                variant: Error::VideosDisabled
            }
            .variant()
        );
        assert_eq!(
            ModalVariant::Info,
            Modal::Error {
                variant: Error::NoMediaFound
            }
            .variant()
        );
        assert_eq!(
            expected,
            Modal::Errors {
                errors: vec![Error::NoMediaFound, Error::VideosDisabled]
            }
            .variant()
        );
        assert_eq!(
            ModalVariant::Info,
            Modal::Errors {
                errors: vec![Error::NoMediaFound]
            }
            .variant()
        );
        assert_eq!(ModalVariant::Editor, Modal::Settings.variant());
    }
}
