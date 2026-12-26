//! Launches and selects Reliquary Archiver on Windows and probes local export readiness.

use std::{
    ffi::{OsStr, OsString},
    fs, io,
    net::{SocketAddr, TcpStream},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr,
    sync::Mutex,
    time::Duration,
};

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_CANCELLED, GetLastError, HANDLE, WAIT_TIMEOUT},
    System::Threading::WaitForSingleObject,
    UI::{
        Controls::Dialogs::{
            CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
            OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        Shell::{IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

const SETTINGS: &str = "archiver-path.json";
const BUNDLED_DIRECTORY: &str = "archiver-v0.20.0";
const BUNDLED_FILENAME: &str = "reliquary-archiver-pktmon-x64.exe";
const EXPORT_PORT: u16 = 23313;
const BUNDLED_ARGS: &[&str] = &["--no-update", "--websocket-port", "23313"];
const BUNDLED_LICENSE: &[u8] = include_bytes!("../third-party/reliquary-archiver/LICENSE");
#[cfg(bundled_archiver)]
const BUNDLED_PROGRAM: Option<&[u8]> = Some(include_bytes!(
    "../../.archiver/reliquary-archiver-pktmon-x64.exe"
));
#[cfg(not(bundled_archiver))]
const BUNDLED_PROGRAM: Option<&[u8]> = None;

struct ElevatedHandle(HANDLE);

// SAFETY: Windows kernel process handles can be queried and closed from any thread.
unsafe impl Send for ElevatedHandle {}

impl Drop for ElevatedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is an owned process handle returned by `ShellExecuteExW`.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

enum LaunchedProcess {
    Child(Child),
    Elevated(ElevatedHandle),
}

impl LaunchedProcess {
    fn is_running(&mut self) -> bool {
        match self {
            Self::Child(child) => child.try_wait().ok().is_some_and(|status| status.is_none()),
            // SAFETY: `handle.0` is a valid process handle owned by `ElevatedHandle`.
            Self::Elevated(handle) => unsafe { WaitForSingleObject(handle.0, 0) == WAIT_TIMEOUT },
        }
    }
}

#[derive(Default)]
pub(crate) struct ArchiverLauncher(Mutex<Option<LaunchedProcess>>);

#[derive(Debug, Serialize)]
pub(crate) struct ArchiverStatus {
    process_running: bool,
    port_listening: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LaunchError {
    DialogFailed,
    InvalidProgram,
    LaunchFailed,
    ElevationCanceled,
    BundledUnavailable,
    SettingsUnavailable,
}

#[tauri::command]
pub(crate) async fn archiver_open(window: WebviewWindow) -> Result<(), LaunchError> {
    let owner = window.hwnd().map_err(|_| LaunchError::LaunchFailed)?.0 as isize;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let directory = app
            .path()
            .app_local_data_dir()
            .map_err(|_| LaunchError::LaunchFailed)?;
        app.state::<ArchiverLauncher>().open(&directory, owner)
    })
    .await
    .map_err(|_| LaunchError::LaunchFailed)?
}

#[tauri::command]
pub(crate) async fn archiver_status(app: AppHandle) -> ArchiverStatus {
    tauri::async_runtime::spawn_blocking(move || ArchiverStatus {
        process_running: app.state::<ArchiverLauncher>().is_running(),
        port_listening: is_export_port_listening(),
    })
    .await
    .unwrap_or(ArchiverStatus {
        process_running: false,
        port_listening: false,
    })
}

#[tauri::command]
pub(crate) async fn archiver_choose(window: WebviewWindow) -> Result<bool, LaunchError> {
    let owner = window.hwnd().map_err(|_| LaunchError::DialogFailed)?.0 as isize;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let directory = app
            .path()
            .app_local_data_dir()
            .map_err(|_| LaunchError::SettingsUnavailable)?;
        let Some(path) = choose_program(owner)? else {
            return Ok(false);
        };
        if !is_archiver(&path) {
            return Err(LaunchError::InvalidProgram);
        }
        let bytes = serde_json::to_vec(&path).map_err(|_| LaunchError::SettingsUnavailable)?;
        fs::create_dir_all(&directory)
            .and_then(|()| replace_file(&directory.join(SETTINGS), &bytes))
            .map_err(|_| LaunchError::SettingsUnavailable)?;
        Ok(true)
    })
    .await
    .map_err(|_| LaunchError::DialogFailed)?
}

