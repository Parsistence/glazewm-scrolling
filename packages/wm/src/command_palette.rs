//! Searchable list of commands and their keybindings.
//!
//! Lists the commands bound in the user config, followed by common
//! commands that aren't bound. See `wm_platform::CommandPalette` for the
//! window itself.

use std::collections::BTreeSet;

use tokio::sync::mpsc;
use wm_common::{
  InvokeCommand, InvokeFocusCommand, InvokeMoveCommand, ParsedConfig,
};
use wm_platform::{
  Dispatcher, Key, Keybinding, KeybindingCheck, KeybindingChecker,
  PaletteContent, PaletteEvent, PaletteFilter, PaletteItem, PaletteMatch,
  PaletteRequest, Rect,
};

/// Commands listed in the palette even if they have no keybinding.
///
/// Excludes commands that need a value from the user (e.g. `size`), and
/// `wm-toggle-pause`, since the palette can't be opened to unpause.
const COMMON_COMMANDS: &[&str] = &[
  "focus --direction left",
  "focus --direction right",
  "focus --direction up",
  "focus --direction down",
  "focus --column first",
  "focus --column last",
  "move --direction left",
  "move --direction right",
  "move --direction up",
  "move --direction down",
  "move --column first",
  "move --column last",
  "center-column",
  "cycle-column-width",
  "toggle-column-full-width",
  "consume-into-column --direction left",
  "consume-into-column --direction right",
  "consume-into-column --from left",
  "consume-into-column --from right",
  "expel-from-column --direction left",
  "expel-from-column --direction right",
  "expel-from-column --direction left --last",
  "expel-from-column --direction right --last",
  "toggle-layout",
  "set-layout scrolling",
  "set-layout tiling",
  "toggle-tiling-direction",
  "close",
  "toggle-floating",
  "toggle-fullscreen",
  "toggle-tiling",
  "set-minimized",
  "position --centered",
  "ignore",
  "set-title-bar-visibility shown",
  "set-title-bar-visibility hidden",
  "set-transparency --opacity-delta -10%",
  "set-transparency --opacity-delta +10%",
  "wm-cycle-focus",
  "focus --recent-workspace",
  "focus --next-active-workspace",
  "focus --prev-active-workspace",
  "focus --next-workspace",
  "focus --prev-workspace",
  "focus --workspace-in-direction left",
  "focus --workspace-in-direction right",
  "move --recent-workspace",
  "move --next-active-workspace",
  "move --prev-active-workspace",
  "move --next-workspace",
  "move --prev-workspace",
  "move --workspace-in-direction left",
  "move --workspace-in-direction right",
  "move-workspace --direction left",
  "move-workspace --direction right",
  "wm-redraw",
  "wm-reload-config",
  "wm-exit",
];

/// A command (or sequence of commands) listed in the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteEntry {
  pub title: String,
  pub commands: Vec<InvokeCommand>,

  /// The command as written in the config. Only set for a single command
  /// that has no entry in the config's keybindings yet.
  pub command_str: Option<String>,

  bindings: Vec<Keybinding>,

  /// Whether the config has an entry for the commands, or one can be
  /// added.
  is_rebindable: bool,
}

impl PaletteEntry {
  /// Creates an entry for running the given commands in sequence.
  fn new(commands: Vec<InvokeCommand>, bindings: Vec<Keybinding>) -> Self {
    let title = commands
      .iter()
      .map(InvokeCommand::title)
      .enumerate()
      .map(|(index, title)| {
        if index == 0 {
          title
        } else {
          lowercase_first(&title)
        }
      })
      .collect::<Vec<_>>()
      .join(", then ");

    Self {
      title,
      commands,
      command_str: None,
      bindings,
      is_rebindable: true,
    }
  }

  /// Creates an entry for a command without an entry in the config.
  fn unbound(command: InvokeCommand, command_str: String) -> Self {
    // Arguments with spaces can't be written in the config.
    let is_rebindable = command_str
      .parse::<InvokeCommand>()
      .is_ok_and(|parsed| parsed == command);

    Self {
      command_str: Some(command_str),
      is_rebindable,
      ..Self::new(vec![command], Vec::new())
    }
  }
}

/// The command palette, and what's needed to run the picked command.
#[derive(Default)]
pub struct CommandPalette {
  /// Window of the palette, if supported on this platform.
  window: Option<wm_platform::CommandPalette>,

