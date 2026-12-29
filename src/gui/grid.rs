use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use iced::{
    Length, alignment, padding,
    widget::{pane_grid, rule},
};

use crate::{
    gui::{
        button,
        common::{Message, PaneEvent, Step},
        icon::Icon,
        player::{self, Player},
        style,
        widget::{Column, Container, Element, Row, Stack},
    },
    lang,
    media::{self, Media},
    prelude::Change,
    resource::{
        config::{self, Playback},
        playlist::{ContentFit, Orientation, OrientationLimit, VisualizerOverride},
        visualizer::CustomVisualizers,
    },
};

pub type Id = pane_grid::Pane;

#[derive(Debug)]
pub enum Error {
    NoMediaAvailable,
}

#[derive(Debug, Clone)]
pub enum Event {
    Player {
        player_id: player::Id,
        event: player::Event,
    },
}

#[derive(Debug, Clone)]
pub struct PendingLoad {
    pub load_id: player::LoadId,
    pub media: Media,
}

#[derive(Debug, Clone)]
pub enum Update {
    PauseChanged { category: player::Category, paused: bool },
    MuteChanged,
    RelativePositionChanged { category: player::Category, position: f64 },
    Step { category: player::Category, step: Step },
    PlayerClosed,
    Load(PendingLoad),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub sources: Vec<media::Source>,
    pub content_fit: ContentFit,
    pub orientation: Orientation,
    pub orientation_limit: OrientationLimit,
    pub visualizer: VisualizerOverride,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterState {
    None,
    Some,
    All,
}

impl FilterState {
    fn from_flags(mut flags: impl Iterator<Item = bool>) -> Self {
        let Some(first) = flags.next() else {
            return Self::All;
        };
        if flags.all(|flag| flag == first) {
            if first { Self::All } else { Self::None }
        } else {
            Self::Some
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AggregateFilterState {
    pub audio: FilterState,
    pub video: FilterState,
    pub image: FilterState,
}

impl Settings {
    pub fn aggregate_source_filter(&self) -> media::SourceFilter {
        if self.sources.is_empty() {
            media::SourceFilter::default()
        } else {
            media::SourceFilter {
                audio: self.sources.iter().any(|s| s.filter().audio),
                video: self.sources.iter().any(|s| s.filter().video),
                image: self.sources.iter().any(|s| s.filter().image),
            }
        }
    }

    pub fn aggregate_source_filter_state(&self) -> AggregateFilterState {
        AggregateFilterState {
            audio: FilterState::from_flags(self.sources.iter().map(|s| s.filter().audio)),
            video: FilterState::from_flags(self.sources.iter().map(|s| s.filter().video)),
            image: FilterState::from_flags(self.sources.iter().map(|s| s.filter().image)),
        }
    }

    pub fn push_source(&mut self, mut source: media::Source) {
        if !self.sources.is_empty() && source.filter().is_default() {
            source.set_filter(self.aggregate_source_filter());
        }
        self.sources.push(source);
    }

    pub fn with_source(mut self, source: media::Source) -> Self {
        self.push_source(source);
        self
    }

    pub fn with_sources(mut self, sources: Vec<media::Source>) -> Self {
        if self.sources.is_empty() {
            self.sources.extend(sources);
        } else {
            let filter = self.aggregate_source_filter();
            self.sources.extend(sources.into_iter().map(|mut source| {
                if source.filter().is_default() {
                    source.set_filter(filter);
                }
                source
            }));
        }
        self
    }
}

pub fn arrange<'a>(
    items: Vec<Element<'a>>,
    orientation: Orientation,
    orientation_limit: OrientationLimit,
    spacing: u32,
) -> Container<'a> {
    let mut row = Row::new().spacing(spacing);
    let mut column = Column::new().spacing(spacing);
    let mut count = 0;
    let limit = match orientation_limit {
        OrientationLimit::Automatic => {
            let mut limit = 1;
            while items.len() > limit * limit {
                limit += 1;
            }
            limit
        }
        OrientationLimit::Fixed(limit) => limit.get(),
    };

    for item in items {
        match orientation {
            Orientation::Horizontal => {
                row = row.push(item);
            }
            Orientation::Vertical => {
                column = column.push(item);
            }
        }
        count += 1;

        if count == limit {
            count = 0;
            match orientation {
                Orientation::Horizontal => {
                    column = column.push(row);
                    row = Row::new().spacing(spacing);
                }
                Orientation::Vertical => {
                    row = row.push(column);
                    column = Column::new().spacing(spacing);
                }
            }
        }
    }

    match orientation {
        Orientation::Horizontal => {
            if count > 0 {
                column = column.push(row);
            }
            Container::new(column)
        }
        Orientation::Vertical => {
            if count > 0 {
                row = row.push(column);
            }
            Container::new(row)
        }
    }
}

#[derive(Default)]
pub struct Grid {
    sources: Vec<media::Source>,
    players: Vec<Player>,
    content_fit: ContentFit,
    orientation: Orientation,
    orientation_limit: OrientationLimit,
    visualizer: VisualizerOverride,
}

impl Grid {
    pub fn new(settings: &Settings) -> Self {
        let players = if settings.sources.is_empty() {
            vec![]
        } else {
            vec![Player::default()]
        };

        Self {
            sources: settings.sources.clone(),
            players,
            content_fit: settings.content_fit,
            orientation: settings.orientation,
            orientation_limit: settings.orientation_limit,
            visualizer: settings.visualizer.clone(),
        }
    }

