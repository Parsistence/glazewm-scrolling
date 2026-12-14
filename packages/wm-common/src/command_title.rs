//! Human-readable descriptions of [`InvokeCommand`]s, e.g. for listing
//! them in the command palette.

use wm_platform::{
  Delta, Direction, LengthUnit, LengthValue, OpacityValue,
};

use crate::{
  ColumnTarget, InvokeAdjustBordersCommand, InvokeCommand,
  InvokeFocusCommand, InvokeMoveCommand, InvokePositionCommand,
  InvokeResizeCommand, SetTransparencyCommand, TilingDirection,
  TitleBarVisibility, WorkspaceLayout, APP_NAME,
};

impl InvokeCommand {
  /// Gets the name of the command as used in the user config and CLI,
  /// without its arguments.
  ///
  /// # Example usage
  ///
  /// ```
  /// # use wm_common::InvokeCommand;
  /// assert_eq!(InvokeCommand::CenterColumn.name(), "center-column");
  /// ```
  #[must_use]
  pub fn name(&self) -> &'static str {
    match self {
      Self::AdjustBorders(_) => "adjust-borders",
      Self::Close => "close",
      Self::CenterColumn => "center-column",
      Self::ConsumeIntoColumn(_) => "consume-into-column",
      Self::CycleColumnWidth => "cycle-column-width",
      Self::ExpelFromColumn { .. } => "expel-from-column",
      Self::Focus(_) => "focus",
      Self::Ignore => "ignore",
      Self::Move(_) => "move",
      Self::MoveWorkspace { .. } => "move-workspace",
      Self::Position(_) => "position",
      Self::Resize(_) => "resize",
      Self::Scroll { .. } => "scroll",
      Self::UpdateWorkspaceConfig { .. } => "update-workspace-config",
      Self::SetFloating { .. } => "set-floating",
      Self::SetFullscreen { .. } => "set-fullscreen",
      Self::SetLayout { .. } => "set-layout",
      Self::SetMinimized => "set-minimized",
      Self::SetTiling => "set-tiling",
      Self::SetTitleBarVisibility { .. } => "set-title-bar-visibility",
      Self::SetTransparency(_) => "set-transparency",
      Self::ShellExec { .. } => "shell-exec",
      Self::Size(_) => "size",
      Self::ToggleColumnFullWidth => "toggle-column-full-width",
      Self::ToggleLayout => "toggle-layout",
      Self::ToggleFloating { .. } => "toggle-floating",
      Self::ToggleFullscreen { .. } => "toggle-fullscreen",
      Self::ToggleMinimized => "toggle-minimized",
      Self::ToggleTiling => "toggle-tiling",
      Self::ToggleTilingDirection => "toggle-tiling-direction",
      Self::SetTilingDirection { .. } => "set-tiling-direction",
      Self::WmCycleFocus { .. } => "wm-cycle-focus",
      Self::WmDisableBindingMode { .. } => "wm-disable-binding-mode",
      Self::WmEnableBindingMode { .. } => "wm-enable-binding-mode",
      Self::WmExit => "wm-exit",
      Self::WmOpenCommandPalette => "wm-open-command-palette",
      Self::WmRedraw => "wm-redraw",
      Self::WmReloadConfig => "wm-reload-config",
      Self::WmTogglePause => "wm-toggle-pause",
    }
  }

  /// Gets a short, human-readable description of what the command does.
  ///
  /// Minor options (e.g. `toggle-floating --centered`) are left out, so
  /// different commands can have the same title.
  ///
  /// # Example usage
  ///
  /// ```
  /// # use wm_common::InvokeCommand;
  /// let command: InvokeCommand = "focus --direction left".parse()?;
  /// assert_eq!(command.title(), "Focus left");
  /// # anyhow::Ok(())
  /// ```
  #[must_use]
  pub fn title(&self) -> String {
    match self {
      Self::AdjustBorders(args) => adjust_borders_title(args),
      Self::Close => "Close window".to_string(),
      Self::CenterColumn => "Center column".to_string(),
      Self::ConsumeIntoColumn(args) => match (&args.direction, &args.from)
      {
        (Some(direction), _) => {
          format!("Stack window into column {}", position(direction))
        }
        (None, Some(from)) => format!(
          "Pull window from column {} into this column",
          position(from)
        ),
        (None, None) => "Stack window into column".to_string(),
      },
      Self::CycleColumnWidth => "Cycle column width".to_string(),
      Self::ExpelFromColumn { direction, last } => format!(
        "Move {} out of column, into new column {}",
        if *last { "last window" } else { "window" },
        position(direction)
      ),
      Self::Focus(args) => focus_title(args),
      Self::Ignore => "Ignore window (stop managing it)".to_string(),
      Self::Move(args) => move_title(args),
      Self::MoveWorkspace { direction } => {
        format!("Move workspace to monitor {}", position(direction))
      }
      Self::Position(args) => position_title(args),
      Self::Resize(args) => resize_title(args),
      Self::Scroll { direction } => {
        format!("Scroll to column {}", position(direction))
      }
      Self::UpdateWorkspaceConfig { workspace, .. } => match workspace {
        Some(name) => format!("Update config of workspace {name}"),
        None => "Update config of workspace".to_string(),
      },
      Self::SetFloating { .. } => "Make window floating".to_string(),
      Self::SetFullscreen { .. } => "Make window fullscreen".to_string(),
      Self::SetLayout { layout } => format!(
        "Set workspace layout to {}",
        match layout {
          WorkspaceLayout::Scrolling => "scrolling",
          WorkspaceLayout::Tiling => "tiling",
        }
      ),
      Self::SetMinimized => "Minimize window".to_string(),
      Self::SetTiling => "Make window tiling".to_string(),
      Self::SetTitleBarVisibility { visibility } => match visibility {
        TitleBarVisibility::Shown => "Show title bar".to_string(),
        TitleBarVisibility::Hidden => "Hide title bar".to_string(),
      },
      Self::SetTransparency(args) => transparency_title(args),
      Self::ShellExec {
        elevated, command, ..
      } => format!(
        "Run {}{}",
        without_program_dir(&command.join(" ")),
        if *elevated { " as administrator" } else { "" }
      ),
      Self::Size(args) => size_title(args),
      Self::ToggleColumnFullWidth => {
        "Toggle full width of column".to_string()
      }
      Self::ToggleLayout => {
        "Toggle workspace layout (scrolling/tiling)".to_string()
      }
      Self::ToggleFloating { .. } => "Toggle floating window".to_string(),
      Self::ToggleFullscreen { .. } => {
        "Toggle fullscreen window".to_string()
      }
      Self::ToggleMinimized => "Toggle minimized window".to_string(),
      Self::ToggleTiling => "Toggle tiling window".to_string(),
      Self::ToggleTilingDirection => "Toggle tiling direction".to_string(),
      Self::SetTilingDirection { tiling_direction } => format!(
        "Set tiling direction to {}",
        match tiling_direction {
          TilingDirection::Horizontal => "horizontal",
          TilingDirection::Vertical => "vertical",
        }
      ),
      Self::WmCycleFocus { .. } => {
        "Cycle focus between tiling, floating and fullscreen".to_string()
      }
      Self::WmDisableBindingMode { name } => {
        format!("Disable binding mode {name}")
      }
      Self::WmEnableBindingMode { name } => {
        format!("Enable binding mode {name}")
      }
      Self::WmExit => format!("Exit {APP_NAME}"),
      Self::WmOpenCommandPalette => "Open command palette".to_string(),
      Self::WmRedraw => "Redraw all windows".to_string(),
      Self::WmReloadConfig => "Reload config".to_string(),
      Self::WmTogglePause => "Pause or unpause window management".into(),
    }
  }
}

