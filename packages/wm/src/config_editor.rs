//! Changes keybindings within the text of the user config.
//!
//! Only the affected lists of bindings are replaced, so that comments and
//! formatting are preserved (which isn't possible by serializing the
//! parsed config).

use std::ops::Range;

use anyhow::{bail, ensure, Context};
use saphyr_parser::{Event, Parser, Span};
use wm_common::{InvokeCommand, ParsedConfig};
use wm_platform::{Keybinding, RebindAction};

/// A change to the keybindings of a command (or sequence of commands).
pub struct KeybindingEdit<'a> {
  pub commands: &'a [InvokeCommand],

  /// The command as written in the config (e.g. `focus --direction
  /// left`). Used if the config has no entry for the command yet.
  pub command_str: Option<&'a str>,

  pub action: &'a RebindAction,
}

/// Applies a change to the text of the user config.
///
/// The new keybinding is removed from any other commands that have it.
///
/// Returns the new text, which is guaranteed to parse to the same config
/// apart from the change.
pub fn edit_keybindings(
  config_str: &str,
  edit: &KeybindingEdit,
) -> anyhow::Result<String> {
  let config: ParsedConfig = serde_yaml::from_str(config_str)?;
  let document = Document::parse(config_str)?;

  let new_keybinding = match edit.action {
    RebindAction::Replace(keybinding) | RebindAction::Add(keybinding) => {
      Some(keybinding)
    }
    RebindAction::Remove => None,
  };
  let removes_existing = !matches!(edit.action, RebindAction::Add(_));

  // The same commands can have multiple entries. The new keybinding is
  // then added to the first one.
  let target_index = config
    .keybindings
    .iter()
    .position(|entry| entry.commands == edit.commands);

  let mut expected = config.clone();
  let mut replacements: Vec<(Range<usize>, String)> = Vec::new();

  for (index, entry) in expected.keybindings.iter_mut().enumerate() {
    let is_target = entry.commands == edit.commands;

    let kept_indices = (0..entry.bindings.len())
      .filter(|binding_index| {
        let is_removed = is_target && removes_existing;
        let is_reassigned = new_keybinding.is_some_and(|keybinding| {
          keybinding.is_equivalent(&entry.bindings[*binding_index])
        });

        !is_removed && !is_reassigned
      })
      .collect::<Vec<_>>();

    let added_keybinding =
      new_keybinding.filter(|_| target_index == Some(index));

    if kept_indices.len() == entry.bindings.len()
      && added_keybinding.is_none()
    {
      continue;
    }

    replacements.push(document.replace_bindings(
      index,
      &kept_indices,
      added_keybinding,
    )?);

    entry.bindings = kept_indices
      .into_iter()
      .map(|binding_index| entry.bindings[binding_index].clone())
      .chain(added_keybinding.cloned())
      .collect();
  }

  if let (None, Some(keybinding)) = (target_index, new_keybinding) {
    let command_str = edit
      .command_str
      .context("This command can't be written in the config.")?;

    replacements.push(document.append_entry(command_str, keybinding)?);
    expected.keybindings.push(wm_common::KeybindingConfig {
      commands: edit.commands.to_vec(),
      bindings: vec![keybinding.clone()],
    });
  }

  // Apply from back to front, so that positions stay valid.
  let mut edited = config_str.to_string();
  replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
  for (range, replacement) in replacements {
    edited.replace_range(range, &replacement);
  }

  ensure!(
    is_same_config(&edited, &expected)?,
    "The config's formatting isn't supported. Change it by hand instead."
  );

  Ok(edited)
}

/// Whether the text of a config parses to the given config.
fn is_same_config(
  config_str: &str,
  expected: &ParsedConfig,
) -> anyhow::Result<bool> {
  let Ok(parsed) = serde_yaml::from_str::<ParsedConfig>(config_str) else {
    return Ok(false);
  };

  Ok(serde_json::to_value(&parsed)? == serde_json::to_value(expected)?)
}

/// A YAML node and its position in the text, as a range of bytes.
struct Node {
  range: Range<usize>,
  kind: NodeKind,
}

enum NodeKind {
  Scalar(String),
  Sequence(Vec<Node>),
  Mapping(Vec<(Node, Node)>),
  Alias,
}

impl Node {
  /// Gets the key and value of an entry, if the node is a mapping.
  fn entry(&self, name: &str) -> Option<(&Node, &Node)> {
    let NodeKind::Mapping(entries) = &self.kind else {
      return None;
    };

    entries
      .iter()
      .find(
        |(key, _)| matches!(&key.kind, NodeKind::Scalar(text) if text == name),
      )
      .map(|(key, value)| (key, value))
  }
}

/// Text of the user config, and the positions of the nodes within it.
struct Document<'a> {
  text: &'a str,
  root: Option<Node>,
}

