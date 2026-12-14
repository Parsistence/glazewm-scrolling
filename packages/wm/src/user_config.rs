use std::{collections::HashMap, env, fs, path::PathBuf};

use anyhow::{ensure, Context, Result};
use wm_common::{
  InvokeCommand, KeybindingConfig, MatchType, ParsedConfig,
  WindowMatchConfig, WindowRuleConfig, WindowRuleEvent, WmEvent,
  WorkspaceConfig, APP_DATA_DIR, CONFIG_PATH_ENV_VAR,
};

use crate::{
  config_editor::{edit_keybindings, KeybindingEdit},
  models::{Monitor, WindowContainer, Workspace},
  traits::{CommonGetters, WindowGetters},
};

/// Resource string for the sample config file.
const SAMPLE_CONFIG: &str =
  include_str!("../../../resources/assets/sample-config.yaml");

#[derive(Debug)]
pub struct UserConfig {
  /// Path to the user config file.
  pub path: PathBuf,

  /// Parsed user config value.
  pub value: ParsedConfig,

  /// Unparsed user config string.
  pub value_str: String,

  /// Hashmap of window rule event types (e.g. `WindowRuleEvent::Manage`)
  /// and the corresponding window rules of that type.
  window_rules_by_event: HashMap<WindowRuleEvent, Vec<WindowRuleConfig>>,
}

impl UserConfig {
  /// Creates an instance of `UserConfig`. Reads and validates the user
  /// config from the given path.
  ///
  /// Creates a new config file from sample if it doesn't exist.
  pub fn new(config_path: Option<PathBuf>) -> anyhow::Result<Self> {
    let default_config_path = home::home_dir()
      .context("Unable to get home directory.")?
      .join(APP_DATA_DIR)
      .join("config.yaml");

    let config_path = config_path
      .or_else(|| env::var(CONFIG_PATH_ENV_VAR).ok().map(PathBuf::from))
      .unwrap_or(default_config_path);

    let (config_value, config_str) = Self::read(&config_path)?;

    let window_rules_by_event = Self::window_rules_by_event(&config_value);

    Ok(Self {
      path: config_path,
      value: config_value,
      value_str: config_str,
      window_rules_by_event,
    })
  }

  /// Reads and validates the user config from the given path.
  ///
  /// Creates a new config file from sample if it doesn't exist.
  fn read(
    config_path: &PathBuf,
  ) -> anyhow::Result<(ParsedConfig, String)> {
    if !config_path.exists() {
      Self::create_sample(config_path)?;
    }

    let config_str = fs::read_to_string(config_path)
      .context("Unable to read config file.")?;

    // TODO: Improve error formatting of serde_yaml errors. Something
    // similar to https://github.com/AlexanderThaller/format_serde_error
    let config_value = serde_yaml::from_str(&config_str)?;

    Ok((config_value, config_str))
  }

  /// Initializes a new config file from the sample config resource.
  fn create_sample(config_path: &PathBuf) -> Result<()> {
    let parent_dir =
      config_path.parent().context("Invalid config path.")?;

    fs::create_dir_all(parent_dir).with_context(|| {
      format!("Unable to create directory {}.", config_path.display())
    })?;

    fs::write(config_path, SAMPLE_CONFIG).with_context(|| {
      format!("Unable to write to {}.", config_path.display())
    })?;

    Ok(())
  }

  pub fn reload(&mut self) -> anyhow::Result<()> {
    let (config_value, config_str) = Self::read(&self.path)?;

    self.window_rules_by_event =
      Self::window_rules_by_event(&config_value);
    self.value = config_value;
    self.value_str = config_str;

    Ok(())
  }

  /// Changes the keybindings of a command, saves the config file and
  /// reloads it. The previous version of the file is kept with `.bak`
  /// appended to its name.
  ///
  /// The file is left as is on failure.
  pub fn edit_keybindings(
    &mut self,
    edit: &KeybindingEdit,
  ) -> anyhow::Result<()> {
    // Replace the actual file if the path is a symlink.
    let config_path = fs::canonicalize(&self.path)
      .context("Unable to find config file.")?;
    let config_str = fs::read_to_string(&config_path)
      .context("Unable to read config file.")?;

    // The change is based on the loaded config (e.g. which command has the
    // keybinding), which has to match the file.
    ensure!(
      config_str == self.value_str,
      "The config file was changed. Reload the config first."
    );

    let edited = edit_keybindings(&config_str, edit)?;

    let with_suffix = |suffix: &str| {
      let mut path = config_path.clone().into_os_string();
      path.push(suffix);
      PathBuf::from(path)
    };

    fs::copy(&config_path, with_suffix(".bak"))
      .context("Unable to back up config file.")?;

    // Replace the file in one step, so that it's never incomplete.
    let temp_path = with_suffix(".tmp");
    fs::write(&temp_path, edited)
      .and_then(|()| fs::rename(&temp_path, &config_path))
      .context("Unable to write config file.")?;

    self.reload()
  }