impl ArchiverLauncher {
    fn open(&self, directory: &Path, owner: isize) -> Result<(), LaunchError> {
        let mut launched = self.0.lock().map_err(|_| LaunchError::LaunchFailed)?;
        if let Some(process) = launched.as_mut() {
            if process.is_running() {
                return Ok(());
            }
            *launched = None;
        }
        let (path, bundled) = match configured_program(directory) {
            Some(path) => (path, false),
            None => (install_bundled_program(directory)?, true),
        };
        let parent = path.parent().ok_or(LaunchError::InvalidProgram)?;
        let args = launch_args(bundled);
        let elevate = needs_elevation(&path, bundled);
        if elevate && !is_elevated() {
            *launched = spawn_elevated(&path, parent, args, owner)?;
            return Ok(());
        }
        let mut command = Command::new(&path);
        command.current_dir(parent).args(args);
        if elevate {
            // PktMon treats EOF as consent to show the Windows elevation prompt.
            command.stdin(Stdio::null());
        }
        let child = command.spawn().map_err(|_| LaunchError::LaunchFailed)?;
        *launched = Some(LaunchedProcess::Child(child));
        Ok(())
    }

    fn is_running(&self) -> bool {
        let Ok(mut launched) = self.0.lock() else {
            return false;
        };
        let Some(process) = launched.as_mut() else {
            return false;
        };
        if process.is_running() {
            true
        } else {
            *launched = None;
            false
        }
    }
}

fn launch_args(bundled: bool) -> &'static [&'static str] {
    if bundled { BUNDLED_ARGS } else { &[] }
}

fn needs_elevation(path: &Path, bundled: bool) -> bool {
    bundled
        || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().contains("pktmon"))
}

fn is_elevated() -> bool {
    // SAFETY: Queries the current process token elevation status via Win32 Shell API.
    unsafe { IsUserAnAdmin() != 0 }
}

fn encode_wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn format_parameters(args: &[&str]) -> Option<Vec<u16>> {
    if args.is_empty() {
        return None;
    }
    let joined = args.join(" ");
    Some(encode_wide(OsStr::new(&joined)))
}

fn spawn_elevated(
    path: &Path,
    parent: &Path,
    args: &[&str],
    owner: isize,
) -> Result<Option<LaunchedProcess>, LaunchError> {
    let verb = encode_wide(OsStr::new("runas"));
    let file = encode_wide(path.as_os_str());
    let directory = encode_wide(parent.as_os_str());
    let parameters = format_parameters(args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: owner as _,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: parameters.as_ref().map_or(ptr::null(), Vec::as_ptr),
        lpDirectory: directory.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: All UTF-16 buffers are NUL-terminated and outlive the synchronous call.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // SAFETY: Reads the thread-local Win32 error set by `ShellExecuteExW`.
        let error = unsafe { GetLastError() };
        return Err(if error == ERROR_CANCELLED {
            LaunchError::ElevationCanceled
        } else {
            LaunchError::LaunchFailed
        });
    }
    Ok(
        (!info.hProcess.is_null())
            .then(|| LaunchedProcess::Elevated(ElevatedHandle(info.hProcess))),
    )
}

fn is_export_port_listening() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], EXPORT_PORT));
    TcpStream::connect_timeout(&address, Duration::from_millis(250)).is_ok()
}

fn configured_program(directory: &Path) -> Option<PathBuf> {
    let json = fs::read(directory.join(SETTINGS)).ok()?;
    serde_json::from_slice::<PathBuf>(&json)
        .ok()
        .filter(|path| is_archiver(path))
}

fn install_bundled_program(directory: &Path) -> Result<PathBuf, LaunchError> {
    let bytes = BUNDLED_PROGRAM.ok_or(LaunchError::BundledUnavailable)?;
    let directory = directory.join(BUNDLED_DIRECTORY);
    let program = directory.join(BUNDLED_FILENAME);
    fs::create_dir_all(&directory)
        .and_then(|()| install_file(&directory.join("LICENSE"), BUNDLED_LICENSE))
        .and_then(|()| install_file(&program, bytes))
        .map_err(|_| LaunchError::BundledUnavailable)?;
    Ok(program)
}

