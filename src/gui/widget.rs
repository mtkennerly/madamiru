use std::ops::RangeInclusive;

use iced::{Alignment, widget as w};

use crate::gui::{
    button, common::Message, font, grid::FilterState, icon::Icon, number_input::NumberField, style::Theme,
};

pub type Renderer = iced::Renderer;

pub type Element<'a> = iced::Element<'a, Message, Theme, Renderer>;

pub type AlignedRows<'a> = crate::gui::aligned_rows::AlignedRows<'a, Message, Theme, Renderer>;
pub type Button<'a> = w::Button<'a, Message, Theme, Renderer>;
pub type Checkbox<'a> = w::Checkbox<'a, Message, Theme, Renderer>;
pub type Column<'a> = w::Column<'a, Message, Theme, Renderer>;
pub type Container<'a> = w::Container<'a, Message, Theme, Renderer>;
pub type DropDown<'a> = crate::gui::dropdown::DropDown<'a, Message, Theme, Renderer>;
pub type PaneGrid<'a> = w::PaneGrid<'a, Message, Theme, Renderer>;
pub type PickList<'a, T, L, V> = w::PickList<'a, T, L, V, Message, Theme, Renderer>;
pub type Responsive<'a> = w::Responsive<'a, Message, Theme, Renderer>;
pub type Row<'a> = w::Row<'a, Message, Theme, Renderer>;
pub type Scrollable<'a> = w::Scrollable<'a, Message, Theme, Renderer>;
pub type Stack<'a> = w::Stack<'a, Message, Theme, Renderer>;
pub type Text<'a> = w::Text<'a, Theme, Renderer>;
pub type TextInput<'a> = w::TextInput<'a, Message, Theme, Renderer>;
pub type Tooltip<'a> = w::Tooltip<'a, Message, Theme, Renderer>;
pub type Undoable<'a, F> = crate::gui::undoable::Undoable<'a, Message, Theme, Renderer, F>;

pub use w::Space;

pub fn checkbox<'a>(
    label: impl w::text::IntoFragment<'a>,
    is_checked: bool,
    f: impl Fn(bool) -> Message + 'a,
) -> Checkbox<'a> {
    Checkbox::new(is_checked)
        .label(label)
        .on_toggle(f)
        .size(20)
        .text_shaping(w::text::Shaping::Advanced)
}

pub fn tri_checkbox<'a>(
    label: impl w::text::IntoFragment<'a>,
    state: FilterState,
    f: impl Fn(bool) -> Message + 'a,
) -> Checkbox<'a> {
    let next_value = state != FilterState::All;
    let cb = Checkbox::new(state != FilterState::None)
        .label(label)
        .on_toggle(move |_| f(next_value))
        .size(20)
        .text_shaping(w::text::Shaping::Advanced);

    match state {
        FilterState::Some => cb.icon(w::checkbox::Icon {
            font: font::ICONS,
            code_point: Icon::Remove.as_char(),
            size: Some(16.into()),
            line_height: w::text::LineHeight::Relative(1.0),
            shaping: w::text::Shaping::Basic,
        }),
        FilterState::None | FilterState::All => cb,
    }
}

pub fn pick_list<'a, T, L, V>(
    options: L,
    selected: Option<V>,
    on_selected: impl Fn(T) -> Message + 'a,
) -> PickList<'a, T, L, V>
where
    T: ToString + PartialEq + Clone,
    L: std::borrow::Borrow<[T]> + 'a,
    V: std::borrow::Borrow<T> + 'a,
    Message: Clone,
    Renderer: iced::advanced::text::Renderer,
{
    PickList::new(options, selected, on_selected)
        .text_shaping(w::text::Shaping::Advanced)
        .padding(5)
}

pub fn number_input<'a>(value: i32, range: RangeInclusive<i32>, change: impl Fn(i32) -> Message + 'a) -> Element<'a> {
    let decrement = (&value > range.start()).then(|| (change)((value - 1).clamp(*range.start(), *range.end())));
    let increment = (&value < range.end()).then(|| (change)((value + 1).clamp(*range.start(), *range.end())));

    Row::<'a>::new()
        .spacing(5)
        .align_y(Alignment::Center)
        .push(NumberField::new(value, range, change))
        .push(button::icon(Icon::Remove).padding(4).on_press_maybe(decrement))
        .push(button::icon(Icon::Add).padding(4).on_press_maybe(increment))
        .into()
}

pub fn text<'a>(content: impl iced::widget::text::IntoFragment<'a>) -> Text<'a> {
    Text::new(content).shaping(w::text::Shaping::Advanced)
}
