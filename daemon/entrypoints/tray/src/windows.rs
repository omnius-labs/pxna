//! The tray keeps one icon in the notification area, starts the daemon beside it, and applies
//! updates on the owner's request (design.md §9.4, §9.5).

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Write as _},
    mem::{size_of, zeroed},
    os::windows::{ffi::OsStrExt as _, process::CommandExt as _},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use velopack::{
    UpdateCheck, UpdateInfo, UpdateManager, VelopackApp,
    sources::{FileSource, GithubSource},
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree},
            LibraryLoader::GetModuleHandleW,
            Registry::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW},
            Threading::{CREATE_NO_WINDOW, CreateMutexW},
        },
        UI::{
            Shell::{
                FOLDERID_Pictures, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, SHGetKnownFolderPath, Shell_NotifyIconW,
                ShellExecuteW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
                GetWindowLongPtrW, IDI_APPLICATION, KillTimer, LoadIconW, MB_ICONERROR, MB_OK, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW, POINT, PostMessageW,
                PostQuitMessage, RegisterClassW, SW_SHOWNORMAL, SetForegroundWindow, SetTimer, SetWindowLongPtrW, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
                WM_APP, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
            },
        },
    },
    core::PCWSTR,
};

const APP_TITLE: &str = "Pxna";
const SITE_URL: &str = "http://127.0.0.1:6050/";
const CONFIG_DIR_NAME: &str = "Pxna";
const LOG_DIR_NAME: &str = "logs";
const LOG_NAME: &str = "daemon.log";
const PREVIOUS_LOG_NAME: &str = "daemon.previous.log";
const TRAY_LOG_NAME: &str = "tray.log";
const MUTEX_NAME: &str = "Local\\OmniusLabs.Pxna.tray";
const WINDOW_CLASS: &str = "PxnaTrayWindow";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Pxna";
const REPOSITORY: &str = "https://github.com/omnius-labs/pxna";

const TRAY_ID: u32 = 1;
const WM_TRAY: u32 = WM_APP + 1;
const WM_DAEMON_EXIT: u32 = WM_APP + 2;
const WM_UPDATE_CHECKED: u32 = WM_APP + 3;
const TIMER_UPDATE: usize = 1;
const FIRST_CHECK_MS: u32 = 60_000;
const CHECK_INTERVAL_MS: u32 = 24 * 60 * 60 * 1000;
const MONITOR_INTERVAL: Duration = Duration::from_millis(500);

/// The daemon finishes its shutdown within this deadline before the tray kills it (design.md §9.4).
const STOP_DEADLINE: Duration = Duration::from_secs(10);

const MENU_OPEN: usize = 1;
const MENU_EDIT_CONFIG: usize = 2;
const MENU_OPEN_FOLDER: usize = 3;
const MENU_RESTART: usize = 4;
const MENU_CHECK_UPDATES: usize = 5;
const MENU_APPLY_UPDATE: usize = 6;
const MENU_LOGIN: usize = 7;
const MENU_QUIT: usize = 8;

// omnius-lint:allow(free-fn) the entry point of this module, which main calls on Windows
pub fn run() -> std::process::ExitCode {
    // The hooks run before anything else, and Velopack exits the process once one of them returns.
    VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .on_after_install_fast_callback(|_| Login::enable())
        .on_before_uninstall_fast_callback(|_| Login::disable())
        .run();

    let Some(_guard) = Guard::acquire() else {
        // A second start opens the browser and leaves the running tray alone (design.md §9.4).
        Shell::open(SITE_URL);
        return std::process::ExitCode::SUCCESS;
    };

    if let Err(message) = App::start() {
        Shell::error(&message);
        return std::process::ExitCode::FAILURE;
    }

    Messages::loop_until_quit();
    std::process::ExitCode::SUCCESS
}

/// One tray per user, held by a named mutex that the OS releases when the process exits.
struct Guard(windows_sys::Win32::Foundation::HANDLE);

