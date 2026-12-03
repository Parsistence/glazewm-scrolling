use std::{
  mem::ManuallyDrop,
  path::{Path, PathBuf},
  time::{Duration, Instant},
};

use windows::{
  core::{ComInterface, BSTR},
  Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{
      GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    },
    System::{
      Com::{
        CoAllowSetForegroundWindow, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER,
        COINIT_APARTMENTTHREADED,
      },
      Threading::{GetCurrentProcess, OpenProcessToken},
      Variant::{
        VariantClear, VARENUM, VARIANT, VARIANT_0, VARIANT_0_0,
        VARIANT_0_0_0, VT_BSTR, VT_I4,
      },
    },
    UI::{
      Shell::{
        IShellBrowser, IShellDispatch2, IShellFolderViewDual,
        IShellWindows, SID_STopLevelBrowser, ShellWindows,
        SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
      },
      WindowsAndMessaging::{SW_HIDE, SW_NORMAL},
    },
  },
};

/// How long to wait for Explorer before giving up on a launch.
const EXPLORER_TIMEOUT: Duration = Duration::from_secs(60);

/// Delay between checks for whether Explorer is ready.
const EXPLORER_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Whether the current process is running with administrator rights.
pub(crate) fn is_process_elevated() -> crate::Result<bool> {
  let mut token = HANDLE::default();
  let mut elevation = TOKEN_ELEVATION::default();
  let mut returned_size = 0;

  // SAFETY: The output pointers are valid for the duration of the calls,
  // the buffer size matches `TOKEN_ELEVATION`, and the token is closed
  // exactly once.
  unsafe {
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token)?;

    #[allow(clippy::cast_possible_truncation)]
    let result = GetTokenInformation(
      token,
      TokenElevation,
      Some(std::ptr::from_mut(&mut elevation).cast()),
      std::mem::size_of::<TOKEN_ELEVATION>() as u32,
      &raw mut returned_size,
    );

    let _ = CloseHandle(token);
    result?;
  }

  Ok(elevation.TokenIsElevated != 0)
}

/// Launches a program without administrator rights from an elevated
/// process.
///
/// Child processes inherit the rights of their parent, so Explorer (which
/// runs unelevated) is asked to launch the program instead.
///
/// If Explorer isn't ready yet (e.g. early during login), the program is
/// launched in the background once it is. It's never launched elevated as
/// a fallback.
///
/// NOTE: If the program can't be found, Explorer shows an error dialog and
/// no error is returned.
pub(crate) fn launch_unelevated(
  program: &str,
  args: &str,
  directory: &Path,
  hide_window: bool,
) -> crate::Result<()> {
  let request = LaunchRequest {
    program: program.to_string(),
    args: args.to_string(),
    directory: directory.to_path_buf(),
    hide_window,
  };

  // Launch synchronously if possible, since the process might be about to
  // exit (e.g. when running shutdown commands).
  let explorer_err = {
    let _com = ComGuard::new();

    match explorer_dispatch() {
      Ok(dispatch) => return request.launch(&dispatch),
      Err(err) => err,
    }
  };

  tracing::info!(
    "Waiting for Explorer to launch '{program}': {explorer_err}"
  );

  std::thread::Builder::new()
    .name("unelevated-launch".to_string())
    .spawn(move || {
      if let Err(err) = request.launch_when_ready() {
        tracing::error!(
          "Failed to launch '{}' without administrator rights: {err}",
          request.program
        );
      }
    })?;

  Ok(())
}

/// A program to be launched by Explorer.
struct LaunchRequest {
  program: String,
  args: String,
  directory: PathBuf,
  hide_window: bool,
}

impl LaunchRequest {
  /// Launches the program via the given Explorer automation object.
  fn launch(&self, dispatch: &IShellDispatch2) -> crate::Result<()> {
    let show_command = if self.hide_window { SW_HIDE } else { SW_NORMAL };

    let mut args = string_variant(&self.args);
    let mut directory = string_variant(&self.directory.to_string_lossy());

    // SAFETY: All variants are initialized. The callee doesn't take
    // ownership of them, so the strings are freed exactly once.
    unsafe {
      // Allow the launched program to take focus. Not critical, since the
      // program is launched regardless.
      let _ = CoAllowSetForegroundWindow(dispatch, None);

      let result = dispatch.ShellExecute(
        &BSTR::from(self.program.as_str()),
        args.clone(),
        directory.clone(),
        VARIANT::default(),
        int_variant(show_command.0),
      );

      let _ = VariantClear(&raw mut args);
      let _ = VariantClear(&raw mut directory);

      result.map_err(Into::into)
    }
  }

