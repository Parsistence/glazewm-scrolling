use wm_platform::{NativeWindow, Rect, WindowId};
#[cfg(target_os = "windows")]
use wm_platform::{NativeWindowWindowsExt, RectDelta};

#[derive(Debug, Clone)]
pub struct NativeWindowProperties {
  pub title: String,
  #[cfg(target_os = "windows")]
  pub class_name: String,
  pub process_name: String,
  pub frame: Rect,
  pub is_minimized: bool,
  pub is_maximized: bool,
  pub is_resizable: bool,

  /// IDs of the window's owner, the owner's owner, and so on.
  ///
  /// # Platform-specific
  ///
  /// - **macOS**: Always empty, since windows don't have owners.
  pub owner_ids: Vec<WindowId>,
  #[cfg(target_os = "windows")]
  pub shadow_borders: RectDelta,
}

impl TryFrom<&NativeWindow> for NativeWindowProperties {
  type Error = anyhow::Error;

  fn try_from(native_window: &NativeWindow) -> Result<Self, Self::Error> {
    Ok(Self {
      title: native_window.title()?,
      #[cfg(target_os = "windows")]
      class_name: native_window.class_name()?,
      process_name: native_window.process_name()?,
      frame: native_window.frame()?,
      is_minimized: native_window.is_minimized()?,
      is_maximized: native_window.is_maximized()?,
      is_resizable: native_window.is_resizable()?,
      #[cfg(target_os = "windows")]
      owner_ids: native_window.owner_window_ids(),
      #[cfg(target_os = "macos")]
      owner_ids: Vec::new(),
      #[cfg(target_os = "windows")]
      shadow_borders: native_window.shadow_borders()?,
    })
  }
}
