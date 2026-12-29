use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};

const MAX_CONCURRENT_SCANS: usize = 4;
const SCAN_BATCH_SIZE_IDLE: usize = 1;
const SCAN_BATCH_SIZE_FILLED: usize = 8;

use iced::{Length, Padding, Subscription, Task, keyboard, widget::pane_grid};
use itertools::Itertools;

use crate::{
    gui::{
        button,
        common::{BrowseFileSubject, Flags, Message, PaneEvent, Selection, Step},
        grid::{self, Grid},
        icon::Icon,
        modal::{self, Modal},
        player::{self, Player},
        shortcuts::{Shortcut, TextHistory},
        style::{self, Theme},
        widget::{Column, Container, DropDown, Element, PaneGrid, Responsive, Row, Stack},
    },
    lang, media,
    path::StrictPath,
    prelude::{Change, Error, STEAM_DECK},
    resource::{
        ResourceFile, SaveableResourceFile,
        cache::Cache,
        config::{self, Config},
        playlist::{self, Playlist},
        visualizer::CustomVisualizers,
    },
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SaveKind {
    Config,
    Cache,
}

pub struct App {
    theme: Theme,
    system_theme: iced::theme::Mode,
    config: Config,
    cache: Cache,
    modals: Vec<Modal>,
    pending_save: HashMap<SaveKind, Instant>,
    modifiers: keyboard::Modifiers,
    grids: pane_grid::State<Grid>,
    media: media::Collection,
    pending_scans: VecDeque<media::Scan>,
    in_flight_scans: usize,
    last_tick: Instant,
    #[allow(unused)] // TODO: https://github.com/iced-rs/iced/pull/2691
    dragging_pane: bool,
    dragged_files: HashSet<StrictPath>,
    viewing_menu: bool,
    viewing_pane_controls: Option<grid::Id>,
    playlist_path: Option<StrictPath>,
    playlist_dirty: bool,
    selection: Selection,
    #[cfg_attr(not(feature = "audio"), allow(unused))]
    default_audio_output_device: Option<String>,
    window_mode: iced::window::Mode,
    custom_visualizers: CustomVisualizers,
}

impl App {
    fn show_modal(&mut self, modal: Modal) {
        self.viewing_pane_controls = None;
        self.modals.push(modal);
    }

    fn close_modal(&mut self) {
        self.modals.pop();
    }

    fn show_error(&mut self, error: Error) {
        self.show_modal(Modal::Error { variant: error })
    }

    fn save(&mut self) {
        self.flush_saves(false);
    }

    fn flush_all_saves(&mut self) {
        self.flush_saves(true);
    }

    fn flush_saves(&mut self, force: bool) {
        let threshold = Duration::from_secs(1);
        let now = Instant::now();

        self.pending_save.retain(|item, then| {
            if !force && (now - *then) < threshold {
                return true;
            }

            match item {
                SaveKind::Config => self.config.save(),
                SaveKind::Cache => self.cache.save(),
            }

            false
        });
    }

    fn save_config(&mut self) {
        self.pending_save.insert(SaveKind::Config, Instant::now());
    }

    fn save_cache(&mut self) {
        self.pending_save.insert(SaveKind::Cache, Instant::now());
    }

    fn open_url(url: String) -> Task<Message> {
        let url2 = url.clone();
        Task::future(async move {
            let result = async { opener::open(url) }.await;

            match result {
                Ok(_) => Message::Ignore,
                Err(e) => {
                    log::error!("Unable to open URL: `{}` - {}", url2, e);
                    Message::OpenUrlFailure { url: url2 }
                }
            }
        })
    }

    pub fn new(flags: Flags, mut config: Config) -> (Self, Task<Message>) {
        let mut errors = vec![];

        let mut modals = vec![];
        let cache = Cache::load().unwrap_or_default().migrate_config(&mut config);
        lang::set(config.view.language);

        let sources = flags.sources.clone();

        log::debug!("Config on startup: {config:?}");

        let mut commands = vec![
            iced::font::load(std::borrow::Cow::Borrowed(crate::gui::font::TEXT_DATA)).map(|_| Message::Ignore),
            iced::font::load(std::borrow::Cow::Borrowed(crate::gui::font::ICONS_DATA)).map(|_| Message::Ignore),
            iced::window::oldest().and_then(iced::window::gain_focus),
            iced::window::oldest().and_then(|id| iced::window::resize(id, iced::Size::new(930.0, 600.0))),
            iced::system::theme().map(Message::SystemThemeChanged),
        ];

        if config.release.check && cache.should_check_app_update() {
            commands.push(Task::future(async move {
                let result = crate::metadata::Release::fetch().await;

                Message::AppReleaseChecked(result.map_err(|x| x.to_string()))
            }))
        }

        let mut playlist_dirty = false;
        let mut playlist_path = sources.first().and_then(|source| match source {
            media::Source::Path { path, .. } => path
                .file_extension()
                .is_some_and(|ext| ext == Playlist::EXTENSION)
                .then_some(path.clone()),
            media::Source::Glob { .. } => None,
        });

        let grids = match playlist_path.as_ref() {
            Some(path) => match Playlist::load_from(path) {
                Ok(playlist) => {
                    commands.push(Self::find_media(
                        playlist.sources(),
                        media::RefreshContext::Launch,
                        playlist_path.clone(),
                        None,
                    ));
                    Self::load_playlist(playlist)
                }
                Err(e) => {
                    playlist_path = None;
                    errors.push(e);
                    let (grids, _grid_id) = pane_grid::State::new(Grid::new(&grid::Settings::default()));
                    grids
                }
            },
            None => {
                let grid_settings = grid::Settings::default().with_sources(sources.clone());
                let grid = match flags.players {
                    Some(players) => Grid::new_with_players(&grid_settings, players.get()),
                    None => Grid::new(&grid_settings),
                };
                let (grids, grid_id) = pane_grid::State::new(grid);

                if sources.is_empty() {
                    modals.push(Modal::new_grid_settings(grid_id, grid_settings));
                } else {
                    playlist_dirty = true;
                }
                commands.push(Self::find_media(
                    sources,
                    media::RefreshContext::Launch,
                    playlist_path.clone(),
                    None,
                ));
                grids
            }
        };

        #[cfg(feature = "video")]
        if !crate::prelude::video_available() {
            errors.push(Error::VideosDisabled);
        }

        if !errors.is_empty() {
            modals.push(Modal::Errors { errors });
        }

        (
            Self {
                theme: Theme::new(&config.view, iced::theme::Mode::None),
                system_theme: iced::theme::Mode::None,
                config,
                cache,
                modals,
                pending_save: Default::default(),
                modifiers: Default::default(),
                grids,
                media: Default::default(),
                pending_scans: VecDeque::new(),
                in_flight_scans: 0,
                last_tick: Instant::now(),
                dragging_pane: false,
                dragged_files: Default::default(),
                viewing_menu: false,
                viewing_pane_controls: None,
                playlist_path,
                playlist_dirty,
                selection: Default::default(),
                #[cfg(feature = "audio")]
                default_audio_output_device: Self::get_audio_device(),
                #[cfg(not(feature = "audio"))]
                default_audio_output_device: None,
                window_mode: iced::window::Mode::Windowed,
                custom_visualizers: CustomVisualizers::load(),
            },
            Task::batch(commands),
        )
    }

    pub fn title(&self) -> String {
        let base = lang::window_title();

        match self.playlist_path.as_ref().map(|x| x.render()) {
            Some(playlist) => format!("{base} | {}{playlist}", if self.playlist_dirty { "*" } else { "" }),
            None => base,
        }
    }

    pub fn theme(&self) -> crate::gui::style::Theme {
        self.theme
    }

    fn refresh(&mut self, context: media::RefreshContext) -> Task<Message> {
        self.media.prune(&self.all_sources());
        let mut tasks = Vec::new();
        for (grid_id, grid) in self.grids.iter_mut() {
            let loads = grid.refresh(&self.media, &self.config.playback, context);
            if !loads.is_empty() {
                tasks.push(Self::spawn_player_loads(*grid_id, loads));
            }
        }
        self.selection.ensure_valid_in_grid(self.selectables_in_grid());
        Task::batch(tasks)
    }

    fn spawn_player_loads(grid_id: grid::Id, loads: Vec<grid::PendingLoad>) -> Task<Message> {
        let tasks = loads.into_iter().map(move |load| {
            Task::future(async move {
                let media_for_worker = load.media.clone();
                let outcome = match tokio::task::spawn_blocking(move || player::prepare_media(&media_for_worker)).await
                {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        log::error!("Failed to join task for player load: {error:?}");
                        player::LoadOutcome::Error(error.to_string())
                    }
                };
                Message::PlayerLoaded {
                    grid_id,
                    load_id: load.load_id,
                    media: load.media,
                    loaded: player::LoadedMedia::new(outcome),
                }
            })
        });
        Task::batch(tasks)
    }

    fn prune_pending_scans(&mut self) {
        let active_keys: HashSet<_> = self.all_sources().iter().map(media::Source::key).collect();
        self.pending_scans
            .retain(|scan| active_keys.contains(&scan.source_key()));
    }

    fn pump_scans(&mut self) -> Task<Message> {
        let needs_media = self.grids.iter().any(|(_, grid)| grid.has_idle_players());
        let batch_size = if needs_media {
            SCAN_BATCH_SIZE_IDLE
        } else {
            SCAN_BATCH_SIZE_FILLED
        };
        let mut tasks = Vec::new();

        while self.in_flight_scans < MAX_CONCURRENT_SCANS && !self.pending_scans.is_empty() {
            let mut batch = Vec::with_capacity(batch_size);
            for _ in 0..batch_size {
                let Some(scan) = self.pending_scans.pop_front() else {
                    break;
                };
                batch.push(scan);
            }
            if batch.is_empty() {
                break;
            }
            self.in_flight_scans += 1;
            tasks.push(Task::future(async move {
                let scans = match tokio::task::spawn_blocking(move || {
                    let mut out = Vec::new();
                    for scan in batch {
                        out.extend(media::Collection::find(scan));
                    }
                    out
                })
                .await
                {
                    Ok(scans) => scans,
                    Err(error) => {
                        log::error!("Failed to join task for queued media scan: {error:?}");
                        Vec::new()
                    }
                };
                Message::MediaScanned {
                    scans,
                    from_queue: true,
                }
            }));
        }

        Task::batch(tasks)
    }

    fn all_idle(&self) -> bool {
        self.grids.iter().all(|(_id, grid)| grid.is_idle())
    }

    fn all_paused(&self) -> Option<bool> {
        let mut relevant = false;
        for (_grid_id, grid) in self.grids.iter() {
            match grid.all_paused() {
                Some(true) => {
                    relevant = true;
                }
                Some(false) => {
                    return Some(false);
                }
                None => {}
            }
        }

        relevant.then_some(true)
    }

    fn all_muted(&self) -> Option<bool> {
        let mut relevant = false;
        for (_grid_id, grid) in self.grids.iter() {
            match grid.all_muted() {
                Some(true) => {
                    relevant = true;
                }
                Some(false) => {
                    return Some(false);
                }
                None => {}
            }
        }

        relevant.then_some(true)
    }

    fn set_paused(&mut self, paused: bool) {
        self.config.playback.paused = paused;
        self.save_config();

        for (_grid_id, grid) in self.grids.iter_mut() {
            let _ = grid.update_all_players(
                player::Event::SetPause(paused),
                &mut self.media,
                &self.config.playback,
                &self.custom_visualizers,
            );
        }
    }

    fn set_window_mode(&mut self, mode: iced::window::Mode) -> Task<Message> {
        self.window_mode = mode;
        iced::window::oldest()
            .and_then(move |id| iced::window::set_mode::<()>(id, mode))
            .map(|_| Message::Ignore)
    }

    fn flip_window_mode(&self) -> Task<Message> {
        iced::window::oldest()
            .and_then(iced::window::mode)
            .map(Message::FlipWindowMode)
    }

    fn generate_event_in_selection(
        &mut self,
        from_app: impl FnOnce(&Self) -> Option<Message>,
        from_grid: impl FnOnce(grid::Id, &Grid) -> Option<PaneEvent>,
        from_player: impl FnOnce(&Player) -> Option<player::Event>,
    ) -> Task<Message> {
        self.generate_event_in_selection_maybe(from_app, from_grid, from_player)
            .unwrap_or_else(Task::none)
    }

    fn generate_event_in_selection_maybe(
        &mut self,
        from_app: impl FnOnce(&Self) -> Option<Message>,
        from_grid: impl FnOnce(grid::Id, &Grid) -> Option<PaneEvent>,
        from_player: impl FnOnce(&Player) -> Option<player::Event>,
    ) -> Option<Task<Message>> {
        match self.selection.pair() {
            Some((grid_id, player_id)) => {
                let grid = self.grids.get_mut(grid_id)?;
                match player_id {
                    Some(player_id) => {
                        let player = grid.player(player_id)?;
                        let event = from_player(player)?;
                        Some(self.update(Message::Player {
                            grid_id,
                            player_id,
                            event,
                        }))
                    }
                    None => {
                        let event = from_grid(grid_id, grid)?;
                        Some(self.update(Message::Pane { event }))
                    }
                }
            }
            None => {
                let message = from_app(self)?;
                Some(self.update(message))
            }
        }
    }

    fn set_muted(&mut self, muted: bool) {
        self.config.playback.muted = muted;
        self.save_config();

        for (_grid_id, grid) in self.grids.iter_mut() {
            let _ = grid.update_all_players(
                player::Event::SetMute(muted),
                &mut self.media,
                &self.config.playback,
                &self.custom_visualizers,
            );
        }
    }

    fn set_volume(&mut self, volume: f32) {
        self.config.playback.volume = volume;
        self.save_config();

        for (_grid_id, grid) in self.grids.iter_mut() {
            let _ = grid.update_all_players(
                player::Event::SetVolume(volume),
                &mut self.media,
                &self.config.playback,
                &self.custom_visualizers,
            );
        }
    }

    fn set_synchronized(&mut self, synchronized: bool) {
        self.config.playback.synchronized = synchronized;
        self.save_config();
    }

    fn can_jump(&self) -> bool {
        self.grids.iter().any(|(_grid_id, grid)| grid.can_jump())
    }

    fn all_sources(&self) -> Vec<media::Source> {
        self.grids
            .iter()
            .flat_map(|(_grid_id, grid)| grid.sources())
            .filter(|source| source.enabled())
            .unique()
            .cloned()
            .collect()
    }

    fn find_media(
        sources: Vec<media::Source>,
        context: media::RefreshContext,
        playlist: Option<StrictPath>,
        collection: Option<&media::Collection>,
    ) -> Task<Message> {
        log::info!("Finding media ({context:?})");
        let sources: Vec<_> = sources.into_iter().filter(|source| source.enabled()).collect();
        let mut tasks = vec![];

        for source in media::order_sources_for_scan(sources) {
            let playlist = playlist.clone();
            let known = collection
                .map(|collection| collection.media_for_source(&source))
                .unwrap_or_default();
            tasks.push(Task::future(async move {
                match tokio::task::spawn_blocking(move || {
                    let mut scans = media::Collection::find(media::Scan::Source {
                        source: source.clone(),
                        original_source: None,
                        playlist,
                        context,
                    });
                    let missing = media::Collection::find_missing(known);
                    if !missing.is_empty() {
                        scans.push(media::Scan::Prune {
                            source,
                            missing,
                            context,
                        });
                    }
                    scans
                })
                .await
                {
                    Ok(scans) => Message::MediaScanned {
                        scans,
                        from_queue: false,
                    },
                    Err(error) => {
                        log::error!("Failed to join task for media scan: {error:?}");
                        Message::Ignore
                    }
                }
            }));
        }

        Task::batch(tasks)
    }

    fn build_playlist(&self) -> Playlist {
        Playlist::new(Self::build_playlist_layout(&self.grids, self.grids.layout()))
    }

    fn build_playlist_layout(panes: &pane_grid::State<Grid>, node: &pane_grid::Node) -> playlist::Layout {
        match node {
            pane_grid::Node::Split {
                axis,
                ratio,
                a: first,
                b: second,
                ..
            } => playlist::Layout::Split(playlist::Split {
                axis: match axis {
                    pane_grid::Axis::Horizontal => playlist::SplitAxis::Horizontal,
                    pane_grid::Axis::Vertical => playlist::SplitAxis::Vertical,
                },
                ratio: *ratio,
                first: Box::new(Self::build_playlist_layout(panes, first)),
                second: Box::new(Self::build_playlist_layout(panes, second)),
            }),
            pane_grid::Node::Pane(pane) => match panes.get(*pane) {
                Some(grid) => {
                    let grid::Settings {
                        sources,
                        content_fit,
                        orientation,
                        orientation_limit,
                        visualizer,
                    } = grid.settings();
                    playlist::Layout::Group(playlist::Group {
                        sources,
                        max_media: grid.total_players(),
                        content_fit,
                        orientation,
                        orientation_limit,
                        visualizer,
                    })
                }
                None => playlist::Layout::Group(playlist::Group::default()),
            },
        }
    }

    fn load_playlist(playlist: Playlist) -> pane_grid::State<Grid> {
        let configuration = Self::load_playlist_layout(playlist.layout);
        pane_grid::State::with_configuration(configuration)
    }

    fn load_playlist_layout(layout: playlist::Layout) -> pane_grid::Configuration<Grid> {
        match layout {
            playlist::Layout::Split(playlist::Split {
                axis,
                ratio,
                first,
                second,
            }) => pane_grid::Configuration::Split {
                axis: match axis {
                    playlist::SplitAxis::Horizontal => pane_grid::Axis::Horizontal,
                    playlist::SplitAxis::Vertical => pane_grid::Axis::Vertical,
                },
                ratio,
                a: Box::new(Self::load_playlist_layout(*first)),
                b: Box::new(Self::load_playlist_layout(*second)),
            },
            playlist::Layout::Group(playlist::Group {
                sources,
                max_media,
                content_fit,
                orientation,
                orientation_limit,
                visualizer,
            }) => {
                let settings = grid::Settings {
                    sources,
                    content_fit,
                    orientation,
                    orientation_limit,
                    visualizer,
                };
                pane_grid::Configuration::Pane(Grid::new_with_players(&settings, max_media))
            }
        }
    }

    #[cfg(feature = "audio")]
    fn get_audio_device() -> Option<String> {
        use rodio::cpal::traits::HostTrait;
        let host = rodio::cpal::default_host();
        host.default_output_device().map(|d| d.to_string())
    }

    /// Rodio/CPAL don't automatically follow changes to the default output device,
    /// so we need to reload the streams if that happens.
    /// More info:
    /// * https://github.com/RustAudio/cpal/issues/740
    /// * https://github.com/RustAudio/rodio/issues/327
    /// * https://github.com/RustAudio/rodio/issues/544
    #[cfg(feature = "audio")]
    fn did_audio_device_change(&mut self) -> bool {
        let device = Self::get_audio_device();

        if self.default_audio_output_device != device {
            log::info!(
                "Default audio device changed: {:?} -> {:?}",
                self.default_audio_output_device.as_ref(),
                device.as_ref()
            );
            self.default_audio_output_device = device;
            true
        } else {
            false
        }
    }

    fn update_playback(&mut self) {
        if let Some(paused) = self.all_paused() {
            self.config.playback.paused = paused;
        }

        if let Some(muted) = self.all_muted()
            && self.config.playback.muted != muted
        {
            self.config.playback.muted = muted;
            self.save_config();
        }
    }

    fn synchronize_players(&mut self, originator: grid::Id, category: player::Category, event: player::Event) {
        if !self.config.playback.synchronized {
            return;
        }
        for (other_grid_id, grid) in self.grids.iter_mut() {
            if *other_grid_id == originator {
                continue;
            }
            grid.synchronize_players(
                None,
                category,
                event.clone(),
                &self.config.playback,
                &self.custom_visualizers,
            );
        }
    }

    fn selectables(&self) -> Vec<(grid::Id, Option<player::Id>)> {
        let mut out = vec![];

        for (grid_id, grid) in self.grids.iter() {
            let player_ids = grid.player_ids();
            if player_ids.len() != 1 {
                out.push((*grid_id, None));
            }
            for player_id in player_ids {
                out.push((*grid_id, Some(player_id)));
            }
        }

        out
    }

    fn selectables_in_grid(&self) -> Vec<(grid::Id, player::Id)> {
        let mut out = vec![];

        for (grid_id, grid) in self.grids.iter() {
            if self.selection.is_grid_selected(*grid_id) {
                for player_id in grid.player_ids() {
                    out.push((*grid_id, player_id));
                }
                break;
            }
        }

        out
    }

    fn handle_grid_update(&mut self, update: grid::Update, grid_id: grid::Id) -> Task<Message> {
        match update {
            grid::Update::PauseChanged { category, paused } => {
                self.update_playback();
                self.synchronize_players(grid_id, category, player::Event::SetPause(paused));
                Task::none()
            }
            grid::Update::MuteChanged => {
                self.update_playback();
                Task::none()
            }
            grid::Update::RelativePositionChanged { category, position } => {
                self.synchronize_players(grid_id, category, player::Event::SeekRelative(position));
                Task::none()
            }
            grid::Update::Step { category, step } => {
                self.synchronize_players(grid_id, category, player::Event::Step(step));
                Task::none()
            }
            grid::Update::PlayerClosed => {
                self.playlist_dirty = true;
                self.update_playback();
                self.selection.ensure_valid_in_grid(self.selectables_in_grid());

                if let Some(grid) = self.grids.get(grid_id)
                    && grid.is_idle()
                {
                    self.show_modal(Modal::new_grid_settings(grid_id, grid.settings()));
                };
                Task::none()
            }
            grid::Update::Load(load) => Self::spawn_player_loads(grid_id, vec![load]),
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Ignore => Task::none(),
            Message::Exit { force } => {
                if self.playlist_dirty && !force && self.config.view.confirm_discard_playlist {
                    self.show_modal(Modal::ConfirmDiscardPlaylist { exit: true });
                    return Task::none();
                }

                // If we don't pause first, you may still hear the videos for a moment after the app closes.
                for (_grid_id, grid) in self.grids.iter_mut() {
                    let _ = grid.update_all_players(
                        player::Event::SetPause(true),
                        &mut self.media,
                        &self.config.playback,
                        &self.custom_visualizers,
                    );
                }
                self.flush_all_saves();
                std::process::exit(0)
            }
            Message::Tick(instant) => {
                let elapsed = instant - self.last_tick;
                self.last_tick = instant;

                let mut tasks = Vec::new();
                for (grid_id, grid) in self.grids.iter_mut() {
                    let loads = grid.tick(elapsed, &self.media, &self.config.playback);
                    if !loads.is_empty() {
                        tasks.push(Self::spawn_player_loads(*grid_id, loads));
                    }
                }
                Task::batch(tasks)
            }
            #[cfg(feature = "audio")]
            Message::CheckAudio => {
                if self.did_audio_device_change() {
                    for (_id, grid) in self.grids.iter_mut() {
                        grid.reload_audio(&self.config.playback);
                    }
                }
                Task::none()
            }
            Message::Save => {
                self.save();
                Task::none()
            }
            Message::SystemThemeChanged(mode) => {
                self.system_theme = mode;
                self.theme = Theme::new(&self.config.view, self.system_theme);
                Task::none()
            }
            Message::CloseModal => {
                self.close_modal();
                Task::none()
            }
            Message::Config { event } => {
                match event {
                    config::Event::Theme(value) => {
                        self.config.view.theme = value;
                        self.theme = Theme::new(&self.config.view, self.system_theme);
                    }
                    config::Event::Language(value) => {
                        lang::set(value);
                        self.config.view.language = value;
                    }
                    config::Event::CheckRelease(value) => {
                        self.config.release.check = value;
                    }
                    config::Event::ImageDuration(value) => {
                        self.config.playback.image_duration = value;
                    }
                    config::Event::MinimumAnimationLoops(value) => {
                        self.config.playback.minimum_animation_loops = value;
                    }
                    config::Event::PauseWhenWindowLosesFocus(value) => {
                        self.config.playback.pause_on_unfocus = value;
                    }
                    config::Event::ConfirmWhenDiscardingUnsavedPlaylist(value) => {
                        self.config.view.confirm_discard_playlist = value;
                    }
                    config::Event::ShowFullscreenControls(value) => {
                        self.config.view.show_fullscreen_controls = value;
                    }
                    config::Event::ShowMediaBorders(value) => {
                        self.config.view.show_media_borders = value;
                    }
                    config::Event::MediaPadding(value) => {
                        self.config.view.media_padding = value;
                    }
                    config::Event::GridPadding(value) => {
                        self.config.view.grid_padding = value;
                    }
                    config::Event::GroupPadding(value) => {
                        self.config.view.group_padding = value;
                    }
                    config::Event::VisualizerMode(value) => {
                        self.config.playback.visualizer.mode = value;
                        for (_id, grid) in self.grids.iter_mut() {
                            grid.sync_visualizers(&self.config.playback.visualizer, &self.custom_visualizers);
                        }
                    }
                    config::Event::VisualizerEffectEnabled(effect, enabled) => {
                        if enabled {
                            self.config.playback.visualizer.disabled.remove(&effect);
                        } else {
                            self.config.playback.visualizer.disabled.insert(effect);
                        }
                        for (_id, grid) in self.grids.iter_mut() {
                            grid.sync_visualizers(&self.config.playback.visualizer, &self.custom_visualizers);
                        }
                    }
                    config::Event::VisualizerTheme(value) => {
                        self.config.playback.visualizer.theme = value;
                    }
                }
                self.save_config();
                Task::none()
            }
            Message::CheckAppRelease => {
                if !self.cache.should_check_app_update() {
                    return Task::none();
                }

                Task::future(async move {
                    let result = crate::metadata::Release::fetch().await;

                    Message::AppReleaseChecked(result.map_err(|x| x.to_string()))
                })
            }
            Message::AppReleaseChecked(outcome) => {
                self.save_cache();
                self.cache.release.checked = chrono::offset::Utc::now();

                match outcome {
                    Ok(release) => {
                        let previous_latest = self.cache.release.latest.clone();
                        self.cache.release.latest = Some(release.version.clone());

                        if previous_latest.as_ref() != Some(&release.version) {
                            // The latest available version has changed (or this is our first time checking)
                            if release.is_update() {
                                self.show_modal(Modal::AppUpdate { release });
                            }
                        }
                    }
                    Err(e) => {
                        log::warn!("App update check failed: {e:?}");
                    }
                }

                Task::none()
            }
            Message::BrowseDir(subject) => Task::future(async move {
                let choice = async move { rfd::AsyncFileDialog::new().pick_folder().await }.await;

                Message::browsed_dir(subject, choice.map(|x| x.path().to_path_buf()))
            }),
            Message::BrowseFile(subject) => Task::future(async move {
                let choice = async move { rfd::AsyncFileDialog::new().pick_file().await }.await;

                Message::browsed_file(subject, choice.map(|x| x.path().to_path_buf()))
            }),
            Message::OpenDir { path } => {
                let path = match path.parent_if_file() {
                    Ok(path) => path,
                    Err(_) => {
                        self.show_error(Error::UnableToOpenPath(path));
                        return Task::none();
                    }
                };

                let path2 = path.clone();
                Task::future(async move {
                    let result = async { opener::open(path.resolve()) }.await;

                    match result {
                        Ok(_) => Message::Ignore,
                        Err(e) => {
                            log::error!("Unable to open directory: `{}` - {:?}", path2.resolve(), e);
                            Message::OpenPathFailure { path: path2 }
                        }
                    }
                })
            }
            Message::OpenFile { path } => {
                let path2 = path.clone();
                Task::future(async move {
                    let result = async { opener::open(path.resolve()) }.await;

                    match result {
                        Ok(_) => Message::Ignore,
                        Err(e) => {
                            log::error!("Unable to open file: `{}` - {:?}", path2.resolve(), e);
                            Message::OpenPathFailure { path: path2 }
                        }
                    }
                })
            }
            Message::OpenPathFailure { path } => {
                self.show_modal(Modal::Error {
                    variant: Error::UnableToOpenPath(path),
                });
                Task::none()
            }
            Message::OpenUrlFailure { url } => {
                self.show_modal(Modal::Error {
                    variant: Error::UnableToOpenUrl(url),
                });
                Task::none()
            }
            Message::KeyboardEvent(event) => {
                use iced::keyboard::{self, Key, Modifiers, key};

                match event {
                    keyboard::Event::KeyPressed { key, modifiers, .. } => match key {
                        Key::Named(key::Named::Tab) => {
                            if !self.modals.is_empty() {
                                if modifiers.shift() {
                                    iced::widget::operation::focus_previous()
                                } else {
                                    iced::widget::operation::focus_next()
                                }
                            } else {
                                self.selection.cycle(self.selectables(), modifiers.shift());
                                Task::none()
                            }
                        }
                        Key::Named(key::Named::Escape) => {
                            if !self.modals.is_empty() {
                                self.modals.pop();
                            } else if !self.dragged_files.is_empty() {
                                self.dragged_files.clear();
                            } else if self.selection.is_any_selected() {
                                self.selection.clear();
                            } else if self.window_mode == iced::window::Mode::Fullscreen {
                                return self.set_window_mode(iced::window::Mode::Windowed);
                            }
                            Task::none()
                        }
                        Key::Named(key::Named::Space) => {
                            if self.modals.is_empty() {
                                self.generate_event_in_selection(
                                    |app| Some(Message::SetPause(!app.config.playback.paused)),
                                    |grid_id, grid| {
                                        Some(PaneEvent::SetPause {
                                            grid_id,
                                            paused: !grid.all_paused().unwrap_or_default(),
                                        })
                                    },
                                    |player| Some(player::Event::SetPause(!player.is_paused().unwrap_or_default())),
                                )
                            } else {
                                Task::none()
                            }
                        }
                        Key::Named(key::Named::ArrowLeft) => {
                            if self.modals.is_empty() {
                                let step = Step::Earlier;
                                self.generate_event_in_selection(
                                    |_| Some(Message::Step(step)),
                                    |grid_id, _| Some(PaneEvent::Step { grid_id, step }),
                                    |_| Some(player::Event::Step(step)),
                                )
                            } else {
                                Task::none()
                            }
                        }
                        Key::Named(key::Named::ArrowRight) => {
                            if self.modals.is_empty() {
                                let step = Step::Later;
                                self.generate_event_in_selection(
                                    |_| Some(Message::Step(step)),
                                    |grid_id, _| Some(PaneEvent::Step { grid_id, step }),
                                    |_| Some(player::Event::Step(step)),
                                )
                            } else {
                                Task::none()
                            }
                        }
                        Key::Named(key::Named::Backspace | key::Named::Delete) => {
                            if self.modals.is_empty() {
                                self.generate_event_in_selection(
                                    |_| None,
                                    |grid_id, _| Some(PaneEvent::Close { grid_id }),
                                    |_| Some(player::Event::Close),
                                )
                            } else {
                                Task::none()
                            }
                        }
                        Key::Named(key::Named::F11) => self.flip_window_mode(),
                        Key::Character(c) => {
                            let command = modifiers == Modifiers::COMMAND;
                            let command_shift = modifiers == Modifiers::COMMAND | Modifiers::SHIFT;

                            if self.modals.is_empty() {
                                match c.as_str() {
                                    "F" | "f" => self.flip_window_mode(),
                                    "J" | "j" => self.generate_event_in_selection(
                                        |_| Some(Message::SeekRandom),
                                        |grid_id, _| Some(PaneEvent::SeekRandom { grid_id }),
                                        |_| Some(player::Event::SeekRandom),
                                    ),
                                    "L" | "l" => {
                                        self.update(Message::SetSynchronized(!self.config.playback.synchronized))
                                    }
                                    "M" | "m" => self.generate_event_in_selection(
                                        |app| Some(Message::SetMute(!app.config.playback.muted)),
                                        |grid_id, grid| {
                                            Some(PaneEvent::SetMute {
                                                grid_id,
                                                muted: !grid.all_muted().unwrap_or_default(),
                                            })
                                        },
                                        |player| Some(player::Event::SetMute(!player.is_muted().unwrap_or_default())),
                                    ),
                                    "N" | "n" if modifiers.is_empty() => {
                                        if let Some((grid_id, _)) = self.selection.pair() {
                                            self.update(Message::Pane {
                                                event: PaneEvent::AddPlayer { grid_id },
                                            })
                                        } else {
                                            Task::none()
                                        }
                                    }
                                    "N" | "n" if command => self.update(Message::PlaylistReset { force: false }),
                                    "O" | "o" if command => self.update(Message::PlaylistSelect { force: false }),
                                    "R" | "r" => self.generate_event_in_selection(
                                        |_| Some(Message::Refresh),
                                        |grid_id, _| Some(PaneEvent::Refresh { grid_id }),
                                        |_| Some(player::Event::Refresh),
                                    ),
                                    "S" | "s" if command => self.update(Message::PlaylistSave),
                                    "S" | "s" if command_shift => self.update(Message::PlaylistSaveAs),
                                    _ => Task::none(),
                                }
                            } else {
                                Task::none()
                            }
                        }
                        _ => Task::none(),
                    },
                    keyboard::Event::KeyReleased { .. } => Task::none(),
                    keyboard::Event::ModifiersChanged(modifiers) => {
                        self.modifiers = modifiers;
                        Task::none()
                    }
                }
            }
            Message::UndoRedo(action, subject) => {
                let shortcut = Shortcut::from(action);
                if let Some(modal) = self.modals.last_mut() {
                    modal.apply_shortcut(subject, shortcut);
                }
                Task::none()
            }
            Message::OpenUrl(url) => Self::open_url(url),
            Message::OpenUrlAndCloseModal(url) => {
                self.close_modal();
                Self::open_url(url)
            }
            Message::Refresh => self.refresh(media::RefreshContext::Manual),
            Message::SetPause(flag) => {
                self.set_paused(flag);
                Task::none()
            }
            Message::SetMute(flag) => {
                self.set_muted(flag);
                Task::none()
            }
            Message::SetVolume { volume } => {
                self.set_volume(volume);
                Task::none()
            }
            Message::SetSynchronized(flag) => {
                self.set_synchronized(flag);
                Task::none()
            }
            Message::SeekRandom => {
                let event = if self.config.playback.synchronized {
                    player::Event::seek_random_relative()
                } else {
                    player::Event::SeekRandom
                };

                for (_grid_id, grid) in self.grids.iter_mut() {
                    let _ = grid.update_all_players(
                        event.clone(),
                        &mut self.media,
                        &self.config.playback,
                        &self.custom_visualizers,
                    );
                }

                Task::none()
            }
            Message::Step(step) => {
                for (_grid_id, grid) in self.grids.iter_mut() {
                    let _ = grid.update_all_players(
                        player::Event::Step(step),
                        &mut self.media,
                        &self.config.playback,
                        &self.custom_visualizers,
                    );
                }
                Task::none()
            }
            Message::Player {
                grid_id,
                player_id,
                event,
            } => {
                let Some(grid) = self.grids.get_mut(grid_id) else {
                    return Task::none();
                };

                if let Some(update) = grid.update(
                    grid::Event::Player { player_id, event },
                    &mut self.media,
                    &self.config.playback,
                    &self.custom_visualizers,
                ) {
                    return self.handle_grid_update(update, grid_id);
                }
                Task::none()
            }
            Message::Modal { event } => {
                if let Some(modal) = self.modals.last_mut()
                    && let Some(update) = modal.update(event)
                {
                    match update {
                        modal::Update::SavedGridSettings { grid_id, settings } => {
                            let context = media::RefreshContext::Edit;
                            self.modals.pop();
                            let sources = settings.sources.clone();
                            if let Some(grid) = self.grids.get_mut(grid_id) {
                                match grid.set_settings(settings) {
                                    Change::Same => {}
                                    Change::Different => {
                                        self.playlist_dirty = true;
                                        grid.sync_visualizers(
                                            &self.config.playback.visualizer,
                                            &self.custom_visualizers,
                                        );
                                    }
                                }
                            }
                            let refresh_task = self.refresh(context);
                            self.prune_pending_scans();
                            let find_task =
                                Self::find_media(sources, context, self.playlist_path.clone(), Some(&self.media));
                            return Task::batch([refresh_task, find_task]);
                        }
                        modal::Update::PlayMedia { grid_id, media } => {
                            if let Some(grid) = self.grids.get_mut(grid_id) {
                                let load = grid.add_player_with_media(media, &self.config.playback);
                                self.playlist_dirty = true;
                                return Self::spawn_player_loads(grid_id, vec![load]);
                            }
                        }
                        modal::Update::Task(task) => {
                            return task;
                        }
                    }
                }
                Task::none()
            }
            Message::ShowSettings => {
                self.show_modal(Modal::Settings);
                Task::none()
            }
            Message::FindMedia => {
                if !self.pending_scans.is_empty() || self.in_flight_scans > 0 {
                    return Task::none();
                }
                Self::find_media(
                    self.all_sources(),
                    media::RefreshContext::Automatic,
                    self.playlist_path.clone(),
                    Some(&self.media),
                )
            }
            Message::MediaScanned { scans, from_queue } => {
                if from_queue {
                    self.in_flight_scans = self.in_flight_scans.saturating_sub(1);
                }
                let active_keys: HashSet<_> = self.all_sources().iter().map(media::Source::key).collect();
                let mut refresh_context = None;
                let mut pruned = false;
                let mut identify_scans = Vec::new();

                for scan in scans {
                    if !active_keys.contains(&scan.source_key()) {
                        continue;
                    }
                    match scan {
                        media::Scan::Found { source, media, context } => {
                            self.media.insert(source, media);
                            refresh_context = Some(context);
                        }
                        media::Scan::Prune {
                            source,
                            missing,
                            context,
                        } => {
                            if self.media.remove_all(&source, &missing) {
                                pruned = true;
                                refresh_context = Some(context);
                            }
                        }
                        scan @ (media::Scan::Identify { .. } | media::Scan::IdentifySequential { .. }) => {
                            identify_scans.push(scan);
                        }
                        scan @ media::Scan::Source { .. } => {
                            self.pending_scans.push_back(scan);
                        }
                    }
                }

                // Prioritize `Scan::Identify` ahead of queued `Scan::Source` items so glob
                // sources identify and display their first files immediately instead of
                // stat-ing every match first, while preserving order within each batch.
                for scan in identify_scans.into_iter().rev() {
                    self.pending_scans.push_front(scan);
                }

                let mut tasks = Vec::new();
                if let Some(context) = refresh_context
                    && (pruned
                        || context == media::RefreshContext::Manual
                        || self.grids.iter().any(|(_, grid)| grid.has_idle_players()))
                {
                    tasks.push(self.refresh(context));
                }
                tasks.push(self.pump_scans());
                Task::batch(tasks)
            }
            Message::PlayerLoaded {
                grid_id,
                load_id,
                media,
                loaded,
            } => {
                let Some(outcome) = loaded.take() else {
                    return Task::none();
                };
                let retry = self.grids.get_mut(grid_id).and_then(|grid| {
                    grid.finish_load(
                        load_id,
                        media,
                        outcome,
                        &mut self.media,
                        &self.config.playback,
                        &self.custom_visualizers,
                    )
                });
                self.update_playback();
                self.selection.ensure_valid_in_grid(self.selectables_in_grid());
                match retry {
                    Some(load) => Self::spawn_player_loads(grid_id, vec![load]),
                    None => Task::none(),
                }
            }
            Message::FileDragDrop(path) => {
                if path.file_extension().is_some_and(|ext| ext == Playlist::EXTENSION) {
                    match self.modals.last() {
                        Some(_) => Task::none(),
                        None => {
                            if self.playlist_dirty && self.config.view.confirm_discard_playlist {
                                self.show_modal(Modal::ConfirmLoadPlaylist { path: Some(path) });
                                Task::none()
                            } else {
                                Task::done(Message::PlaylistLoad { path })
                            }
                        }
                    }
                } else {
                    match self.modals.last_mut() {
                        Some(Modal::GridSettings {
                            settings, histories, ..
                        }) => {
                            histories.sources.push(TextHistory::path(&path));
                            settings.push_source(media::Source::new_path(path));
                            Task::batch([
                                iced::window::oldest().and_then(iced::window::gain_focus),
                                modal::scroll_down(),
                            ])
                        }
                        Some(_) => Task::none(),
                        None => {
                            if self.grids.len() == 1 {
                                let (grid_id, grid) = self.grids.iter().last().unwrap();

                                let settings = grid.settings().with_source(media::Source::new_path(path));

                                self.show_modal(Modal::new_grid_settings(*grid_id, settings));
                                Task::batch([
                                    iced::window::oldest().and_then(iced::window::gain_focus),
                                    modal::scroll_down(),
                                ])
                            } else {
                                self.dragged_files.insert(path);
                                iced::window::oldest().and_then(iced::window::gain_focus)
                            }
                        }
                    }
                }
            }
            Message::FileDragDropGridSelected(grid_id) => {
                let Some(grid) = self.grids.get(grid_id) else {
                    return Task::none();
                };

                let settings = grid
                    .settings()
                    .with_sources(self.dragged_files.drain().map(media::Source::new_path).collect());

                self.show_modal(Modal::new_grid_settings(grid_id, settings));
                modal::scroll_down()
            }
            Message::WindowFocused => {
                for (_grid_id, grid) in self.grids.iter_mut() {
                    let _ = grid.update_all_players(
                        player::Event::WindowFocused,
                        &mut self.media,
                        &self.config.playback,
                        &self.custom_visualizers,
                    );
                }
                Task::none()
            }
            Message::WindowUnfocused => {
                for (_grid_id, grid) in self.grids.iter_mut() {
                    let _ = grid.update_all_players(
                        player::Event::WindowUnfocused,
                        &mut self.media,
                        &self.config.playback,
                        &self.custom_visualizers,
                    );
                }
                Task::none()
            }
            Message::CheckWindowMode => iced::window::oldest()
                .and_then(iced::window::mode)
                .map(Message::StoreWindowMode),
            Message::StoreWindowMode(mode) => {
                self.window_mode = mode;
                Task::none()
            }
            Message::FlipWindowMode(mode) => {
                use iced::window;

                let mode = match mode {
                    window::Mode::Windowed => window::Mode::Fullscreen,
                    window::Mode::Fullscreen => window::Mode::Windowed,
                    window::Mode::Hidden => window::Mode::Windowed,
                };

                self.set_window_mode(mode)
            }
            Message::Pane { event } => {
                match event {
                    PaneEvent::Drag(event) => match event {
                        pane_grid::DragEvent::Picked { .. } => {
                            self.dragging_pane = true;
                        }
                        pane_grid::DragEvent::Dropped { pane, target } => {
                            self.playlist_dirty = true;
                            self.dragging_pane = false;
                            self.grids.drop(pane, target);
                        }
                        pane_grid::DragEvent::Canceled { .. } => {
                            self.dragging_pane = false;
                        }
                    },
                    PaneEvent::Resize(event) => {
                        self.playlist_dirty = true;
                        self.grids.resize(event.split, event.ratio);
                    }
                    PaneEvent::Split { grid_id, axis } => {
                        let idle = self.grids.get(grid_id).is_some_and(|grid| grid.is_idle());
                        let settings = grid::Settings::default();
                        if let Some((grid_id, _split)) = self.grids.split(axis, grid_id, Grid::new(&settings)) {
                            self.playlist_dirty = true;
                            if !idle {
                                self.show_modal(Modal::new_grid_settings(grid_id, settings));
                            }
                        }
                    }
                    PaneEvent::Close { grid_id } => {
                        self.playlist_dirty = true;
                        self.grids.close(grid_id);
                        self.media.prune(&self.all_sources());
                        self.prune_pending_scans();
                        self.update_playback();
                        self.selection.clear();
                    }
                    PaneEvent::AddPlayer { grid_id } => {
                        let Some(grid) = self.grids.get_mut(grid_id) else {
                            return Task::none();
                        };

                        match grid.add_player(&self.media, &self.config.playback) {
                            Ok(load) => {
                                self.playlist_dirty = true;
                                return Self::spawn_player_loads(grid_id, vec![load]);
                            }
                            Err(e) => match e {
                                grid::Error::NoMediaAvailable => {
                                    self.show_modal(Modal::Error {
                                        variant: Error::NoMediaFound,
                                    });
                                }
                            },
                        }
                    }
                    PaneEvent::ShowSettings { grid_id } => {
                        if let Some(grid) = self.grids.get(grid_id) {
                            self.show_modal(Modal::new_grid_settings(grid_id, grid.settings()));
                        }
                    }
                    PaneEvent::ShowMedia { grid_id } => {
                        if let Some(grid) = self.grids.get(grid_id) {
                            self.show_modal(Modal::GridMedia {
                                grid_id,
                                sources: grid.sources().to_vec(),
                            });
                        }
                    }
                    PaneEvent::ShowControls { grid_id } => {
                        if self.viewing_pane_controls.is_some_and(|x| x == grid_id) {
                            self.viewing_pane_controls = None;
                        } else {
                            self.viewing_pane_controls = Some(grid_id);
                        }
                    }
                    PaneEvent::CloseControls => {
                        self.viewing_pane_controls = None;
                    }
                    PaneEvent::SetMute { grid_id, muted } => {
                        if let Some(grid) = self.grids.get_mut(grid_id) {
                            let _ = grid.update_all_players(
                                player::Event::SetMute(muted),
                                &mut self.media,
                                &self.config.playback,
                                &self.custom_visualizers,
                            );

                            self.update_playback();
                        }
                    }
                    PaneEvent::SetPause { grid_id, paused } => {
                        if let Some(grid) = self.grids.get_mut(grid_id) {
                            let _ = grid.update_all_players(
                                player::Event::SetPause(paused),
                                &mut self.media,
                                &self.config.playback,
                                &self.custom_visualizers,
                            );

                            self.update_playback();
                        }
                    }
                    PaneEvent::SeekRandom { grid_id } => {
                        let event = if self.config.playback.synchronized {
                            player::Event::seek_random_relative()
                        } else {
                            player::Event::SeekRandom
                        };

                        if let Some(grid) = self.grids.get_mut(grid_id) {
                            let _ = grid.update_all_players(
                                event.clone(),
                                &mut self.media,
                                &self.config.playback,
                                &self.custom_visualizers,
                            );

                            for category in grid.categories() {
                                self.synchronize_players(grid_id, category, event.clone());
                            }
                        }
                    }
                    PaneEvent::Step { grid_id, step } => {
                        let event = player::Event::Step(step);

                        if let Some(grid) = self.grids.get_mut(grid_id) {
                            let _ = grid.update_all_players(
                                event.clone(),
                                &mut self.media,
                                &self.config.playback,
                                &self.custom_visualizers,
                            );

                            for category in grid.categories() {
                                self.synchronize_players(grid_id, category, event.clone());
                            }
                        }
                    }
                    PaneEvent::Refresh { grid_id } => {
                        if let Some(grid) = self.grids.get_mut(grid_id) {
                            let loads = grid.update_all_players(
                                player::Event::Refresh,
                                &mut self.media,
                                &self.config.playback,
                                &self.custom_visualizers,
                            );
                            return Self::spawn_player_loads(grid_id, loads);
                        }
                    }
                }
                Task::none()
            }
            Message::PlaylistReset { force } => {
                if self.playlist_dirty && !force && self.config.view.confirm_discard_playlist {
                    self.show_modal(Modal::ConfirmDiscardPlaylist { exit: false });
                    return Task::none();
                }

                self.close_modal();
                let (grids, _grid_id) = pane_grid::State::new(Grid::new(&grid::Settings::default()));
                self.grids = grids;
                self.playlist_dirty = false;
                self.playlist_path = None;
                self.media.clear();
                self.pending_scans.clear();

                Task::none()
            }
            Message::PlaylistSelect { force } => {
                if self.playlist_dirty && !force && self.config.view.confirm_discard_playlist {
                    self.show_modal(Modal::ConfirmLoadPlaylist { path: None });
                    return Task::none();
                }

                self.close_modal();

                Task::future(async move {
                    let choice = async move {
                        rfd::AsyncFileDialog::new()
                            .add_filter(lang::thing::playlist(), &[Playlist::EXTENSION])
                            .pick_file()
                            .await
                    }
                    .await;

                    Message::browsed_file(
                        BrowseFileSubject::Playlist { save: false },
                        choice.map(|x| x.path().to_path_buf()),
                    )
                })
            }
            Message::PlaylistLoad { path } => {
                self.modals.clear();

                match Playlist::load_from(&path) {
                    Ok(playlist) => {
                        self.playlist_dirty = false;
                        self.playlist_path = Some(path.clone());

                        let context = media::RefreshContext::Playlist;
                        self.pending_scans.clear();
                        self.grids = Self::load_playlist(playlist);
                        let refresh_task = self.refresh(context);
                        let find_task = Self::find_media(
                            self.all_sources(),
                            context,
                            self.playlist_path.clone(),
                            Some(&self.media),
                        );
                        Task::batch([refresh_task, find_task])
                    }
                    Err(e) => {
                        self.show_error(e);
                        Task::none()
                    }
                }
            }
            Message::PlaylistSave => {
                if let Some(path) = self.playlist_path.as_ref() {
                    let playlist = self.build_playlist();
                    match playlist.save_to(path) {
                        Ok(_) => {
                            self.playlist_dirty = false;
                        }
                        Err(e) => {
                            self.show_error(e);
                        }
                    }
                }

                Task::none()
            }
            Message::PlaylistSaveAs => Task::future(async move {
                let choice = async move {
                    rfd::AsyncFileDialog::new()
                        .set_file_name(Playlist::FILE_NAME)
                        .add_filter(lang::thing::playlist(), &[Playlist::EXTENSION])
                        .save_file()
                        .await
                }
                .await;

                Message::browsed_file(
                    BrowseFileSubject::Playlist { save: true },
                    choice.map(|x| x.path().to_path_buf()),
                )
            }),
            Message::PlaylistSavedAs { path } => {
                self.playlist_path = Some(path.clone());

                let playlist = self.build_playlist();
                match playlist.save_to(&path) {
                    Ok(_) => {
                        self.playlist_dirty = false;
                        Self::find_media(
                            self.all_sources()
                                .into_iter()
                                .filter(|x| x.has_playlist_placeholder())
                                .collect(),
                            media::RefreshContext::Edit,
                            self.playlist_path.clone(),
                            Some(&self.media),
                        )
                    }
                    Err(e) => {
                        self.show_error(e);
                        Task::none()
                    }
                }
            }
            Message::ShowMenu { show } => {
                self.viewing_menu = show.unwrap_or(!self.viewing_menu);
                Task::none()
            }
            Message::Menu { message } => {
                self.viewing_menu = false;
                self.update(*message)
            }
            Message::ReloadCustomVisualizers => {
                self.custom_visualizers.reload();
                for (_id, grid) in self.grids.iter_mut() {
                    grid.sync_visualizers(&self.config.playback.visualizer, &self.custom_visualizers);
                }
                Task::none()
            }
            Message::OpenCustomVisualizersDir => {
                let dir = CustomVisualizers::dir();
                if let Ok(std_dir) = dir.as_std_path_buf()
                    && let Err(e) = std::fs::create_dir_all(&std_dir)
                {
                    log::error!(
                        "Unable to create custom visualizers directory '{}': {e}",
                        std_dir.display()
                    );
                    self.show_error(Error::UnableToOpenPath(dir));
                    return Task::none();
                }

                let dir2 = dir.clone();
                Task::future(async move {
                    let result = async { opener::open(dir.resolve()) }.await;
                    match result {
                        Ok(_) => Message::Ignore,
                        Err(e) => {
                            log::error!(
                                "Unable to open custom visualizers directory: `{}` - {:?}",
                                dir2.resolve(),
                                e
                            );
                            Message::OpenPathFailure { path: dir2 }
                        }
                    }
                })
            }
        }
    }

    fn map_subscription_event(event: iced::Event, status: iced::event::Status) -> Option<Message> {
        match event {
            iced::Event::Keyboard(event @ keyboard::Event::ModifiersChanged(_)) => Some(Message::KeyboardEvent(event)),
            iced::Event::Keyboard(event) if status == iced::event::Status::Ignored => {
                Some(Message::KeyboardEvent(event))
            }
            iced::Event::Window(iced::window::Event::CloseRequested) => Some(Message::Exit { force: false }),
            iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                Some(Message::FileDragDrop(StrictPath::from(path)))
            }
            iced::Event::Window(iced::window::Event::Resized(_)) => Some(Message::CheckWindowMode),
            iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
            iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::WindowUnfocused),
            _ => None,
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            iced::system::theme_changes().map(Message::SystemThemeChanged),
            iced::event::listen_with(|event, status, _window| Self::map_subscription_event(event, status)),
            iced::time::every(Duration::from_millis(16)).map(Message::Tick),
            iced::time::every(Duration::from_secs(60 * 10)).map(|_| Message::FindMedia),
        ];

        #[cfg(feature = "audio")]
        subscriptions.push(iced::time::every(Duration::from_millis(1000)).map(|_| Message::CheckAudio));

        if !self.pending_save.is_empty() {
            subscriptions.push(iced::time::every(Duration::from_millis(200)).map(|_| Message::Save));
        }

        if self.config.release.check {
            subscriptions.push(iced::time::every(Duration::from_secs(60 * 60 * 24)).map(|_| Message::CheckAppRelease));
        }

        iced::Subscription::batch(subscriptions)
    }

    pub fn view(&self) -> Element {
        let dragging_file = !self.dragged_files.is_empty();
        let obscured = !self.modals.is_empty();

        let show_controls = match self.window_mode {
            iced::window::Mode::Windowed => true,
            iced::window::Mode::Fullscreen => self.config.view.show_fullscreen_controls,
            iced::window::Mode::Hidden => true,
        };

        Responsive::new(move |viewport| {
            let controls = show_controls.then(|| {
                let left_controls = DropDown::new(
                    button::icon(Icon::Menu)
                        .on_press(Message::ShowMenu { show: None })
                        .obscured(obscured),
                    Container::new(
                        Column::new()
                            .push(
                                button::menu(Icon::FolderOpen, lang::action::open_playlist())
                                    .on_press(Message::menu(Message::PlaylistSelect { force: false }))
                                    .padding(4),
                            )
                            .push(
                                button::menu(Icon::Save, lang::action::save_playlist())
                                    .on_press(Message::menu(Message::PlaylistSave))
                                    .enabled(self.playlist_dirty && self.playlist_path.is_some())
                                    .padding(4),
                            )
                            .push(
                                button::menu(Icon::SaveAs, lang::action::save_playlist_as_new_file())
                                    .on_press(Message::menu(Message::PlaylistSaveAs))
                                    .padding(4),
                            )
                            .push(
                                button::menu(Icon::PlaylistRemove, lang::action::start_new_playlist())
                                    .on_press(Message::menu(Message::PlaylistReset { force: false }))
                                    .enabled(self.playlist_dirty || self.playlist_path.is_some())
                                    .padding(4),
                            )
                            .push(STEAM_DECK.then(|| {
                                button::menu(Icon::LogOut, lang::action::exit_app())
                                    .on_press(Message::menu(Message::Exit { force: false }))
                                    .padding(4)
                            }))
                            .padding(4),
                    )
                    .class(style::Container::Tooltip),
                    self.viewing_menu,
                )
                .on_dismiss(Message::ShowMenu { show: Some(false) });

                let right_controls = Row::new().push(
                    button::icon(Icon::Settings)
                        .on_press(Message::ShowSettings)
                        .obscured(obscured)
                        .tooltip_below(lang::thing::settings()),
                );

                let center_controls = Container::new(
                    Row::new()
                        .push(
                            button::icon(if self.config.playback.synchronized {
                                Icon::Link
                            } else {
                                Icon::Unlink
                            })
                            .on_press(Message::SetSynchronized(!self.config.playback.synchronized))
                            .obscured(obscured)
                            .tooltip_below(if self.config.playback.synchronized {
                                lang::action::desynchronize()
                            } else {
                                lang::action::synchronize()
                            }),
                        )
                        .push(
                            button::icon(if self.config.playback.muted {
                                Icon::Mute
                            } else {
                                Icon::VolumeHigh
                            })
                            .on_press(Message::SetMute(!self.config.playback.muted))
                            .obscured(obscured)
                            .tooltip_below(if self.config.playback.muted {
                                lang::action::unmute()
                            } else {
                                lang::action::mute()
                            }),
                        )
                        .push(
                            button::icon(if self.config.playback.paused {
                                Icon::Play
                            } else {
                                Icon::Pause
                            })
                            .on_press(Message::SetPause(!self.config.playback.paused))
                            .obscured(obscured)
                            .tooltip_below(if self.config.playback.paused {
                                lang::action::play()
                            } else {
                                lang::action::pause()
                            }),
                        )
                        .push(
                            button::icon(Icon::TimerRefresh)
                                .on_press(Message::SeekRandom)
                                .enabled(!self.all_idle() && self.can_jump())
                                .obscured(obscured)
                                .tooltip_below(lang::action::jump_position()),
                        )
                        .push(
                            button::icon(Icon::Refresh)
                                .on_press(Message::Refresh)
                                .enabled(!self.all_idle())
                                .obscured(obscured)
                                .tooltip_below(lang::action::shuffle()),
                        ),
                )
                .class(style::Container::Control);

                Container::new(
                    Stack::new()
                        .push(Container::new(left_controls).align_left(Length::Fill))
                        .push(Container::new(right_controls).align_right(Length::Fill))
                        .push(Container::new(center_controls).center(Length::Fill)),
                )
                .padding(Padding::new(5.0).bottom(0.0))
            });

            let grids = PaneGrid::new(&self.grids, |grid_id, grid, _maximized| {
                let selected = self.selection.is_grid_only_selected(grid_id);
                let content = pane_grid::Content::new(
                    Container::new(grid.view(
                        grid_id,
                        selected,
                        self.selection.player_for_grid(grid_id),
                        obscured,
                        dragging_file,
                        &self.config.view,
                        &self.config.playback.visualizer,
                        &self.theme,
                        &self.custom_visualizers,
                    ))
                    .padding(self.config.view.grid_padding as u16)
                    .class(style::Container::PlayerGroup { selected }),
                );

                if show_controls {
                    content.title_bar({
                        let mut bar = pane_grid::TitleBar::new(" ")
                            .class(style::Container::PlayerGroupTitle)
                            .controls(pane_grid::Controls::dynamic(
                                grid.controls(grid_id, obscured, self.grids.len() > 1),
                                DropDown::new(
                                    button::mini_icon(Icon::MoreVert)
                                        .on_press(Message::Pane {
                                            event: PaneEvent::ShowControls { grid_id },
                                        })
                                        .obscured(obscured),
                                    Container::new(grid.controls(grid_id, obscured, self.grids.len() > 1))
                                        .class(style::Container::PlayerGroupControls),
                                    self.viewing_pane_controls.is_some_and(|x| x == grid_id),
                                )
                                .on_dismiss(Message::Pane {
                                    event: PaneEvent::CloseControls,
                                }),
                            ));

                        if grid.is_idle() {
                            bar = bar.always_show_controls();
                        }

                        bar
                    })
                } else {
                    content
                }
            })
            .spacing(self.config.view.group_padding as u32)
            .on_drag(|event| Message::Pane {
                event: PaneEvent::Drag(event),
            })
            .on_resize(5, |event| Message::Pane {
                event: PaneEvent::Resize(event),
            });

            let content = Container::new(
                Column::new().spacing(5).push(controls).push(
                    Container::new(grids).padding(
                        Padding::new(0.0)
                            .bottom(self.config.view.group_padding as u32)
                            .horizontal(self.config.view.group_padding as u32),
                    ),
                ),
            )
            .class(style::Container::Primary);

            let stack = Stack::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .push(content)
                .push(self.modals.last().map(|modal| {
                    modal.view(
                        viewport,
                        &self.config,
                        &self.modifiers,
                        self.playlist_path.as_ref(),
                        &self.media,
                        modal
                            .grid_id()
                            .and_then(|grid_id| self.grids.get(grid_id).map(|grid| grid.active_media()))
                            .unwrap_or_default(),
                        &self.custom_visualizers,
                    )
                }));

            Container::new(stack).width(Length::Fill).height(Length::Fill).into()
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flush_all_saves_persists_recent_pending_config_immediately() {
        struct ResetConfigDir(Option<std::path::PathBuf>);
        impl Drop for ResetConfigDir {
            fn drop(&mut self) {
                *crate::prelude::CONFIG_DIR.lock().unwrap_or_else(|e| e.into_inner()) = self.0.take();
            }
        }

        let tmp = tempfile::tempdir().unwrap();
        let prev = crate::prelude::CONFIG_DIR
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(tmp.path().to_path_buf());
        let _reset = ResetConfigDir(prev);

        let (mut app, _) = App::new(Flags::default(), Config::default());
        app.config.view.theme = config::Theme::Light;
        app.save_config();
        assert!(app.pending_save.contains_key(&SaveKind::Config));

        // Debounced save() does not flush immediately.
        app.save();
        assert!(app.pending_save.contains_key(&SaveKind::Config));

        // Forced flush persists immediately even within the 1-second debounce window.
        app.flush_all_saves();
        assert!(app.pending_save.is_empty());
        assert_eq!(config::Theme::Light, Config::load().unwrap().view.theme);
    }

    #[test]
    fn media_scanned_drops_stale_sources_and_prioritizes_identify_in_order() {
        let active = media::Source::new_glob("/active/*.svg".to_string());
        let stale = media::Source::new_path(StrictPath::new("/stale"));

        let (mut app, _) = App::new(Flags::default(), Config::default());
        let grid_id = *app.grids.iter().next().unwrap().0;
        let _ = app
            .grids
            .get_mut(grid_id)
            .unwrap()
            .set_settings(grid::Settings::default().with_source(active.clone()));

        let s1 = media::Scan::Source {
            source: media::Source::new_path(StrictPath::new("/active/1.svg")),
            original_source: Some(active.clone()),
            playlist: None,
            context: media::RefreshContext::Launch,
        };
        let s2 = media::Scan::Source {
            source: media::Source::new_path(StrictPath::new("/active/2.svg")),
            original_source: Some(active.clone()),
            playlist: None,
            context: media::RefreshContext::Launch,
        };
        let stale_queued = media::Scan::Identify {
            source: stale.clone(),
            path: StrictPath::new("/stale/1.svg"),
            context: media::RefreshContext::Launch,
        };
        app.pending_scans.push_back(s1.clone());
        app.pending_scans.push_back(stale_queued);
        app.pending_scans.push_back(s2.clone());

        app.prune_pending_scans();
        assert_eq!(
            vec![s1.clone(), s2.clone()],
            app.pending_scans.iter().cloned().collect::<Vec<_>>()
        );

        // Keep `pump_scans` from popping items so we can inspect exact queue order.
        app.in_flight_scans = MAX_CONCURRENT_SCANS;

        let id1 = media::Scan::Identify {
            source: active.clone(),
            path: StrictPath::new("/active/a.svg"),
            context: media::RefreshContext::Launch,
        };
        let id2 = media::Scan::Identify {
            source: active.clone(),
            path: StrictPath::new("/active/b.svg"),
            context: media::RefreshContext::Launch,
        };
        let s3 = media::Scan::Source {
            source: media::Source::new_path(StrictPath::new("/active/3.svg")),
            original_source: Some(active.clone()),
            playlist: None,
            context: media::RefreshContext::Launch,
        };

        let _ = app.update(Message::MediaScanned {
            scans: vec![
                media::Scan::Found {
                    source: stale.clone(),
                    media: media::Media::Svg {
                        path: StrictPath::new("/stale/found.svg"),
                    },
                    context: media::RefreshContext::Launch,
                },
                media::Scan::Identify {
                    source: stale.clone(),
                    path: StrictPath::new("/stale/2.svg"),
                    context: media::RefreshContext::Launch,
                },
                id1.clone(),
                id2.clone(),
                s3.clone(),
            ],
            from_queue: false,
        });

        assert!(app.media.media_for_source(&stale).is_empty());
        assert_eq!(
            vec![id1, id2, s1, s2, s3],
            app.pending_scans.iter().cloned().collect::<Vec<_>>()
        );
    }

    #[test]
    fn player_loaded_missing_clears_selection_on_hidden_idle_slot() {
        let source = media::Source::new_path(StrictPath::new("/missing-dir"));
        let missing = media::Media::Svg {
            path: StrictPath::new("/missing-dir/1.svg"),
        };

        let (mut app, _) = App::new(Flags::default(), Config::default());
        let grid_id = *app.grids.iter().next().unwrap().0;
        let _ = app
            .grids
            .get_mut(grid_id)
            .unwrap()
            .set_settings(grid::Settings::default().with_source(source.clone()));
        app.media.insert(source, missing.clone());

        let loads = app.grids.get_mut(grid_id).unwrap().refresh(
            &app.media,
            &app.config.playback,
            media::RefreshContext::Launch,
        );
        assert_eq!(1, loads.len());

        // Select the loading player slot.
        app.selection.cycle(app.selectables(), false);
        assert_eq!(Some((grid_id, Some(player::Id(0)))), app.selection.pair());

        let _ = app.update(Message::PlayerLoaded {
            grid_id,
            load_id: loads[0].load_id,
            media: missing,
            loaded: player::LoadedMedia::new(player::LoadOutcome::Missing),
        });

        assert!(app.grids.get(grid_id).unwrap().player_ids().is_empty());
        assert_eq!(None, app.selection.pair());
    }

    #[test]
    fn player_loaded_preserves_grid_level_selection() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("1.svg");
        std::fs::write(&file, b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();

        let source = media::Source::new_path(StrictPath::from(dir.path()));
        let media = media::Media::Svg {
            path: StrictPath::from(file.as_path()).normalized(),
        };

        let (mut app, _) = App::new(Flags::default(), Config::default());
        let grid_id = *app.grids.iter().next().unwrap().0;
        let grid = app.grids.get_mut(grid_id).unwrap();
        let _ = grid.set_settings(grid::Settings::default().with_source(source.clone()));
        app.media.insert(source, media.clone());

        // Select the grid itself while it has 0 visible players.
        app.selection.cycle(app.selectables(), false);
        assert_eq!(Some((grid_id, None)), app.selection.pair());

        let loads = app.grids.get_mut(grid_id).unwrap().refresh(
            &app.media,
            &app.config.playback,
            media::RefreshContext::Launch,
        );
        assert_eq!(1, loads.len());

        let outcome = player::prepare_media(&loads[0].media);
        let _ = app.update(Message::PlayerLoaded {
            grid_id,
            load_id: loads[0].load_id,
            media,
            loaded: player::LoadedMedia::new(outcome),
        });

        assert_eq!(Some((grid_id, None)), app.selection.pair());
    }

    #[test]
    fn captured_keyboard_events_are_ignored_except_modifiers() {
        let escape = iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        });
        assert!(App::map_subscription_event(escape.clone(), iced::event::Status::Captured).is_none());
        assert!(matches!(
            App::map_subscription_event(escape, iced::event::Status::Ignored),
            Some(Message::KeyboardEvent(_))
        ));

        let modifiers = iced::Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::SHIFT));
        assert!(matches!(
            App::map_subscription_event(modifiers, iced::event::Status::Captured),
            Some(Message::KeyboardEvent(_))
        ));
    }
}