    pub fn new_with_players(settings: &Settings, players: usize) -> Self {
        Self {
            sources: settings.sources.clone(),
            players: std::iter::repeat_with(Player::default).take(players).collect(),
            content_fit: settings.content_fit,
            orientation: settings.orientation,
            orientation_limit: settings.orientation_limit,
            visualizer: settings.visualizer.clone(),
        }
    }

    fn playback(&self, playback: &Playback) -> Playback {
        playback
            .with_paused_maybe(self.all_paused())
            .with_muted_maybe(self.all_muted())
            .with_visualizer_mode(self.visualizer.effective_mode(&playback.visualizer))
    }

    pub fn sync_visualizers(&mut self, vis_config: &config::Visualizer, custom_visualizers: &CustomVisualizers) {
        let mode = self.visualizer.effective_mode(vis_config);
        for player in &mut self.players {
            player.prune_visualizer_overrides(custom_visualizers);
            let picked = vis_config.reconcile_effect(&mode, player.current_visualizer_effect(), custom_visualizers);
            player.set_visualizer_effect(picked);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.players.iter().all(Player::is_idle)
    }

    pub fn has_idle_players(&self) -> bool {
        self.players.iter().any(Player::is_idle)
    }

    #[must_use]
    pub fn tick(&mut self, elapsed: Duration, collection: &media::Collection, playback: &Playback) -> Vec<PendingLoad> {
        let playback = self.playback(playback);
        let mut loads = Vec::new();

        let updates: Vec<_> = self
            .players
            .iter_mut()
            .enumerate()
            .rev()
            .map(|(index, player)| (index, player.tick(elapsed)))
            .collect();

        for (index, update) in updates {
            if let Some(update) = update {
                match update {
                    player::Update::PauseChanged(_) => {}
                    player::Update::MuteChanged => {}
                    player::Update::RelativePositionChanged(_) => {}
                    player::Update::Step { .. } => {}
                    player::Update::EndOfStream => {
                        let media =
                            collection.pick_one(&self.sources, self.active_media(), self.players[index].media());

                        match media {
                            Some(media) => {
                                let load_id = player::next_load_id();
                                let load_playback = playback.with_muted_maybe(self.players[index].is_muted());
                                self.players[index].start_loading(media.clone(), load_id, &load_playback);
                                loads.push(PendingLoad { load_id, media });
                            }
                            None => {
                                self.players[index].restart();
                            }
                        }
                    }
                    player::Update::Refresh => {}
                    player::Update::Close => {}
                    #[cfg(feature = "audio")]
                    player::Update::VisualizerOverrideCleared => {}
                }
            }
        }

        loads
    }

    #[cfg(feature = "audio")]
    pub fn reload_audio(&mut self, playback: &Playback) {
        let playback = self.playback(playback);

        for player in &mut self.players {
            player.reload_audio(&playback);
        }
    }

    pub fn remove(&mut self, id: player::Id) {
        self.players.remove(id.0);
    }

    pub fn all_paused(&self) -> Option<bool> {
        let mut relevant = false;
        for player in &self.players {
            match player.is_paused() {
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

    pub fn all_muted(&self) -> Option<bool> {
        let mut relevant = false;
        for player in &self.players {
            match player.is_muted() {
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

    pub fn can_jump(&self) -> bool {
        self.players.iter().any(|player| player.can_jump())
    }

    pub fn settings(&self) -> Settings {
        Settings {
            sources: self.sources.clone(),
            content_fit: self.content_fit,
            orientation: self.orientation,
            orientation_limit: self.orientation_limit,
            visualizer: self.visualizer.clone(),
        }
    }

    #[must_use]
    pub fn set_settings(&mut self, settings: Settings) -> Change {
        if self.players.is_empty() && settings.sources.iter().any(|x| !x.is_empty() && x.enabled()) {
            self.players.push(Player::default());
        }

        if self.settings() == settings {
            return Change::Same;
        }

        let Settings {
            sources,
            content_fit,
            orientation,
            orientation_limit,
            visualizer,
        } = settings;

        self.sources = sources;
        self.content_fit = content_fit;
        self.orientation = orientation;
        self.orientation_limit = orientation_limit;
        self.visualizer = visualizer;

        Change::Different
    }

    pub fn sources(&self) -> &[media::Source] {
        &self.sources
    }

    pub fn active_media(&self) -> HashSet<&Media> {
        self.players.iter().filter_map(|x| x.media()).collect()
    }

    pub fn categories(&self) -> HashSet<player::Category> {
        self.players.iter().map(|player| player.category()).collect()
    }

    pub fn total_players(&self) -> usize {
        self.players.len()
    }

    pub fn player_ids(&self) -> Vec<player::Id> {
        self.players
            .iter()
            .enumerate()
            .filter(|(_, player)| !player.is_idle())
            .map(|(i, _player)| player::Id(i))
            .collect()
    }

    #[must_use]
    pub fn refresh(
        &mut self,
        collection: &media::Collection,
        playback: &Playback,
        context: media::RefreshContext,
    ) -> Vec<PendingLoad> {
        let playback = self.playback(playback);
        let mut active: HashMap<Media, usize> = HashMap::new();
        for media in self.players.iter().filter_map(|p| p.media()) {
            *active.entry(media.clone()).or_default() += 1;
        }
        let force = match context {
            media::RefreshContext::Launch => false,
            media::RefreshContext::Edit => false,
            media::RefreshContext::Playlist => false,
            media::RefreshContext::Automatic => false,
            media::RefreshContext::Manual => true,
        };
        let mut loads = Vec::new();

        for player in self.players.iter_mut() {
            let old_media = player.media().cloned();
            let outdated = old_media
                .as_ref()
                .map(|old_media| collection.is_outdated(old_media, &self.sources))
                .unwrap_or(true);

            if player.is_error() && !force && !outdated {
                continue;
            }

            let refresh = force || outdated || player.is_error();

            if refresh {
                if let Some(old_media) = &old_media
                    && let Some(count) = active.get_mut(old_media)
                {
                    *count -= 1;
                    if *count == 0 {
                        active.remove(old_media);
                    }
                }

                match collection.pick_one(&self.sources, active.keys().collect(), old_media.as_ref()) {
                    Some(new_media) => {
                        let load_id = player::next_load_id();
                        let load_playback = playback.with_muted_maybe(player.is_muted());
                        player.start_loading(new_media.clone(), load_id, &load_playback);
                        *active.entry(new_media.clone()).or_default() += 1;
                        loads.push(PendingLoad {
                            load_id,
                            media: new_media,
                        });
                    }
                    None => {
                        player.go_idle();
                    }
                }
            }
        }

        loads
    }

    #[must_use]
    pub fn finish_load(
        &mut self,
        load_id: player::LoadId,
        media: Media,
        outcome: player::LoadOutcome,
        collection: &mut media::Collection,
        playback: &Playback,
        custom_visualizers: &CustomVisualizers,
    ) -> Option<PendingLoad> {
        let index = self.players.iter().position(|p| p.load_id() == Some(load_id))?;
        let playback = self.playback(playback);

        match outcome {
            player::LoadOutcome::Missing => {
                collection.remove_media(&media);
                let mut active: HashSet<_> = self.active_media().into_iter().cloned().collect();
                active.remove(&media);

                match collection.pick_one(&self.sources, active.iter().collect(), Some(&media)) {
                    Some(next_media) => {
                        let next_id = player::next_load_id();
                        let load_playback = playback.with_muted_maybe(self.players[index].is_muted());
                        self.players[index].start_loading(next_media.clone(), next_id, &load_playback);
                        Some(PendingLoad {
                            load_id: next_id,
                            media: next_media,
                        })
                    }
                    None => {
                        self.players[index].go_idle();
                        None
                    }
                }
            }
            player::LoadOutcome::Ready(prepared) => {
                if self.players[index]
                    .finish_loading(media.clone(), Ok(prepared), &playback, custom_visualizers)
                    .is_err()
                {
                    collection.mark_error(&media);
                }
                None
            }
            player::LoadOutcome::Error(message) => {
                let _ = self.players[index].finish_loading(media.clone(), Err(message), &playback, custom_visualizers);
                collection.mark_error(&media);
                None
            }
        }
    }

    pub fn add_player(&mut self, collection: &media::Collection, playback: &Playback) -> Result<PendingLoad, Error> {
        let playback = self.playback(playback);

        let Some(media) = collection.pick_one(&self.sources, self.active_media(), None) else {
            return Err(Error::NoMediaAvailable);
        };

        let load_id = player::next_load_id();
        let player = Player::loading(media.clone(), load_id, &playback);
        if let Some(slot) = self.players.iter_mut().find(|p| p.is_idle()) {
            *slot = player;
        } else {
            self.players.push(player);
        }

        Ok(PendingLoad { load_id, media })
    }

    #[must_use]
    pub fn add_player_with_media(&mut self, media: Media, playback: &Playback) -> PendingLoad {
        let playback = self.playback(playback);
        let load_id = player::next_load_id();
        let player = Player::loading(media.clone(), load_id, &playback);
        if let Some(slot) = self.players.iter_mut().find(|p| p.is_idle()) {
            *slot = player;
        } else {
            self.players.push(player);
        }

        PendingLoad { load_id, media }
    }

    pub fn player(&self, player_id: player::Id) -> Option<&Player> {
        self.players.get(player_id.0)
    }

    #[must_use]
    pub fn update(
        &mut self,
        event: Event,
        collection: &mut media::Collection,
        playback: &Playback,
        custom_visualizers: &CustomVisualizers,
    ) -> Option<Update> {
        let playback = self.playback(playback);

        match event {
            Event::Player { player_id, event } => {
                let active_media: HashSet<_> = self.active_media().into_iter().cloned().collect();
                let player = self.players.get_mut(player_id.0)?;
                let category = player.category();

                match player.update(event, &playback, custom_visualizers) {
                    Some(update) => match update {
                        player::Update::MuteChanged => Some(Update::MuteChanged),
                        player::Update::PauseChanged(paused) => {
                            self.synchronize_players(
                                Some(player_id),
                                category,
                                player::Event::SetPause(paused),
                                &playback,
                                custom_visualizers,
                            );
                            Some(Update::PauseChanged { category, paused })
                        }
                        player::Update::RelativePositionChanged(position) => {
                            self.synchronize_players(
                                Some(player_id),
                                category,
                                player::Event::SeekRelative(position),
                                &playback,
                                custom_visualizers,
                            );
                            Some(Update::RelativePositionChanged { category, position })
                        }
                        player::Update::Step(step) => {
                            self.synchronize_players(
                                Some(player_id),
                                category,
                                player::Event::Step(step),
                                &playback,
                                custom_visualizers,
                            );
                            Some(Update::Step { category, step })
                        }
                        player::Update::EndOfStream => {
                            let media =
                                collection.pick_one(&self.sources, active_media.iter().collect(), player.media());

                            match media {
                                Some(media) => {
                                    let load_id = player::next_load_id();
                                    let load_playback = playback.with_muted_maybe(player.is_muted());
                                    player.start_loading(media.clone(), load_id, &load_playback);
                                    Some(Update::Load(PendingLoad { load_id, media }))
                                }
                                None => {
                                    player.restart();
                                    None
                                }
                            }
                        }
                        player::Update::Refresh => {
                            let failed = player.is_error();

                            let media =
                                collection.pick_one(&self.sources, active_media.iter().collect(), player.media());

                            match media {
                                Some(media) => {
                                    let load_id = player::next_load_id();
                                    let load_playback = playback.with_muted_maybe(player.is_muted());
                                    player.start_loading(media.clone(), load_id, &load_playback);
                                    Some(Update::Load(PendingLoad { load_id, media }))
                                }
                                None => {
                                    if failed {
                                        self.remove(player_id);
                                        Some(Update::PlayerClosed)
                                    } else {
                                        player.restart();
                                        None
                                    }
                                }
                            }
                        }
                        player::Update::Close => {
                            self.remove(player_id);
                            self.players.retain(|player| !player.is_idle());
                            Some(Update::PlayerClosed)
                        }
                        #[cfg(feature = "audio")]
                        player::Update::VisualizerOverrideCleared => {
                            let picked = playback.visualizer.reconcile_effect(
                                &playback.visualizer.mode,
                                player.current_visualizer_effect(),
                                custom_visualizers,
                            );
                            player.set_visualizer_effect(picked);
                            None
                        }
                    },
                    None => None,
                }
            }
        }
    }

    #[must_use]
    pub fn update_all_players(
        &mut self,
        event: player::Event,
        collection: &mut media::Collection,
        playback: &Playback,
        custom_visualizers: &CustomVisualizers,
    ) -> Vec<PendingLoad> {
        let playback = self.playback(playback).with_synchronized(false);
        let mut loads = Vec::new();

        let player_ids: Vec<_> = self
            .players
            .iter()
            .enumerate()
            .map(|(id, _)| player::Id(id))
            .rev()
            .collect();
        for player_id in player_ids {
            if let Some(Update::Load(load)) = self.update(
                Event::Player {
                    player_id,
                    event: event.clone(),
                },
                collection,
                &playback,
                custom_visualizers,
            ) {
                loads.push(load);
            }
        }

        loads
    }

    pub fn synchronize_players(
        &mut self,
        originator: Option<player::Id>,
        category: player::Category,
        event: player::Event,
        playback: &Playback,
        custom_visualizers: &CustomVisualizers,
    ) {
        if !playback.synchronized {
            return;
        }
        for (i, player) in self.players.iter_mut().enumerate() {
            if Some(player::Id(i)) == originator || category != player.category() {
                continue;
            }
            let _ = player.update(event.clone(), playback, custom_visualizers);
        }
    }

    pub fn view(
        &self,
        grid_id: Id,
        selected: bool,
        selected_player: Option<player::Id>,
        obscured: bool,
        dragging_file: bool,
        view_config: &config::View,
        vis_config: &config::Visualizer,
        theme: &style::Theme,
        custom_visualizers: &CustomVisualizers,
    ) -> Element {
        let obscured = obscured || dragging_file;
        let spacing = view_config.media_padding as u32;
        let padding = view_config.media_padding as u16;
        let vis_theme = self.visualizer.effective_theme(vis_config);

        let items: Vec<_> = self
            .players
            .iter()
            .enumerate()
            .filter(|(_, player)| !player.is_idle())
            .map(|(i, player)| {
                let player_id = player::Id(i);
                let selected_player = selected_player == Some(player_id);
                Container::new(player.view(
                    grid_id,
                    player_id,
                    selected || selected_player,
                    obscured,
                    self.content_fit,
                    self.orientation,
                    self.orientation_limit,
                    spacing,
                    theme,
                    vis_theme,
                    custom_visualizers,
                ))
                .padding(padding)
                .class(style::Container::Player {
                    selected: selected_player,
                })
                .into()
            })
            .collect();

        let body = if items.is_empty() {
            Container::new("")
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(padding)
                .class(style::Container::Player { selected: false })
        } else {
            arrange(items, self.orientation, self.orientation_limit, spacing)
        };

        Stack::new()
            .push(body)
            .push(
                dragging_file.then_some(
                    Container::new("")
                        .center(Length::Fill)
                        .class(style::Container::FileDrag),
                ),
            )
            .push(
                dragging_file.then_some(
                    Container::new(
                        button::max_icon(Icon::PlaylistAdd).on_press(Message::FileDragDropGridSelected(grid_id)),
                    )
                    .center(Length::Fill),
                ),
            )
            .into()
    }

    pub fn controls(&self, grid_id: Id, obscured: bool, has_siblings: bool) -> Element<'_> {
        let show_player_controls = has_siblings && !self.is_idle();

        Row::new()
            .align_y(alignment::Vertical::Center)
            .push(self.all_muted().filter(|_| show_player_controls).map(|all_muted| {
                button::mini_icon(if all_muted { Icon::Mute } else { Icon::VolumeHigh })
                    .on_press(Message::Pane {
                        event: PaneEvent::SetMute {
                            grid_id,
                            muted: !all_muted,
                        },
                    })
                    .obscured(obscured)
                    .tooltip(if all_muted {
                        lang::action::unmute()
                    } else {
                        lang::action::mute()
                    })
            }))
            .push(self.all_paused().filter(|_| show_player_controls).map(|all_paused| {
                button::mini_icon(if all_paused { Icon::Play } else { Icon::Pause })
                    .on_press(Message::Pane {
                        event: PaneEvent::SetPause {
                            grid_id,
                            paused: !all_paused,
                        },
                    })
                    .obscured(obscured)
                    .tooltip(if all_paused {
                        lang::action::play()
                    } else {
                        lang::action::pause()
                    })
            }))
            .push((show_player_controls && self.can_jump()).then(|| {
                button::mini_icon(Icon::TimerRefresh)
                    .on_press(Message::Pane {
                        event: PaneEvent::SeekRandom { grid_id },
                    })
                    .obscured(obscured)
                    .tooltip(lang::action::jump_position())
            }))
            .push(show_player_controls.then(|| {
                button::mini_icon(Icon::Refresh)
                    .on_press(Message::Pane {
                        event: PaneEvent::Refresh { grid_id },
                    })
                    .obscured(obscured)
                    .tooltip(lang::action::shuffle())
            }))
            .push(show_player_controls.then(|| {
                Container::new(rule::vertical(2))
                    .height(10)
                    .padding(padding::left(5).right(5))
            }))
            .push(
                button::mini_icon(Icon::SplitVertical)
                    .on_press(Message::Pane {
                        event: PaneEvent::Split {
                            grid_id,
                            axis: pane_grid::Axis::Horizontal,
                        },
                    })
                    .obscured(obscured)
                    .tooltip(lang::action::split_vertically()),
            )
            .push(
                button::mini_icon(Icon::SplitHorizontal)
                    .on_press(Message::Pane {
                        event: PaneEvent::Split {
                            grid_id,
                            axis: pane_grid::Axis::Vertical,
                        },
                    })
                    .obscured(obscured)
                    .tooltip(lang::action::split_horizontally()),
            )
            .push(
                button::mini_icon(Icon::Add)
                    .on_press(Message::Pane {
                        event: PaneEvent::AddPlayer { grid_id },
                    })
                    .enabled(self.sources.iter().any(|source| source.enabled()))
                    .obscured(obscured)
                    .tooltip(lang::action::add_player()),
            )
            .push(
                button::mini_icon(Icon::PlaylistAdd)
                    .on_press(Message::Pane {
                        event: PaneEvent::ShowMedia { grid_id },
                    })
                    .obscured(obscured)
                    .tooltip(lang::thing::media()),
            )
            .push(
                button::mini_icon(Icon::Settings)
                    .on_press(Message::Pane {
                        event: PaneEvent::ShowSettings { grid_id },
                    })
                    .obscured(obscured)
                    .tooltip(lang::thing::settings()),
            )
            .push(
                button::mini_icon(Icon::Close)
                    .on_press(Message::Pane {
                        event: PaneEvent::Close { grid_id },
                    })
                    .enabled(has_siblings)
                    .obscured(obscured)
                    .tooltip(lang::action::close()),
            )
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::StrictPath;

    #[test]
    fn with_sources_preserves_explicit_filters_and_inherits_aggregate_for_new_default_sources() {
        let video_only = media::SourceFilter {
            audio: false,
            video: true,
            image: false,
        };
        let mut cli_source = media::Source::new_path(StrictPath::new("/clips"));
        cli_source.set_filter(video_only);

        // Initial grid from CLI sources preserves explicit filters.
        let settings = Settings::default().with_sources(vec![cli_source]);
        assert_eq!(video_only, settings.sources[0].filter());

        // Appending a new default source inherits the existing group's aggregate filter.
        let settings = settings.with_source(media::Source::new_path(StrictPath::new("/more")));
        assert_eq!(video_only, settings.sources[1].filter());
    }

    #[test]
    fn idle_players_are_hidden_from_player_ids_and_dropped_on_manual_close() {
        let dir = tempfile::tempdir().unwrap();
        let file1 = dir.path().join("01.svg");
        let file2 = dir.path().join("02.svg");
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        std::fs::write(&file1, svg).unwrap();
        std::fs::write(&file2, svg).unwrap();

        let source = media::Source::new_path(StrictPath::from(dir.path()));
        let settings = Settings::default().with_source(source.clone());
        let mut grid = Grid::new_with_players(&settings, 5);
        assert!(Grid::default().is_idle());
        assert!(grid.is_idle());
        assert!(grid.has_idle_players());

        let mut collection = media::Collection::default();
        collection.insert(
            source.clone(),
            Media::Svg {
                path: StrictPath::from(file1.as_path()).normalized(),
            },
        );
        collection.insert(
            source,
            Media::Svg {
                path: StrictPath::from(file2.as_path()).normalized(),
            },
        );

        let playback = Playback::default();
        let custom_visualizers = CustomVisualizers::default();
        let loads = grid.refresh(&collection, &playback, media::RefreshContext::Launch);
        assert_eq!(2, loads.len());
        for load in loads {
            let outcome = player::prepare_media(&load.media);
            assert!(
                grid.finish_load(
                    load.load_id,
                    load.media,
                    outcome,
                    &mut collection,
                    &playback,
                    &custom_visualizers,
                )
                .is_none()
            );
        }

        // 5 total slots preserved, but only the 2 active players are exposed as visible IDs.
        assert!(!grid.is_idle());
        assert!(grid.has_idle_players());
        assert_eq!(5, grid.total_players());
        assert_eq!(vec![player::Id(0), player::Id(1)], grid.player_ids());

        // Manually closing one active player also drops the 3 hidden idle slots.
        let update = grid.update(
            Event::Player {
                player_id: player::Id(0),
                event: player::Event::Close,
            },
            &mut collection,
            &playback,
            &custom_visualizers,
        );
        assert!(matches!(update, Some(Update::PlayerClosed)));
        assert_eq!(1, grid.total_players());
        assert_eq!(vec![player::Id(0)], grid.player_ids());
    }

    #[test]
    fn finish_load_ignores_stale_load_ids_and_retries_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("01-missing.svg");
        let existing = dir.path().join("02-ok.svg");
        let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>";
        // Write `missing` before normalizing so both paths canonicalize to the
        // same temp-dir prefix (e.g., Windows 8.3 short paths like `RUNNER~1`
        // vs. `runneradmin`, or macOS `/var` vs. `/private/var`), then delete it
        // to simulate a file disappearing after scan.
        std::fs::write(&missing, svg).unwrap();
        std::fs::write(&existing, svg).unwrap();
        let missing_media = Media::Svg {
            path: StrictPath::from(missing.as_path()).normalized(),
        };
        let existing_media = Media::Svg {
            path: StrictPath::from(existing.as_path()).normalized(),
        };
        std::fs::remove_file(&missing).unwrap();

        let mut source = media::Source::new_path(StrictPath::from(dir.path()));
        source.set_order(media::SourceOrder::Sequential);
        let settings = Settings::default().with_source(source.clone());
        let mut grid = Grid::new_with_players(&settings, 1);

        let mut collection = media::Collection::default();
        collection.insert(source.clone(), missing_media.clone());
        collection.insert(source, existing_media.clone());

        let playback = Playback::default();
        let custom_visualizers = CustomVisualizers::default();
        let loads = grid.refresh(&collection, &playback, media::RefreshContext::Launch);
        assert_eq!(1, loads.len());
        assert_eq!(missing_media, loads[0].media);

        // Stale load_id is ignored without disturbing the slot.
        assert!(
            grid.finish_load(
                loads[0].load_id + 999,
                missing_media.clone(),
                player::LoadOutcome::Error("stale".to_string()),
                &mut collection,
                &playback,
                &custom_visualizers,
            )
            .is_none()
        );
        assert_eq!(Some(loads[0].load_id), grid.players[0].load_id());

        // Missing file removes it from collection and queues the next file.
        let outcome = player::prepare_media(&loads[0].media);
        assert!(matches!(outcome, player::LoadOutcome::Missing));
        let retry = grid
            .finish_load(
                loads[0].load_id,
                loads[0].media.clone(),
                outcome,
                &mut collection,
                &playback,
                &custom_visualizers,
            )
            .expect("should retry with next file");
        assert_eq!(existing_media, retry.media);

        let outcome = player::prepare_media(&retry.media);
        assert!(
            grid.finish_load(
                retry.load_id,
                retry.media,
                outcome,
                &mut collection,
                &playback,
                &custom_visualizers,
            )
            .is_none()
        );
        assert_eq!(Some(&existing_media), grid.players[0].media());
    }

    #[test]
    fn manual_refresh_avoids_repeating_media_in_same_player_unless_only_option() {
        let s1 = media::Source::new_path(StrictPath::new("/media/01.svg"));
        let s2 = media::Source::new_path(StrictPath::new("/media/02.svg"));
        let s3 = media::Source::new_path(StrictPath::new("/media/03.svg"));
        let m1 = Media::Svg {
            path: StrictPath::new("/media/01.svg"),
        };
        let m2 = Media::Svg {
            path: StrictPath::new("/media/02.svg"),
        };
        let m3 = Media::Svg {
            path: StrictPath::new("/media/03.svg"),
        };

        let playback = Playback::default();

        // 1 player with 2 single-file sources: every manual refresh alternates instead of repeating.
        let mut collection = media::Collection::default();
        collection.insert(s1.clone(), m1.clone());
        collection.insert(s2.clone(), m2.clone());

        let settings = Settings::default().with_sources(vec![s1.clone(), s2.clone()]);
        let mut grid = Grid::new_with_players(&settings, 1);

        let initial = grid.refresh(&collection, &playback, media::RefreshContext::Launch);
        assert_eq!(1, initial.len());
        let mut prev = initial[0].media.clone();

        for _ in 0..20 {
            let loads = grid.refresh(&collection, &playback, media::RefreshContext::Manual);
            assert_eq!(1, loads.len());
            assert_ne!(prev, loads[0].media);
            prev = loads[0].media.clone();
        }

        // 1 player with 1 single-file source: manual refresh keeps the only option instead of going idle.
        let single_settings = Settings::default().with_source(s1.clone());
        let mut single_grid = Grid::new_with_players(&single_settings, 1);
        let initial = single_grid.refresh(&collection, &playback, media::RefreshContext::Launch);
        assert_eq!(
            vec![m1.clone()],
            initial.into_iter().map(|l| l.media).collect::<Vec<_>>()
        );
        let loads = single_grid.refresh(&collection, &playback, media::RefreshContext::Manual);
        assert_eq!(vec![m1.clone()], loads.into_iter().map(|l| l.media).collect::<Vec<_>>());
        assert_eq!(Some(&m1), single_grid.players[0].media());

        // 2 players with 3 single-file sources: neither player repeats its previous media or duplicates the other.
        collection.insert(s3.clone(), m3.clone());
        let three_settings = Settings::default().with_sources(vec![s1, s2, s3]);
        let mut two_player_grid = Grid::new_with_players(&three_settings, 2);
        let initial = two_player_grid.refresh(&collection, &playback, media::RefreshContext::Launch);
        assert_eq!(2, initial.len());
        let mut prev_pair = [initial[0].media.clone(), initial[1].media.clone()];
        assert_ne!(prev_pair[0], prev_pair[1]);

        for _ in 0..20 {
            let loads = two_player_grid.refresh(&collection, &playback, media::RefreshContext::Manual);
            assert_eq!(2, loads.len());
            assert_ne!(prev_pair[0], loads[0].media);
            assert_ne!(prev_pair[1], loads[1].media);
            assert_ne!(loads[0].media, loads[1].media);
            prev_pair = [loads[0].media.clone(), loads[1].media.clone()];
        }
    }
}