fn install_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let matches = || fs::read(path).is_ok_and(|installed| installed == bytes);
    if matches() {
        return Ok(());
    }
    // Another simulator instance may finish installing and launch the same file first.
    replace_file(path, bytes).or_else(|error| if matches() { Ok(()) } else { Err(error) })
}

fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let pending = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = fs::write(&pending, bytes).and_then(|()| fs::rename(&pending, path));
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

fn is_archiver(path: &Path) -> bool {
    path.is_absolute()
        && path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                let name = name.to_ascii_lowercase();
                name == "reliquary-archiver.exe"
                    || (name.starts_with("reliquary-archiver-") && name.ends_with(".exe"))
            })
}

fn choose_program(owner: isize) -> Result<Option<PathBuf>, LaunchError> {
    let mut file = vec![0_u16; 32_768];
    let filter: Vec<_> = "Reliquary Archiver\0reliquary-archiver*.exe\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<_> = "选择 Reliquary Archiver 程序\0".encode_utf16().collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFilter: filter.as_ptr(),
        lpstrTitle: title.as_ptr(),
        lpstrFile: file.as_mut_ptr(),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..OPENFILENAMEW::default()
    };
    // SAFETY: The title and filter are NUL-terminated. All buffers outlive the synchronous
    // call, and the only writable buffer is allocated for nMaxFile UTF-16 code units.
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        let end = file
            .iter()
            .position(|unit| *unit == 0)
            .ok_or(LaunchError::DialogFailed)?;
        return Ok(Some(PathBuf::from(OsString::from_wide(&file[..end]))));
    }
    // SAFETY: Queries the result of the common dialog on the same thread.
    if unsafe { CommDlgExtendedError() } == 0 {
        Ok(None)
    } else {
        Err(LaunchError::DialogFailed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench_tests::TestData;

    #[test]
    fn reads_only_existing_archiver_overrides() {
        let data = TestData::in_directory(Path::new(env!("CARGO_MANIFEST_DIR")));
        let directory = data.path();
        let settings = directory.join(SETTINGS);
        let program = directory.join("reliquary-archiver-custom.exe");
        replace_file(&settings, &serde_json::to_vec(&program).unwrap()).unwrap();
        assert!(configured_program(directory).is_none());

        fs::write(&program, b"fixture").unwrap();
        assert_eq!(configured_program(directory), Some(program));

        replace_file(&settings, b"invalid JSON").unwrap();
        assert!(configured_program(directory).is_none());
    }

    #[test]
    fn detects_elevation_and_launch_arguments() {
        assert!(needs_elevation(
            Path::new("C:/x/reliquary-archiver.exe"),
            true
        ));
        assert!(needs_elevation(
            Path::new("C:/x/reliquary-archiver-pktmon-x64.exe"),
            false
        ));
        assert!(!needs_elevation(
            Path::new("C:/x/reliquary-archiver-pcap-x64.exe"),
            false
        ));
        assert!(!needs_elevation(
            Path::new("C:/x/reliquary-archiver.exe"),
            false
        ));

        assert_eq!(launch_args(true), BUNDLED_ARGS);
        assert!(launch_args(false).is_empty());

        assert!(format_parameters(&[]).is_none());
        let wide = format_parameters(BUNDLED_ARGS).unwrap();
        assert_eq!(wide.last(), Some(&0));
        let decoded = OsString::from_wide(&wide[..wide.len() - 1]);
        assert_eq!(decoded, "--no-update --websocket-port 23313");
    }

    #[cfg(bundled_archiver)]
    #[test]
    fn installs_and_repairs_the_bundled_program_with_its_license() {
        let data = TestData::in_directory(Path::new(env!("CARGO_MANIFEST_DIR")));
        let directory = data.path();
        assert!(configured_program(directory).is_none());
        let program = install_bundled_program(directory).unwrap();
        assert_eq!(
            program,
            directory.join(BUNDLED_DIRECTORY).join(BUNDLED_FILENAME)
        );
        assert_eq!(
            fs::read(program.with_file_name("LICENSE")).unwrap(),
            BUNDLED_LICENSE
        );
        let expected = BUNDLED_PROGRAM.unwrap();
        assert_eq!(fs::read(&program).unwrap(), expected);
        fs::write(&program, b"incomplete copy").unwrap();
        assert_eq!(install_bundled_program(directory).unwrap(), program);
        assert_eq!(fs::read(&program).unwrap(), expected);
    }
}
