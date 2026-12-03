use std::{
    num::NonZeroUsize,
    time::{Duration, Instant},
};

use iced::{
    Length,
    widget::{pane_grid, text_input},
};

use crate::{
    gui::{
        grid, modal, player,
        shortcuts::TextHistories,
        style,
        widget::{Element, TextInput, Undoable},
    },
    media,
    prelude::StrictPath,
    resource::config,
};

const ERROR_ICON: text_input::Icon<iced::Font> = text_input::Icon {
    font: crate::gui::font::ICONS,
    code_point: crate::gui::icon::Icon::Error.as_char(),
    size: None,
    spacing: 5.0,
    side: text_input::Side::Right,
};

#[derive(Clone, Debug, Default)]
pub struct Flags {
    pub sources: Vec<media::Source>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Ignore,
    Exit {
        force: bool,
    },
    Tick(Instant),
    #[cfg(feature = "audio")]
    CheckAudio,
    Save,
    CloseModal,
    Config {
        event: config::Event,
    },
    CheckAppRelease,
    AppReleaseChecked(Result<crate::metadata::Release, String>),
    BrowseDir(BrowseSubject),
    BrowseFile(BrowseFileSubject),
    OpenDir {
        path: StrictPath,
    },
    OpenFile {
        path: StrictPath,
    },
    OpenPathFailure {
        path: StrictPath,
    },
    OpenUrlFailure {
        url: String,
    },
    KeyboardEvent(iced::keyboard::Event),
    UndoRedo(crate::gui::undoable::Action, UndoSubject),
    OpenUrl(String),
    OpenUrlAndCloseModal(String),
    Refresh,
    SetPause(bool),
    SetMute(bool),
    SetVolume {
        volume: f32,
    },
    SetSynchronized(bool),
    SeekRandom,
    Step(Step),
    Player {
        grid_id: grid::Id,
        player_id: player::Id,
        event: player::Event,
    },
    Modal {
        event: modal::Event,
    },
    ShowSettings,
    FindMedia,
    MediaScanned(Vec<media::Scan>),
    FileDragDrop(StrictPath),
    FileDragDropGridSelected(grid::Id),
    WindowFocused,
    WindowUnfocused,
    CheckWindowMode,
    StoreWindowMode(iced::window::Mode),
    FlipWindowMode(iced::window::Mode),
    Pane {
        event: PaneEvent,
    },
    PlaylistReset {
        force: bool,
    },
    PlaylistSelect {
        force: bool,
    },
    PlaylistLoad {
        path: StrictPath,
    },
    PlaylistSave,
    PlaylistSaveAs,
    PlaylistSavedAs {
        path: StrictPath,
    },
    ShowMenu {
        show: Option<bool>,
    },
    Menu {
        message: Box<Self>,
    },
    ReloadCustomVisualizers,
    OpenCustomVisualizersDir,
}

impl Message {
    pub fn browsed_dir(subject: BrowseSubject, choice: Option<std::path::PathBuf>) -> Self {
        match choice {
            Some(path) => match subject {
                BrowseSubject::Source { index } => Self::Modal {
                    event: modal::Event::EditedSource {
                        action: EditAction::Change(index, crate::path::render_pathbuf(&path)),
                    },
                },
            },
            None => Self::Ignore,
        }
    }

    pub fn browsed_file(subject: BrowseFileSubject, choice: Option<std::path::PathBuf>) -> Self {
        match choice {
            Some(path) => match subject {
                BrowseFileSubject::Source { index } => Self::Modal {
                    event: modal::Event::EditedSource {
                        action: EditAction::Change(index, crate::path::render_pathbuf(&path)),
                    },
                },
                BrowseFileSubject::Playlist { save } => {
                    if save {
                        Self::PlaylistSavedAs {
                            path: StrictPath::from(path),
                        }
                    } else {
                        Self::PlaylistLoad {
                            path: StrictPath::from(path),
                        }
                    }
                }
            },
            None => Self::Ignore,
        }
    }