impl<'a> Document<'a> {
  /// Parses the text of the user config.
  fn parse(text: &'a str) -> anyhow::Result<Self> {
    let mut reader = NodeReader {
      text,
      byte_offsets: text
        .char_indices()
        .map(|(offset, _)| offset)
        .chain([text.len()])
        .collect(),
      parser: Parser::new_from_str(text),
    };

    Ok(Self {
      text,
      root: reader.read_root()?,
    })
  }

  /// Line break used in the text.
  fn line_break(&self) -> &'static str {
    if self.text.contains("\r\n") {
      "\r\n"
    } else {
      "\n"
    }
  }

  /// Whether a collection uses the flow style (e.g. `[a, b]`) rather than
  /// being written on separate lines.
  fn is_flow(&self, node: &Node) -> bool {
    self.text[node.range.clone()].starts_with(['[', '{'])
  }

  /// Indentation of a node that starts on the given position, as spaces.
  fn indentation(&self, position: usize) -> String {
    let line_start = self.text[..position]
      .rfind('\n')
      .map_or(0, |line_break| line_break + 1);

    " ".repeat(self.text[line_start..position].chars().count())
  }

  /// Replaces the bindings of an entry in `keybindings`.
  ///
  /// `kept_indices` are the indices of existing bindings to keep.
  ///
  /// Returns the range to replace and the text to replace it with.
  fn replace_bindings(
    &self,
    entry_index: usize,
    kept_indices: &[usize],
    added_keybinding: Option<&Keybinding>,
  ) -> anyhow::Result<(Range<usize>, String)> {
    let (key, value) = self
      .root
      .as_ref()
      .and_then(|root| root.entry("keybindings"))
      .and_then(|(_, keybindings)| match &keybindings.kind {
        NodeKind::Sequence(entries) => entries.get(entry_index),
        _ => None,
      })
      .and_then(|entry| entry.entry("bindings"))
      .context("The command has no `bindings` in the config.")?;

    let NodeKind::Sequence(bindings) = &value.kind else {
      bail!("The command's `bindings` in the config aren't a list.");
    };

    // Keep existing bindings exactly as they were written.
    let mut new_bindings = kept_indices
      .iter()
      .map(|index| {
        bindings
          .get(*index)
          .map(|binding| self.text[binding.range.clone()].to_string())
          .context("Unexpected number of `bindings` in the config.")
      })
      .collect::<anyhow::Result<Vec<_>>>()?;
    new_bindings.extend(added_keybinding.map(format_keybinding));

    if self.is_flow(value) {
      return Ok((
        value.range.clone(),
        format!("[{}]", new_bindings.join(", ")),
      ));
    }

    // An empty list can only be written in the flow style, which has to
    // follow the key.
    if new_bindings.is_empty() {
      return Ok((key.range.end..value.range.end, ": []".to_string()));
    }

    let separator = format!(
      "{}{}",
      self.line_break(),
      self.indentation(value.range.start)
    );
    let lines = new_bindings
      .iter()
      .map(|binding| format!("- {binding}"))
      .collect::<Vec<_>>();

    Ok((value.range.clone(), lines.join(&separator)))
  }

  /// Adds an entry to the end of `keybindings`.
  ///
  /// Returns the range to replace and the text to replace it with.
  fn append_entry(
    &self,
    command_str: &str,
    keybinding: &Keybinding,
  ) -> anyhow::Result<(Range<usize>, String)> {
    let line_break = self.line_break();
    let format_entry = |indentation: &str| {
      format!(
        "{indentation}- commands: [{}]{line_break}\
         {indentation}  bindings: [{}]",
        quote(command_str),
        format_keybinding(keybinding),
      )
    };

    let keybindings = self
      .root
      .as_ref()
      .and_then(|root| root.entry("keybindings"))
      .map(|(_, keybindings)| keybindings);

    let Some(keybindings) = keybindings else {
      let end = self.text.len();
      let separator = if self.text.is_empty() || self.text.ends_with('\n')
      {
        ""
      } else {
        line_break
      };

      return Ok((
        end..end,
        format!(
          "{separator}{line_break}keybindings:{line_break}{}{line_break}",
          format_entry("  ")
        ),
      ));
    };

    let is_block_sequence = matches!(&keybindings.kind, NodeKind::Sequence(entries) if !entries.is_empty())
      && !self.is_flow(keybindings);

    ensure!(
      is_block_sequence,
      "The config's `keybindings` aren't a list of separate lines."
    );

    // Insert after the last line of the last entry, which may end with a
    // comment.
    let end = keybindings.range.end;
    let line_end = self.text[end..]
      .find(['\r', '\n'])
      .map_or(self.text.len(), |offset| end + offset);

    Ok((
      line_end..line_end,
      format!(
        "{line_break}{line_break}{}",
        format_entry(&self.indentation(keybindings.range.start))
      ),
    ))
  }
}

