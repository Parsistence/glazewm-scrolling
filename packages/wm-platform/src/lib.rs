#![warn(clippy::all, clippy::pedantic)]
#![allow(clippy::missing_errors_doc)]
#![feature(iterator_try_collect)]

mod command_palette;
mod dispatcher;
mod display;
mod display_listener;
mod error;
mod event_loop;
mod keybinding_listener;
mod models;
mod mouse_listener;
mod native_window;
#[cfg(any(target_os = "windows", test))]
mod palette_recording;
mod platform_event;
mod platform_impl;
mod single_instance;
mod slide_animator;
mod thread_bound;
mod window_listener;
mod window_preview;

#[cfg(feature = "test_utils")]
pub mod test_utils;

pub use command_palette::*;
pub use dispatcher::*;
pub use display::*;
pub use display_listener::*;
pub use error::*;
pub use event_loop::*;
pub use keybinding_listener::*;
pub use models::*;
pub use mouse_listener::*;
pub use native_window::*;
#[cfg(target_os = "windows")]
pub(crate) use palette_recording::{
  PaletteRecording, RecordingMode, RecordingOutcome, RecordingStep,
};
pub use platform_event::*;
pub use single_instance::*;
pub use slide_animator::*;
pub use thread_bound::*;
pub use window_listener::*;
pub use window_preview::*;
// TODO: Avoid exposing `windows` crate types in the public API.
#[cfg(target_os = "windows")]
pub use windows::Win32::UI::WindowsAndMessaging::{
  SET_WINDOW_POS_FLAGS, SWP_ASYNCWINDOWPOS, SWP_FRAMECHANGED,
  SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOSENDCHANGING, WINDOW_EX_STYLE,
  WINDOW_STYLE, WS_CAPTION, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
  WS_MAXIMIZEBOX, WS_VISIBLE,
};
