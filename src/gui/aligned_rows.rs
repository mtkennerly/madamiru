use iced::{
    Element, Event, Length, Padding, Point, Rectangle, Size, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget,
        layout::{Limits, Node},
        overlay, renderer,
        widget::{Operation, Tree},
    },
    mouse,
};

struct RowIndices {
    label: usize,
    control: Option<usize>,
}

/// Two-column form layout that measures controls before labels so controls are never
/// crushed when space is tight, lets labels wrap cleanly into the remaining width,
/// and computes per-row heights so wrapped labels stay vertically centered without
/// clipping or misaligning subsequent rows.
pub struct AlignedRows<'a, Message, Theme = crate::gui::style::Theme, Renderer = iced::Renderer> {
    children: Vec<Element<'a, Message, Theme, Renderer>>,
    rows: Vec<RowIndices>,
    col_spacing: f32,
    row_spacing: f32,
    padding: Padding,
    min_label_width: f32,
    max_label_width: Option<f32>,
}

impl<'a, Message, Theme, Renderer> Default for AlignedRows<'a, Message, Theme, Renderer> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, Message, Theme, Renderer> AlignedRows<'a, Message, Theme, Renderer> {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
            rows: Vec::new(),
            col_spacing: 0.0,
            row_spacing: 0.0,
            padding: Padding::ZERO,
            min_label_width: 0.0,
            max_label_width: None,
        }
    }

    pub fn col_spacing(mut self, spacing: f32) -> Self {
        self.col_spacing = spacing;
        self
    }

    pub fn row_spacing(mut self, spacing: f32) -> Self {
        self.row_spacing = spacing;
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn min_label_width(mut self, width: f32) -> Self {
        self.min_label_width = width.max(0.0);
        self
    }

    pub fn max_label_width(mut self, width: f32) -> Self {
        self.max_label_width = Some(width);
        self
    }

    pub fn push(
        mut self,
        label: impl Into<Element<'a, Message, Theme, Renderer>>,
        control: Option<impl Into<Element<'a, Message, Theme, Renderer>>>,
    ) -> Self {
        let label_idx = self.children.len();
        self.children.push(label.into());
        let control_idx = control.map(|c| {
            let idx = self.children.len();
            self.children.push(c.into());
            idx
        });
        self.rows.push(RowIndices {
            label: label_idx,
            control: control_idx,
        });
        self
    }
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for AlignedRows<'a, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let inner_limits = limits.shrink(self.padding);
        let max_size = inner_limits.max();

        let mut nodes: Vec<Option<Node>> = vec![None; self.children.len()];

        // Pass 1: Measure controls first so they get their natural width while still
        // reserving at least `min_label_width` (when configured) so wrapping controls
        // wrap instead of crushing the label column on narrow viewports.
        let min_label = self.min_label_width.min(self.max_label_width.unwrap_or(f32::INFINITY));
        let max_control_avail = if max_size.width.is_finite() && min_label > 0.0 {
            (max_size.width - min_label.min(max_size.width * 0.5) - self.col_spacing).max(0.0)
        } else {
            max_size.width
        };
        let control_limits = Limits::new(Size::ZERO, Size::new(max_control_avail, f32::INFINITY));
        let mut max_control_width: f32 = 0.0;
        let mut has_controls = false;

        for row in &self.rows {
            if let Some(idx) = row.control {
                has_controls = true;
                let node =
                    self.children[idx]
                        .as_widget_mut()
                        .layout(&mut tree.children[idx], renderer, &control_limits);
                max_control_width = max_control_width.max(node.size().width);
                nodes[idx] = Some(node);
            }
        }

        // Pass 2: Lay out labels in the remaining width (capped if configured).
        let reserved_for_controls = if has_controls {
            max_control_width + self.col_spacing
        } else {
            0.0
        };
        let mut avail_label_width = (max_size.width - reserved_for_controls).max(0.0);
        if let Some(cap) = self.max_label_width {
            avail_label_width = avail_label_width.min(cap);
        }
        let label_limits = Limits::new(Size::ZERO, Size::new(avail_label_width, f32::INFINITY));
        let mut actual_label_width: f32 = 0.0;

        for row in &self.rows {
            let idx = row.label;
            let node = self.children[idx]
                .as_widget_mut()
                .layout(&mut tree.children[idx], renderer, &label_limits);
            actual_label_width = actual_label_width.max(node.size().width);
            nodes[idx] = Some(node);
        }

        // Pass 3: Position each row with its own height and vertically centered cells.
        let mut y = self.padding.top;
        let control_x = self.padding.left + actual_label_width + self.col_spacing;

        for (i, row) in self.rows.iter().enumerate() {
            let label_height = nodes[row.label].as_ref().map(|n| n.size().height).unwrap_or(0.0);
            let control_height = row
                .control
                .and_then(|idx| nodes[idx].as_ref())
                .map(|n| n.size().height)
                .unwrap_or(0.0);
            let row_height = label_height.max(control_height);

            if let Some(node) = nodes[row.label].as_mut() {
                let offset_y = (row_height - label_height) / 2.0;
                node.move_to_mut(Point::new(self.padding.left, y + offset_y));
            }
            if let Some(idx) = row.control
                && let Some(node) = nodes[idx].as_mut()
            {
                let offset_y = (row_height - control_height) / 2.0;
                node.move_to_mut(Point::new(control_x, y + offset_y));
            }

            y += row_height;
            if i + 1 < self.rows.len() {
                y += self.row_spacing;
            }
        }

        let inner_width = actual_label_width + reserved_for_controls;
        let inner_height = y - self.padding.top;
        let size = limits.resolve(
            Length::Shrink,
            Length::Shrink,
            Size::new(inner_width, inner_height).expand(self.padding),
        );

        let positioned: Vec<Node> = nodes.into_iter().map(|n| n.unwrap_or_default()).collect();
        Node::with_children(size, positioned)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
                .for_each(|((child, state), layout)| {
                    child.as_widget_mut().operate(state, layout, renderer, operation);
                });
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((child, state), layout) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
            child
                .as_widget_mut()
                .update(state, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, state), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((child, state), layout) in self.children.iter().zip(&tree.children).zip(layout.children()) {
            child
                .as_widget()
                .draw(state, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.children, tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message, Theme, Renderer> From<AlignedRows<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(rows: AlignedRows<'a, Message, Theme, Renderer>) -> Self {
        Element::new(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FixedWidget {
        width: f32,
        height: f32,
        wrap_at_width: bool,
    }

    impl FixedWidget {
        fn fixed(width: f32, height: f32) -> Self {
            Self {
                width,
                height,
                wrap_at_width: false,
            }
        }

        fn wrapping(width: f32, line_height: f32) -> Self {
            Self {
                width,
                height: line_height,
                wrap_at_width: true,
            }
        }
    }

    impl Widget<(), (), ()> for FixedWidget {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Shrink, Length::Shrink)
        }

        fn layout(&mut self, _tree: &mut Tree, _renderer: &(), limits: &Limits) -> Node {
            if self.wrap_at_width && limits.max().width < self.width && limits.max().width > 0.0 {
                let lines = (self.width / limits.max().width).ceil();
                Node::new(Size::new(limits.max().width, self.height * lines))
            } else {
                let w = self.width.min(limits.max().width);
                Node::new(Size::new(w, self.height))
            }
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut (),
            _theme: &(),
            _style: &renderer::Style,
            _layout: Layout<'_>,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }
    }

    impl From<FixedWidget> for Element<'_, (), (), ()> {
        fn from(widget: FixedWidget) -> Self {
            Element::new(widget)
        }
    }

    #[test]
    fn controls_keep_natural_width_and_wrapped_labels_expand_their_row() {
        let mut widget: AlignedRows<'_, (), (), ()> = AlignedRows::new()
            .col_spacing(10.0)
            .row_spacing(10.0)
            .max_label_width(350.0)
            .push(FixedWidget::wrapping(80.0, 20.0), Some(FixedWidget::fixed(100.0, 30.0)))
            .push(FixedWidget::wrapping(400.0, 20.0), None::<FixedWidget>)
            .push(FixedWidget::wrapping(70.0, 20.0), Some(FixedWidget::fixed(90.0, 30.0)));

        let mut tree = Tree::new(&widget as &dyn Widget<_, _, _>);
        let node = widget.layout(&mut tree, &(), &Limits::new(Size::ZERO, Size::new(310.0, 500.0)));

        // Available width 310 - (control 100 + spacing 10) = 200px for labels.
        // Row 1 label (400px) wraps into 2 lines (200x40).
        let children = node.children();
        // Row 0: label at (0, 5), control at (210, 0) with full width 100.
        assert_eq!(Point::new(0.0, 5.0), children[0].bounds().position());
        assert_eq!(Size::new(100.0, 30.0), children[1].size());
        assert_eq!(Point::new(210.0, 0.0), children[1].bounds().position());
        // Row 1: wrapped label at (0, 40) with height 40 (no clipping!).
        assert_eq!(Point::new(0.0, 40.0), children[2].bounds().position());
        assert_eq!(Size::new(200.0, 40.0), children[2].size());
        // Row 2: starts after row 1's full 40px height + 10px spacing = y 90.
        assert_eq!(Point::new(0.0, 95.0), children[3].bounds().position());
        assert_eq!(Point::new(210.0, 90.0), children[4].bounds().position());
        assert_eq!(Size::new(90.0, 30.0), children[4].size());
    }

    #[test]
    fn min_label_width_makes_wrapping_controls_wrap_instead_of_crushing_labels() {
        let mut widget: AlignedRows<'_, (), (), ()> = AlignedRows::new()
            .col_spacing(10.0)
            .row_spacing(10.0)
            .min_label_width(80.0)
            .max_label_width(350.0)
            .push(
                FixedWidget::wrapping(70.0, 20.0),
                Some(FixedWidget::wrapping(280.0, 25.0)),
            );

        let mut tree = Tree::new(&widget as &dyn Widget<_, _, _>);
        let node = widget.layout(&mut tree, &(), &Limits::new(Size::ZERO, Size::new(300.0, 500.0)));

        // Available width 300 reserves 80px for labels + 10px spacing => 210px for controls.
        // The 280px wrapping control wraps to 2 lines (210x50), leaving the 70px label unwrapped.
        let children = node.children();
        assert_eq!(Size::new(70.0, 20.0), children[0].size());
        assert_eq!(Point::new(0.0, 15.0), children[0].bounds().position());
        assert_eq!(Size::new(210.0, 50.0), children[1].size());
        assert_eq!(Point::new(80.0, 0.0), children[1].bounds().position());
    }
}
