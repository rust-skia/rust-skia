//! The time that the scenes animate with. The Space key stops it and starts it again, so that a
//! still frame can be inspected or compared while the page keeps drawing it.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use web_sys::{Document, HtmlInputElement, KeyboardEvent, Performance};

/// The animation's time, in seconds. Created by [`Clock::new`], and read once per frame by
/// [`Clock::tick`].
pub struct Clock {
    performance: Performance,
    /// Whether the animation stands still, which the Space key toggles.
    stopped: Rc<Cell<bool>>,
    /// The animation's time at the last tick.
    seconds: f64,
    /// The performance clock's time at the last tick, in seconds.
    last: f64,
}

impl Clock {
    /// Starts the clock at the performance clock's time, and starts following the Space key.
    pub fn new(document: &Document, performance: Performance) -> Result<Self, JsValue> {
        let stopped = Rc::new(Cell::new(false));
        let key = {
            let stopped = stopped.clone();
            Closure::<dyn Fn(KeyboardEvent)>::new(move |event: KeyboardEvent| {
                // Space on a focused input, such as a selector button, belongs to that input.
                let on_input = event
                    .target()
                    .is_some_and(|target| target.is_instance_of::<HtmlInputElement>());
                if event.key() == " " && !on_input {
                    // Space would otherwise scroll the page.
                    event.prevent_default();
                    stopped.set(!stopped.get());
                }
            })
        };
        document.add_event_listener_with_callback("keydown", key.as_ref().unchecked_ref())?;
        // The listener lives as long as the page.
        key.forget();
        let now = performance.now() / 1000.0;
        Ok(Self {
            performance,
            stopped,
            seconds: now,
            last: now,
        })
    }

    /// The animation's time for the next frame: advanced by the time since the last tick, unless
    /// the animation is stopped.
    pub fn tick(&mut self) -> f64 {
        let now = self.performance.now() / 1000.0;
        if !self.stopped.get() {
            self.seconds += now - self.last;
        }
        self.last = now;
        self.seconds
    }
}