  /// Entries of the listed items. Present while the palette is open.
  open_entries: Option<Vec<PaletteEntry>>,

  /// Commands that were picked since the WM started, most recent first.
  recent: Vec<Vec<InvokeCommand>>,
}

impl CommandPalette {
  /// Creates the palette's window.
  ///
  /// Returns the receiver of its notifications, or `None` if the palette
  /// isn't supported on this platform.
  pub fn enable(
    &mut self,
    dispatcher: &Dispatcher,
  ) -> Option<mpsc::UnboundedReceiver<PaletteEvent>> {
    match wm_platform::CommandPalette::new(dispatcher) {
      Ok((window, event_rx)) => {
        self.window = Some(window);
        Some(event_rx)
      }
      Err(err) => {
        tracing::warn!("Command palette is unavailable: {}", err);
        None
      }
    }
  }

  /// Whether the palette is open, and therefore has focus.
  pub fn is_open(&self) -> bool {
    self.open_entries.is_some()
  }

  /// Gets an entry of the open palette by its item index.
  pub fn open_entry(&self, item_index: usize) -> Option<&PaletteEntry> {
    self.open_entries.as_ref()?.get(item_index)
  }

  /// Opens the palette on a display. Has no effect if it's already open.
  ///
  /// `display_rect` and `scale_factor` are those of the display.
  pub fn open(
    &mut self,
    config: &ParsedConfig,
    display_rect: Rect,
    scale_factor: f32,
  ) -> anyhow::Result<()> {
    if self.is_open() {
      return Ok(());
    }

    let Some(window) = &self.window else {
      anyhow::bail!("The command palette is unavailable.");
    };

    let entries = sort_by_recency(palette_entries(config), &self.recent);

    window.show(PaletteRequest {
      content: palette_content(&entries, config),
      placeholder: "Search commands or keybindings".to_string(),
      display_rect,
      scale_factor,
    })?;

    self.open_entries = Some(entries);

    Ok(())
  }

  /// Updates the open palette after a change to keybindings, keeping the
  /// order of its items.
  ///
  /// `message` tells the user whether the change succeeded.
  pub fn update(
    &mut self,
    config: &ParsedConfig,
    message: Result<String, String>,
  ) {
    let (Some(window), Some(entries)) =
      (&self.window, &mut self.open_entries)
    else {
      return;
    };

    update_bindings(entries, config);

    if let Err(err) =
      window.update(palette_content(entries, config), message)
    {
      tracing::warn!("Failed to update command palette: {}", err);
    }
  }

  /// Handles the palette having been closed by the user. `picked_item` is
  /// the index of the item that was picked, if any.
  ///
  /// Returns the commands to run, if any were picked. Focus then has to be
  /// given to another window, followed by a call to
  /// [`CommandPalette::hide`].
  pub fn handle_closed(
    &mut self,
    picked_item: Option<usize>,
  ) -> Option<Vec<InvokeCommand>> {
    let entries = self.open_entries.take()?;
    let picked = entries.into_iter().nth(picked_item?)?.commands;
    self.recent.retain(|commands| *commands != picked);
    self.recent.insert(0, picked.clone());

    Some(picked)
  }

  /// Hides the palette after a command was picked.
  pub fn hide(&self) {
    if let Some(window) = &self.window {
      if let Err(err) = window.hide() {
        tracing::warn!("Failed to hide command palette: {}", err);
      }
    }
  }
}

/// Gets all entries to list: first those with keybindings (in the order of
/// the user config), then the ones without.
fn palette_entries(config: &ParsedConfig) -> Vec<PaletteEntry> {
  let mut entries: Vec<PaletteEntry> = Vec::new();

  for keybinding in &config.keybindings {
    let commands = &keybinding.commands;

    // Opening the palette from within the palette has no use.
    if commands.is_empty()
      || commands.contains(&InvokeCommand::WmOpenCommandPalette)
    {
      continue;
    }

    match entries.iter_mut().find(|entry| entry.commands == *commands) {
      Some(entry) => entry.bindings.extend(keybinding.bindings.clone()),
      None => entries.push(PaletteEntry::new(
        commands.clone(),
        keybinding.bindings.clone(),
      )),
    }
  }

  for entry in unbound_candidates(config) {
    // Compare titles rather than commands, so that commands aren't listed
    // again if they're bound with other options (e.g. `toggle-floating
    // --centered`).
    if !entries.iter().any(|other| other.title == entry.title) {
      entries.push(entry);
    }
  }

  entries
}