    pub fn menu(message: Self) -> Self {
        Self::Menu {
            message: Box::new(message),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditAction {
    Add,
    Change(usize, String),
    Remove(usize),
    Move(usize, EditDirection),
}

impl EditAction {
    pub fn move_up(index: usize) -> Self {
        Self::Move(index, EditDirection::Up)
    }

    pub fn move_down(index: usize) -> Self {
        Self::Move(index, EditDirection::Down)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditDirection {
    Up,
    Down,
}

impl EditDirection {
    pub fn shift(&self, index: usize) -> usize {
        match self {
            Self::Up => index - 1,
            Self::Down => index + 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseSubject {
    Source { index: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseFileSubject {
    Source { index: usize },
    Playlist { save: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UndoSubject {
    ImageDuration,
    MinimumAnimationLoops,
    Source { index: usize },
    OrientationLimit,
}

impl UndoSubject {
    pub fn view_with<'a>(self, histories: &TextHistories) -> Element<'a> {
        match self {
            Self::ImageDuration => self.view(&histories.image_duration.current()),
            Self::MinimumAnimationLoops => self.view(&histories.minimum_animation_loops.current()),
            Self::Source { .. } => self.view(""),
            Self::OrientationLimit { .. } => self.view(""),
        }
    }

    pub fn view<'a>(self, current: &str) -> Element<'a> {
        let event: Box<dyn Fn(String) -> Message> = match self {
            UndoSubject::ImageDuration => Box::new(move |value| Message::Config {
                event: config::Event::ImageDurationRaw(value),
            }),
            UndoSubject::MinimumAnimationLoops => Box::new(move |value| Message::Config {
                event: config::Event::MinimumAnimationLoopsRaw(value),
            }),
            UndoSubject::Source { index } => Box::new(move |value| Message::Modal {
                event: modal::Event::EditedSource {
                    action: EditAction::Change(index, value),
                },
            }),
            UndoSubject::OrientationLimit => Box::new(move |value| Message::Modal {
                event: modal::Event::EditedGridOrientationLimit { raw_limit: value },
            }),
        };

        let placeholder = "";

        let icon = match self {
            UndoSubject::ImageDuration => (current.parse::<NonZeroUsize>().is_err()).then_some(ERROR_ICON),
            UndoSubject::MinimumAnimationLoops => (current.parse::<usize>().is_err()).then_some(ERROR_ICON),
            UndoSubject::Source { .. } => (!path_appears_valid(current)).then_some(ERROR_ICON),
            UndoSubject::OrientationLimit => (current.parse::<NonZeroUsize>().is_err()).then_some(ERROR_ICON),
        };

        let width = match self {
            UndoSubject::ImageDuration => Length::Fixed(80.0),
            UndoSubject::MinimumAnimationLoops => Length::Fixed(80.0),
            UndoSubject::Source { .. } => Length::Fill,
            UndoSubject::OrientationLimit => Length::Fixed(80.0),
        };

        Undoable::new(
            {
                let mut input = TextInput::new(placeholder, current)
                    .on_input(event)
                    .class(style::TextInput)
                    .padding(5)
                    .width(width);

                if let Some(icon) = icon {
                    input = input.icon(icon);
                }

                input
            },
            move |action| Message::UndoRedo(action, self),
        )
        .into()
    }
}

fn path_appears_valid(path: &str) -> bool {
    !path.contains("://")
}

#[derive(Debug, Clone)]
pub enum PaneEvent {
    Drag(pane_grid::DragEvent),
    Resize(pane_grid::ResizeEvent),
    Split { grid_id: grid::Id, axis: pane_grid::Axis },
    Close { grid_id: grid::Id },
    AddPlayer { grid_id: grid::Id },
    ShowSettings { grid_id: grid::Id },
    ShowMedia { grid_id: grid::Id },
    ShowControls { grid_id: grid::Id },
    CloseControls,
    SetMute { grid_id: grid::Id, muted: bool },
    SetPause { grid_id: grid::Id, paused: bool },
    SeekRandom { grid_id: grid::Id },
    Step { grid_id: grid::Id, step: Step },
    Refresh { grid_id: grid::Id },
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Selection {
    grid: Option<grid::Id>,
    player: Option<player::Id>,
}

impl Selection {
    pub fn is_any_selected(&self) -> bool {
        self.grid.is_some() || self.player.is_some()
    }

    pub fn is_grid_selected(&self, grid: grid::Id) -> bool {
        self.grid == Some(grid)
    }

    pub fn is_grid_only_selected(&self, grid: grid::Id) -> bool {
        self.grid == Some(grid) && self.player.is_none()
    }

    pub fn pair(&self) -> Option<(grid::Id, Option<player::Id>)> {
        self.grid.map(|grid| (grid, self.player))
    }

    pub fn player_for_grid(&self, grid: grid::Id) -> Option<player::Id> {
        if self.grid == Some(grid) { self.player } else { None }
    }

    pub fn clear(&mut self) {
        self.grid = None;
        self.player = None;
    }

    pub fn cycle(&mut self, available: Vec<(grid::Id, Option<player::Id>)>, reverse: bool) {
        if available.is_empty() {
            self.grid = None;
            self.player = None;
            return;
        }

        let result = match self
            .grid
            .and_then(|grid_id| available.iter().position(|x| *x == (grid_id, self.player)))
        {
            Some(index) => {
                if reverse {
                    index.checked_sub(1).map(|index| available[index])
                } else {
                    available.get(index + 1).copied()
                }
            }
            None => {
                if reverse {
                    available.last().copied()
                } else {
                    available.first().copied()
                }
            }
        };

        match result {
            Some((grid, player)) => {
                self.grid = Some(grid);
                self.player = player;
            }
            None => {
                self.grid = None;
                self.player = None;
            }
        }
    }

    pub fn ensure_valid_in_grid(&mut self, available: Vec<(grid::Id, player::Id)>) {
        let known = self
            .grid
            .and_then(|grid_id| {
                available
                    .iter()
                    .position(|(g, p)| *g == grid_id && Some(*p) == self.player)
            })
            .is_some();

        if !known {
            match available.last().copied() {
                Some((grid, player)) => {
                    self.grid = Some(grid);
                    self.player = Some(player);
                }
                None => {
                    self.grid = None;
                    self.player = None;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Step {
    Earlier,
    Later,
}

impl Step {
    pub fn compute(&self, position: Duration, duration: Duration, size: Duration) -> Duration {
        match self {
            Step::Earlier => position.saturating_sub(size),
            Step::Later => (position + size).min(duration),
        }
    }
}