  /// Gets the event to emit after the config has changed.
  pub fn changed_event(&self) -> anyhow::Result<WmEvent> {
    Ok(WmEvent::UserConfigChanged {
      config_path: self
        .path
        .to_str()
        .context("Invalid config path.")?
        .to_string(),
      config_string: self.value_str.clone(),
      parsed_config: self.value.clone(),
    })
  }

  fn default_window_rules(
    config_value: &ParsedConfig,
  ) -> Vec<WindowRuleConfig> {
    let mut window_rules = Vec::new();

    let floating_defaults =
      &config_value.window_behavior.state_defaults.floating;

    // Default float rules.
    window_rules.push(WindowRuleConfig {
      commands: vec![InvokeCommand::SetFloating {
        centered: Some(floating_defaults.centered),
        shown_on_top: Some(floating_defaults.shown_on_top),
        x_pos: None,
        y_pos: None,
        width: None,
        height: None,
      }],
      match_window: vec![
        WindowMatchConfig {
          window_class: Some(MatchType::Equals { equals:
          // W10/W11 system dialog shown when moving and deleting files.
          "OperationStatusWindow".to_string(),
        }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_class: Some(MatchType::Equals { equals:
          // W10/W11 system dialogs (e.g. File Explorer save/open dialog).
          "#32770".to_string(),
        }),
          ..WindowMatchConfig::default()
        },
      ],
      on: vec![WindowRuleEvent::Manage],
      run_once: true,
    });

    // Default ignore rules.
    window_rules.push(WindowRuleConfig {
      commands: vec![InvokeCommand::Ignore],
      match_window: vec![
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            equals: "SearchApp".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            equals: "SearchHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            equals: "ShellExperienceHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            // W10/11 start menu.
            equals: "StartMenuExperienceHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            // W10/11 screen snipping tool.
            equals: "ScreenClippingHost".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
        WindowMatchConfig {
          window_process: Some(MatchType::Equals {
            // W11 lock screen.
            equals: "LockApp".to_string(),
          }),
          ..WindowMatchConfig::default()
        },
      ],
      on: vec![WindowRuleEvent::Manage],
      run_once: true,
    });

    window_rules
  }

  fn window_rules_by_event(
    config_value: &ParsedConfig,
  ) -> HashMap<WindowRuleEvent, Vec<WindowRuleConfig>> {
    let mut window_rules_by_event = HashMap::new();

    // Combine user-defined window rules with the default ones.
    let default_window_rules = Self::default_window_rules(config_value);
    let all_window_rules = config_value
      .window_rules
      .iter()
      .chain(default_window_rules.iter());

    for window_rule in all_window_rules {
      for event_type in &window_rule.on {
        window_rules_by_event
          .entry(event_type.clone())
          .or_insert_with(Vec::new)
          .push(window_rule.clone());
      }
    }

    window_rules_by_event
  }

  /// Window rules that should be applied to the window when the given
  /// event occurs.
  pub fn pending_window_rules(
    &self,
    window: &WindowContainer,
    event: &WindowRuleEvent,
  ) -> Vec<WindowRuleConfig> {
    self
      .window_rules_by_event
      .get(event)
      .unwrap_or(&Vec::new())
      .iter()
      .filter(|rule| {
        // Skip if window has already ran the rule.
        !window.done_window_rules().contains(rule)
          && Self::window_matches(window, &rule.match_window)
      })
      .cloned()
      .collect::<Vec<_>>()
  }

  /// Whether the window is prevented from pulling focus to itself while
  /// off-screen, per `window_behavior.prevent_focus_steal`.
  pub fn prevents_focus_steal(&self, window: &WindowContainer) -> bool {
    Self::window_matches(
      window,
      &self.value.window_behavior.prevent_focus_steal,
    )
  }

  /// Whether the window matches any of the given match configs.
  fn window_matches(
    window: &WindowContainer,
    match_configs: &[WindowMatchConfig],
  ) -> bool {
    let window_title = window.native_properties().title;
    #[cfg(target_os = "windows")]
    let window_class = window.native_properties().class_name;
    let window_process = window.native_properties().process_name;

    match_configs.iter().any(|match_config| {
      let is_process_match = match_config
        .window_process
        .as_ref()
        .is_none_or(|match_type| {
          // TODO: Temp fix for matching Zebar on both platforms with the
          // same process name. Consider using lowercase for every
          // `equals` match type.
          if window_process == "Zebar" {
            match_type.is_match("Zebar") || match_type.is_match("zebar")
          } else {
            match_type.is_match(&window_process)
          }
        });

      let is_class_match = {
        #[cfg(target_os = "windows")]
        {
          match_config
            .window_class
            .as_ref()
            .is_none_or(|match_type| match_type.is_match(&window_class))
        }
        #[cfg(not(target_os = "windows"))]
        {
          match_config.window_class.is_none()
        }
      };

      let is_title_match = match_config
        .window_title
        .as_ref()
        .is_none_or(|match_type| match_type.is_match(&window_title));

      is_process_match && is_class_match && is_title_match
    })
  }

  pub fn inactive_workspace_configs(
    &self,
    active_workspaces: &[Workspace],
  ) -> Vec<&WorkspaceConfig> {
    self
      .value
      .workspaces
      .iter()
      .filter(|config| {
        !active_workspaces
          .iter()
          .any(|workspace| workspace.config().name == config.name)
      })
      .collect()
  }

  pub fn workspace_config_for_monitor(
    &self,
    monitor: &Monitor,
    active_workspaces: &[Workspace],
  ) -> Option<&WorkspaceConfig> {
    let inactive_configs =
      self.inactive_workspace_configs(active_workspaces);

    inactive_configs.into_iter().find(|&config| {
      config
        .bind_to_monitor
        .as_ref()
        .is_some_and(|monitor_index| {
          monitor.index() == *monitor_index as usize
        })
    })
  }

  /// Gets the first inactive workspace config, prioritizing configs that
  /// don't have a monitor binding.
  pub fn next_inactive_workspace_config(
    &self,
    active_workspaces: &[Workspace],
  ) -> Option<&WorkspaceConfig> {
    let inactive_configs =
      self.inactive_workspace_configs(active_workspaces);

    inactive_configs
      .iter()
      .find(|config| config.bind_to_monitor.is_none())
      .or(inactive_configs.first())
      .copied()
  }

  pub fn workspace_config_index(
    &self,
    workspace_name: &str,
  ) -> Option<usize> {
    self
      .value
      .workspaces
      .iter()
      .position(|config| config.name == workspace_name)
  }

  pub fn sort_workspaces(&self, workspaces: &mut [Workspace]) {
    workspaces.sort_by_key(|workspace| {
      self.workspace_config_index(&workspace.config().name)
    });
  }

  /// Keybinding configs that should be active for the current binding mode
  /// and pause state.
  ///
  /// When paused, only the configs with `InvokeCommand::WmTogglePause` are
  /// returned so that unpausing remains possible.
  pub fn active_keybinding_configs(
    &self,
    binding_modes: &[wm_common::BindingModeConfig],
    is_paused: bool,
  ) -> impl Iterator<Item = KeybindingConfig> {
    let source_configs = if let Some(first_mode) = binding_modes.first() {
      &first_mode.keybindings
    } else {
      &self.value.keybindings
    }
    .clone();

    source_configs.into_iter().filter(move |kb| {
      if is_paused {
        kb.commands
          .contains(&wm_common::InvokeCommand::WmTogglePause)
      } else {
        true
      }
    })
  }
}

#[cfg(test)]
impl UserConfig {
  /// Creates a `UserConfig` from the default (sample) config, without
  /// reading or writing a config file.
  pub fn mock() -> Self {
    let value = serde_yaml::from_str(SAMPLE_CONFIG)
      .expect("Sample config should be valid.");

    Self {
      path: PathBuf::new(),
      value,
      value_str: SAMPLE_CONFIG.to_string(),
      window_rules_by_event: HashMap::new(),
    }
  }
}

#[cfg(test)]
mod tests {
  use wm_common::{
    InvokeCommand, InvokeConsumeIntoColumnCommand, ParsedConfig,
    WorkspaceLayout,
  };
  use wm_platform::{Direction, LengthUnit, LengthValue, RebindAction};

