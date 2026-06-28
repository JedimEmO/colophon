//! A small three-state wrapper for async-loaded data, rendered via signals.

use std::future::Future;

use dominator::{html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::{Mutable, SignalExt};
use wasm_bindgen_futures::spawn_local;

#[derive(Clone)]
pub enum Loadable<T> {
    Loading,
    Loaded(T),
    Failed(String),
}

/// Drive an async fetch into a `Mutable<Loadable<T>>`. Any error is stringified.
pub fn load_into<T, E, F, Fut>(slot: Mutable<Loadable<T>>, make_future: F)
where
    T: 'static,
    E: std::fmt::Display,
    F: FnOnce() -> Fut + 'static,
    Fut: Future<Output = Result<T, E>> + 'static,
{
    slot.set(Loadable::Loading);
    spawn_local(async move {
        match make_future().await {
            Ok(value) => slot.set(Loadable::Loaded(value)),
            Err(err) => slot.set(Loadable::Failed(err.to_string())),
        }
    });
}

/// Render a `Loadable<T>` signal into a Dom: spinner / error / content.
pub fn loadable_view<T>(slot: Mutable<Loadable<T>>, render: impl Fn(T) -> Dom + 'static) -> Dom
where
    T: Clone + 'static,
{
    html!("div", {
        .child_signal(slot.signal_cloned().map(move |state| Some(match state {
            Loadable::Loading => loading_view(),
            Loadable::Failed(message) => error_view(&message),
            Loadable::Loaded(value) => render(value),
        })))
    })
}

pub fn loading_view() -> Dom {
    html!("div", {
        .dwclass!("p-t-12 text-woodsmoke-500 text-sm")
        .text("Loading…")
    })
}

pub fn error_view(message: &str) -> Dom {
    html!("div", {
        .dwclass!("p-t-12 text-red-400 text-sm")
        .text(&format!("Couldn't load content: {message}"))
    })
}