/// Updates the bindings of entries to match the config, keeping their
/// order.
fn update_bindings(entries: &mut [PaletteEntry], config: &ParsedConfig) {
  let mut updated = palette_entries(config);

  for entry in entries {
    let updated_index = updated
      .iter()
      .position(|other| other.commands == entry.commands);

    match updated_index {
      Some(index) => *entry = updated.swap_remove(index),
      None => entry.bindings.clear(),
    }
  }
}

/// Gets commands to list even if they have no keybinding.
fn unbound_candidates(config: &ParsedConfig) -> Vec<PaletteEntry> {
  let common_commands = COMMON_COMMANDS.iter().filter_map(|command_str| {
    command_str
      .parse()
      .inspect_err(|err| {
        tracing::warn!("Invalid palette command '{command_str}': {err}");
      })
      .ok()
      .map(|command| {
        PaletteEntry::unbound(command, (*command_str).to_string())
      })
  });

  let binding_modes = config.binding_modes.iter().map(|mode| {
    PaletteEntry::unbound(
      InvokeCommand::WmEnableBindingMode {
        name: mode.name.clone(),
      },
      format!("wm-enable-binding-mode --name {}", mode.name),
    )
  });

  let focus_workspaces = config.workspaces.iter().map(|workspace| {
    PaletteEntry::unbound(
      InvokeCommand::Focus(InvokeFocusCommand {
        workspace: Some(workspace.name.clone()),
        ..Default::default()
      }),
      format!("focus --workspace {}", workspace.name),
    )
  });

  let move_to_workspaces = config.workspaces.iter().map(|workspace| {
    PaletteEntry::unbound(
      InvokeCommand::Move(InvokeMoveCommand {
        workspace: Some(workspace.name.clone()),
        ..Default::default()
      }),
      format!("move --workspace {}", workspace.name),
    )
  });

  common_commands
    .chain(binding_modes)
    .chain(focus_workspaces)
    .chain(move_to_workspaces)
    .collect()
}

/// Moves recently picked entries to the front, most recent first.
fn sort_by_recency(
  mut entries: Vec<PaletteEntry>,
  recent: &[Vec<InvokeCommand>],
) -> Vec<PaletteEntry> {
  entries.sort_by_key(|entry| {
    recent
      .iter()
      .position(|commands| *commands == entry.commands)
      .unwrap_or(recent.len())
  });

  entries
}

/// Gets what to show in the palette for the given entries.
fn palette_content(
  entries: &[PaletteEntry],
  config: &ParsedConfig,
) -> PaletteContent {
  PaletteContent {
    items: entries.iter().map(palette_item).collect(),
    filter: palette_filter(entries),
    check_keybinding: keybinding_checker(entries, config),
  }
}

/// Gets the labels of a keybinding's keys, as shown to the user.
pub fn keybinding_label(keybinding: &Keybinding) -> Vec<String> {
  keybinding.keys().iter().map(Key::label).collect()
}

/// Creates a function for checking whether a keybinding can be assigned to
/// one of the given entries.
fn keybinding_checker(
  entries: &[PaletteEntry],
  config: &ParsedConfig,
) -> KeybindingChecker {
  let entries = entries.to_vec();

  // Not listed in the palette, and thus not possible to get back from
  // there.
  let palette_bindings = config
    .keybindings
    .iter()
    .filter(|entry| {
      entry
        .commands
        .contains(&InvokeCommand::WmOpenCommandPalette)
    })
    .flat_map(|entry| entry.bindings.clone())
    .collect::<Vec<_>>();

  Box::new(move |item_index, keybinding| {
    if let Some(reason) = invalid_reason(keybinding) {
      return KeybindingCheck::Invalid(reason.to_string());
    }

    let is_used_in = |bindings: &[Keybinding]| {
      bindings.iter().any(|other| other.is_equivalent(keybinding))
    };

    if is_used_in(&palette_bindings) {
      return KeybindingCheck::Invalid(
        "These keys open the command palette. Press other keys."
          .to_string(),
      );
    }

    entries
      .iter()
      .enumerate()
      .find(|(index, entry)| {
        *index != item_index && is_used_in(&entry.bindings)
      })
      .map_or(KeybindingCheck::Available, |(_, entry)| {
        KeybindingCheck::UsedBy(entry.title.clone())
      })
  })
}

