use anyhow::Context;
use wm_common::{TilingDirection, WindowState};
use wm_platform::Direction;

use super::set_focused_descendant;
use crate::{
  models::{Container, TilingContainer},
  traits::{CommonGetters, TilingDirectionGetters, WindowGetters},
  wm_state::WmState,
};

/// Focuses the nearest container in the given direction.
///
/// Dialogs in scrolling workspaces are treated as part of their owner's
/// column, so focus moves from there. Other floating windows only move
/// focus between each other.
pub fn focus_in_direction(
  origin_container: &Container,
  direction: &Direction,
  state: &mut WmState,
) -> anyhow::Result<()> {
  let dialog_owner = scrolling_dialog_owner(origin_container);
  let origin_container = dialog_owner.as_ref().unwrap_or(origin_container);

  let focus_target = match origin_container {
    Container::TilingWindow(_) => {
      // If a suitable focus target isn't found in the current workspace,
      // attempt to find a workspace in the given direction.
      tiling_focus_target(origin_container, direction)?.map_or_else(
        || workspace_focus_target(origin_container, direction, state),
        |container| Ok(Some(container)),
      )?
    }
    Container::NonTilingWindow(ref non_tiling_window) => {
      match non_tiling_window.state() {
        WindowState::Floating(_) => {
          floating_focus_target(origin_container, direction)
        }
        WindowState::Fullscreen(_) => {
          workspace_focus_target(origin_container, direction, state)?
        }
        _ => None,
      }
    }
    Container::Workspace(_) => {
      workspace_focus_target(origin_container, direction, state)?
    }
    _ => None,
  };

  // Set focus to the target container.
  if let Some(focus_target) = focus_target {
    set_focused_descendant(&focus_target, None);
    state.pending_sync.queue_focus_change().queue_cursor_jump();
  }

  Ok(())
}

/// Gets the tiling window that owns the given container, if the container
/// is a floating dialog in a scrolling workspace.
///
/// Moving focus between floating windows instead would trap focus in modal
/// dialogs. Their app's other windows are disabled, and immediately hand
/// focus back to the dialog.
fn scrolling_dialog_owner(container: &Container) -> Option<Container> {
  let window = container
    .as_window_container()
    .ok()
    .filter(|window| matches!(window.state(), WindowState::Floating(_)))?;

  container
    .scrolling_workspace()?
    .tiling_owners_of(&window)
    .into_iter()
    .next()
    .map(Into::into)
}

fn floating_focus_target(
  origin_container: &Container,
  direction: &Direction,
) -> Option<Container> {
  let is_floating = |sibling: &Container| {
    sibling.as_non_tiling_window().is_some_and(|window| {
      matches!(window.state(), WindowState::Floating(_))
    })
  };

  let mut floating_siblings =
    origin_container.siblings().filter(is_floating);

  // Wrap if next/previous floating window is not found.
  match direction {
    Direction::Left => origin_container
      .next_siblings()
      .find(is_floating)
      .or_else(|| floating_siblings.last()),
    Direction::Right => origin_container
      .prev_siblings()
      .find(is_floating)
      .or_else(|| floating_siblings.next()),
    // Cannot focus vertically from a floating window.
    _ => None,
  }
}

/// Gets a focus target within the current workspace. Traverse upwards from
/// the origin container to find an adjacent container that can be focused.
fn tiling_focus_target(
  origin_container: &Container,
  direction: &Direction,
) -> anyhow::Result<Option<Container>> {
  let tiling_direction = TilingDirection::from_direction(direction);
  let mut origin_or_ancestor = origin_container.clone();

  // Traverse upwards from the focused container. Stop searching when a
  // workspace is encountered.
  while !origin_or_ancestor.is_workspace() {
    let parent = origin_or_ancestor
      .parent()
      .and_then(|parent| parent.as_direction_container().ok())
      .context("No direction container.")?;

    // Skip if the tiling direction doesn't match.
    if parent.tiling_direction() != tiling_direction {
      origin_or_ancestor = parent.into();
      continue;
    }

    // Get the next/prev tiling sibling depending on the tiling direction.
    let focus_target = match direction {
      Direction::Up | Direction::Left => origin_or_ancestor
        .prev_siblings()
        .find_map(|c| c.as_tiling_container().ok()),
      _ => origin_or_ancestor
        .next_siblings()
        .find_map(|c| c.as_tiling_container().ok()),
    };

    match focus_target {
      Some(target) => {
        // Return once a suitable focus target is found.
        return Ok(match target {
          TilingContainer::TilingWindow(_) => Some(target.into()),
          TilingContainer::Split(split) => split
            .descendant_in_direction(&direction.inverse())
            .map(Into::into),
        });
      }
      None => origin_or_ancestor = parent.into(),
    }
  }

  Ok(None)
}