  /// Launches the program once Explorer is ready.
  ///
  /// Blocks until then, or until `EXPLORER_TIMEOUT` has passed.
  fn launch_when_ready(&self) -> crate::Result<()> {
    let _com = ComGuard::new();
    let started_at = Instant::now();

    loop {
      std::thread::sleep(EXPLORER_RETRY_DELAY);

      match explorer_dispatch() {
        Ok(dispatch) => return self.launch(&dispatch),
        Err(err) if started_at.elapsed() >= EXPLORER_TIMEOUT => {
          return Err(err);
        }
        Err(_) => {}
      }
    }
  }
}

/// Gets an automation object that lives in the Explorer process that hosts
/// the desktop.
///
/// Returns an error if Explorer isn't running or isn't ready yet.
///
/// Ref: <https://devblogs.microsoft.com/oldnewthing/20131118-00/?p=2643>
fn explorer_dispatch() -> crate::Result<IShellDispatch2> {
  let mut desktop: Option<IDispatch> = None;
  let mut desktop_handle = 0;

  // SAFETY: COM is initialized by the callers, and all pointers are valid
  // for the duration of the calls.
  unsafe {
    let shell_windows: IShellWindows =
      CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;

    // The location is `CSIDL_DESKTOP`, which is 0.
    shell_windows.FindWindowSW(
      &int_variant(0),
      &VARIANT::default(),
      SWC_DESKTOP,
      &raw mut desktop_handle,
      SWFO_NEEDDISPATCH,
      &raw mut desktop,
    )?;

    let desktop = desktop.ok_or_else(|| {
      crate::Error::Platform("Explorer's desktop not found.".to_string())
    })?;

    let browser: IShellBrowser = desktop
      .cast::<IServiceProvider>()?
      .QueryService(&SID_STopLevelBrowser)?;

    let folder_view = browser
      .QueryActiveShellView()?
      .GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?
      .cast::<IShellFolderViewDual>()?;

    Ok(folder_view.Application()?.cast()?)
  }
}

/// Creates a variant that holds a string.
///
/// The string has to be freed with `VariantClear`.
fn string_variant(value: &str) -> VARIANT {
  variant(
    VT_BSTR,
    VARIANT_0_0_0 {
      bstrVal: ManuallyDrop::new(BSTR::from(value)),
    },
  )
}

/// Creates a variant that holds an integer.
fn int_variant(value: i32) -> VARIANT {
  variant(VT_I4, VARIANT_0_0_0 { lVal: value })
}

/// Creates a variant from a type and a matching value.
fn variant(vt: VARENUM, value: VARIANT_0_0_0) -> VARIANT {
  VARIANT {
    Anonymous: VARIANT_0 {
      Anonymous: ManuallyDrop::new(VARIANT_0_0 {
        vt,
        wReserved1: 0,
        wReserved2: 0,
        wReserved3: 0,
        Anonymous: value,
      }),
    },
  }
}

/// Keeps COM initialized on the current thread until dropped.
///
/// Used instead of `COM_INIT`, since that uninitializes COM in a
/// thread-local destructor, which is prone to deadlocks for short-lived
/// threads.
struct ComGuard {
  needs_uninit: bool,
}

impl ComGuard {
  /// Initializes COM on the current thread.
  ///
  /// This is reference counted, and can be used on threads where COM is
  /// already initialized.
  fn new() -> Self {
    // SAFETY: Balanced by `CoUninitialize` on drop if successful. It fails
    // if COM is already initialized with a different threading model, in
    // which case COM is still usable.
    let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };

    Self {
      needs_uninit: result.is_ok(),
    }
  }
}

impl Drop for ComGuard {
  fn drop(&mut self) {
    if self.needs_uninit {
      // SAFETY: Balances the successful `CoInitializeEx` call in `new`.
      unsafe { CoUninitialize() };
    }
  }
}
