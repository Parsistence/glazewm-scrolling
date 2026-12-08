use tracing::info;
use wm_common::{DisplayState, HideMethod};
use wm_platform::NativeWindow;
#[cfg(target_os = "windows")]
use wm_platform::{NativeWindowWindowsExt, WS_VISIBLE};

use crate::{
  commands::window::unmanage_window, traits::WindowGetters,
  user_config::UserConfig, wm_state::WmState,
};

/// Handles a window being hidden (or cloaked).
///
/// Updates the window's display state if the WM hid it, and otherwise
/// unmanages it.
pub fn handle_window_hidden(
  native_window: &NativeWindow,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let found_window = state.window_from_native(native_window);

  if let Some(window) = found_window {
    info!("Window hidden: {window}");

    // The WM only removes `WS_VISIBLE` with `HideMethod::Hide`. With other
    // hide methods, a window without it was hidden by its app, whatever
    // its display state (e.g. a console window that its app hides right
    // after creating it, while the WM is still showing it).
    #[cfg(target_os = "windows")]
    if config.value.general.hide_method != HideMethod::Hide
      && !window.native().has_window_style(WS_VISIBLE)
    {
      unmanage_window(window, state)?;
      return Ok(());
    }

    // Update the display state.
    if config.value.general.hide_method != HideMethod::PlaceInCorner
      && window.display_state() == DisplayState::Hiding
    {
      window.set_display_state(DisplayState::Hidden);
      return Ok(());
    }

    // Unmanage the window if it's not in a display state transition. Also,
    // since window events are not 100% guaranteed to be in correct order,
    // we need to ignore events where the window is not actually hidden.
    if (config.value.general.hide_method == HideMethod::PlaceInCorner
      || window.display_state() == DisplayState::Shown)
      && !window.native().is_visible().unwrap_or(false)
    {
      unmanage_window(window, state)?;
    }
  }

  Ok(())
}