/// Gets why a keybinding can't be used for any command, or `None` if it
/// can.
fn invalid_reason(keybinding: &Keybinding) -> Option<&'static str> {
  let key = keybinding.trigger_key();
  let has_modifier = |modifier: Key| {
    keybinding
      .keys()
      .iter()
      .any(|key| key.modifier() == Some(modifier))
  };

  let is_reserved = match key {
    Key::L => has_modifier(Key::Win),
    Key::Delete => has_modifier(Key::Ctrl) && has_modifier(Key::Alt),
    _ => false,
  };

  if is_reserved {
    return Some("These keys are reserved by Windows. Press other keys.");
  }

  // Keys that aren't used for typing work without modifiers.
  if has_modifier(Key::Win)
    || has_modifier(Key::Ctrl)
    || has_modifier(Key::Alt)
  {
    return None;
  }

  match key {
    Key::F2 => Some("The command palette uses F2. Press other keys."),
    Key::F1
    | Key::F3
    | Key::F4
    | Key::F5
    | Key::F6
    | Key::F7
    | Key::F8
    | Key::F9
    | Key::F10
    | Key::F11
    | Key::F12
    | Key::F13
    | Key::F14
    | Key::F15
    | Key::F16
    | Key::F17
    | Key::F18
    | Key::F19
    | Key::F20
    | Key::F21
    | Key::F22
    | Key::F23
    | Key::F24
    | Key::VolumeUp
    | Key::VolumeDown
    | Key::VolumeMute
    | Key::MediaNextTrack
    | Key::MediaPrevTrack
    | Key::MediaStop
    | Key::MediaPlayPause
    | Key::PrintScreen => None,
    _ => Some("Include Win, Ctrl or Alt, so that you can still type."),
  }
}

/// Gets how an entry is shown in the palette.
fn palette_item(entry: &PaletteEntry) -> PaletteItem {
  PaletteItem {
    title: entry.title.clone(),
    shortcuts: entry.bindings.iter().map(keybinding_label).collect(),
    is_rebindable: entry.is_rebindable,
  }
}

/// Creates a filter for searching the given entries.
fn palette_filter(entries: &[PaletteEntry]) -> PaletteFilter {
  let targets = entries
    .iter()
    .map(|entry| SearchTarget {
      title: normalized_chars(&entry.title),
      command_names: entry
        .commands
        .iter()
        .map(InvokeCommand::name)
        .collect(),
      bindings: entry
        .bindings
        .iter()
        .map(|binding| {
          binding.keys().iter().copied().map(key_names).collect()
        })
        .collect(),
    })
    .collect::<Vec<_>>();

  Box::new(move |query| search(&targets, query))
}

/// Text of an entry that a search query is matched against.
struct SearchTarget {
  /// Normalized characters of the title.
  title: Vec<char>,

  command_names: Vec<&'static str>,

  /// Names of each key of each keybinding (see [`key_names`]).
  bindings: Vec<Vec<Vec<String>>>,
}

/// Score of a keybinding that consists of exactly the searched keys.
/// Higher than any score for matching text.
const EXACT_BINDING_SCORE: u32 = u32::MAX;

/// Score of a keybinding that has other keys besides the searched ones.
/// Lower than any score for matching text, since key names are also words
/// to search for (e.g. "left", or "win" while typing "window").
const PARTIAL_BINDING_SCORE: u32 = 0;

/// Finds the targets whose text or keybindings match the query, best match
/// first. Equally good matches keep their order.
fn search(targets: &[SearchTarget], query: &str) -> Vec<PaletteMatch> {
  let words = query
    .split_whitespace()
    .map(normalized_chars)
    .collect::<Vec<_>>();
  let key_query = KeyQuery::new(query);

  let mut matches = targets
    .iter()
    .enumerate()
    .filter_map(|(item_index, target)| {
      let text_match = match_text(target, &words);
      let binding_match = key_query.match_bindings(&target.bindings);

      let score = text_match
        .as_ref()
        .map(|(score, _)| *score)
        .max(binding_match.as_ref().map(|(score, _)| *score))?;

      let matched = PaletteMatch {
        item_index,
        highlighted_chars: text_match.unwrap_or_default().1,
        highlighted_shortcuts: binding_match.unwrap_or_default().1,
      };

      Some((score, matched))
    })
    .collect::<Vec<_>>();

  // This sort is stable.
  matches.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
  matches.into_iter().map(|(_, matched)| matched).collect()
}

