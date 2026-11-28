use anyhow::{Context as _, Result, ensure};
use gpui::{Image, ImageFormat, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HMODULE, HWND, LPARAM,
        LRESULT, POINT, RECT, WPARAM,
    },
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    System::{
        LibraryLoader::{
            FindResourceW, GetModuleHandleW, LoadResource, LockResource, SizeofResource,
        },
        Threading::CreateMutexW,
    },
    UI::{
        Controls::{LIM_SMALL, LoadIconMetric},
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi,
            SetProcessDpiAwarenessContext,
        },
        Shell::{
            DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
            RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
        },
        WindowsAndMessaging::*,
    },
};
use windows::core::{HSTRING, PCWSTR, w};

const TRAY: u32 = WM_APP + 190;
pub(crate) const PIN: u32 = WM_APP + 191;
pub(crate) const COMPACT: u32 = WM_APP + 192;
pub(crate) const MIN_WIDTH: f32 = 320.0;
pub(crate) const MIN_HEIGHT: f32 = 290.0;
const COMPACT_HEIGHT: f32 = 82.0;
// Resource group 1 in dashboard.rc is also GPUI's Windows class icon.
const DASHBOARD_ICON: PCWSTR = PCWSTR(1 as *const u16);

pub(crate) fn setup_dpi() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub(crate) fn title_icon() -> Option<Arc<Image>> {
    let module = unsafe { GetModuleHandleW(None) }.ok()?;
    let group = icon_resource(module, DASHBOARD_ICON, RT_GROUP_ICON)?;
    let frame =
        unsafe { LookupIconIdFromDirectoryEx(group.as_ptr(), true, 32, 32, LR_DEFAULTCOLOR) };
    let png = icon_resource(module, PCWSTR(frame as *const u16), RT_ICON)?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}

fn icon_resource(module: HMODULE, name: PCWSTR, kind: PCWSTR) -> Option<Vec<u8>> {
    unsafe {
        let resource = FindResourceW(Some(module), name, kind);
        if resource.is_invalid() {
            return None;
        }
        let size = SizeofResource(Some(module), resource) as usize;
        let data = LockResource(LoadResource(Some(module), resource).ok()?);
        if data.is_null() || size == 0 {
            return None;
        }
        // The resource stays mapped in the executable while we copy its bytes.
        Some(std::slice::from_raw_parts(data.cast(), size).to_vec())
    }
}

pub(crate) struct Instance {
    mutex: HANDLE,
    property: HSTRING,
    activation: u32,
}

struct Search<'a> {
    property: &'a HSTRING,
    found: Option<HWND>,
}

unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
    let search = unsafe { &mut *(data.0 as *mut Search<'_>) };
    if !unsafe { GetPropW(hwnd, search.property) }.is_invalid() {
        search.found = Some(hwnd);
        return false.into();
    }
    true.into()
}

impl Instance {
    pub fn claim(name: &str) -> Result<Option<Self>> {
        let qualified = format!("CindyDashboard.GPUI.{name}");
        let mutex =
            unsafe { CreateMutexW(None, false, &HSTRING::from(format!("Local\\{qualified}"))) }
                .context("无法打开 Dashboard 实例互斥量")?;
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let property = HSTRING::from(&qualified);
        let activation = unsafe { RegisterWindowMessageW(&property) };
        let instance = Self {
            mutex,
            property,
            activation,
        };
        ensure!(activation != 0, "无法注册 Dashboard 唤回消息");
        if !already_exists {
            return Ok(Some(instance));
        }

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut search = Search {
                property: &instance.property,
                found: None,
            };
            let _ =
                unsafe { EnumWindows(Some(find_window), LPARAM(&mut search as *mut _ as isize)) };
            if let Some(hwnd) = search.found {
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    let _ = AllowSetForegroundWindow(pid);
                    PostMessageW(Some(hwnd), activation, WPARAM(0), LPARAM(0))?;
                }
                return Ok(None);
            }
            ensure!(
                Instant::now() < deadline,
                "现有 Dashboard 尚未创建窗口，请稍后重试"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.mutex) };
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Geometry {
    position: Option<(i32, i32)>,
    pub width: f32,
    pub height: f32,
    pub pinned: bool,
    pub compact: bool,
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            position: None,
            width: 420.0,
            height: 700.0,
            pinned: true,
            compact: false,
        }
    }
}

impl Geometry {
    pub fn load(path: &Path) -> Self {
        let mut saved: Self = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        saved.width = saved.width.clamp(MIN_WIDTH, 4096.0);
        saved.height = saved.height.clamp(MIN_HEIGHT, 4096.0);
        saved
    }
}