  use super::{UserConfig, SAMPLE_CONFIG};
  use crate::{
    config_editor::KeybindingEdit,
    models::{TilingWindow, WindowContainer},
  };

  #[test]
  fn sample_config_parses_with_scrolling_defaults() {
    let config: ParsedConfig =
      serde_yaml::from_str(SAMPLE_CONFIG).unwrap();

    let scrolling = &config.general.scrolling;
    assert_eq!(
      scrolling.default_column_width,
      LengthValue {
        amount: 0.5,
        unit: LengthUnit::Percentage,
      }
    );
    assert_eq!(scrolling.column_width_presets.len(), 4);

    assert!(config
      .workspaces
      .iter()
      .all(|workspace| workspace.layout == WorkspaceLayout::Scrolling));

    let has_command = |expected: &InvokeCommand| {
      config
        .keybindings
        .iter()
        .any(|keybinding| keybinding.commands.contains(expected))
    };
    assert!(has_command(&InvokeCommand::ToggleLayout));
    assert!(has_command(&InvokeCommand::CycleColumnWidth));
    assert!(has_command(&InvokeCommand::CenterColumn));
    assert!(has_command(&InvokeCommand::ToggleColumnFullWidth));
    assert!(has_command(&InvokeCommand::ConsumeIntoColumn(
      InvokeConsumeIntoColumnCommand {
        direction: None,
        from: Some(Direction::Right),
      }
    )));
    assert!(has_command(&InvokeCommand::ExpelFromColumn {
      direction: Direction::Right,
      last: true,
    }));
  }