impl Guard {
    fn acquire() -> Option<Self> {
        let name = Wide::of(MUTEX_NAME);
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return None;
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            return None;
        }
        Some(Self(handle))
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct Messages;

impl Messages {
    fn loop_until_quit() {
        let mut message: MSG = unsafe { zeroed() };
        loop {
            let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
            if result <= 0 {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    unsafe extern "system" fn window(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match message {
            WM_TRAY => {
                if let Some(app) = unsafe { App::of(window) } {
                    match lparam as u32 {
                        WM_RBUTTONUP => app.open_menu(),
                        WM_LBUTTONUP => Shell::open(SITE_URL),
                        _ => {}
                    }
                }
                0
            }
            WM_DAEMON_EXIT => {
                if let Some(app) = unsafe { App::of(window) } {
                    app.daemon_exited();
                }
                0
            }
            WM_UPDATE_CHECKED => 0,
            WM_TIMER => {
                if let Some(app) = unsafe { App::of(window) } {
                    app.timer();
                }
                0
            }
            WM_DESTROY => {
                if let Some(app) = unsafe { App::of(window) } {
                    TrayIcon::remove(app);
                    app.daemon.lock().expect("the daemon lock is never poisoned").stop();
                }
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }
}

struct App {
    window: HWND,
    config_dir: PathBuf,
    log_dir: PathBuf,
    daemon: Arc<Mutex<Daemon>>,
    updates: Arc<Mutex<Updates>>,
}

impl App {
    /// Creates the window, the daemon, and the icon, and hangs the state on the window.
    fn start() -> Result<(), String> {
        unsafe {
            CoInitializeEx(null(), COINIT_APARTMENTTHREADED);
        }

        let config_dir = LocalAppData::path()?.join(CONFIG_DIR_NAME);
        let log_dir = config_dir.join(LOG_DIR_NAME);
        fs::create_dir_all(&log_dir).map_err(|error| format!("could not create {}: {error}", log_dir.display()))?;
        Config::ensure(&config_dir).map_err(|error| format!("could not write the configuration: {error}"))?;

        let window = Window::create().ok_or_else(|| "could not create the tray window".to_string())?;
        let app = Box::new(Self {
            window,
            config_dir,
            log_dir,
            daemon: Arc::new(Mutex::new(Daemon::new())),
            updates: Arc::new(Mutex::new(Updates::Idle)),
        });
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, Box::into_raw(app) as isize);
        }

        let app = unsafe { App::of(window) }.expect("the tray stores itself on its window");
        Daemon::start(&app.daemon, &app.config_dir, &app.log_dir, window);
        TrayIcon::add(app);
        unsafe {
            SetTimer(window, TIMER_UPDATE, FIRST_CHECK_MS, None);
        }
        Ok(())
    }

    /// The state hung on the window, or `None` while the window is still being created.
    unsafe fn of(window: HWND) -> Option<&'static mut Self> {
        unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Self).as_mut() }
    }

    fn open_menu(&mut self) {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }

        let update = self.updates.lock().expect("the update lock is never poisoned").clone();
        let login = Login::enabled();
        let mut entries: Vec<(usize, String, u32)> = vec![
            (MENU_OPEN, "Open Pxna".to_string(), MF_STRING),
            (MENU_EDIT_CONFIG, "Edit pxna.toml".to_string(), MF_STRING),
            (MENU_OPEN_FOLDER, "Open the data folder".to_string(), MF_STRING),
            (0, String::new(), MF_SEPARATOR),
            (MENU_RESTART, "Restart the daemon".to_string(), MF_STRING),
            (MENU_CHECK_UPDATES, "Check for updates".to_string(), MF_STRING),
        ];
        if let Updates::Available { info, .. } = &update {
            entries.push((MENU_APPLY_UPDATE, format!("Update to {}", info.TargetFullRelease.Version), MF_STRING));
        }
        entries.push((0, String::new(), MF_SEPARATOR));
        entries.push((MENU_LOGIN, "Start at login".to_string(), MF_STRING | if login { MF_CHECKED } else { 0 }));
        entries.push((0, String::new(), MF_SEPARATOR));
        entries.push((MENU_QUIT, "Quit".to_string(), MF_STRING));

        for (id, label, flags) in &entries {
            let label = Wide::of(label);
            unsafe {
                AppendMenuW(menu, *flags, *id, label.as_ptr());
            }
        }

