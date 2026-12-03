use std::{
  fmt::{self, Display},
  path::Path,
  str::FromStr,
  sync::{Arc, Mutex, Weak},
  time::Duration,
};

use anyhow::Context;
use auto_launch::AutoLaunch;
use tokio::sync::mpsc;
use tray_icon::{
  menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
  Icon, TrayIcon, TrayIconBuilder,
};
use wm_common::APP_NAME;
#[cfg(target_os = "windows")]
use wm_platform::DispatcherExtWindows;
use wm_platform::{Dispatcher, ThreadBound};

#[derive(Debug, Clone, Eq, PartialEq)]
enum TrayMenuId {
  ReloadConfig,
  ShowConfigFolder,
  #[cfg(target_os = "windows")]
  ToggleWindowAnimations,
  RunOnStartup,
  Exit,
}

impl Display for TrayMenuId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      TrayMenuId::ReloadConfig => write!(f, "reload_config"),
      TrayMenuId::ShowConfigFolder => write!(f, "show_config_folder"),
      #[cfg(target_os = "windows")]
      TrayMenuId::ToggleWindowAnimations => {
        write!(f, "toggle_window_animations")
      }
      TrayMenuId::RunOnStartup => write!(f, "run_on_startup"),
      TrayMenuId::Exit => write!(f, "exit"),
    }
  }
}

impl FromStr for TrayMenuId {
  type Err = anyhow::Error;

  fn from_str(event: &str) -> Result<Self, Self::Err> {
    match event {
      "show_config_folder" => Ok(Self::ShowConfigFolder),
      "reload_config" => Ok(Self::ReloadConfig),
      #[cfg(target_os = "windows")]
      "toggle_window_animations" => Ok(Self::ToggleWindowAnimations),
      "run_on_startup" => Ok(Self::RunOnStartup),
      "exit" => Ok(Self::Exit),
      _ => anyhow::bail!("Invalid tray menu event: {}", event),
    }
  }
}

/// Holds the tray icon once it has been created.
type TrayIconSlot = Mutex<Option<ThreadBound<TrayIcon>>>;

pub struct SystemTray {
  pub config_reload_rx: mpsc::UnboundedReceiver<()>,
  pub exit_rx: mpsc::UnboundedReceiver<()>,
  _icon_thread: Option<std::thread::JoinHandle<()>>,
  _tray_icon: Arc<TrayIconSlot>,
}

impl SystemTray {
  /// Installs the system tray.
  ///
  /// The tray icon is created in the background on the event loop thread,
  /// and might appear later (e.g. if the taskbar isn't ready yet when
  /// launched during login). Failing to create it is not an error, since
  /// the WM is fully usable without it.
  pub fn new(config_path: &Path, dispatcher: Dispatcher) -> Self {
    let (exit_tx, exit_rx) = mpsc::unbounded_channel();
    let (config_reload_tx, config_reload_rx) = mpsc::unbounded_channel();

    let animations_enabled = Arc::new(Mutex::new({
      #[cfg(target_os = "windows")]
      {
        dispatcher.window_animations_enabled().unwrap_or(false)
      }
      #[cfg(not(target_os = "windows"))]
      {
        false
      }
    }));

    let run_on_startup_enabled = Arc::new(Mutex::new(
      auto_launch_instance()
        .and_then(|auto_launch| {
          auto_launch.is_enabled().map_err(Into::into)
        })
        .unwrap_or(false),
    ));

    let tray_icon = Arc::new(TrayIconSlot::default());

    std::thread::spawn({
      let tray_icon = Arc::downgrade(&tray_icon);
      let dispatcher = dispatcher.clone();
      let animations_enabled = animations_enabled.clone();
      let run_on_startup_enabled = run_on_startup_enabled.clone();

      move || {
        Self::install_tray_icon(
          &tray_icon,
          &dispatcher,
          &animations_enabled,
          &run_on_startup_enabled,
        );
      }
    });

    // Spawn thread to handle tray menu events.
    let config_path = config_path.to_owned();
    let icon_thread = std::thread::spawn(move || {
      let menu_event_rx = MenuEvent::receiver();

      while let Ok(event) = menu_event_rx.recv() {
        if let Ok(menu_event) = TrayMenuId::from_str(event.id.as_ref()) {
          if let Err(err) = Self::handle_menu_event(
            &menu_event,
            &dispatcher,
            &config_path,
            &config_reload_tx,
            &exit_tx,
            &animations_enabled,
            &run_on_startup_enabled,
          ) {
            tracing::warn!("Failed to handle tray menu event: {}", err);
          }
        }
      }
    });

    Self {
      config_reload_rx,
      exit_rx,
      _icon_thread: Some(icon_thread),
      _tray_icon: tray_icon,
    }
  }

