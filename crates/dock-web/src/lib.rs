//! CEF (Chromium Embedded Framework) rendered off-screen into a libcosmic window.
//!
//! - [`engine`] starts CEF. It must run first in `main`, because CEF re-launches the
//!   same executable for its renderer, GPU and utility processes.
//! - [`WebView`] owns one browser. Frames, titles, cursors and page events are
//!   collected on CEF's UI thread (the main thread, since we pump CEF ourselves) and
//!   picked up by the app on its next update.
//! - [`widget::web_view`] draws the latest frame and turns iced input into
//!   [`InputEvent`]s for [`WebView::input`].
//!
//! Everything here runs on the main thread: the app calls [`engine::pump`] from its
//! update loop, and CEF runs its callbacks during that call.

mod brand;
pub mod clipboard;
pub mod engine;
mod handlers;
pub mod input;
mod renderer;
mod surface;
mod view;
pub mod widget;

pub use clipboard::ClipboardData;
pub use input::InputEvent;
pub use surface::{Surface, frames_uploaded};
pub use view::{Busy, Close, DialogKind, Download, DownloadState, FindResult, MediaUse, Navigation, Options, PageDialog, ShareKind, WebEvent, WebView};
