use std::f32::consts::PI;

use iced::{
    Background, Border, Color, Gradient, Radians, Shadow, Vector,
    border::Radius,
    gradient,
    widget::{button, checkbox, container, pane_grid, pick_list, rule, scrollable, slider, svg, text_input},
};

use crate::resource::config;

macro_rules! rgb8 {
    ($r:expr, $g:expr, $b:expr) => {
        Color::from_rgb($r as f32 / 255.0, $g as f32 / 255.0, $b as f32 / 255.0)
    };
}

trait ColorExt {
    fn alpha(self, alpha: f32) -> Color;
}

impl ColorExt for Color {
    fn alpha(mut self, alpha: f32) -> Self {
        self.a = alpha;
        self
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VisualizerColors {
    pub bg: [f32; 4],
    pub fg: [f32; 4],
    pub accent: [f32; 4],
    pub is_light: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    source: config::View,
    system_theme: iced::theme::Mode,
    background: Color,
    modal_background: Color,
    overlay_edge: Color,
    overlay_center: Color,
    overlay_field: Color,
    overlay_text: Color,
    field: Color,
    text: Color,
    text_button: Color,
    text_selection: Color,
    positive: Color,
    accent: Color,
    negative: Color,
    disabled: Color,
}

impl Theme {
    pub fn new(config: &config::View, system_theme: iced::theme::Mode) -> Self {
        let light_text = rgb8!(26, 29, 34);
        let dark_background = rgb8!(41, 41, 41);
        let dark_field = rgb8!(74, 74, 74);
        let light = Self {
            source: *config,
            system_theme,
            background: rgb8!(246, 247, 249),
            modal_background: light_text.alpha(0.22),
            overlay_edge: Color::BLACK,
            overlay_center: dark_background,
            overlay_field: dark_field,
            overlay_text: Color::WHITE,
            field: rgb8!(222, 225, 230),
            text: light_text,
            text_button: Color::WHITE,
            text_selection: Color::from_rgb(0.8, 0.8, 1.0),
            positive: rgb8!(28, 107, 223),
            accent: rgb8!(28, 107, 223),
            negative: rgb8!(255, 0, 0),
            disabled: rgb8!(169, 169, 169),
        };

        let resolved = match config.theme {
            config::Theme::System => match system_theme {
                iced::theme::Mode::Light => config::Theme::Light,
                iced::theme::Mode::Dark | iced::theme::Mode::None => config::Theme::Dark,
            },
            other => other,
        };

        match resolved {
            config::Theme::Light => light,
            config::Theme::Dark | config::Theme::System => Self {
                background: dark_background,
                modal_background: dark_field.alpha(0.5),
                field: dark_field,
                text: Color::WHITE,
                accent: rgb8!(92, 158, 255),
                ..light
            },
        }
    }

    pub fn visualizer_colors(&self, vis_theme: Option<config::Theme>) -> VisualizerColors {
        let resolved = match vis_theme {
            None => *self,
            Some(theme) => Self::new(&config::View { theme, ..self.source }, self.system_theme),
        };

        let srgb_luma =
            0.2126 * resolved.background.r + 0.7152 * resolved.background.g + 0.0722 * resolved.background.b;
        let is_light = u32::from(srgb_luma > 0.5);

        VisualizerColors {
            bg: resolved.background.into_linear(),
            fg: resolved.text.into_linear(),
            accent: resolved.positive.into_linear(),
            is_light,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(&config::View::default(), iced::theme::Mode::None)
    }
}

impl iced::theme::Base for Theme {
    fn default(_preference: iced::theme::Mode) -> Self {
        <Theme as Default>::default()
    }

    fn mode(&self) -> iced::theme::Mode {
        match self.source.theme {
            config::Theme::System => self.system_theme,
            config::Theme::Light => iced::theme::Mode::Light,
            config::Theme::Dark => iced::theme::Mode::Dark,
        }
    }

    fn base(&self) -> iced::theme::Style {
        iced::theme::Style {
            background_color: self.background,
            text_color: self.text,
        }
    }

    fn palette(&self) -> Option<iced::theme::Palette> {
        None
    }

    fn name(&self) -> &str {
        match self.source.theme {
            config::Theme::System => "system",
            config::Theme::Light => "light",
            config::Theme::Dark => "dark",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Text;
impl iced::widget::text::Catalog for Theme {
    type Class<'a> = Text;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, _item: &Self::Class<'_>) -> iced::widget::text::Style {
        iced::widget::text::Style { color: None }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Menu;
impl iced::widget::overlay::menu::Catalog for Theme {
    type Class<'a> = Menu;

    fn default<'a>() -> <Self as iced::overlay::menu::Catalog>::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &<Self as iced::overlay::menu::Catalog>::Class<'_>) -> iced::overlay::menu::Style {
        iced::overlay::menu::Style {
            background: self.field.into(),
            border: Border {
                color: self.text.alpha(0.5),
                width: 1.0,
                radius: 5.0.into(),
            },
            text_color: self.text,
            selected_background: self.positive.into(),
            selected_text_color: self.text_button,
            shadow: Shadow::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Button {
    #[default]
    Primary,
    Secondary,
    Negative,
    Bare,
    Icon,
    OverlayIcon,
    IconToggle {
        open: bool,
        active: bool,
    },
}
impl button::Catalog for Theme {
    type Class<'a> = Button;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, class: &Self::Class<'_>, status: button::Status) -> button::Style {
        let active = button::Style {
            background: match class {
                Button::Primary => Some(self.positive.into()),
                Button::Secondary => Some(self.field.into()),
                Button::Negative => Some(self.negative.into()),
                Button::Bare | Button::Icon | Button::OverlayIcon | Button::IconToggle { open: false, .. } => None,
                Button::IconToggle { open: true, .. } => Some(self.field.alpha(0.6).into()),
            },
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: match class {
                    Button::IconToggle { .. } => 5.0.into(),
                    _ => 10.0.into(),
                },
            },
            text_color: match class {
                Button::IconToggle { active: true, .. } => self.accent,
                Button::OverlayIcon => self.overlay_text,
                Button::Secondary | Button::Bare | Button::Icon | Button::IconToggle { active: false, .. } => self.text,
                _ => self.text_button,
            },
            shadow: Shadow {
                offset: Vector::new(1.0, 1.0),
                ..Default::default()
            },
            snap: true,
        };

        match status {
            button::Status::Active => active,
            button::Status::Hovered => button::Style {
                background: match class {
                    Button::Primary => Some(self.positive.alpha(0.8).into()),
                    Button::Secondary => Some(self.field.alpha(0.8).into()),
                    Button::Negative => Some(self.negative.alpha(0.8).into()),
                    Button::OverlayIcon => Some(self.overlay_text.alpha(0.2).into()),
                    Button::Bare | Button::Icon | Button::IconToggle { open: false, .. } => {
                        Some(self.text.alpha(0.2).into())
                    }
                    Button::IconToggle { open: true, .. } => Some(self.field.into()),
                },
                border: active.border,
                text_color: match class {
                    Button::IconToggle { active: true, .. } => self.accent.alpha(0.9),
                    Button::OverlayIcon => self.overlay_text.alpha(0.9),
                    Button::Secondary | Button::Bare | Button::Icon | Button::IconToggle { active: false, .. } => {
                        self.text.alpha(0.9)
                    }
                    _ => self.text_button.alpha(0.9),
                },
                shadow: Shadow {
                    offset: Vector::new(1.0, 2.0),
                    ..Default::default()
                },
                snap: true,
            },
            button::Status::Pressed => button::Style {
                shadow: Shadow {
                    offset: Vector::default(),
                    ..active.shadow
                },
                ..active
            },
            button::Status::Disabled => button::Style {
                shadow: Shadow {
                    offset: Vector::default(),
                    ..active.shadow
                },
                background: active.background.map(|background| match background {
                    Background::Color(color) => Background::Color(Color {
                        a: color.a * 0.5,
                        ..color
                    }),
                    Background::Gradient(gradient) => Background::Gradient(gradient.scale_alpha(0.5)),
                }),
                text_color: Color {
                    a: active.text_color.a * 0.5,
                    ..active.text_color
                },
                ..active
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Container {
    #[default]
    Wrapper,
    Control,
    Primary,
    ModalForeground,
    ModalBackground,
    Player {
        selected: bool,
    },
    PlayerOverlayTop,
    PlayerOverlayCenter,
    PlayerOverlayBottom,
    PlayerGroup {
        selected: bool,
    },
    PlayerGroupControls,
    PlayerGroupTitle,
    Tooltip,
    VisualizerSelected,
    FileDrag,
}
impl container::Catalog for Theme {
    type Class<'a> = Container;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, class: &Self::Class<'_>) -> container::Style {
        container::Style {
            background: Some(match class {
                Container::Wrapper => Color::TRANSPARENT.into(),
                Container::Control => self.field.alpha(0.15).into(),
                Container::Player { .. } => self.field.alpha(0.15).into(),
                Container::PlayerOverlayTop => Background::Gradient(Gradient::Linear(
                    gradient::Linear::new(Radians(PI))
                        .add_stop(0.0, self.overlay_edge.alpha(0.75))
                        .add_stop(0.6, self.overlay_edge.alpha(0.45))
                        .add_stop(1.0, self.overlay_edge.alpha(0.0)),
                )),
                Container::PlayerOverlayCenter => self.overlay_center.alpha(0.7).into(),
                Container::PlayerOverlayBottom => Background::Gradient(Gradient::Linear(
                    gradient::Linear::new(Radians(0.0))
                        .add_stop(0.0, self.overlay_edge.alpha(0.75))
                        .add_stop(0.6, self.overlay_edge.alpha(0.45))
                        .add_stop(1.0, self.overlay_edge.alpha(0.0)),
                )),
                Container::PlayerGroup { .. } => self.field.alpha(0.3).into(),
                Container::PlayerGroupControls => self.field.into(),
                Container::PlayerGroupTitle => self.field.alpha(0.45).into(),
                Container::ModalBackground => self.modal_background.into(),
                Container::Tooltip => self.field.into(),
                Container::VisualizerSelected => self.positive.alpha(0.14).into(),
                Container::FileDrag => self.field.alpha(0.9).into(),
                _ => self.background.into(),
            }),
            border: Border {
                color: match class {
                    Container::Wrapper
                    | Container::PlayerOverlayTop
                    | Container::PlayerOverlayCenter
                    | Container::PlayerOverlayBottom => Color::TRANSPARENT,
                    Container::Control => self.field.alpha(0.8),
                    Container::Player { selected } => {
                        if *selected {
                            self.positive.alpha(0.8)
                        } else {
                            self.field.alpha(0.8)
                        }
                    }
                    Container::PlayerGroup { selected } => {
                        if *selected {
                            self.positive
                        } else {
                            self.field
                        }
                    }
                    Container::PlayerGroupTitle => self.field,
                    Container::PlayerGroupControls => self.disabled,
                    Container::ModalForeground => self.disabled,
                    _ => self.text,
                },
                width: match class {
                    Container::Player { .. } => {
                        if self.source.show_media_borders {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Container::Control
                    | Container::PlayerGroup { .. }
                    | Container::PlayerGroupControls
                    | Container::PlayerGroupTitle
                    | Container::ModalForeground => 1.0,
                    _ => 0.0,
                },
                radius: match class {
                    Container::Control => 10.0.into(),
                    Container::ModalForeground | Container::PlayerGroupControls => 10.0.into(),
                    Container::Player { .. } => {
                        if self.source.show_media_borders {
                            10.0.into()
                        } else {
                            0.0.into()
                        }
                    }
                    Container::PlayerOverlayCenter => 30.0.into(),
                    Container::PlayerGroup { .. } => Radius::new(0.0),
                    Container::PlayerGroupTitle => Radius::new(10.0).bottom(0.0),
                    Container::ModalBackground => 5.0.into(),
                    Container::Tooltip => 20.0.into(),
                    Container::VisualizerSelected => 6.0.into(),
                    _ => 0.0.into(),
                },
            },
            text_color: match class {
                Container::Wrapper => None,
                Container::PlayerOverlayTop | Container::PlayerOverlayCenter | Container::PlayerOverlayBottom => {
                    Some(self.overlay_text)
                }
                _ => Some(self.text),
            },
            shadow: Shadow {
                color: Color::TRANSPARENT,
                offset: Vector::ZERO,
                blur_radius: 0.0,
            },
            snap: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scrollable;
impl scrollable::Catalog for Theme {
    type Class<'a> = Scrollable;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &Self::Class<'_>, status: scrollable::Status) -> scrollable::Style {
        let active = scrollable::Style {
            auto_scroll: scrollable::AutoScroll {
                background: self.background.into(),
                border: Border::default(),
                shadow: Shadow::default(),
                icon: self.text,
            },
            container: container::Style::default(),
            vertical_rail: scrollable::Rail {
                background: Some(Color::TRANSPARENT.into()),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 5.0.into(),
                },
                scroller: scrollable::Scroller {
                    background: self.text.alpha(0.7).into(),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 5.0.into(),
                    },
                },
            },
            horizontal_rail: scrollable::Rail {
                background: Some(Color::TRANSPARENT.into()),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 5.0.into(),
                },
                scroller: scrollable::Scroller {
                    background: self.text.alpha(0.7).into(),
                    border: Border {
                        color: Color::TRANSPARENT,
                        width: 0.0,
                        radius: 5.0.into(),
                    },
                },
            },
            gap: None,
        };

        match status {
            scrollable::Status::Active { .. } => active,
            scrollable::Status::Hovered {
                is_horizontal_scrollbar_hovered,
                is_vertical_scrollbar_hovered,
                ..
            } => {
                if !is_horizontal_scrollbar_hovered && !is_vertical_scrollbar_hovered {
                    return active;
                }

                scrollable::Style {
                    vertical_rail: scrollable::Rail {
                        background: Some(self.text.alpha(0.4).into()),
                        border: Border {
                            color: self.text.alpha(0.8),
                            ..active.vertical_rail.border
                        },
                        ..active.vertical_rail
                    },
                    horizontal_rail: scrollable::Rail {
                        background: Some(self.text.alpha(0.4).into()),
                        border: Border {
                            color: self.text.alpha(0.8),
                            ..active.horizontal_rail.border
                        },
                        ..active.horizontal_rail
                    },
                    ..active
                }
            }
            scrollable::Status::Dragged { .. } => self.style(
                _class,
                scrollable::Status::Hovered {
                    is_horizontal_scrollbar_hovered: true,
                    is_vertical_scrollbar_hovered: true,
                    is_horizontal_scrollbar_disabled: false,
                    is_vertical_scrollbar_disabled: false,
                },
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PickList;
impl pick_list::Catalog for Theme {
    type Class<'a> = PickList;

    fn default<'a>() -> <Self as pick_list::Catalog>::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &<Self as pick_list::Catalog>::Class<'_>, status: pick_list::Status) -> pick_list::Style {
        let active = pick_list::Style {
            border: Border {
                color: self.text.alpha(0.7),
                width: 1.0,
                radius: 5.0.into(),
            },
            background: self.field.alpha(0.6).into(),
            text_color: self.text,
            placeholder_color: self.text.alpha(0.5),
            handle_color: self.text,
        };

        match status {
            pick_list::Status::Active => active,
            pick_list::Status::Hovered => pick_list::Style {
                background: self.field.into(),
                ..active
            },
            pick_list::Status::Opened { .. } => active,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Checkbox;
impl checkbox::Catalog for Theme {
    type Class<'a> = Checkbox;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &Self::Class<'_>, status: checkbox::Status) -> checkbox::Style {
        let active = checkbox::Style {
            background: self.field.alpha(0.6).into(),
            icon_color: self.text,
            border: Border {
                color: self.text.alpha(0.6),
                width: 1.0,
                radius: 5.0.into(),
            },
            text_color: Some(self.text),
        };

        match status {
            checkbox::Status::Active { .. } => active,
            checkbox::Status::Hovered { .. } => checkbox::Style {
                background: self.field.into(),
                ..active
            },
            checkbox::Status::Disabled { .. } => checkbox::Style {
                background: match active.background {
                    Background::Color(color) => Background::Color(Color {
                        a: color.a * 0.5,
                        ..color
                    }),
                    Background::Gradient(gradient) => Background::Gradient(gradient.scale_alpha(0.5)),
                },
                ..active
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TextInput;
impl text_input::Catalog for Theme {
    type Class<'a> = TextInput;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &Self::Class<'_>, status: text_input::Status) -> text_input::Style {
        let active = text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: Border {
                color: self.text.alpha(0.8),
                width: 1.0,
                radius: 5.0.into(),
            },
            icon: self.negative,
            placeholder: self.text.alpha(0.5),
            value: self.text,
            selection: self.text_selection,
        };

        match status {
            text_input::Status::Active => active,
            text_input::Status::Hovered | text_input::Status::Focused { .. } => text_input::Style {
                border: Border {
                    color: self.text,
                    ..active.border
                },
                ..active
            },
            text_input::Status::Disabled => text_input::Style {
                background: self.disabled.into(),
                value: self.text.alpha(0.5),
                ..active
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Slider {
    #[default]
    Default,
    Overlay,
}
impl iced::widget::slider::Catalog for Theme {
    type Class<'a> = Slider;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, class: &Self::Class<'_>, status: slider::Status) -> slider::Style {
        let fade = 0.75;
        let unfilled = match class {
            Slider::Default => self.field,
            Slider::Overlay => self.overlay_field,
        };

        let active = slider::Style {
            rail: slider::Rail {
                backgrounds: (self.positive.alpha(fade).into(), unfilled.alpha(fade).into()),
                width: 5.0,
                border: Border {
                    color: unfilled.alpha(fade),
                    width: 1.0,
                    radius: 5.0.into(),
                },
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius: 5.0 },
                background: self.positive.alpha(fade).into(),
                border_width: 1.0,
                border_color: unfilled.alpha(fade),
            },
        };

        match status {
            slider::Status::Active => active,
            slider::Status::Hovered | slider::Status::Dragged => slider::Style {
                rail: slider::Rail {
                    backgrounds: (self.positive.into(), unfilled.into()),
                    border: Border {
                        color: unfilled,
                        ..active.rail.border
                    },
                    ..active.rail
                },
                handle: slider::Handle {
                    background: self.positive.into(),
                    border_color: unfilled,
                    ..active.handle
                },
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Svg;
impl svg::Catalog for Theme {
    type Class<'a> = Svg;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &Self::Class<'_>, _status: svg::Status) -> svg::Style {
        svg::Style { color: None }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PaneGrid;
impl pane_grid::Catalog for Theme {
    type Class<'a> = PaneGrid;

    fn default<'a>() -> <Self as pane_grid::Catalog>::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &<Self as pane_grid::Catalog>::Class<'_>) -> pane_grid::Style {
        pane_grid::Style {
            hovered_region: pane_grid::Highlight {
                background: self.positive.alpha(0.5).into(),
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 0.0,
                    radius: 5.0.into(),
                },
            },
            hovered_split: pane_grid::Line {
                color: self.disabled,
                width: 2.0,
            },
            picked_split: pane_grid::Line {
                color: self.disabled.alpha(0.8),
                width: 2.0,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rule;
impl rule::Catalog for Theme {
    type Class<'a> = Rule;

    fn default<'a>() -> Self::Class<'a> {
        Default::default()
    }

    fn style(&self, _class: &Self::Class<'_>) -> rule::Style {
        rule::Style {
            color: self.disabled,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_theme_follows_os_mode_and_defaults_to_dark() {
        let light = Theme::new(
            &config::View {
                theme: config::Theme::Light,
                ..Default::default()
            },
            iced::theme::Mode::None,
        );
        let dark = Theme::new(
            &config::View {
                theme: config::Theme::Dark,
                ..Default::default()
            },
            iced::theme::Mode::None,
        );

        let system_view = config::View {
            theme: config::Theme::System,
            ..Default::default()
        };

        assert_eq!(
            light.background,
            Theme::new(&system_view, iced::theme::Mode::Light).background
        );
        assert_eq!(
            dark.background,
            Theme::new(&system_view, iced::theme::Mode::Dark).background
        );
        assert_eq!(
            dark.background,
            Theme::new(&system_view, iced::theme::Mode::None).background
        );

        assert_eq!(
            1,
            Theme::new(&system_view, iced::theme::Mode::Light)
                .visualizer_colors(None)
                .is_light
        );
        assert_eq!(
            0,
            Theme::new(&system_view, iced::theme::Mode::Dark)
                .visualizer_colors(None)
                .is_light
        );
    }
}
