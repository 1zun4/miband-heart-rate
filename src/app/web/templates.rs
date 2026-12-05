//! The pages the server renders.

use askama::Template;

use crate::app::state::{Settings, WidgetState};

/// The widget itself.
///
/// The settings are written into the markup so the page can draw a complete,
/// correctly scaled graph before the first live update arrives.
#[derive(Template)]
#[template(path = "widget.html")]
pub struct Widget {
    pub display: WidgetState,
    pub settings: Settings,
}
