//! One popover at a time: a list under a dropdown, a color picker under a swatch, the ··· menu. A
//! control says where it is (`anchor`) and, while it is the open one, what it shows (`show`); the
//! window draws that over everything, under the control, with a clear layer around it that closes it
//! on a click (`take`). Only the window's thread draws, so this keeps its state there.

use gpui::{AnyElement, App, Bounds, IntoElement, Pixels, SharedString, Styled, Window, canvas};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static OPEN: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    static ANCHORS: RefCell<HashMap<SharedString, Bounds<Pixels>>> = RefCell::new(HashMap::new());
    static LAYER: RefCell<Option<Layer>> = const { RefCell::new(None) };
}

/// Which side of its control a popover lines up with.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Right,
}

/// What the window draws over everything this frame.
pub struct Layer {
    /// Where the control is, in the window.
    pub under: Bounds<Pixels>,
    pub align: Align,
    pub content: AnyElement,
}

/// Whether `id`'s popover is the open one.
pub fn is_open(id: &str) -> bool {
    OPEN.with(|open| open.borrow().as_ref().is_some_and(|o| o.as_ref() == id))
}

/// Opens `id`'s popover, or closes it if it is the open one.
pub fn toggle(id: &str, window: &mut Window) {
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        *open = if open.as_ref().is_some_and(|o| o.as_ref() == id) { None } else { Some(SharedString::from(id.to_owned())) };
    });
    window.refresh();
}

/// Closes whatever popover is open.
pub fn close(window: &mut Window) {
    OPEN.with(|open| open.borrow_mut().take());
    window.refresh();
}

/// Closes whatever popover is open, from where there is no window at hand.
pub fn forget() {
    OPEN.with(|open| open.borrow_mut().take());
}

/// A layer the size of its parent that notes where the parent is, for `id`'s popover.
pub fn anchor(id: &str) -> impl IntoElement {
    let id = SharedString::from(id.to_owned());
    canvas(
        move |bounds, _, _| {
            ANCHORS.with(|anchors| anchors.borrow_mut().insert(id, bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// While `id` is the open popover, has the window draw `content` under it this frame.
pub fn show(id: &str, align: Align, content: impl IntoElement) {
    if !is_open(id) {
        return;
    }
    let Some(under) = ANCHORS.with(|anchors| anchors.borrow().get(id).copied()) else {
        return;
    };
    LAYER.with(|layer| *layer.borrow_mut() = Some(Layer { under, align, content: content.into_any_element() }));
}

/// What `show` left for this frame, if anything.
pub fn take() -> Option<Layer> {
    LAYER.with(|layer| layer.borrow_mut().take())
}

/// Runs `f` and closes the popover, for a pick in a list.
pub fn pick_and_close(window: &mut Window, cx: &mut App, f: &dyn Fn(&mut Window, &mut App)) {
    f(window, cx);
    close(window);
}