  /// Creates the tray icon and stores it in the given slot, retrying a
  /// limited number of times on failure.
  ///
  /// Blocks until the icon is created, all attempts have failed, or the
  /// `SystemTray` is dropped.
  ///
  /// # Platform-specific
  ///
  /// - **Windows**: Waits for the taskbar to be ready before each attempt.
  ///   Creating the icon would otherwise fail, after blocking the event
  ///   loop for several seconds.
  fn install_tray_icon(
    slot: &Weak<TrayIconSlot>,
    dispatcher: &Dispatcher,
    animations_enabled: &Mutex<bool>,
    run_on_startup_enabled: &Mutex<bool>,
  ) {
    const MAX_ATTEMPTS: u32 = 5;
    const RETRY_DELAY: Duration = Duration::from_secs(1);

    let mut attempt = 1;

    while slot.strong_count() > 0 {
      #[cfg(target_os = "windows")]
      if !dispatcher.is_taskbar_ready() {
        std::thread::sleep(RETRY_DELAY);
        continue;
      }

      // Errors have to be returned from the closure rather than unwrapped.
      // A panic within the event loop's window procedure can't unwind, and
      // aborts the process.
      let result = dispatcher
        .dispatch_sync(|| {
          let animations_enabled = animations_enabled
            .lock()
            .map_or_else(|err| *err.into_inner(), |enabled| *enabled);
          let run_on_startup_enabled = run_on_startup_enabled
            .lock()
            .map_or_else(|err| *err.into_inner(), |enabled| *enabled);

          Self::create_tray_icon(
            animations_enabled,
            run_on_startup_enabled,
          )
          .map(|icon| ThreadBound::new(icon, dispatcher.clone()))
        })
        .map_err(anyhow::Error::from)
        .flatten();

      match result {
        Ok(icon) => {
          if let Some(slot) = slot.upgrade() {
            *slot
              .lock()
              .unwrap_or_else(std::sync::PoisonError::into_inner) =
              Some(icon);
          }

          tracing::info!("System tray icon created.");
          return;
        }
        Err(err) if attempt < MAX_ATTEMPTS => {
          tracing::warn!(
            "Failed to create system tray icon (attempt \
             {attempt}/{MAX_ATTEMPTS}): {err}"
          );
        }
        Err(err) => {
          tracing::error!(
            "Failed to create system tray icon. Continuing without it: \
             {err}"
          );
          return;
        }
      }

      attempt += 1;
      std::thread::sleep(RETRY_DELAY);
    }
  }

