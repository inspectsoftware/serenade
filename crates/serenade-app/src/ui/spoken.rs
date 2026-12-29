use std::panic::Location;

use gpui_kit::{
    A11ySubtreeBuilder, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Role, Window,
    accesskit::{AriaCurrent, Live, Node},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Usual,
    Here,
    News,
    Urgent,
}

/// An element with a state that only a screen reader has to be told about.
pub struct Spoken<E> {
    element: E,
    state: State,
}

pub trait SpokenExt: Element {
    /// Marks the one link that leads to the page that is shown already.
    fn told_here(self, is_here: bool) -> Spoken<Self> {
        let state = if is_here { State::Here } else { State::Usual };
        Spoken {
            element: self,
            state,
        }
    }

    /// Lets a screen reader say the name of this element whenever it changes.
    fn told_at_once(self, is_urgent: bool) -> Spoken<Self> {
        let state = if is_urgent {
            State::Urgent
        } else {
            State::News
        };
        Spoken {
            element: self,
            state,
        }
    }
}

impl<E: Element> SpokenExt for E {}

impl<E: Element> Element for Spoken<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut Node) {
        self.element.write_a11y_info(node);
        match self.state {
            State::Usual => {}
            State::Here => node.set_aria_current(AriaCurrent::Page),
            State::News => node.set_live(Live::Polite),
            State::Urgent => node.set_live(Live::Assertive),
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.element.a11y_synthetic_children(prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.element
            .prepaint(id, inspector_id, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element
            .paint(id, inspector_id, bounds, layout, prepaint, window, cx);
    }
}