struct State {
    geometry: Cell<Geometry>,
    file: PathBuf,
    tray: Cell<bool>,
    quitting: Cell<bool>,
    window_icons: RefCell<WindowIcons>,
    tray_icon: Icon,
    property: HSTRING,
    activation: u32,
    taskbar_created: u32,
    title: Vec<u16>,
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

struct WindowIcons {
    small: Icon,
    large: Icon,
}

impl WindowIcons {
    fn load(module: HINSTANCE, dpi: u32) -> Result<Self> {
        let load = |width, height| unsafe {
            LoadImageW(
                Some(module),
                DASHBOARD_ICON,
                IMAGE_ICON,
                GetSystemMetricsForDpi(width, dpi),
                GetSystemMetricsForDpi(height, dpi),
                LR_DEFAULTCOLOR,
            )
            .map(|handle| Icon(HICON(handle.0)))
        };
        Ok(Self {
            small: load(SM_CXSMICON, SM_CYSMICON).context("无法加载 Dashboard 小窗口图标")?,
            large: load(SM_CXICON, SM_CYICON).context("无法加载 Dashboard 大窗口图标")?,
        })
    }

    fn apply(&self, hwnd: HWND) {
        for (size, icon) in [(ICON_SMALL, &self.small), (ICON_BIG, &self.large)] {
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(size as usize)),
                    Some(LPARAM(icon.0.0 as isize)),
                );
            }
        }
    }
}

fn dpi(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

fn apply_geometry(hwnd: HWND, geometry: Geometry, on_launch: bool) {
    let scale = dpi(hwnd);
    let height = if geometry.compact {
        COMPACT_HEIGHT
    } else {
        geometry.height
    };
    let mut width = (geometry.width * scale).round() as i32;
    let mut height = (height * scale).round() as i32;
    let mut work = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut window_rect = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut window_rect) };
    let position = if on_launch {
        geometry.position
    } else {
        Some((window_rect.left, window_rect.top))
    };
    let anchor = position.map_or(POINT::default(), |(x, y)| POINT { x, y });
    let monitor = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
    let mut out = position.unwrap_or((window_rect.left, window_rect.top));
    if unsafe { GetMonitorInfoW(monitor, &mut work) }.as_bool() {
        let area = work.rcWork;
        width = width.min(area.right - area.left);
        height = height.min(area.bottom - area.top);
        let (left, top) = position.unwrap_or((area.right - width - 16, area.top + 16));
        out = (
            left.clamp(area.left, area.right - width),
            top.clamp(area.top, area.bottom - height),
        );
    }
    let after = if geometry.pinned {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(after),
            out.0,
            out.1,
            width,
            height,
            SWP_NOACTIVATE,
        )
    };
}

impl State {
    fn save(&self, hwnd: HWND) {
        if unsafe { IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() } {
            return;
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
            return;
        }
        let scale = dpi(hwnd);
        let mut geometry = self.geometry.get();
        geometry.position = Some((rect.left, rect.top));
        if !geometry.compact {
            geometry.width = (rect.right - rect.left) as f32 / scale;
            geometry.height = (rect.bottom - rect.top) as f32 / scale;
        }
        self.geometry.set(geometry);
        if let Ok(bytes) = serde_json::to_vec_pretty(&geometry) {
            let temporary = self.file.with_extension("tmp");
            if fs::write(&temporary, bytes).is_ok() {
                let _ = fs::rename(temporary, &self.file);
            }
        }
    }

    fn icon(&self, hwnd: HWND) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: self.tray_icon.0,
            ..Default::default()
        };
        let len = self.title.len().min(data.szTip.len() - 1);
        data.szTip[..len].copy_from_slice(&self.title[..len]);
        data
    }

    fn add_tray(&self, hwnd: HWND) {
        self.tray
            .set(unsafe { Shell_NotifyIconW(NIM_ADD, &self.icon(hwnd)) }.as_bool());
        if !self.tray.get() && !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            show(hwnd);
        }
    }
}

fn show(hwnd: HWND) {
    let state = if unsafe { IsIconic(hwnd) }.as_bool() {
        SW_RESTORE
    } else {
        SW_SHOW
    };
    unsafe {
        let _ = ShowWindow(hwnd, state);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn tray_menu(hwnd: HWND) -> i32 {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("打开"));
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("退出"));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let result = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0;
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        result
    }
}

