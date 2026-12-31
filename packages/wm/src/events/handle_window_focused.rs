use anyhow::Context;
use tracing::info;
use wm_common::{DisplayState, WindowRuleEvent, WmEvent};
use wm_platform::NativeWindow;

use crate::{
  commands::{
    container::set_focused_descendant, window::run_window_rules,
    workspace::focus_workspace,
  },
  models::WorkspaceTarget,
  traits::{CommonGetters, WindowGetters},
  user_config::UserConfig,
  wm_state::WmState,
};

pub fn handle_window_focused(
  native_window: &NativeWindow,
  state: &mut WmState,
  config: &mut UserConfig,
) -> anyhow::Result<()> {
  let found_window = state.window_from_native(native_window);
  let focused_container =
    state.focused_container().context("No focused container.")?;

  // Update the focus sync state. If the OS focused window is not same as
  // the WM's focused container, then the focus is not synced.
  state.is_focus_synced = match focused_container.as_window_container() {
    Ok(window) => *window.native() == *native_window,
    _ => native_window.is_desktop_window().unwrap_or(false),
  };

  // Handle overriding focus on close/minimize. After a window is closed
  // or minimized, the OS or the closed application might automatically
  // switch focus to a different window. To force focus to go to the WM's
  // target focus container, we reassign any focus events 100ms after
  // close/minimize. This will cause focus to briefly flicker to the OS
  // focus target and then to the WM's focus target.
  if should_override_focus(state) {
    state.pending_sync.queue_focus_change();
    return Ok(());
  }

  // Ignore the focus event if window is being hidden by the WM. The WM's
  // focused container is an exception: it's hidden while its strip slides
  // (e.g. after another window is closed), and still needs its focus
  // effects.
  if let Some(window) = &found_window {
    if window.display_state() == DisplayState::Hiding
      && focused_container != window.clone().into()
    {
      return Ok(());
    }
  }

  // Focus effect should be updated for any change in focus that shouldn't
  // be overwritten. The incoming focus event at this point is either:
  //  1. WM's focus container (window or workspace). This is the desktop
  //     window in the case of a workspace.
  //  2. An ignored window.
  //  3. A window that received manual focus.
  state.pending_sync.queue_focused_effect_update();

  if let Some(window) = found_window {
    let workspace = window.workspace().context("No workspace")?;

    // Native focus has been synced to the WM's focused container.
    if focused_container == window.clone().into() {
      state.is_focus_synced = true;
      state.pending_sync.queue_workspace_to_reorder(workspace);
      return Ok(());
    }

    info!("Window manually focused: {window}");

    // Off-screen windows that may not steal focus (e.g. Steam Big Picture
    // after its screensaver closes) get no WM focus. Instead, native focus
    // is restored to the WM's focused container.
    if window.display_state() == DisplayState::Hidden
      && config.prevents_focus_steal(&window)
    {
      info!("Preventing focus steal by off-screen window: {window}");
      state.pending_sync.queue_focus_change();
      return Ok(());
    }

    // Handle focus events from windows on hidden workspaces. For example,
    // if Discord is forcefully shown by the OS when it's on a hidden
    // workspace, switch focus to Discord's workspace.
    if window.display_state() == DisplayState::Hidden {
      info!("Focusing off-screen window: {window}");

      focus_workspace(
        WorkspaceTarget::Name(workspace.config().name),
        state,
        config,
      )?;
    }

    // Update the WM's focus state.
    set_focused_descendant(&window.clone().into(), None);

    // Run window rules for focus events.
    run_window_rules(
      window.clone(),
      &WindowRuleEvent::Focus,
      state,
      config,
    )?;

    state.is_focus_synced = true;
    state.pending_sync.queue_workspace_to_reorder(workspace);

    // Broadcast the focus change event.
    state.emit_event(WmEvent::FocusChanged {
      focused_container: window.to_dto()?,
    });
  }

  Ok(())
}

/// Returns true if focus should be reassigned to the WM's focus container.
fn should_override_focus(state: &WmState) -> bool {
  let has_recent_unmanage = state
    .unmanaged_or_minimized_timestamp
    .is_some_and(|time| time.elapsed().as_millis() < 100);

  has_recent_unmanage && !state.is_focus_synced
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
  use wm_common::DisplayState;
  use wm_platform::{NativeWindow, NativeWindowWindowsExt};

  use super::handle_window_focused;
  use crate::{
    commands::container::set_focused_descendant,
    models::{Monitor, TilingWindow, Workspace},
    traits::WindowGetters,
    user_config::UserConfig,
    wm_state::WmState,
  };

  /// Handles a focus event for a window that's being hidden, where either
  /// that window or another one has WM focus.
  ///
  /// Returns whether an update of the focus effects was queued.
  fn updates_effects_while_hiding(has_wm_focus: bool) -> bool {
    let hiding = TilingWindow::mock()
      .native(NativeWindow::from_handle(1))
      .call();
    let other = TilingWindow::mock()
      .native(NativeWindow::from_handle(2))
      .call();

    let workspace = Workspace::mock()
      .tiling_containers(vec![hiding.clone().into(), other.clone().into()])
      .call();
    let mut state = WmState::mock(vec![Monitor::mock()
      .workspaces(vec![workspace])
      .call()]);

    hiding.set_display_state(DisplayState::Hiding);
    let focused = if has_wm_focus { &hiding } else { &other };
    set_focused_descendant(&focused.clone().into(), None);

    handle_window_focused(
      &hiding.native().clone(),
      &mut state,
      &mut UserConfig::mock(),
    )
    .unwrap();

    state.pending_sync.needs_focused_effect_update()
  }

  #[test]
  fn updates_effects_of_focused_window_hidden_for_slide() {
    assert!(updates_effects_while_hiding(true));
  }

  #[test]
  fn ignores_focus_of_other_window_being_hidden() {
    assert!(!updates_effects_while_hiding(false));
  }
}