/// Describes the position of something relative to the current container
/// (e.g. "to the left").
fn position(direction: &Direction) -> &'static str {
  match direction {
    Direction::Left => "to the left",
    Direction::Right => "to the right",
    Direction::Up => "above",
    Direction::Down => "below",
  }
}

/// Describes a direction to move in (e.g. "left").
fn direction_name(direction: &Direction) -> &'static str {
  match direction {
    Direction::Left => "left",
    Direction::Right => "right",
    Direction::Up => "up",
    Direction::Down => "down",
  }
}

/// Formats a length without its sign (e.g. "2%" or "10px").
fn unsigned_length(length: &LengthValue) -> String {
  match length.unit {
    LengthUnit::Percentage => {
      format!("{}%", (length.amount * 100.0).abs().round())
    }
    LengthUnit::Pixel => format!("{}px", length.amount.abs()),
  }
}

/// Formats an opacity as a percentage.
fn opacity_percentage(opacity: &OpacityValue) -> String {
  format!("{}%", (opacity.0 * 100.0).round())
}

/// Strips the directory from the program in a shell command, so that its
/// name comes first (e.g. `C:\Apps\foo.exe --bar` -> `foo.exe --bar`).
///
/// Only applies to paths ending in `.exe`. Otherwise it's ambiguous where
/// the program ends, since unquoted paths may contain spaces.
fn without_program_dir(command: &str) -> &str {
  let Some(extension_start) = command.to_ascii_lowercase().find(".exe")
  else {
    return command;
  };

  match command[..extension_start].rfind(['\\', '/']) {
    Some(separator) => &command[separator + 1..],
    None => command,
  }
}