/// Gets a focus target outside of the current workspace in the given
/// direction.
///
/// This will descend into the workspace in the given direction, and will
/// always return a tiling container. This makes it different from the
/// `focus_workspace` command with `FocusWorkspaceTarget::Direction`.
fn workspace_focus_target(
  origin_container: &Container,
  direction: &Direction,
  state: &WmState,
) -> anyhow::Result<Option<Container>> {
  let monitor = origin_container.monitor().context("No monitor.")?;

  let target_workspace = state
    .monitor_in_direction(&monitor, direction)?
    .and_then(|monitor| monitor.displayed_workspace());

  let focused_fullscreen = target_workspace
    .as_ref()
    .and_then(|workspace| workspace.descendant_focus_order().next())
    .filter(|focused| match focused {
      Container::NonTilingWindow(window) => {
        matches!(window.state(), WindowState::Fullscreen(_))
      }
      _ => false,
    });

  let focus_target = focused_fullscreen
    .or_else(|| {
      target_workspace.as_ref().and_then(|workspace| {
        workspace
          .descendant_in_direction(&direction.inverse())
          .map(Into::into)
      })
    })
    .or(target_workspace.map(Into::into));

  Ok(focus_target)
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
  use uuid::Uuid;
  use wm_common::WorkspaceLayout;
  use wm_platform::{Direction, NativeWindow, NativeWindowWindowsExt};

  use super::focus_in_direction;
  use crate::{
    commands::container::set_focused_descendant,
    models::{Monitor, NonTilingWindow, TilingWindow, Workspace},
    traits::CommonGetters,
    wm_state::WmState,
  };

  /// Creates a state with a scrolling workspace of 3 columns, where the
  /// middle window owns a dialog, which in turn owns a nested dialog.
  fn setup() -> (WmState, Vec<TilingWindow>, NonTilingWindow) {
    let [owner_id, dialog_id] =
      [2, 4].map(|handle| NativeWindow::from_handle(handle).id());

    let windows = (1..=3)
      .map(|handle| {
        TilingWindow::mock()
          .native(NativeWindow::from_handle(handle))
          .call()
      })
      .collect::<Vec<_>>();

    let dialog = NonTilingWindow::mock()
      .native(NativeWindow::from_handle(4))
      .owner_ids(vec![owner_id])
      .call();

    let nested_dialog = NonTilingWindow::mock()
      .native(NativeWindow::from_handle(5))
      .owner_ids(vec![dialog_id, owner_id])
      .call();

    let workspace = Workspace::mock()
      .layout(WorkspaceLayout::Scrolling)
      .tiling_containers(windows.iter().cloned().map(Into::into).collect())
      .non_tiling_windows(vec![dialog, nested_dialog.clone()])
      .call();

    let monitor = Monitor::mock().workspaces(vec![workspace]).call();
    (WmState::mock(vec![monitor]), windows, nested_dialog)
  }

  /// Gets the ID of the container that's focused after moving focus from
  /// the given dialog.
  fn focused_after(
    state: &mut WmState,
    dialog: &NonTilingWindow,
    direction: &Direction,
  ) -> Option<Uuid> {
    set_focused_descendant(&dialog.clone().into(), None);
    focus_in_direction(&dialog.clone().into(), direction, state).unwrap();
    state.focused_container().map(|container| container.id())
  }

  #[test]
  fn focus_moves_from_dialog_to_columns_next_to_its_owner() {
    let (mut state, windows, dialog) = setup();

    assert_eq!(
      focused_after(&mut state, &dialog, &Direction::Left),
      Some(windows[0].id())
    );
    assert_eq!(
      focused_after(&mut state, &dialog, &Direction::Right),
      Some(windows[2].id())
    );
  }
}