        let mut point: POINT = unsafe { zeroed() };
        unsafe {
            GetCursorPos(&mut point);
            SetForegroundWindow(self.window);
        }
        let command = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, point.x, point.y, 0, self.window, null()) };
        unsafe {
            PostMessageW(self.window, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }

        if command != 0 {
            self.command(command as usize);
        }
    }

    fn command(&mut self, command: usize) {
        match command {
            MENU_OPEN => Shell::open(SITE_URL),
            MENU_EDIT_CONFIG => Shell::edit(&self.config_dir.join(Config::FILE_NAME)),
            MENU_OPEN_FOLDER => Shell::open(&self.config_dir),
            MENU_RESTART => {
                {
                    let mut daemon = self.daemon.lock().expect("the daemon lock is never poisoned");
                    daemon.stop();
                }
                Daemon::start(&self.daemon, &self.config_dir, &self.log_dir, self.window);
                TrayIcon::show(self, APP_TITLE);
            }
            MENU_CHECK_UPDATES => Updates::start(self.window, self.config_dir.clone(), self.log_dir.clone(), self.updates.clone()),
            MENU_APPLY_UPDATE => Updates::apply(self.log_dir.clone(), self.daemon.clone(), self.updates.clone()),
            MENU_LOGIN => {
                if Login::enabled() {
                    Login::disable();
                } else {
                    Login::enable();
                }
            }
            MENU_QUIT => unsafe {
                DestroyWindow(self.window);
            },
            _ => {}
        }
    }

    fn daemon_exited(&mut self) {
        TrayIcon::show(self, "Pxna: the daemon stopped");
        TrayIcon::notify(self, "The daemon stopped", "Pxna is not available until it is restarted from this menu.");
    }

    fn timer(&mut self) {
        unsafe {
            KillTimer(self.window, TIMER_UPDATE);
            SetTimer(self.window, TIMER_UPDATE, CHECK_INTERVAL_MS, None);
        }
        if !Config::check_disabled(&self.config_dir) {
            Updates::start(self.window, self.config_dir.clone(), self.log_dir.clone(), self.updates.clone());
        }
    }
}

struct Window;

impl Window {
    fn create() -> Option<HWND> {
        let class_name = Wide::of(WINDOW_CLASS);
        let title = Wide::of(APP_TITLE);
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(Messages::window),
                hInstance: instance,
                lpszClassName: class_name.as_ptr(),
                ..zeroed()
            };
            if RegisterClassW(&class) == 0 {
                return None;
            }
            let window = CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, null_mut(), null_mut(), instance, null());
            (!window.is_null()).then_some(window)
        }
    }
}

/// The notification icon, which is the only face of the tray.
struct TrayIcon;

impl TrayIcon {
    fn add(app: &App) {
        let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = app.window;
        data.uID = TRAY_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        Wide::copy(APP_TITLE, &mut data.szTip);
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &data);
        }
    }

    fn remove(app: &App) {
        let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = app.window;
        data.uID = TRAY_ID;
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }

    /// Changes the tooltip, so that the icon shows whether the daemon runs.
    fn show(app: &App, tooltip: &str) {
        let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = app.window;
        data.uID = TRAY_ID;
        data.uFlags = NIF_TIP;
        Wide::copy(tooltip, &mut data.szTip);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn notify(app: &App, title: &str, text: &str) {
        let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = app.window;
        data.uID = TRAY_ID;
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        Wide::copy(title, &mut data.szInfoTitle);
        Wide::copy(text, &mut data.szInfo);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
}

/// The daemon of this package, started beside the tray and stopped by closing its standard input.
struct Daemon {
    child: Option<std::process::Child>,
    stdin: Option<std::process::ChildStdin>,
}

impl Daemon {
    fn new() -> Self {
        Self { child: None, stdin: None }
    }

    /// Starts the daemon beside the tray with no console window and the log of this run, and watches it.
    fn start(daemon: &Arc<Mutex<Self>>, config_dir: &Path, log_dir: &Path, window: HWND) {
        let exe = match std::env::current_exe() {
            Ok(exe) => exe.with_file_name("pxna-daemon.exe"),
            Err(error) => {
                Tray::log(log_dir, &format!("could not find the daemon: {error}"));
                return;
            }
        };
        let mut state = daemon.lock().expect("the daemon lock is never poisoned");
        if state.child.is_some() {
            return;
        }
        let log = match Self::open_log(log_dir) {
            Ok(log) => log,
            Err(error) => {
                Tray::log(log_dir, &format!("could not open the daemon log: {error}"));
                return;
            }
        };
        let mut command = std::process::Command::new(&exe);
        command
            .arg("start")
            .arg("--config-dir")
            .arg(config_dir)
            .arg("--stop-on-stdin-close")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::from(log.try_clone().expect("a cloned log handle")))
            .stderr(std::process::Stdio::from(log))
            .creation_flags(CREATE_NO_WINDOW);
        match command.spawn() {
            Ok(mut child) => {
                state.stdin = child.stdin.take();
                state.child = Some(child);
            }
            Err(error) => {
                Tray::log(log_dir, &format!("could not start {}: {error}", exe.display()));
                return;
            }
        }
        drop(state);

        let daemon = daemon.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(MONITOR_INTERVAL);
                let exited = {
                    let mut state = daemon.lock().expect("the daemon lock is never poisoned");
                    match state.child.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(_)) => {
                                state.child = None;
                                true
                            }
                            Ok(None) => false,
                            Err(_) => {
                                state.child = None;
                                true
                            }
                        },
                        None => return,
                    }
                };
                if exited {
                    unsafe {
                        PostMessageW(window, WM_DAEMON_EXIT, 0, 0);
                    }
                    return;
                }
            }
        });
    }

    /// Closes the standard input, waits for the daemon to finish, and kills it only past the deadline.
    fn stop(&mut self) {
        self.stdin = None;
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let deadline = Instant::now() + STOP_DEADLINE;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
                _ => {
                    _ = child.kill();
                    _ = child.wait();
                    break;
                }
            }
        }
        self.child = None;
    }

    /// Moves the log of the previous run aside, so that this run starts a fresh file.
    fn open_log(log_dir: &Path) -> io::Result<File> {
        let log = log_dir.join(LOG_NAME);
        if log.exists() {
            let previous = log_dir.join(PREVIOUS_LOG_NAME);
            _ = fs::remove_file(&previous);
            _ = fs::rename(&log, &previous);
        }
        fs::OpenOptions::new().create(true).append(true).open(log)
    }
}

