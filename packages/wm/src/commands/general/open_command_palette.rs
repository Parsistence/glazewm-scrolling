use anyhow::Context;
use wm_common::WmEvent;

use crate::{
  models::Container, traits::CommonGetters, user_config::UserConfig,
  wm_state::WmState,
};

/// Opens the command palette on the monitor of the given container.
///
/// Ends any active binding mode, since its keybindings typically have no
/// modifiers and would prevent typing in the palette.
pub fn open_command_palette(
  subject_container: &Container,
  state: &mut WmState,
  config: &UserConfig,
) -> anyhow::Result<()> {
  let monitor = subject_container.monitor().context("No monitor.")?;
  let properties = monitor.native_properties();

  state.command_palette.open(
    &config.value,
    properties.working_area,
    properties.scale_factor,
  )?;

  if !state.binding_modes.is_empty() {
    state.binding_modes.clear();
    state.emit_event(WmEvent::BindingModesChanged {
      new_binding_modes: Vec::new(),
    });
  }

  Ok(())
}
