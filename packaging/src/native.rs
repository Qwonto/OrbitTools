//! Native, per-user setup window. No shell command strings or installer scripts.
use crate::{
    core::{Install, State},
    products::PRODUCT,
};
use std::{
    cell::{Cell, OnceCell},
    ffi::OsString,
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows::{
    core::{Interface, GUID, PCWSTR},
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_LocalAppData, IShellLinkW, SHGetKnownFolderPath,
            ShellExecuteW, ShellLink, KF_FLAG_DEFAULT,
        },
    },
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
            Gdi::*,
        },
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::{
            LibraryLoader::{
                GetModuleHandleW, SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
            },
            Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken},
        },
        UI::{
            Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED},
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem},
            Input::KeyboardAndMouse::{
                GetDoubleClickTime, GetFocus, SetFocus, VK_ESCAPE, VK_RETURN,
            },
            WindowsAndMessaging::*,
        },
    },
};

const TOGGLE: i32 = 100;
const REMOVE: i32 = 101;
const FOLDER: i32 = 102;
const PRIMARY: i32 = 103;
const BG: [u8; 3] = [16, 19, 26];
const MUTED: [u8; 3] = [178, 187, 203];
const FG: [u8; 3] = [246, 248, 255];
const HERO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/front.raw"));
struct Session {
    plan: Install<'static>,
    dpi: u32,
    state: Cell<State>,
    desktop: Cell<bool>,
    busy: Cell<bool>,
    last_install: Cell<Option<std::time::Instant>>,
}
thread_local! {static SESSION:OnceCell<Session> = const {OnceCell::new()};}

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn path_wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
fn rgb(c: [u8; 3]) -> u32 {
    u32::from_le_bytes([c[0], c[1], c[2], 0])
}
fn text_error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}
fn dialog(h: HWND, msg: &str, flags: MESSAGEBOX_STYLE) -> i32 {
    unsafe { MessageBoxW(h, wstr(msg).as_ptr(), wstr(PRODUCT.name).as_ptr(), flags) }
}
fn known(id: &GUID) -> io::Result<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(text_error)?;
        let result = PathBuf::from(OsString::from_wide(p.as_wide()));
        CoTaskMemFree(Some(p.0.cast()));
        Ok(result)
    }
}
fn make_link(exe: &Path, link: &Path) -> io::Result<()> {
    let raw_exe = path_wide(exe);
    let wd = path_wide(exe);
    let dest = path_wide(link);
    unsafe {
        let s: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(text_error)?;
        s.SetPath(PCWSTR(raw_exe.as_ptr())).map_err(text_error)?;
        s.SetWorkingDirectory(PCWSTR(wd.as_ptr()))
            .map_err(text_error)?;
        s.SetDescription(PCWSTR(wstr(PRODUCT.name).as_ptr()))
            .map_err(text_error)?;
        let f: IPersistFile = s.cast().map_err(text_error)?;
        f.Save(PCWSTR(dest.as_ptr()), true).map_err(text_error)?;
    }
    Ok(())
}
fn normal_user() -> io::Result<()> {
    unsafe {
        let mut h = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut h) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut elevate = TOKEN_ELEVATION::default();
        let mut size = 0;
        let ok = GetTokenInformation(
            h,
            TokenElevation,
            (&mut elevate as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        let err = io::Error::last_os_error();
        CloseHandle(h);
        if ok == 0 {
            return Err(err);
        }
        if elevate.TokenIsElevated != 0 {
            return Err(io::Error::other(
                "Запустите установщик обычным двойным щелчком, без прав администратора.",
            ));
        }
    }
    Ok(())
}

impl Session {
    fn d(&self, x: i32) -> i32 {
        ((x as i64 * self.dpi as i64 + 48) / 96) as i32
    }
    fn r(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.d(x),
            top: self.d(y),
            right: self.d(x + w),
            bottom: self.d(y + h),
        }
    }
    fn ready(&self) -> bool {
        self.state.get() == State::Ready
    }
    fn caption(&self, id: i32) -> &'static str {
        match (id, self.ready()) {
            (PRIMARY, false) => "Установить",
            (PRIMARY, true) => "Инструкция",
            (TOGGLE, false) => {
                if self.desktop.get() {
                    "С ярлыком папки на рабочем столе"
                } else {
                    "Ярлык папки на рабочем столе"
                }
            }
            (TOGGLE, true) => "Создать ярлык папки на рабочем столе",
            (FOLDER, _) => "Открыть папку",
            (REMOVE, _) => "Удалить…",
            _ => "",
        }
    }

    unsafe fn init_buttons(&self, h: HWND, instance: HINSTANCE) -> io::Result<()> {
        for (id, x, y, wid, hei) in [
            (TOGGLE, 26, 282, 360, 36),
            (REMOVE, 28, 381, 112, 44),
            (FOLDER, 301, 381, 166, 44),
            (PRIMARY, 480, 381, 172, 44),
        ] {
            let rc = self.r(x, y, wid, hei);
            let btn = CreateWindowExW(
                0,
                w!("BUTTON"),
                wstr(self.caption(id)).as_ptr(),
                WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                h,
                id as HMENU,
                instance,
                null(),
            );
            if btn.is_null() {
                return Err(io::Error::last_os_error());
            }
        }
        self.redraw(h);
        Ok(())
    }
    unsafe fn redraw(&self, h: HWND) {
        for id in [TOGGLE, FOLDER, REMOVE, PRIMARY] {
            let b = GetDlgItem(h, id);
            let visible = self.ready() || id == TOGGLE || id == PRIMARY;
            SetWindowTextW(b, wstr(self.caption(id)).as_ptr());
            ShowWindow(b, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
            InvalidateRect(b, null(), 0);
        }
        InvalidateRect(h, null(), 0);
    }
    unsafe fn label(
        &self,
        dc: HDC,
        s: &str,
        mut r: RECT,
        px: i32,
        width: i32,
        col: [u8; 3],
        extra: u32,
    ) {
        let f = CreateFontW(
            -self.d(px),
            0,
            0,
            0,
            width,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, f);
        SetTextColor(dc, rgb(col));
        SetBkMode(dc, TRANSPARENT as i32);
        DrawTextW(
            dc,
            wstr(s).as_ptr(),
            -1,
            &mut r,
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | extra,
        );
        SelectObject(dc, old);
        DeleteObject(f);
    }
    unsafe fn round(&self, dc: HDC, r: RECT, fill: [u8; 3], edge: [u8; 3], radius: i32) {
        let b = CreateSolidBrush(rgb(fill));
        let p = CreatePen(PS_SOLID, 1, rgb(edge));
        let old_b = SelectObject(dc, b);
        let old_p = SelectObject(dc, p);
        RoundRect(
            dc,
            r.left,
            r.top,
            r.right,
            r.bottom,
            self.d(radius * 2),
            self.d(radius * 2),
        );
        SelectObject(dc, old_p);
        SelectObject(dc, old_b);
        DeleteObject(p);
        DeleteObject(b);
    }
    unsafe fn fill(&self, dc: HDC, r: RECT, c: [u8; 3]) {
        let brush = CreateSolidBrush(rgb(c));
        FillRect(dc, &r, brush);
        DeleteObject(brush);
    }
    unsafe fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let dc = item.hDC;
        let id = item.CtlID as i32;
        let r = item.rcItem;
        self.fill(dc, r, BG);
        let pressed = item.itemState & ODS_SELECTED != 0;
        let focus = item.itemState & ODS_FOCUS != 0;
        let accent = PRODUCT.color;
        if id == TOGGLE {
            let x = if self.ready() { 4 } else { 34 };
            if !self.ready() {
                let active = self.desktop.get();
                self.round(
                    dc,
                    self.r(4, 8, 20, 20),
                    if active { accent } else { [31, 35, 46] },
                    if active { accent } else { [105, 114, 135] },
                    6,
                );
                if active {
                    self.label(dc, "✓", self.r(4, 6, 20, 22), 17, 700, BG, DT_CENTER);
                }
            }
            self.label(
                dc,
                self.caption(id),
                self.r(x, 0, 320, 36),
                15,
                500,
                if self.ready() { accent } else { FG },
                0,
            );
        } else {
            let (fill, edge, col) = if id == PRIMARY {
                (
                    if pressed {
                        accent.map(|c| c.saturating_sub(30))
                    } else {
                        accent
                    },
                    accent,
                    [12, 15, 28],
                )
            } else if id == REMOVE {
                (BG, BG, [251, 169, 167])
            } else {
                (
                    if pressed { [27, 30, 40] } else { [34, 39, 51] },
                    [60, 65, 81],
                    FG,
                )
            };
            self.round(dc, r, fill, edge, 12);
            self.label(dc, self.caption(id), r, 16, 600, col, DT_CENTER);
        }
        if focus {
            let mut fc = r;
            InflateRect(&mut fc, -4, -4);
            DrawFocusRect(dc, &fc);
        }
    }
    unsafe fn paint(&self, h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let front = BeginPaint(h, &mut ps);
        if front.is_null() {
            return;
        }
        let dc = CreateCompatibleDC(front);
        let (w, hg) = (self.d(680), self.d(451));
        let bmp = CreateCompatibleBitmap(front, w, hg);
        let old = SelectObject(dc, bmp);
        self.fill(dc, self.r(0, 0, 680, 451), BG);
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 680,
            biHeight: -182,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        };
        SetStretchBltMode(dc, HALFTONE);
        StretchDIBits(
            dc,
            0,
            0,
            w,
            self.d(182),
            0,
            0,
            680,
            182,
            HERO.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        let accent = PRODUCT.color;
        self.label(
            dc,
            &format!(
                "O R B I T     /     WINDOWS  x64     /     {}",
                PRODUCT.version
            ),
            self.r(30, 26, 410, 22),
            13,
            600,
            accent,
            0,
        );
        self.label(
            dc,
            PRODUCT.name,
            self.r(27, 50, 430, 67),
            if PRODUCT.name.len() > 16 { 37 } else { 43 },
            650,
            FG,
            DT_END_ELLIPSIS,
        );
        self.label(
            dc,
            PRODUCT.intro,
            self.r(30, 119, 430, 30),
            16,
            400,
            MUTED,
            DT_END_ELLIPSIS,
        );
        self.fill(dc, self.r(30, 179, 620, 1), [45, 50, 63]);
        self.label(
            dc,
            if self.ready() {
                "Приложение установлено"
            } else {
                "Установка для текущего пользователя"
            },
            self.r(30, 190, 490, 30),
            16,
            600,
            if self.ready() { accent } else { FG },
            0,
        );
        self.label(
            dc,
            &format!("{:.1} МБ", PRODUCT.size() as f64 / 1048576.),
            self.r(532, 190, 118, 30),
            15,
            400,
            MUTED,
            DT_RIGHT,
        );
        self.round(dc, self.r(28, 227, 624, 44), [23, 28, 38], [46, 53, 70], 10);
        self.label(
            dc,
            &self.plan.root().to_string_lossy(),
            self.r(42, 227, 596, 44),
            15,
            400,
            FG,
            DT_PATH_ELLIPSIS,
        );
        self.label(
            dc,
            PRODUCT.note,
            self.r(30, 320, 620, 28),
            14,
            400,
            MUTED,
            0,
        );
        self.fill(dc, self.r(30, 361, 620, 1), [45, 50, 63]);
        if !self.ready() {
            self.label(
                dc,
                "Для удаления запустите этот установщик повторно.",
                self.r(30, 381, 437, 44),
                14,
                400,
                MUTED,
                0,
            );
        }
        BitBlt(front, 0, 0, w, hg, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        EndPaint(h, &ps);
    }

    fn shortcut(&self) -> io::Result<()> {
        self.plan
            .add_shortcut(&known(&FOLDERID_Desktop)?, make_link)
    }
    unsafe fn action(&self, h: HWND, id: i32) -> io::Result<()> {
        match (id,self.ready()) {
            (TOGGLE,false)=>{self.desktop.set(!self.desktop.get());self.redraw(h);}
            (TOGGLE,true)=>{self.shortcut()?;dialog(h,"Ярлык готов.",MB_OK|MB_ICONINFORMATION);}
            (PRIMARY,false)=>{
                self.plan.install()?;self.last_install.set(Some(std::time::Instant::now()));self.state.set(State::Ready);self.redraw(h);
                // Avoid opening instructions on a queued second click or Enter.
                SetFocus(GetDlgItem(h,FOLDER));
                if self.desktop.get(){
                    if let Err(e)=self.shortcut(){
                        dialog(h,&format!("Приложение установлено, но ярлык не создан.\n\n{e}"),MB_OK|MB_ICONWARNING);
                    }
                }
            }
            (PRIMARY,true)=>{
                if self.last_install.get().is_some_and(|t|t.elapsed().as_millis()<GetDoubleClickTime() as u128){return Ok(())}
                if self.plan.state()? != State::Ready {
                    return Err(io::Error::other("Папка не найдена."))
                }
                dialog(h, &format!("{} работает из командной строки.\n\n1. Нажмите «Открыть папку».\n2. В адресной строке Проводника введите powershell и нажмите Enter.\n3. В терминале выполните:\n\n.\\{} --help\n\nПодробнее: START.txt в папке утилиты. Сохраняйте свои файлы отдельно.", PRODUCT.name, PRODUCT.assets[0].name), MB_OK|MB_ICONINFORMATION);
            }
            (FOLDER,true)=>{
                if self.plan.state()?!=State::Ready{return Err(io::Error::other("Папка не найдена."))}
                let path=path_wide(&self.plan.root());
                let result=ShellExecuteW(None,windows::core::w!("open"),PCWSTR(path.as_ptr()),None,None,windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL);
                if result.0 as usize<=32 {return Err(io::Error::other("Не удалось открыть папку."))}
            }
            (REMOVE,true)=>{
                if dialog(h,&format!("Удалить {} и созданный установщиком ярлык?\n\nНастройки и данные профиля сохранятся.",PRODUCT.name),
                    MB_YESNO|MB_DEFBUTTON2|MB_ICONQUESTION)==IDYES {
                    let desktop=known(&FOLDERID_Desktop).ok();
                    self.plan.uninstall(desktop.as_deref())?;
                    dialog(h,"Приложение удалено. Данные профиля сохранены.",MB_OK|MB_ICONINFORMATION);
                    DestroyWindow(h);
                }
            }
            _=>{}
        }
        Ok(())
    }
}
unsafe extern "system" fn window_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    SESSION.with(|cell| {
        let Some(s) = cell.get() else {
            return DefWindowProcW(h, m, wp, lp);
        };
        match m {
            WM_DRAWITEM if lp != 0 => {
                s.draw_button(&*(lp as *const DRAWITEMSTRUCT));
                1
            }
            WM_PAINT => {
                s.paint(h);
                0
            }
            WM_ERASEBKGND => 1,
            WM_COMMAND => {
                let id = (wp & 0xffff) as i32;
                if wp >> 16 == 0
                    && (TOGGLE..=PRIMARY).contains(&id)
                    && lp != 0
                    && GetDlgItem(h, id) == lp as HWND
                    && !s.busy.replace(true)
                {
                    if let Err(e) = s.action(h, id) {
                        dialog(
                            h,
                            &format!("Не удалось выполнить действие.\n\n{e}"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                    s.busy.set(false);
                }
                0
            }
            WM_CLOSE if s.busy.get() => 0,
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    })
}
unsafe fn show() -> io::Result<()> {
    normal_user()?;
    let plan = Install {
        app: &PRODUCT,
        base: known(&FOLDERID_LocalAppData)?,
    };
    let state = plan.state()?;
    let dpi = GetDpiForSystem().max(96);
    let s = Session {
        plan,
        dpi,
        state: Cell::new(state),
        desktop: Cell::new(false),
        busy: Cell::new(false),
        last_install: Cell::new(None),
    };
    let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let mut r = s.r(0, 0, 680, 451);
    if AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi) == 0 {
        return Err(io::Error::last_os_error());
    }
    let instance = GetModuleHandleW(null());
    let class = w!("Qwan.Orbit.Setup.MainWindow");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hIcon: LoadIconW(instance, 1 as *const u16),
        lpszClassName: class,
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return Err(io::Error::last_os_error());
    }
    if SESSION.with(|c| c.set(s).is_err()) {
        return Err(io::Error::other("Повторный запуск окна."));
    }
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let x = ((GetSystemMetrics(SM_CXSCREEN) - w) / 2).max(0);
    let y = ((GetSystemMetrics(SM_CYSCREEN) - h) / 2).max(0);
    let title = wstr(&format!("{}  ·  Установка и удаление", PRODUCT.name));
    let hwnd = CreateWindowExW(
        0,
        class,
        title.as_ptr(),
        style,
        x,
        y,
        w,
        h,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return Err(io::Error::last_os_error());
    }
    let dark = 1i32;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
        (&dark as *const i32).cast(),
        4,
    );
    SESSION.with(|c| c.get().unwrap().init_buttons(hwnd, instance))?;
    ShowWindow(hwnd, SW_SHOWNORMAL);
    SetFocus(GetDlgItem(hwnd, PRIMARY));
    let mut msg = MSG::default();
    loop {
        let next = GetMessageW(&mut msg, null_mut(), 0, 0);
        if next < 0 {
            return Err(io::Error::last_os_error());
        }
        if next == 0 {
            break;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            continue;
        }
        if msg.message == WM_KEYDOWN && msg.wParam == VK_RETURN as usize {
            let focused = GetFocus();
            if !focused.is_null() && GetParent(focused) == hwnd && msg.lParam & (1 << 30) == 0 {
                SendMessageW(focused, BM_CLICK, 0, 0);
            }
            continue;
        }
        if IsDialogMessageW(hwnd, &msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
pub fn run() {
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        let key = wstr(&format!("Local\\Qwan.{}.Setup.v1", PRODUCT.id));
        let lock = CreateMutexW(null(), 0, key.as_ptr());
        let err = GetLastError();
        if lock.is_null() || err == ERROR_ALREADY_EXISTS {
            if !lock.is_null() {
                CloseHandle(lock);
            }
            dialog(
                null_mut(),
                "Установщик уже открыт или недоступен.",
                MB_OK | MB_ICONINFORMATION,
            );
            return;
        }
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if init.is_ok() {
            if let Err(e) = show() {
                dialog(null_mut(), &e.to_string(), MB_OK | MB_ICONERROR);
            }
            CoUninitialize();
        } else {
            dialog(
                null_mut(),
                "Не удалось открыть интерфейс Windows.",
                MB_OK | MB_ICONERROR,
            );
        }
        CloseHandle(lock);
    }
}