/// Matches all words of the search query against a target's title and
/// command names.
///
/// Returns the total score and the indices of the matched title
/// characters, or `None` if any of the words don't match.
fn match_text(
  target: &SearchTarget,
  words: &[Vec<char>],
) -> Option<(u32, Vec<usize>)> {
  let mut total_score = 0;
  let mut highlighted = BTreeSet::new();

  for word in words {
    let (score, positions) = match_word(target, word)?;
    total_score += score;
    highlighted.extend(positions);
  }

  Some((total_score, highlighted.into_iter().collect()))
}

/// A search query interpreted as the keys of a keybinding, separated by
/// `+` or spaces (e.g. `win+r` or `win r`).
struct KeyQuery {
  /// Normalized names of the searched keys.
  keys: Vec<String>,

  /// Whether the last key may be incomplete (e.g. `win+pag`). Only the
  /// case when using `+`, since it's otherwise likely to be a regular
  /// word.
  allows_prefix: bool,
}

impl KeyQuery {
  /// Parses the search query.
  fn new(query: &str) -> Self {
    let query = query.trim();
    let has_separator = query.contains('+');

    let mut keys = if has_separator {
      query.split('+').map(normalized_key_name).collect()
    } else {
      query
        .split_whitespace()
        .map(normalized_key_name)
        .collect::<Vec<_>>()
    };
    keys.retain(|key| !key.is_empty());

    // The last `+` is the key itself in e.g. `win++`.
    let is_plus_key = query
      .strip_suffix('+')
      .is_some_and(|rest| rest.trim_end().ends_with('+'));

    if is_plus_key {
      keys.push("plus".to_string());
    }

    Self {
      keys,
      allows_prefix: has_separator,
    }
  }

  /// Finds the keybindings that contain all searched keys, in any order.
  ///
  /// Returns the score of the best one and the indices of all of them, or
  /// `None` if there are none.
  fn match_bindings(
    &self,
    bindings: &[Vec<Vec<String>>],
  ) -> Option<(u32, Vec<usize>)> {
    let matches = bindings
      .iter()
      .enumerate()
      .filter_map(|(index, binding)| {
        Some((self.match_binding(binding)?, index))
      })
      .collect::<Vec<_>>();

    let best_score = matches.iter().map(|(score, _)| *score).max()?;
    let indices = matches
      .into_iter()
      .filter(|(score, _)| *score == best_score)
      .map(|(_, index)| index)
      .collect();

    Some((best_score, indices))
  }

  /// Gets the score of a keybinding, or `None` if it doesn't contain all
  /// searched keys.
  fn match_binding(&self, binding: &[Vec<String>]) -> Option<u32> {
    let (last_key, other_keys) = self.keys.split_last()?;

    let has_key =
      |key: &String| binding.iter().any(|names| names.contains(key));
    let has_prefix = || {
      binding
        .iter()
        .flatten()
        .any(|name| name.starts_with(last_key.as_str()))
    };

    if !other_keys.iter().all(has_key) {
      return None;
    }

    if has_key(last_key) {
      Some(if binding.len() == self.keys.len() {
        EXACT_BINDING_SCORE
      } else {
        PARTIAL_BINDING_SCORE
      })
    } else {
      (self.allows_prefix && has_prefix()).then_some(PARTIAL_BINDING_SCORE)
    }
  }
}

/// Gets the normalized names that a key can be searched by: its names in
/// the user config, its label in the palette, and common alternatives.
fn key_names(key: Key) -> Vec<String> {
  let alternatives: &[&str] = match key {
    Key::Win => &["windows", "super"],
    Key::OemPlus => &["plus"],
    Key::OemMinus => &["minus"],
    _ => &[],
  };

  key
    .all_aliases()
    .unwrap_or_default()
    .iter()
    .chain(alternatives)
    .map(|name| normalized_key_name(name))
    .chain([normalized_key_name(&key.label())])
    .collect()
}

/// Normalizes the name of a key, so that e.g. `Page Down`, `page_down` and
/// `pagedown` are the same.
fn normalized_key_name(name: &str) -> String {
  name
    .chars()
    .filter(|character| !character.is_whitespace() && *character != '_')
    .flat_map(char::to_lowercase)
    .collect()
}

