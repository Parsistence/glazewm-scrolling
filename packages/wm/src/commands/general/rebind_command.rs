use wm_platform::{Keybinding, RebindAction};

use crate::{
  command_palette::{keybinding_label, PaletteEntry},
  config_editor::KeybindingEdit,
  user_config::UserConfig,
  wm_state::WmState,
};

/// Changes the keybindings of an item in the open command palette, and
/// saves them to the user config.
///
/// Failures are shown in the palette rather than returned, since an error
/// dialog would close the palette.
pub fn rebind_command(
  item_index: usize,
  action: &RebindAction,
  state: &mut WmState,
  config: &mut UserConfig,
) {
  let Some(entry) = state.command_palette.open_entry(item_index).cloned()
  else {
    return;
  };

  let message = match save_keybinding(&entry, action, state, config) {
    Ok(()) => {
      tracing::info!(
        "Changed keybinding of '{}': {action:?}",
        entry.title
      );
      Ok(success_message(&entry, action))
    }
    Err(err) => {
      tracing::warn!(
        "Failed to change keybinding of '{}': {err:?}",
        entry.title
      );
      Err(format!("Not saved. {err}"))
    }
  };

  state.command_palette.update(&config.value, message);
}

/// Saves the change to the user config and applies it.
///
/// Nothing but keybindings can have changed, so there's no need for a full
/// reload of the config (which redraws all windows).
fn save_keybinding(
  entry: &PaletteEntry,
  action: &RebindAction,
  state: &WmState,
  config: &mut UserConfig,
) -> anyhow::Result<()> {
  config.edit_keybindings(&KeybindingEdit {
    commands: &entry.commands,
    command_str: entry.command_str.as_deref(),
    action,
  })?;

  // Causes the keybinding listener to be updated.
  state.emit_event(config.changed_event()?);

  Ok(())
}

/// Gets the message to show after the change was saved.
fn success_message(entry: &PaletteEntry, action: &RebindAction) -> String {
  let title = &entry.title;
  let label =
    |keybinding: &Keybinding| keybinding_label(keybinding).join("+");

  match action {
    RebindAction::Replace(keybinding) => {
      format!("Saved. \"{title}\" is now {}.", label(keybinding))
    }
    RebindAction::Add(keybinding) => {
      format!("Saved. \"{title}\" is now also {}.", label(keybinding))
    }
    RebindAction::Remove => {
      format!("Saved. \"{title}\" no longer has a keybinding.")
    }
  }
}