  #[test]
  fn sample_config_has_no_duplicate_keybindings() {
    let config: ParsedConfig =
      serde_yaml::from_str(SAMPLE_CONFIG).unwrap();

    let bindings = config
      .keybindings
      .iter()
      .flat_map(|keybinding| &keybinding.bindings)
      .collect::<Vec<_>>();

    for (index, binding) in bindings.iter().enumerate() {
      assert!(
        !bindings[..index].contains(binding),
        "Duplicate keybinding: {binding:?}"
      );
    }
  }

  #[test]
  fn sample_config_prevents_steam_big_picture_focus_steal() {
    let config = UserConfig::mock();
    let window = |process: &str, title: &str| -> WindowContainer {
      TilingWindow::mock()
        .process_name(process.to_string())
        .title(title.to_string())
        .call()
        .into()
    };

    assert!(config.prevents_focus_steal(&window(
      "steamwebhelper",
      "Steam Big Picture Mode"
    )));
    assert!(
      !config.prevents_focus_steal(&window("steamwebhelper", "Steam"))
    );
    assert!(!config
      .prevents_focus_steal(&window("firefox", "Steam Big Picture Mode")));
  }

  #[test]
  fn edit_keybindings_saves_file_and_backup() {
    let dir = std::env::temp_dir()
      .join(format!("glazewm-test-{}", uuid::Uuid::new_v4()));
    let path = dir.join("config.yaml");

    // Creates the file from the sample config.
    let mut config = UserConfig::new(Some(path.clone())).unwrap();
    let original = config.value_str.clone();

    let edit = KeybindingEdit {
      commands: &[InvokeCommand::CenterColumn],
      command_str: None,
      action: &RebindAction::Remove,
    };
    config.edit_keybindings(&edit).unwrap();

    let saved = std::fs::read_to_string(&path).unwrap();
    assert_ne!(saved, original);
    assert_eq!(saved, config.value_str);
    assert_eq!(
      std::fs::read_to_string(dir.join("config.yaml.bak")).unwrap(),
      original
    );
    assert!(config.value.keybindings.iter().any(|entry| {
      entry.commands == [InvokeCommand::CenterColumn]
        && entry.bindings.is_empty()
    }));

    // Changes made by the user in the meantime aren't overwritten.
    let changed = format!("{saved}# Changed.\n");
    std::fs::write(&path, &changed).unwrap();
    assert!(config.edit_keybindings(&edit).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);

    std::fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn prevent_focus_steal_defaults_to_empty() {
    let config: ParsedConfig = serde_yaml::from_str("{}").unwrap();
    assert_eq!(config.window_behavior.prevent_focus_steal, vec![]);
  }

  #[test]
  fn workspace_layout_can_be_set_per_workspace() {
    let config: ParsedConfig = serde_yaml::from_str(
      "workspaces:\n  - name: '1'\n    layout: 'tiling'\n  - name: '2'\n",
    )
    .unwrap();

    assert_eq!(config.workspaces[0].layout, WorkspaceLayout::Tiling);
    assert_eq!(config.workspaces[1].layout, WorkspaceLayout::Scrolling);
  }
}
