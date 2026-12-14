//! Recording of a new keybinding for an item of the command palette
//! (platform-independent).

use crate::{Key, Keybinding, KeybindingCheck, RebindAction};

/// What happens to the existing keybindings of the item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecordingMode {
  /// The new keybinding replaces all existing ones.
  Replace,

  /// The new keybinding is added to the existing ones.
  Add,
}

/// Progress of a recording.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RecordingStep {
  /// No keys have been pressed yet.
  Waiting,

  /// The pressed keys can't be used, for the given reason.
  Rejected(String),

  /// The pressed keys are waiting for confirmation.
  Captured {
    keybinding: Keybinding,

    /// Title of the item that currently has the keybinding.
    used_by: Option<String>,
  },

  /// Removal of all keybindings is waiting for confirmation.
  Removing,
}

/// How to proceed after a key press.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RecordingOutcome {
  Continue,
  Cancel,
  Save(RebindAction),
}

/// A recording of a new keybinding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PaletteRecording {
  pub item_index: usize,
  pub mode: RecordingMode,
  pub step: RecordingStep,

  /// Whether the change has been confirmed and is being saved.
  pub is_saving: bool,
}

impl PaletteRecording {
  /// Starts a recording for an item.
  pub fn new(item_index: usize, mode: RecordingMode) -> Self {
    Self {
      item_index,
      mode,
      step: RecordingStep::Waiting,
      is_saving: false,
    }
  }

  /// Handles the press of a key other than a modifier.
  ///
  /// `modifiers` are the modifiers being held, and `check` determines
  /// whether a keybinding can be used.
  pub fn handle_key(
    &mut self,
    key: Key,
    modifiers: &[Key],
    check: impl FnOnce(&Keybinding) -> KeybindingCheck,
  ) -> RecordingOutcome {
    if self.is_saving {
      return RecordingOutcome::Continue;
    }

    if modifiers.is_empty() {
      match key {
        Key::Escape => return RecordingOutcome::Cancel,
        Key::Enter => return self.confirm(),
        Key::Delete | Key::Backspace
          if self.mode == RecordingMode::Replace =>
        {
          self.step = RecordingStep::Removing;
          return RecordingOutcome::Continue;
        }
        _ => {}
      }
    }

    let keys = modifiers.iter().copied().chain([key]).collect();

    // Never fails, since there's at least one key.
    let Ok(keybinding) = Keybinding::new(keys) else {
      return RecordingOutcome::Continue;
    };

    self.step = match check(&keybinding) {
      KeybindingCheck::Available => RecordingStep::Captured {
        keybinding,
        used_by: None,
      },
      KeybindingCheck::UsedBy(title) => RecordingStep::Captured {
        keybinding,
        used_by: Some(title),
      },
      KeybindingCheck::Invalid(reason) => RecordingStep::Rejected(reason),
    };

    RecordingOutcome::Continue
  }

  /// Confirms the current step, if there's anything to save.
  fn confirm(&mut self) -> RecordingOutcome {
    let action = match &self.step {
      RecordingStep::Captured { keybinding, .. } => match self.mode {
        RecordingMode::Replace => {
          RebindAction::Replace(keybinding.clone())
        }
        RecordingMode::Add => RebindAction::Add(keybinding.clone()),
      },
      RecordingStep::Removing => RebindAction::Remove,
      RecordingStep::Waiting | RecordingStep::Rejected(_) => {
        return RecordingOutcome::Continue;
      }
    };

    self.is_saving = true;
    RecordingOutcome::Save(action)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// Presses keys that are available as a keybinding.
  fn press(
    recording: &mut PaletteRecording,
    key: Key,
    modifiers: &[Key],
  ) -> RecordingOutcome {
    recording.handle_key(key, modifiers, |_| KeybindingCheck::Available)
  }

  #[test]
  fn saves_last_pressed_keybinding_on_enter() {
    let mut recording = PaletteRecording::new(0, RecordingMode::Replace);

    // There's nothing to save yet.
    assert_eq!(
      press(&mut recording, Key::Enter, &[]),
      RecordingOutcome::Continue
    );

    press(&mut recording, Key::R, &[Key::Win]);
    press(&mut recording, Key::T, &[Key::Win, Key::Shift]);

    let keybinding =
      Keybinding::new(vec![Key::Win, Key::Shift, Key::T]).unwrap();
    assert_eq!(
      press(&mut recording, Key::Enter, &[]),
      RecordingOutcome::Save(RebindAction::Replace(keybinding))
    );

    // Only saves once.
    assert_eq!(
      press(&mut recording, Key::Enter, &[]),
      RecordingOutcome::Continue
    );
  }

  #[test]
  fn control_keys_with_modifiers_are_recorded() {
    let mut recording = PaletteRecording::new(0, RecordingMode::Add);
    press(&mut recording, Key::Enter, &[Key::Win]);

    let keybinding = Keybinding::new(vec![Key::Win, Key::Enter]).unwrap();
    assert_eq!(
      press(&mut recording, Key::Enter, &[]),
      RecordingOutcome::Save(RebindAction::Add(keybinding))
    );
  }

  #[test]
  fn delete_removes_after_confirmation() {
    let mut recording = PaletteRecording::new(0, RecordingMode::Replace);

    assert_eq!(
      press(&mut recording, Key::Delete, &[]),
      RecordingOutcome::Continue
    );
    assert_eq!(
      press(&mut recording, Key::Enter, &[]),
      RecordingOutcome::Save(RebindAction::Remove)
    );
  }

  #[test]
  fn rejected_keybinding_is_not_saved() {
    let mut recording = PaletteRecording::new(0, RecordingMode::Replace);
    press(&mut recording, Key::R, &[Key::Win]);

    recording.handle_key(Key::R, &[], |_| {
      KeybindingCheck::Invalid("Invalid".to_string())
    });

    assert_eq!(
      recording.step,
      RecordingStep::Rejected("Invalid".to_string())
    );
    assert_eq!(
      press(&mut recording, Key::Enter, &[]),
      RecordingOutcome::Continue
    );
    assert_eq!(
      press(&mut recording, Key::Escape, &[]),
      RecordingOutcome::Cancel
    );
  }
}