/// Gets the title of an `adjust-borders` command.
fn adjust_borders_title(args: &InvokeAdjustBordersCommand) -> String {
  let sides = [
    ("top", &args.top),
    ("right", &args.right),
    ("bottom", &args.bottom),
    ("left", &args.left),
  ]
  .into_iter()
  .filter_map(|(side, length)| {
    let length = length.as_ref()?;
    let sign = if length.amount < 0.0 { "-" } else { "" };
    Some(format!("{side} {sign}{}", unsigned_length(length)))
  })
  .collect::<Vec<_>>();

  format!("Adjust window borders ({})", sides.join(", "))
}

/// Gets the workspace targeted by the flags shared by the `focus` and
/// `move` commands (e.g. "next workspace").
fn workspace_flag_target(
  flags: [(bool, &'static str); 7],
) -> Option<&'static str> {
  flags
    .into_iter()
    .find_map(|(is_set, target)| is_set.then_some(target))
}

/// Gets the title of a `focus` command.
fn focus_title(args: &InvokeFocusCommand) -> String {
  if let Some(direction) = &args.direction {
    return format!("Focus {}", direction_name(direction));
  }

  if let Some(direction) = &args.workspace_in_direction {
    return format!("Focus workspace on monitor {}", position(direction));
  }

  if let Some(name) = &args.workspace {
    return format!("Focus workspace {name}");
  }

  if let Some(index) = args.monitor {
    return format!("Focus monitor {}", index + 1);
  }

  if let Some(column) = args.column {
    return match column {
      ColumnTarget::First => "Focus first column".to_string(),
      ColumnTarget::Last => "Focus last column".to_string(),
    };
  }

  workspace_flag_target([
    (args.next_active_workspace, "next active workspace"),
    (args.prev_active_workspace, "previous active workspace"),
    (args.next_workspace, "next workspace"),
    (args.prev_workspace, "previous workspace"),
    (
      args.next_active_workspace_on_monitor,
      "next active workspace on this monitor",
    ),
    (
      args.prev_active_workspace_on_monitor,
      "previous active workspace on this monitor",
    ),
    (args.recent_workspace, "most recent workspace"),
  ])
  .map_or_else(
    // The only remaining target is a container ID, which says nothing to
    // a user.
    || "Focus container".to_string(),
    |target| format!("Focus {target}"),
  )
}

/// Gets the title of a `move` command.
fn move_title(args: &InvokeMoveCommand) -> String {
  if let Some(direction) = &args.direction {
    return format!("Move window {}", direction_name(direction));
  }

  if let Some(direction) = &args.workspace_in_direction {
    return format!(
      "Move window to workspace on monitor {}",
      position(direction)
    );
  }

  if let Some(name) = &args.workspace {
    return format!("Move window to workspace {name}");
  }

  if let Some(column) = args.column {
    return match column {
      ColumnTarget::First => "Move column to start".to_string(),
      ColumnTarget::Last => "Move column to end".to_string(),
    };
  }

  workspace_flag_target([
    (args.next_active_workspace, "next active workspace"),
    (args.prev_active_workspace, "previous active workspace"),
    (args.next_workspace, "next workspace"),
    (args.prev_workspace, "previous workspace"),
    (
      args.next_active_workspace_on_monitor,
      "next active workspace on this monitor",
    ),
    (
      args.prev_active_workspace_on_monitor,
      "previous active workspace on this monitor",
    ),
    (args.recent_workspace, "most recent workspace"),
  ])
  .map_or_else(
    || "Move window".to_string(),
    |target| format!("Move window to {target}"),
  )
}

/// Gets the title of a `position` command.
fn position_title(args: &InvokePositionCommand) -> String {
  if args.centered {
    return "Center floating window".to_string();
  }

  let coordinates = [("x", args.x_pos), ("y", args.y_pos)]
    .into_iter()
    .filter_map(|(axis, value)| Some(format!("{axis} {}", value?)))
    .collect::<Vec<_>>();

  format!("Move floating window to {}", coordinates.join(", "))
}

/// Gets the title of a `resize` command.
fn resize_title(args: &InvokeResizeCommand) -> String {
  let changes = [("width", &args.width), ("height", &args.height)]
    .into_iter()
    .filter_map(|(dimension, length)| {
      let length = length.as_ref()?;
      let verb = if length.amount < 0.0 {
        "decrease"
      } else {
        "increase"
      };

      Some(format!("{verb} {dimension} by {}", unsigned_length(length)))
    })
    .collect::<Vec<_>>();

  format!("Resize window: {}", changes.join(", "))
}

/// Gets the title of a `size` command.
fn size_title(args: &InvokeResizeCommand) -> String {
  let sizes = [("width", &args.width), ("height", &args.height)]
    .into_iter()
    .filter_map(|(dimension, length)| {
      Some(format!(
        "{dimension} to {}",
        unsigned_length(length.as_ref()?)
      ))
    })
    .collect::<Vec<_>>();

  format!("Set window {}", sizes.join(" and "))
}

/// Gets the title of a `set-transparency` command.
fn transparency_title(args: &SetTransparencyCommand) -> String {
  if let Some(Delta { inner, is_negative }) = &args.opacity_delta {
    return format!(
      "{} window opacity by {}",
      if *is_negative { "Decrease" } else { "Increase" },
      opacity_percentage(inner)
    );
  }

  match &args.opacity {
    Some(opacity) => {
      format!("Set window opacity to {}", opacity_percentage(opacity))
    }
    None => "Set window opacity".to_string(),
  }
}

#[cfg(test)]
mod tests {
  use clap::CommandFactory;

  use super::*;

  /// Gets the title of a command as written in the user config.
  fn title(command: &str) -> String {
    command
      .parse::<InvokeCommand>()
      .expect("Command should be valid.")
      .title()
  }

  #[test]
  fn titles_describe_arguments() {
    for (command, expected) in [
      ("focus --direction up", "Focus up"),
      ("focus --workspace 3", "Focus workspace 3"),
      ("focus --recent-workspace", "Focus most recent workspace"),
      ("move --column last", "Move column to end"),
      (
        "consume-into-column --from right",
        "Pull window from column to the right into this column",
      ),
      ("resize --width -2%", "Resize window: decrease width by 2%"),
      (
        "resize --width +10px --height 5%",
        "Resize window: increase width by 10px, increase height by 5%",
      ),
      ("size --width 50%", "Set window width to 50%"),
      (
        "set-transparency --opacity-delta -5%",
        "Decrease window opacity by 5%",
      ),
      (
        "adjust-borders --top -5px",
        "Adjust window borders (top -5px)",
      ),
    ] {
      assert_eq!(title(command), expected, "{command}");
    }
  }

  #[test]
  fn shell_exec_title_omits_program_directory() {
    assert_eq!(title("shell-exec wt -d C:/"), "Run wt -d C:/");
    assert_eq!(
      title(r"shell-exec --elevated C:\My Apps\Foo.exe --path C:\x"),
      r"Run Foo.exe --path C:\x as administrator"
    );
  }

  #[test]
  fn names_are_valid_commands() {
    let cli = InvokeCommand::command();

    for command in [
      "adjust-borders --top 1px",
      "consume-into-column --from left",
      "expel-from-column --direction left",
      "set-tiling-direction horizontal",
      "set-title-bar-visibility shown",
      "toggle-column-full-width",
      "wm-enable-binding-mode --name resize",
      "wm-open-command-palette",
    ] {
      let name = command
        .parse::<InvokeCommand>()
        .expect("Command should be valid.")
        .name();

      assert!(command.starts_with(name), "{command}");
      assert!(cli.find_subcommand(name).is_some(), "{name}");
    }
  }
}