/// Matches a word of the search query against a target.
///
/// Returns the score of the best way to match it and the indices of the
/// matched title characters, or `None` if it doesn't match.
fn match_word(
  target: &SearchTarget,
  word: &[char],
) -> Option<(u32, Vec<usize>)> {
  let title = &target.title;
  let is_word_start = |index: usize| {
    title[index].is_alphanumeric()
      && (index == 0 || !title[index - 1].is_alphanumeric())
  };

  // Part of the title, preferably an entire word or the start of one.
  let best_occurrence = title
    .windows(word.len())
    .enumerate()
    .filter(|(_, window)| *window == word)
    .map(|(start, _)| {
      let end = start + word.len();
      let is_word_end =
        title.get(end).is_none_or(|next| !next.is_alphanumeric());

      let score = match (is_word_start(start), is_word_end) {
        (true, true) => 5,
        (true, false) => 4,
        (false, _) => 2,
      };

      // Prefer titles that start with the word.
      (score + u32::from(start == 0), start)
    })
    .max_by_key(|(score, start)| (*score, std::cmp::Reverse(*start)));

  if let Some((score, start)) = best_occurrence {
    return Some((score, (start..start + word.len()).collect()));
  }

  // Initials of consecutive words in the title (e.g. "fl" for "Focus
  // left").
  let initials = (0..title.len())
    .filter(|index| is_word_start(*index))
    .collect::<Vec<_>>();

  let matched_initials = initials.windows(word.len()).find(|window| {
    window
      .iter()
      .zip(word)
      .all(|(index, character)| title[*index] == *character)
  });

  if let Some(matched_initials) = matched_initials {
    return Some((1, matched_initials.to_vec()));
  }

  // Name of the command in the config, so that e.g. "consume" can be found
  // too. There's nothing to highlight, since it isn't shown.
  let word = word.iter().collect::<String>();
  target
    .command_names
    .iter()
    .any(|name| name.contains(&word))
    .then(|| (1, Vec::new()))
}

/// Gets the characters of a string for case-insensitive matching.
///
/// Returns exactly one character for each character of the string, so that
/// indices are the same for both.
fn normalized_chars(text: &str) -> Vec<char> {
  text
    .chars()
    .map(|character| character.to_lowercase().next().unwrap_or(character))
    .collect()
}

