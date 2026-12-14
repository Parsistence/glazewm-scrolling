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
  Dispatcher, Key, Keybinding, PaletteClosed, PaletteFilter, PaletteItem,
  PaletteMatch, PaletteRequest, Rect,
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
struct PaletteEntry {
  title: String,
  commands: Vec<InvokeCommand>,
  bindings: Vec<Keybinding>,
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
      bindings,
    }
  }
}

/// The command palette, and what's needed to run the picked command.
#[derive(Default)]
pub struct CommandPalette {
  /// Window of the palette, if supported on this platform.
  window: Option<wm_platform::CommandPalette>,

  /// Commands of each listed item. Present while the palette is open.
  open_commands: Option<Vec<Vec<InvokeCommand>>>,

  /// Commands that were picked since the WM started, most recent first.
  recent: Vec<Vec<InvokeCommand>>,
}

impl CommandPalette {
  /// Creates the palette's window.
  ///
  /// Returns the receiver of notifications for when the palette is closed,
  /// or `None` if the palette isn't supported on this platform.
  pub fn enable(
    &mut self,
    dispatcher: &Dispatcher,
  ) -> Option<mpsc::UnboundedReceiver<PaletteClosed>> {
    match wm_platform::CommandPalette::new(dispatcher) {
      Ok((window, closed_rx)) => {
        self.window = Some(window);
        Some(closed_rx)
      }
      Err(err) => {
        tracing::warn!("Command palette is unavailable: {}", err);
        None
      }
    }
  }

  /// Whether the palette is open, and therefore has focus.
  pub fn is_open(&self) -> bool {
    self.open_commands.is_some()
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
      items: entries.iter().map(palette_item).collect(),
      filter: palette_filter(&entries),
      placeholder: "Search commands".to_string(),
      display_rect,
      scale_factor,
    })?;

    self.open_commands =
      Some(entries.into_iter().map(|entry| entry.commands).collect());

    Ok(())
  }

  /// Handles the palette having been closed by the user.
  ///
  /// Returns the commands to run, if any were picked. Focus then has to be
  /// given to another window, followed by a call to
  /// [`CommandPalette::hide`].
  pub fn handle_closed(
    &mut self,
    closed: PaletteClosed,
  ) -> Option<Vec<InvokeCommand>> {
    let mut open_commands = self.open_commands.take()?;
    let picked_item = closed.picked_item?;

    if picked_item >= open_commands.len() {
      return None;
    }

    let picked = open_commands.swap_remove(picked_item);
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

  for command in unbound_candidates(config) {
    let entry = PaletteEntry::new(vec![command], Vec::new());

    // Compare titles rather than commands, so that commands aren't listed
    // again if they're bound with other options (e.g. `toggle-floating
    // --centered`).
    if !entries.iter().any(|other| other.title == entry.title) {
      entries.push(entry);
    }
  }

  entries
}

/// Gets commands to list even if they have no keybinding.
fn unbound_candidates(config: &ParsedConfig) -> Vec<InvokeCommand> {
  let common_commands = COMMON_COMMANDS.iter().filter_map(|command| {
    command
      .parse()
      .inspect_err(|err| {
        tracing::warn!("Invalid palette command '{command}': {err}");
      })
      .ok()
  });

  let binding_modes = config.binding_modes.iter().map(|mode| {
    InvokeCommand::WmEnableBindingMode {
      name: mode.name.clone(),
    }
  });

  let focus_workspaces = config.workspaces.iter().map(|workspace| {
    InvokeCommand::Focus(InvokeFocusCommand {
      workspace: Some(workspace.name.clone()),
      ..Default::default()
    })
  });

  let move_to_workspaces = config.workspaces.iter().map(|workspace| {
    InvokeCommand::Move(InvokeMoveCommand {
      workspace: Some(workspace.name.clone()),
      ..Default::default()
    })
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

/// Gets how an entry is shown in the palette.
fn palette_item(entry: &PaletteEntry) -> PaletteItem {
  PaletteItem {
    title: entry.title.clone(),
    shortcuts: entry
      .bindings
      .iter()
      .map(|binding| binding.keys().iter().map(Key::label).collect())
      .collect(),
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
    })
    .collect::<Vec<_>>();

  Box::new(move |query| search(&targets, query))
}

/// Text of an entry that a search query is matched against.
struct SearchTarget {
  /// Normalized characters of the title.
  title: Vec<char>,

  command_names: Vec<&'static str>,
}

/// Finds the targets that match all words in the query, best match first.
/// Equally good matches keep their order.
fn search(targets: &[SearchTarget], query: &str) -> Vec<PaletteMatch> {
  let words = query
    .split_whitespace()
    .map(normalized_chars)
    .collect::<Vec<_>>();

  let mut matches = targets
    .iter()
    .enumerate()
    .filter_map(|(item_index, target)| {
      let mut total_score = 0;
      let mut highlighted = BTreeSet::new();

      for word in &words {
        let (score, positions) = match_word(target, word)?;
        total_score += score;
        highlighted.extend(positions);
      }

      let matched = PaletteMatch {
        item_index,
        highlighted_chars: highlighted.into_iter().collect(),
      };

      Some((total_score, matched))
    })
    .collect::<Vec<_>>();

  // This sort is stable.
  matches.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
  matches.into_iter().map(|(_, matched)| matched).collect()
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
  fn picked_commands_are_listed_first_next_time() {
    let config = UserConfig::mock().value;
    let entries = palette_entries(&config);
    let mut palette = CommandPalette::default();

    // Pick the third entry, then the sixth.
    for index in [2, 5] {
      palette.open_commands =
        Some(entries.iter().map(|entry| entry.commands.clone()).collect());

      let picked = palette.handle_closed(PaletteClosed {
        picked_item: Some(index),
      });
      assert_eq!(picked.as_ref(), Some(&entries[index].commands));
      assert!(!palette.is_open());
    }

    let sorted = sort_by_recency(entries.clone(), &palette.recent);
    assert_eq!(
      sorted[..3],
      [entries[5].clone(), entries[2].clone(), entries[0].clone()]
    );
  }

  #[test]
  fn dismissing_runs_nothing() {
    let mut palette = CommandPalette {
      open_commands: Some(vec![vec![InvokeCommand::Close]]),
      ..Default::default()
    };

    let picked =
      palette.handle_closed(PaletteClosed { picked_item: None });

    assert_eq!(picked, None);
    assert!(!palette.is_open());
    assert_eq!(palette.recent.len(), 0);
  }
}
