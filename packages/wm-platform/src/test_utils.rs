//! Utilities for testing.
//!
//! Available via the `test_utils` Cargo feature.
use std::sync::{atomic::AtomicBool, Arc};

#[cfg(target_os = "windows")]
use windows::{
  core::w,
  Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, MSG,
    PM_REMOVE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_OVERLAPPEDWINDOW,
  },
};

use crate::platform_impl;
#[cfg(target_os = "macos")]
pub use crate::WindowId;
pub use crate::{Dispatcher, Display, NativeWindow};

impl Dispatcher {
  /// Creates a mock `Dispatcher` for use in tests.
  ///
  /// Calling any methods on the mock is undefined behavior and may panic.
  #[must_use]
  pub fn mock() -> Self {
    Self::new(None, Arc::new(AtomicBool::new(false)))
  }
}

impl NativeWindow {
  /// Creates a mock `NativeWindow` for use in tests.
  ///
  /// Calling any methods on the mock is undefined behavior and may panic.
  #[must_use]
  pub fn mock() -> Self {
    #[cfg(target_os = "windows")]
    {
      platform_impl::NativeWindow::new(0).into()
    }
    #[cfg(target_os = "macos")]
    {
      #[allow(invalid_value)]
      platform_impl::NativeWindow::new(
        WindowId(0),
        unsafe { std::mem::zeroed() },
        unsafe { std::mem::zeroed() },
      )
      .into()
    }
  }
}

impl Display {
  /// Creates a mock `Display` for use in tests.
  ///
  /// Calling any methods on the mock is undefined behavior and may panic.
  #[must_use]
  pub fn mock() -> Self {
    Self {
      #[cfg(target_os = "windows")]
      inner: platform_impl::Display::new(0),
      #[cfg(target_os = "macos")]
      #[allow(invalid_value)]
      inner: unsafe { std::mem::zeroed() },
    }
  }
}

/// A real OS window for testing calls that mocks can't handle.
///
/// The window is never visible to the user: it's created hidden, and as a
/// layered window without attributes, which the OS doesn't render even if
/// it's shown. It's destroyed on drop.
///
/// # Platform-specific
///
/// - **macOS**: Not available.
#[cfg(target_os = "windows")]
pub struct TestNativeWindow {
  window: NativeWindow,
}

#[cfg(target_os = "windows")]
impl TestNativeWindow {
  /// Creates a window owned by the current thread.
  pub fn new() -> crate::Result<Self> {
    // SAFETY: `STATIC` is a window class predefined by the OS, and all
    // other pointer arguments are optional.
    let handle = unsafe {
      CreateWindowExW(
        WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        w!("STATIC"),
        w!("GlazeWM test window"),
        WS_OVERLAPPEDWINDOW,
        0,
        0,
        300,
        200,
        None,
        None,
        None,
        None,
      )
    };

    if handle.0 == 0 {
      return Err(windows::core::Error::from_win32().into());
    }

    Ok(Self {
      window: platform_impl::NativeWindow::new(handle.0).into(),
    })
  }

  /// Gets the underlying `NativeWindow`.
  #[must_use]
  pub fn window(&self) -> &NativeWindow {
    &self.window
  }

  /// Processes the current thread's queued messages, so that asynchronous
  /// calls (e.g. `NativeWindow::minimize`) are applied.
  pub fn process_messages(&self) {
    let mut message = MSG::default();

    // SAFETY: `message` is valid for writes, and is only dispatched after
    // being filled by `PeekMessageW`.
    unsafe {
      while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool()
      {
        DispatchMessageW(&raw const message);
      }
    }
  }
}

#[cfg(target_os = "windows")]
impl Drop for TestNativeWindow {
  fn drop(&mut self) {
    // SAFETY: The window was created by this instance. Failure (e.g. if
    // it's already destroyed) is harmless.
    let _ = unsafe { DestroyWindow(self.window.inner.hwnd()) };
  }
}