/// The tray's own log, for what happens before the daemon writes its own.
struct Tray;

impl Tray {
    fn log(log_dir: &Path, line: &str) {
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log_dir.join(TRAY_LOG_NAME)) {
            _ = writeln!(file, "{line}");
        }
    }
}

/// Creates the configuration on the first start and reads the one setting the tray needs.
struct Config;

impl Config {
    const FILE_NAME: &str = "pxna.toml";

    fn ensure(config_dir: &Path) -> io::Result<()> {
        let path = config_dir.join(Self::FILE_NAME);
        if path.exists() {
            return Ok(());
        }
        let pictures = KnownFolder::pictures().unwrap_or_default();
        let text = format!(
            r#"[core]
listen_addr = "127.0.0.1:6050"
state_dir = "state"

[logging]
level = "info"
json = false

[[libraries]]
id = "pictures"
name = "Pictures"
path = "{}"
readonly = true
"#,
            Toml::escape(&pictures)
        );
        fs::write(path, text)
    }

    /// `[update] check = false` turns the check off, as it does for the daemon (design.md §9.5).
    fn check_disabled(config_dir: &Path) -> bool {
        let Ok(text) = fs::read_to_string(config_dir.join(Self::FILE_NAME)) else {
            return false;
        };
        toml::from_str::<ConfigFile>(&text).map(|file| !file.update.check).unwrap_or(false)
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ConfigFile {
    update: UpdateSection,
}

#[derive(Deserialize)]
#[serde(default)]
struct UpdateSection {
    check: bool,
}

impl Default for UpdateSection {
    fn default() -> Self {
        Self { check: true }
    }
}

/// Turns a Windows path into a value of a TOML basic string.
struct Toml;

impl Toml {
    fn escape(value: &str) -> String {
        value.replace('\\', "\\\\").replace('"', "\\\"")
    }
}

struct LocalAppData;

impl LocalAppData {
    fn path() -> Result<PathBuf, String> {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).ok_or_else(|| "LOCALAPPDATA is not set".to_string())
    }
}

/// The Pictures folder, through the known-folder API rather than the user profile path.
struct KnownFolder;

impl KnownFolder {
    fn pictures() -> Option<String> {
        unsafe {
            let mut path = null_mut();
            if SHGetKnownFolderPath(&FOLDERID_Pictures, 0, null_mut(), &mut path) != 0 {
                return None;
            }
            let mut length = 0;
            while *path.add(length) != 0 {
                length += 1;
            }
            let value = String::from_utf16_lossy(std::slice::from_raw_parts(path, length));
            CoTaskMemFree(path as _);
            Some(value)
        }
    }
}

/// The login entry of this user, which the install hook adds and the uninstall hook removes.
struct Login;

impl Login {
    fn enable() {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let value: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
        let name = Wide::of(RUN_VALUE);
        let key_path = Wide::of(RUN_KEY);
        unsafe {
            let mut key = null_mut();
            if RegCreateKeyExW(HKEY_CURRENT_USER, key_path.as_ptr(), 0, null(), 0, KEY_SET_VALUE, null(), &mut key, null_mut()) != 0 {
                return;
            }
            RegSetValueExW(key, name.as_ptr(), 0, REG_SZ, value.as_ptr() as *const u8, (value.len() * 2) as u32);
            RegCloseKey(key);
        }
    }

    fn disable() {
        let name = Wide::of(RUN_VALUE);
        let key_path = Wide::of(RUN_KEY);
        unsafe {
            let mut key = null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, key_path.as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
                return;
            }
            RegDeleteValueW(key, name.as_ptr());
            RegCloseKey(key);
        }
    }