/// Converts the first character of a string to lowercase.
fn lowercase_first(text: &str) -> String {
  let mut chars = text.chars();

  chars.next().map_or_else(String::new, |first| {
    first.to_lowercase().chain(chars).collect()
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::user_config::UserConfig;

  /// Parses a config with the given keybindings.
  fn config(yaml: &str) -> ParsedConfig {
    serde_yaml::from_str(yaml).expect("Config should be valid.")
  }

  /// Gets the titles of the entries matching a query, best match first.
  fn search_titles(entries: &[PaletteEntry], query: &str) -> Vec<String> {
    palette_filter(entries)(query)
      .into_iter()
      .map(|matched| entries[matched.item_index].title.clone())
      .collect()
  }

  #[test]
  fn common_commands_are_valid() {
    for command in COMMON_COMMANDS {
      assert!(command.parse::<InvokeCommand>().is_ok(), "{command}");
    }
  }

  #[test]
  fn lists_bound_commands_once_with_all_bindings() {
    let entries = palette_entries(&config(
      r"
keybindings:
  - commands: ['close']
    bindings: ['alt+q']
  - commands: ['toggle-floating --centered']
    bindings: ['alt+f']
  - commands: ['close']
    bindings: ['alt+w', 'alt+x']
",
    ));

    assert_eq!(entries[0].title, "Close window");
    assert_eq!(entries[0].bindings.len(), 3);
    assert_eq!(entries[1].title, "Toggle floating window");

    for title in ["Close window", "Toggle floating window"] {
      let count =
        entries.iter().filter(|entry| entry.title == title).count();
      assert_eq!(count, 1, "{title}");
    }
  }

  #[test]
  fn lists_unbound_workspaces_and_binding_modes() {
    let entries = palette_entries(&config(
      "workspaces:\n  - name: 'my web'\nbinding_modes:\n  - name: 'resize'",
    ));

    for title in [
      "Focus workspace my web",
      "Move window to workspace my web",
      "Enable binding mode resize",
    ] {
      let entry = entries.iter().find(|entry| entry.title == title);
      assert!(entry.is_some_and(|entry| entry.bindings.is_empty()));
    }
  }

  #[test]
  fn sample_config_entries_have_unique_titles() {
    let entries = palette_entries(&UserConfig::mock().value);

    for (index, entry) in entries.iter().enumerate() {
      assert!(
        !entries[..index]
          .iter()
          .any(|other| other.title == entry.title),
        "Duplicate title: {}",
        entry.title
      );
    }

    assert!(!entries.iter().any(|entry| entry
      .commands
      .contains(&InvokeCommand::WmOpenCommandPalette)));
  }

  #[test]
  fn title_describes_command_sequence() {
    let entries = palette_entries(&config(
      r"
keybindings:
  - commands: ['move --workspace 1', 'focus --workspace 1']
    bindings: ['alt+shift+1']
",
    ));

    assert_eq!(
      entries[0].title,
      "Move window to workspace 1, then focus workspace 1"
    );
  }

  #[test]
  fn search_ranks_better_matches_first() {
    let entries = palette_entries(&UserConfig::mock().value);

    for (query, expected) in [
      ("focus left", "Focus left"),
      ("LEFT foc", "Focus left"),
      ("focus workspace 1", "Focus workspace 1"),
      ("close", "Close window"),
      ("reload", "Reload config"),
      ("ccw", "Cycle column width"),
      // Only part of the command name.
      ("consume", "Stack window into column to the left"),
    ] {
      assert_eq!(
        search_titles(&entries, query).first().map(String::as_str),
        Some(expected),
        "{query}"
      );
    }

    assert_eq!(search_titles(&entries, "focus xyz").len(), 0);
    assert_eq!(search_titles(&entries, " ").len(), entries.len());
  }

  #[test]
  fn search_highlights_matched_characters() {
    let targets = [SearchTarget {
      title: normalized_chars("Focus left"),
      command_names: vec!["focus"],
      bindings: Vec::new(),
    }];

    let highlighted = |query: &str| {
      search(&targets, query)
        .into_iter()
        .next()
        .map(|matched| matched.highlighted_chars)
    };

    assert_eq!(highlighted("le fo"), Some(vec![0, 1, 6, 7]));
    assert_eq!(highlighted("fl"), Some(vec![0, 6]));
    assert_eq!(highlighted(""), Some(vec![]));
  }

  #[test]
  fn search_finds_commands_by_keybinding() {
    let entries = palette_entries(&config(
      r"
keybindings:
  - commands: ['toggle-fullscreen']
    bindings: ['win+shift+r']
  - commands: ['cycle-column-width']
    bindings: ['win+r']
  - commands: ['resize --width +2%']
    bindings: ['win+oem_plus']
  - commands: ['focus --next-active-workspace']
    bindings: ['alt+n', 'win+page_down']
",
    ));

    // The exact keybinding comes first, also if other commands' titles
    // match (here, 'r' and 'win' as in 'Resize window').
    for query in ["win+r", "WIN + R", "win r", "r+win", "windows r"] {
      assert_eq!(
        search_titles(&entries, query)[0],
        "Cycle column width",
        "{query}"
      );
    }

    // Incomplete keybindings, and ones with additional modifiers.
    assert_eq!(
      search_titles(&entries, "win+r"),
      ["Cycle column width", "Toggle fullscreen window"]
    );
    assert_eq!(search_titles(&entries, "win+").len(), 4);

    for query in ["win+pag", "win+page down", "win+page_down"] {
      assert_eq!(
        search_titles(&entries, query),
        ["Focus next active workspace"],
        "{query}"
      );
    }

    for query in ["win++", "win + +", "win+plus"] {
      assert_eq!(
        search_titles(&entries, query),
        ["Resize window: increase width by 2%"],
        "{query}"
      );
    }

    assert_eq!(search_titles(&entries, "win+q").len(), 0);
  }

  #[test]
  fn search_highlights_matched_keybinding() {
    let entries = palette_entries(&config(
      r"
keybindings:
  - commands: ['close']
    bindings: ['alt+q', 'win+w']
",
    ));

    let matches = palette_filter(&entries)("win+w");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].highlighted_shortcuts, [1]);
    assert_eq!(matches[0].highlighted_chars.len(), 0);
  }

  #[test]
  fn key_names_rank_below_matching_titles() {
    let entries = palette_entries(&config(
      r"
keybindings:
  - commands: ['wm-redraw']
    bindings: ['win+left']
  - commands: ['focus --direction left']
    bindings: ['alt+h']
",
    ));

    let titles = search_titles(&entries, "left");
    let position = |title: &str| titles.iter().position(|t| t == title);
    assert!(position("Focus left") < position("Redraw all windows"));
  }

  #[test]
  fn picked_commands_are_listed_first_next_time() {
    let config = UserConfig::mock().value;
    let entries = palette_entries(&config);
    let mut palette = CommandPalette::default();

    // Pick the third entry, then the sixth.
    for index in [2, 5] {
      palette.open_entries = Some(entries.clone());

      let picked = palette.handle_closed(Some(index));
      assert_eq!(picked.as_ref(), Some(&entries[index].commands));
      assert!(!palette.is_open());
    }

    let sorted = sort_by_recency(entries.clone(), &palette.recent);
    assert_eq!(
      sorted[..3],
      [entries[5].clone(), entries[2].clone(), entries[0].clone()]
    );
  }

  /// Creates a keybinding from its keys.
  fn keybinding(keys: &[Key]) -> Keybinding {
    Keybinding::new(keys.to_vec()).expect("Keybinding should be valid.")
  }

  #[test]
  fn checks_whether_keybinding_can_be_used() {
    let config = config(
      r"
keybindings:
  - commands: ['close']
    bindings: ['win+shift+q']
  - commands: ['wm-redraw']
    bindings: ['win+w']
  - commands: ['wm-open-command-palette']
    bindings: ['win+p']
",
    );
    let check = keybinding_checker(&palette_entries(&config), &config);

    for (keys, expected) in [
      (&[Key::Win, Key::X][..], KeybindingCheck::Available),
      (&[Key::F5], KeybindingCheck::Available),
      // Already assigned to the same command.
      (&[Key::Win, Key::W], KeybindingCheck::Available),
      (
        &[Key::Shift, Key::Win, Key::Q],
        KeybindingCheck::UsedBy("Close window".to_string()),
      ),
    ] {
      assert_eq!(check(1, &keybinding(keys)), expected, "{keys:?}");
    }

    for keys in [
      &[Key::Win, Key::P][..],
      &[Key::Win, Key::L],
      &[Key::Ctrl, Key::Alt, Key::Delete],
      &[Key::R],
      &[Key::Shift, Key::R],
      &[Key::F2],
    ] {
      assert!(
        matches!(check(1, &keybinding(keys)), KeybindingCheck::Invalid(_)),
        "{keys:?}"
      );
    }
  }

  #[test]
  fn updating_bindings_keeps_order() {
    let before = config(
      r"
keybindings:
  - commands: ['close']
    bindings: ['win+q']
  - commands: ['wm-redraw']
    bindings: ['win+w']
",
    );
    let after = config(
      r"
keybindings:
  - commands: ['close']
    bindings: []
  - commands: ['wm-redraw']
    bindings: ['win+w']
  - commands: ['toggle-tiling']
    bindings: ['win+q']
",
    );

    let mut entries = palette_entries(&before);
    let titles = |entries: &[PaletteEntry]| {
      entries
        .iter()
        .map(|entry| entry.title.clone())
        .collect::<Vec<_>>()
    };
    let titles_before = titles(&entries);
    update_bindings(&mut entries, &after);

    assert_eq!(titles(&entries), titles_before);
    assert_eq!(entries[0].bindings, []);

    let toggle_tiling = entries
      .iter()
      .find(|entry| entry.commands == [InvokeCommand::ToggleTiling]);
    assert_eq!(
      toggle_tiling.map(|entry| entry.bindings.clone()),
      Some(vec![keybinding(&[Key::Win, Key::Q])])
    );
  }

  #[test]
  fn command_with_spaces_in_argument_is_not_rebindable() {
    let entries = palette_entries(&config(
      "workspaces:\n  - name: 'my web'\n  - name: 'web'",
    ));
    let is_rebindable = |title: &str| {
      entries
        .iter()
        .find(|entry| entry.title == title)
        .map(|entry| entry.is_rebindable)
    };

    assert_eq!(is_rebindable("Focus workspace web"), Some(true));
    assert_eq!(is_rebindable("Focus workspace my web"), Some(false));
  }

  #[test]
  fn dismissing_runs_nothing() {
    let mut palette = CommandPalette {
      open_entries: Some(vec![PaletteEntry::new(
        vec![InvokeCommand::Close],
        Vec::new(),
      )]),
      ..Default::default()
    };

    let picked = palette.handle_closed(None);

    assert_eq!(picked, None);
    assert!(!palette.is_open());
    assert_eq!(palette.recent.len(), 0);
  }
}