/// Reads a tree of nodes from the events of a YAML parser.
struct NodeReader<'a> {
  text: &'a str,

  /// Offset in bytes of each character, followed by the length of the
  /// text. The parser's positions are in characters.
  byte_offsets: Vec<usize>,

  parser: Parser<'a, saphyr_parser::StrInput<'a>>,
}

impl<'a> NodeReader<'a> {
  /// Gets the next event and its position in bytes.
  fn next(&mut self) -> anyhow::Result<(Event<'a>, Range<usize>)> {
    let (event, span): (Event, Span) =
      self.parser.next().context("Unexpected end of config.")??;

    let byte_offset = |index: usize| {
      self
        .byte_offsets
        .get(index)
        .copied()
        .unwrap_or(self.text.len())
    };

    let start = byte_offset(span.start.index());
    let end = byte_offset(span.end.index()).max(start);

    Ok((event, start..end))
  }

  /// Reads the root node of the first document, or `None` if it's empty.
  fn read_root(&mut self) -> anyhow::Result<Option<Node>> {
    loop {
      match self.next()? {
        (Event::StreamStart | Event::DocumentStart(_), _) => {}
        (Event::StreamEnd | Event::DocumentEnd, _) => return Ok(None),
        (event, range) => return self.read_node(event, range).map(Some),
      }
    }
  }

  /// Reads the node that starts with the given event.
  fn read_node(
    &mut self,
    event: Event<'a>,
    range: Range<usize>,
  ) -> anyhow::Result<Node> {
    let start = range.start;

    match event {
      Event::Scalar(text, ..) => Ok(Node {
        range,
        kind: NodeKind::Scalar(text.into_owned()),
      }),
      Event::Alias(_) => Ok(Node {
        range,
        kind: NodeKind::Alias,
      }),
      Event::SequenceStart(..) => {
        let mut items = Vec::new();

        loop {
          match self.next()? {
            (Event::SequenceEnd, end) => {
              let last_item = items.last().map(|item: &Node| &item.range);

              return Ok(Node {
                range: start..self.collection_end(start, last_item, &end),
                kind: NodeKind::Sequence(items),
              });
            }
            (event, range) => items.push(self.read_node(event, range)?),
          }
        }
      }
      Event::MappingStart(..) => {
        let mut entries = Vec::new();

        loop {
          match self.next()? {
            (Event::MappingEnd, end) => {
              let last_value = entries
                .last()
                .map(|(_, value): &(Node, Node)| &value.range);

              return Ok(Node {
                range: start..self.collection_end(start, last_value, &end),
                kind: NodeKind::Mapping(entries),
              });
            }
            (event, range) => {
              let key = self.read_node(event, range)?;
              let (event, range) = self.next()?;
              entries.push((key, self.read_node(event, range)?));
            }
          }
        }
      }
      event => bail!("Unexpected event in config: {event:?}"),
    }
  }

  /// Gets the position where a collection ends.
  ///
  /// The parser only detects the end of collections on separate lines at
  /// the node that follows. Use the end of the last item instead, to
  /// exclude the comments in between.
  fn collection_end(
    &self,
    start: usize,
    last_item: Option<&Range<usize>>,
    end_event: &Range<usize>,
  ) -> usize {
    if self.text[start..].starts_with(['[', '{']) {
      // Position after the closing bracket.
      (end_event.start + 1).min(self.text.len())
    } else {
      last_item.map_or(start, |range| range.end)
    }
  }
}

/// Formats a keybinding as written in the config (e.g. `'win+r'`).
fn format_keybinding(keybinding: &Keybinding) -> String {
  let keys = keybinding
    .keys()
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>();

  quote(&keys.join("+"))
}