fn resize_border(hwnd: HWND, screen_point: LPARAM, compact: bool) -> Option<u32> {
    if unsafe { IsZoomed(hwnd) }.as_bool() {
        return None;
    }
    let x = screen_point.0 as i16 as i32;
    let y = (screen_point.0 >> 16) as i16 as i32;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    // Include the visible edge as well as the invisible DWM frame. Give these
    // pixels to Windows before GPUI checks its draggable client title bar.
    let edge = (9.0 * dpi(hwnd)).ceil() as i32;
    let side = if x < rect.left + edge {
        HTLEFT
    } else if x >= rect.right - edge {
        HTRIGHT
    } else {
        HTCLIENT
    };
    let vertical = if compact {
        HTCLIENT
    } else if y < rect.top + edge {
        HTTOP
    } else if y >= rect.bottom - edge {
        HTBOTTOM
    } else {
        HTCLIENT
    };
    match (side, vertical) {
        (HTLEFT, HTTOP) => Some(HTTOPLEFT),
        (HTRIGHT, HTTOP) => Some(HTTOPRIGHT),
        (HTLEFT, HTBOTTOM) => Some(HTBOTTOMLEFT),
        (HTRIGHT, HTBOTTOM) => Some(HTBOTTOMRIGHT),
        (HTCLIENT, HTCLIENT) => None,
        (HTCLIENT, vertical) => Some(vertical),
        (side, _) => Some(side),
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const State) };
    if message == state.activation {
        show(hwnd);
        return LRESULT(0);
    }
    if message == state.taskbar_created {
        state.add_tray(hwnd);
        return LRESULT(0);
    }
    match message {
        WM_DPICHANGED => {
            let dpi = u32::from(wparam.0 as u16);
            if let Ok(module) = unsafe { GetModuleHandleW(None) }
                && let Ok(icons) = WindowIcons::load(module.into(), dpi)
            {
                icons.apply(hwnd);
                state.window_icons.replace(icons);
            }
        }
        WM_NCHITTEST => {
            if let Some(edge) = resize_border(hwnd, lparam, state.geometry.get().compact) {
                return LRESULT(edge as isize);
            }
        }
        TRAY => match lparam.0 as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => show(hwnd),
            WM_RBUTTONUP => match tray_menu(hwnd) {
                1 => show(hwnd),
                2 => {
                    state.quitting.set(true);
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                }
                _ => {}
            },
            _ => {}
        },
        WM_CLOSE => {
            state.save(hwnd);
            if state.tray.get() && !state.quitting.get() {
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                return LRESULT(0);
            }
        }
        WM_EXITSIZEMOVE => state.save(hwnd),
        PIN => {
            let mut geometry = state.geometry.get();
            geometry.pinned = wparam.0 != 0;
            state.geometry.set(geometry);
            let after = if geometry.pinned {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
            state.save(hwnd);
        }
        COMPACT => {
            state.save(hwnd);
            let mut geometry = state.geometry.get();
            if unsafe { IsZoomed(hwnd) }.as_bool() {
                let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
            }
            geometry.compact = wparam.0 != 0;
            state.geometry.set(geometry);
            apply_geometry(hwnd, geometry, false);
            state.save(hwnd);
        }
        WM_GETMINMAXINFO if state.geometry.get().compact => {
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            let limits = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            let height = (COMPACT_HEIGHT * dpi(hwnd)).round() as i32;
            limits.ptMinTrackSize.y = height;
            limits.ptMaxTrackSize.y = height;
            return result;
        }
        WM_NCDESTROY => unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &state.icon(hwnd));
            let _ = RemovePropW(hwnd, &state.property);
            let _ = RemoveWindowSubclass(hwnd, Some(subclass), id);
            let result = DefSubclassProc(hwnd, message, wparam, lparam);
            drop(Box::from_raw(data as *mut State));
            return result;
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

pub(crate) fn attach(
    window: &Window,
    instance: &Instance,
    geometry: Geometry,
    file: PathBuf,
    title: &str,
) -> Result<()> {
    let hwnd = window_hwnd(window)?;
    let module = unsafe { GetModuleHandleW(None) }?.into();
    let window_icons = WindowIcons::load(module, unsafe { GetDpiForWindow(hwnd) }.max(96))?;
    let tray_icon = Icon(
        unsafe { LoadIconMetric(Some(module), DASHBOARD_ICON, LIM_SMALL) }
            .context("无法加载 Dashboard 托盘图标")?,
    );
    let state = Box::new(State {
        geometry: Cell::new(geometry),
        file,
        tray: Cell::new(false),
        quitting: Cell::new(false),
        window_icons: RefCell::new(window_icons),
        tray_icon,
        property: instance.property.clone(),
        activation: instance.activation,
        taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        title: title.encode_utf16().collect(),
    });
    let state = Box::into_raw(state);
    // The subclass (on GPUI's UI thread) owns this allocation until WM_NCDESTROY.
    if !unsafe { SetWindowSubclass(hwnd, Some(subclass), 1, state as usize) }.as_bool() {
        unsafe { drop(Box::from_raw(state)) };
        anyhow::bail!("无法注册 Dashboard 窗口回调");
    }
    unsafe {
        SetPropW(
            hwnd,
            &instance.property,
            Some(HANDLE(1usize as *mut c_void)),
        )?;
        (&*state).window_icons.borrow().apply(hwnd);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let style = (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
        let _ = ShowWindow(hwnd, SW_HIDE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style as isize);
        apply_geometry(hwnd, geometry, true);
        (&*state).add_tray(hwnd);
    }
    show(hwnd);
    Ok(())
}

fn window_hwnd(window: &Window) -> Result<HWND> {
    let handle = HasWindowHandle::window_handle(window)
        .map_err(|error| anyhow::anyhow!("无法获取 Windows 窗口句柄：{error:?}"))?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        anyhow::bail!("GPUI 未创建 Windows 窗口");
    };
    Ok(HWND(handle.hwnd.get() as *mut c_void))
}

pub(crate) fn post(window: &Window, message: u32, setting: bool) {
    if let Ok(hwnd) = window_hwnd(window) {
        let _ = unsafe { PostMessageW(Some(hwnd), message, WPARAM(setting as usize), LPARAM(0)) };
    }
}

pub(crate) fn report_error(message: &str) {
    let _ = unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("Cindy Dashboard"),
            MB_OK | MB_ICONERROR,
        )
    };
}
