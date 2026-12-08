//! The buttons in the page's menu bar that choose the renderer of the visible view: radio buttons
//! named `backend`, whose values are the names of the backends in the query string.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Event, HtmlInputElement};

use crate::Backend;

/// The renderer that the user chose. Created by [`Selector::new`].
pub struct Selector {
    /// Set by the buttons' change events.
    chosen: Rc<Cell<Backend>>,
}

impl Selector {
    /// Checks the button of `initial`, disables the button of each backend in `unavailable` with
    /// the reason as its tooltip, and starts following the buttons.
    pub fn new(
        document: &Document,
        initial: Backend,
        unavailable: &[(Backend, String)],
    ) -> Result<Self, JsValue> {
        let chosen = Rc::new(Cell::new(initial));
        for backend in Backend::ALL {
            let button = button(document, backend)?;
            button.set_checked(backend == initial);
            if let Some((_, reason)) = unavailable.iter().find(|(other, _)| *other == backend) {
                button.set_disabled(true);
                if let Some(label) = button.parent_element() {
                    label.set_attribute("title", reason)?;
                }
            }
            let change = {
                let chosen = chosen.clone();
                Closure::<dyn Fn(Event)>::new(move |_: Event| chosen.set(backend))
            };
            button.add_event_listener_with_callback("change", change.as_ref().unchecked_ref())?;
            // The listener lives as long as the page.
            change.forget();
        }
        Ok(Self { chosen })
    }

    /// The backend whose button is checked, which draws the visible view.
    pub fn chosen(&self) -> Backend {
        self.chosen.get()
    }
}

/// The radio button of `backend`.
fn button(document: &Document, backend: Backend) -> Result<HtmlInputElement, JsValue> {
    document
        .query_selector(&format!("input[name=backend][value={}]", backend.value()))?
        .ok_or_else(|| format!("no button for {}", backend.name()))?
        .dyn_into()
        .map_err(Into::into)
}