    fn enabled() -> bool {
        let name = Wide::of(RUN_VALUE);
        let key_path = Wide::of(RUN_KEY);
        unsafe {
            let mut key = null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, key_path.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != 0 {
                return false;
            }
            let mut size = 0;
            let found = RegQueryValueExW(key, name.as_ptr(), null(), null_mut(), null_mut(), &mut size) == 0;
            RegCloseKey(key);
            found
        }
    }
}

/// What the update check knows: nothing yet, or a release the owner may apply.
#[derive(Clone)]
enum Updates {
    Idle,
    Available { info: UpdateInfo, manager: Arc<UpdateManager> },
}

impl Updates {
    fn manager() -> Result<UpdateManager, String> {
        match std::env::var_os("PXNA_TRAY_UPDATE_FEED") {
            Some(feed) => UpdateManager::new(FileSource::new(PathBuf::from(feed)), None, None),
            None => UpdateManager::new(GithubSource::new(REPOSITORY, None, false), None, None),
        }
        .map_err(|error| error.to_string())
    }

    /// Checks in the background, so that the notification area keeps answering while the network is slow.
    fn start(window: HWND, config_dir: PathBuf, log_dir: PathBuf, updates: Arc<Mutex<Updates>>) {
        let _ = config_dir;
        thread::spawn(move || {
            let manager = match Self::manager() {
                Ok(manager) => Arc::new(manager),
                Err(error) => {
                    Tray::log(&log_dir, &format!("the update check is unavailable: {error}"));
                    return;
                }
            };
            let state = match manager.check_for_updates() {
                Ok(UpdateCheck::UpdateAvailable(info)) => Updates::Available { info: *info, manager },
                Ok(_) => Updates::Idle,
                Err(error) => {
                    Tray::log(&log_dir, &format!("the update check failed: {error}"));
                    Updates::Idle
                }
            };
            *updates.lock().expect("the update lock is never poisoned") = state;
            unsafe {
                PostMessageW(window, WM_UPDATE_CHECKED, 0, 0);
            }
        });
    }

    /// Downloads the release, stops the daemon, and lets Velopack apply it and restart the tray.
    fn apply(log_dir: PathBuf, daemon: Arc<Mutex<Daemon>>, updates: Arc<Mutex<Updates>>) {
        let state = updates.lock().expect("the update lock is never poisoned").clone();
        let Updates::Available { info, manager } = state else {
            return;
        };
        thread::spawn(move || {
            if let Err(error) = manager.download_updates(&info, None) {
                Tray::log(&log_dir, &format!("the update could not be downloaded: {error}"));
                return;
            }
            daemon.lock().expect("the daemon lock is never poisoned").stop();
            if let Err(error) = manager.apply_updates_and_restart(&info.TargetFullRelease) {
                Tray::log(&log_dir, &format!("the update could not be applied: {error}"));
            }
        });
    }
}

struct Shell;

impl Shell {
    fn open(target: impl AsRef<OsStr>) {
        Self::execute("open", target.as_ref(), None);
    }

    fn edit(path: &Path) {
        Self::execute("open", OsStr::new("notepad.exe"), Some(path));
    }

    fn execute(operation: &str, target: &OsStr, argument: Option<&Path>) {
        let operation = Wide::of(operation);
        let target = Wide::of_os(target);
        let argument = argument.map(Wide::of_path);
        unsafe {
            ShellExecuteW(
                null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                argument.as_ref().map_or(null(), |value| value.as_ptr()),
                null(),
                SW_SHOWNORMAL,
            );
        }
    }

    fn error(message: &str) {
        let text = Wide::of(message);
        let title = Wide::of(APP_TITLE);
        unsafe {
            MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }
}

/// A NUL-terminated UTF-16 buffer for the wide Win32 calls.
struct Wide(Vec<u16>);

impl Wide {
    fn of(text: &str) -> Self {
        Self(text.encode_utf16().chain([0]).collect())
    }

    fn of_os(value: &OsStr) -> Self {
        Self(value.encode_wide().chain([0]).collect())
    }

    fn of_path(path: &Path) -> Self {
        Self::of_os(path.as_os_str())
    }

    fn copy(text: &str, buffer: &mut [u16]) {
        let value = Self::of(text);
        let length = value.0.len().min(buffer.len());
        buffer[..length].copy_from_slice(&value.0[..length]);
        buffer[length - 1] = 0;
    }

    fn as_ptr(&self) -> PCWSTR {
        self.0.as_ptr()
    }
}