/// Formats text as a single-quoted YAML string.
fn quote(text: &str) -> String {
  format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
  use wm_platform::Key;

  use super::*;
  use crate::user_config::UserConfig;

  const CONFIG: &str = r#"# Süßer Kommentar
general:
  show_all_in_taskbar: false

keybindings:
  # Cycle.
  - commands: ['cycle-column-width']
    bindings: ['win+r'] # Trailing.

  # Two bindings.
  - commands: ['move --direction left']
    bindings: ["win+ctrl+left", 'win+shift+oem_comma']

  # Separate lines.
  - commands:
      - close
    bindings:
      - 'alt+q'
      # Between.
      - win+w # Last.

# After.
workspaces:
  - name: '1'
"#;

  /// Creates a keybinding from its representation in the config.
  fn keybinding(text: &str) -> Keybinding {
    let keys = text
      .split('+')
      .map(|key| key.parse::<Key>().expect("Key should be valid."))
      .collect();

    Keybinding::new(keys).expect("Keybinding should be valid.")
  }

  fn replace(text: &str) -> RebindAction {
    RebindAction::Replace(keybinding(text))
  }

  /// Applies a change for a single command.
  fn edit(
    config: &str,
    command: &str,
    action: &RebindAction,
  ) -> anyhow::Result<String> {
    edit_keybindings(
      config,
      &KeybindingEdit {
        commands: &[command.parse()?],
        command_str: Some(command),
        action,
      },
    )
  }

  #[test]
  fn replaces_only_the_bindings() {
    assert_eq!(
      edit(CONFIG, "cycle-column-width", &replace("win+shift+t")).unwrap(),
      CONFIG.replace("['win+r'] #", "['win+shift+t'] #")
    );

    assert_eq!(
      edit(CONFIG, "move --direction left", &replace("win+h")).unwrap(),
      CONFIG.replace(
        r#"["win+ctrl+left", 'win+shift+oem_comma']"#,
        "['win+h']"
      )
    );
  }

  #[test]
  fn adds_to_existing_bindings() {
    assert_eq!(
      edit(
        CONFIG,
        "move --direction left",
        &RebindAction::Add(keybinding("win+h"))
      )
      .unwrap(),
      CONFIG.replace("oem_comma']", "oem_comma', 'win+h']")
    );

    assert_eq!(
      edit(CONFIG, "close", &RebindAction::Add(keybinding("win+h")))
        .unwrap(),
      CONFIG.replace(
        "      - 'alt+q'\n      # Between.\n      - win+w # Last.",
        "      - 'alt+q'\n      - win+w\n      - 'win+h' # Last."
      )
    );
  }

  #[test]
  fn reassigns_from_other_command_regardless_of_key_order() {
    assert_eq!(
      edit(
        CONFIG,
        "cycle-column-width",
        &replace("shift+win+oem_comma")
      )
      .unwrap(),
      CONFIG
        .replace("['win+r'] #", "['shift+win+oem_comma'] #")
        .replace(r#"["win+ctrl+left", 'win+shift+oem_comma']"#, {
          r#"["win+ctrl+left"]"#
        })
    );
  }

  #[test]
  fn removes_bindings() {
    assert_eq!(
      edit(CONFIG, "cycle-column-width", &RebindAction::Remove).unwrap(),
      CONFIG.replace("['win+r'] #", "[] #")
    );

    assert_eq!(
      edit(CONFIG, "close", &RebindAction::Remove).unwrap(),
      CONFIG.replace(
        "bindings:\n      - 'alt+q'\n      # Between.\n      - win+w # Last.",
        "bindings: [] # Last."
      )
    );
  }

  #[test]
  fn appends_entry_for_command_without_one() {
    assert_eq!(
      edit(CONFIG, "toggle-tiling", &replace("win+t")).unwrap(),
      CONFIG.replace(
        "# Last.\n",
        "# Last.\n\n  - commands: ['toggle-tiling']\n    bindings: ['win+t']\n"
      )
    );

    assert_eq!(
      edit("gaps: {}", "close", &replace("win+t")).unwrap(),
      "gaps: {}\n\nkeybindings:\n  - commands: ['close']\n    \
       bindings: ['win+t']\n"
    );
  }

  #[test]
  fn preserves_windows_line_breaks() {
    let config = CONFIG.replace('\n', "\r\n");
    let edited =
      edit(&config, "toggle-tiling", &replace("win+t")).unwrap();

    assert_eq!(
      edited.matches('\n').count(),
      edited.matches("\r\n").count()
    );
  }

  #[test]
  fn fails_for_unsupported_formatting() {
    // Changing one list would also change the other.
    let shared = "keybindings:\n  - commands: ['close']\n    \
                  bindings: &keys ['win+q']\n  \
                  - commands: ['wm-redraw']\n    bindings: *keys\n";
    assert!(edit(shared, "close", &replace("win+t")).is_err());

    let flow = "keybindings: [{ commands: ['close'], bindings: [] }]";
    assert!(edit(flow, "wm-redraw", &replace("win+t")).is_err());
  }

  #[test]
  fn every_command_in_sample_config_can_be_changed() {
    let config = UserConfig::mock();

    for entry in &config.value.keybindings {
      for action in [
        replace("ctrl+alt+shift+f12"),
        RebindAction::Add(keybinding("ctrl+alt+shift+f12")),
        RebindAction::Remove,
      ] {
        let edited = edit_keybindings(
          &config.value_str,
          &KeybindingEdit {
            commands: &entry.commands,
            command_str: None,
            action: &action,
          },
        )
        .unwrap();

        // Everything is a single-line change.
        let changed_lines = edited
          .lines()
          .zip(config.value_str.lines())
          .filter(|(new, old)| new != old)
          .count();

        assert_eq!(
          edited.lines().count(),
          config.value_str.lines().count()
        );
        assert_eq!(changed_lines, 1);
      }
    }
  }
}