  fn create_tray_icon(
    // LINT: `animations_enabled` is only used on Windows.
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
    animations_enabled: bool,
    run_on_startup_enabled: bool,
  ) -> anyhow::Result<TrayIcon> {
    let reload_config_item = MenuItem::with_id(
      TrayMenuId::ReloadConfig,
      "Reload config",
      true,
      None,
    );

    let config_dir_item = MenuItem::with_id(
      TrayMenuId::ShowConfigFolder,
      "Show config folder",
      true,
      None,
    );

    #[cfg(target_os = "windows")]
    let toggle_animations_item = CheckMenuItem::with_id(
      TrayMenuId::ToggleWindowAnimations,
      "Window animations",
      true,
      animations_enabled,
      None,
    );

    let run_on_startup_item = CheckMenuItem::with_id(
      TrayMenuId::RunOnStartup,
      "Run on system startup",
      true,
      run_on_startup_enabled,
      None,
    );

    let exit_item =
      MenuItem::with_id(TrayMenuId::Exit, "Exit", true, None);

    let tray_menu = Menu::new();
    tray_menu.append_items(&[
      &reload_config_item,
      &config_dir_item,
      #[cfg(target_os = "windows")]
      &toggle_animations_item,
      &run_on_startup_item,
      &PredefinedMenuItem::separator(),
      &exit_item,
    ])?;

    let icon = Self::load_icon(include_bytes!(
      "../../../resources/assets/icon.png"
    ))?;

    let tray_icon = TrayIconBuilder::new()
      .with_menu(Box::new(tray_menu))
      .with_tooltip(format!("{APP_NAME} v{}", env!("VERSION_NUMBER")))
      .with_icon(icon)
      .build()?;

    Ok(tray_icon)
  }

  fn load_icon(bytes: &[u8]) -> anyhow::Result<Icon> {
    let (icon_rgba, icon_width, icon_height) = {
      let image = image::load_from_memory(bytes)
        .context("Failed to to create tray icon image from resource.")?
        .into_rgba8();

      let (width, height) = image.dimensions();
      let rgba = image.into_raw();
      (rgba, width, height)
    };

    Ok(tray_icon::Icon::from_rgba(
      icon_rgba,
      icon_width,
      icon_height,
    )?)
  }

  fn handle_menu_event(
    menu_id: &TrayMenuId,
    dispatcher: &Dispatcher,
    config_path: &Path,
    config_reload_tx: &mpsc::UnboundedSender<()>,
    exit_tx: &mpsc::UnboundedSender<()>,
    // LINT: `animations_enabled` is only used on Windows.
    #[cfg_attr(not(target_os = "windows"), allow(unused_variables))]
    animations_enabled: &Arc<Mutex<bool>>,
    run_on_startup_enabled: &Arc<Mutex<bool>>,
  ) -> anyhow::Result<()> {
    tracing::info!("Processing tray menu event: {:?}", menu_id);

    match menu_id {
      TrayMenuId::ShowConfigFolder => {
        dispatcher.open_file_explorer({
          #[cfg(target_os = "windows")]
          {
            config_path.parent().context("Invalid config path.")?
          }
          #[cfg(target_os = "macos")]
          {
            // On macOS, pass the file path directly since Finder
            // navigates one level too high with the parent directory.
            config_path
          }
        })?;

        Ok(())
      }
      TrayMenuId::ReloadConfig => {
        config_reload_tx.send(())?;
        Ok(())
      }
      #[cfg(target_os = "windows")]
      TrayMenuId::ToggleWindowAnimations => {
        let mut animations_enabled = animations_enabled.lock().unwrap();
        dispatcher.set_window_animations_enabled(!*animations_enabled)?;
        *animations_enabled = !*animations_enabled;
        Ok(())
      }
      TrayMenuId::RunOnStartup => {
        let mut run_on_startup_enabled =
          run_on_startup_enabled.lock().unwrap();

        if *run_on_startup_enabled {
          auto_launch_instance()?.disable()?;
        } else {
          auto_launch_instance()?.enable()?;
        }

        *run_on_startup_enabled = !*run_on_startup_enabled;
        Ok(())
      }
      TrayMenuId::Exit => {
        exit_tx.send(())?;
        Ok(())
      }
    }
  }
}

/// Creates a new [`AutoLaunch`] instance for managing auto-launch at
/// system startup.
fn auto_launch_instance() -> anyhow::Result<AutoLaunch> {
  let exe_path = std::env::current_exe()?.to_string_lossy().to_string();
  let args: [&str; 0] = [];

  #[cfg(target_os = "windows")]
  let instance = AutoLaunch::new(APP_NAME, &exe_path, &args);

  #[cfg(target_os = "macos")]
  let instance = AutoLaunch::new(APP_NAME, &exe_path, false, &args);

  Ok(instance)
}
