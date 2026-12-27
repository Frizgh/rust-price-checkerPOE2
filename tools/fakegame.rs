//! Поддельная «игра» для проверки exe под Wine: окно с заголовком игры, которое по Ctrl+C отдаёт текст предмета.
//! Сценарий - файл с командами: text, wait, key, move, click, wheel, shot, state, front, exit.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use std::io::Write;
    use std::ptr::{null, null_mut};
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*, SystemInformation::GetTickCount64, Threading::Sleep};
    use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};
    static TEXT: Mutex<String> = Mutex::new(String::new());
    static LOG: Mutex<String> = Mutex::new(String::new());
    fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
    fn log(s: &str) { let t = format!("{} {}\n", unsafe { GetTickCount64() }, s); LOG.lock().unwrap().push_str(&t); if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("fake.log") { let _ = f.write_all(t.as_bytes()); } }
    unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let who = if GetWindowLongPtrW(h, GWLP_USERDATA) == 7 { "ДРУГАЯ ПРОГРАММА" } else { "игра" };
                log(&format!("{who}: клавиша {wp:#x} ctrl={}", GetKeyState(VK_CONTROL as i32) < 0));
                if wp == 0x43 && GetKeyState(VK_CONTROL as i32) < 0 {
                    let t = TEXT.lock().unwrap().clone();
                    if !t.is_empty() && OpenClipboard(h) != 0 {
                        EmptyClipboard();
                        let v = w(&t.replace('\n', "\r\n"));
                        let g = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2);
                        let p = GlobalLock(g) as *mut u16;
                        std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
                        GlobalUnlock(g);
                        SetClipboardData(13, g);
                        CloseClipboard();
                    }
                }
                0
            }
            WM_LBUTTONDOWN => { log("игра: клик"); 0 }
            WM_ACTIVATE => { log(&format!("игра: фокус {}", wp & 0xFFFF)); 0 }
            WM_PAINT => { let mut ps: PAINTSTRUCT = std::mem::zeroed(); let dc = BeginPaint(h, &mut ps); let b = CreateSolidBrush(0x00384438); FillRect(dc, &ps.rcPaint, b); DeleteObject(b); EndPaint(h, &ps); 0 }
            WM_DESTROY => { PostQuitMessage(0); 0 }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
    let a: Vec<String> = std::env::args().collect();
    let script = std::fs::read_to_string(&a[1]).unwrap();
    unsafe {
        let inst = GetModuleHandleW(null());
        let cn = w("POEWindowClass");
        let c = WNDCLASSW { style: 0, lpfnWndProc: Some(proc_), cbClsExtra: 0, cbWndExtra: 0, hInstance: inst, hIcon: null_mut(), hCursor: null_mut(), hbrBackground: null_mut(), lpszMenuName: null(), lpszClassName: cn.as_ptr() };
        RegisterClassW(&c);
        let h = CreateWindowExW(0, cn.as_ptr(), w("Path of Exile 2").as_ptr(), WS_POPUP | WS_VISIBLE, 0, 0, 1920, 1080, null_mut(), null_mut(), inst, null());
        let o = CreateWindowExW(0, cn.as_ptr(), w("Notepad").as_ptr(), WS_POPUP, 100, 600, 400, 300, null_mut(), null_mut(), inst, null());
        SetWindowLongPtrW(o, GWLP_USERDATA, 7);
        let oo = o as isize;
        SetForegroundWindow(h);
        let hh = h as isize;
        std::thread::spawn(move || {
            let key = |vk: u16, up: bool| { let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: MapVirtualKeyW(vk as u32, 0) as u16, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } } }; SendInput(1, &i, size_of::<INPUT>() as i32); };
            let mouse = |f: u32, d: i32| { let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: d as u32, dwFlags: f, time: 0, dwExtraInfo: 0 } } }; SendInput(1, &i, size_of::<INPUT>() as i32); };
            let popup = || FindWindowW(w("PriceCheckPopup").as_ptr(), null());
            let state = |tag: &str| { let p = popup(); let mut r: RECT = std::mem::zeroed(); GetWindowRect(p, &mut r); log(&format!("{tag}: окно видно {} место {},{} размер {}x{} впереди игра {}", IsWindowVisible(p), r.left, r.top, r.right - r.left, r.bottom - r.top, GetForegroundWindow() as isize == hh)); };
            for l in script.lines() {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.is_empty() || f[0].starts_with('#') { continue; }
                match f[0] {
                    "text" => *TEXT.lock().unwrap() = if f.len() > 1 { std::fs::read_to_string(f[1]).unwrap() } else { String::new() },
                    "wait" => Sleep(f[1].parse().unwrap()),
                    // нажать клавишу и засечь, через сколько появится окно
                    "check" => {
                        let vis = IsWindowVisible(popup());
                        let t = std::time::Instant::now();
                        let hold = match f.get(1) { Some(&"shift") => VK_LSHIFT, Some(&"ctrl") => VK_LCONTROL, _ => 0 };
                        if hold != 0 { key(hold, false); }
                        key(VK_OEM_3, false); key(VK_OEM_3, true);
                        if hold != 0 { if f.len() > 2 { Sleep(60); } key(hold, true); }
                        if vis == 0 { while IsWindowVisible(popup()) == 0 && t.elapsed().as_millis() < 1500 { std::hint::spin_loop(); } log(&format!("ОТКЛИК {:.1} мс", t.elapsed().as_secs_f64() * 1000.0)); }
                    }
                    "mods" => log(&format!("зажато: shift={} ctrl={} alt={}", GetAsyncKeyState(VK_SHIFT as i32) < 0, GetAsyncKeyState(VK_CONTROL as i32) < 0, GetAsyncKeyState(VK_MENU as i32) < 0)),
                    "down" => key(u16::from_str_radix(f[1], 16).unwrap(), false),
                    "up" => key(u16::from_str_radix(f[1], 16).unwrap(), true),
                    "key" => { let v = u16::from_str_radix(f[1], 16).unwrap(); key(v, false); key(v, true); }
                    "move" => { SetCursorPos(f[1].parse().unwrap(), f[2].parse().unwrap()); }
                    // координаты относительно окна оценки
                    "over" | "click" => { let mut r: RECT = std::mem::zeroed(); GetWindowRect(popup(), &mut r); SetCursorPos(r.left + f[1].parse::<i32>().unwrap(), r.top + f[2].parse::<i32>().unwrap()); Sleep(40); if f[0] == "click" { mouse(MOUSEEVENTF_LEFTDOWN, 0); Sleep(30); mouse(MOUSEEVENTF_LEFTUP, 0); } }
                    "gameclick" => { SetCursorPos(f[1].parse().unwrap(), f[2].parse().unwrap()); Sleep(40); mouse(MOUSEEVENTF_LEFTDOWN, 0); Sleep(90); mouse(MOUSEEVENTF_LEFTUP, 0); }
                    "wheel" => mouse(MOUSEEVENTF_WHEEL, f[1].parse().unwrap()),
                    "state" => state(f.get(1).unwrap_or(&"")),
                    "front" => { SetForegroundWindow(hh as HWND); }
                    "other" => { ShowWindow(oo as HWND, SW_SHOW); SetForegroundWindow(oo as HWND); }
                    "mini" => { ShowWindow(hh as HWND, SW_MINIMIZE); }
                    "shot" => {
                        let (x, y, cw, ch) = if f.len() > 5 { (f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap(), f[5].parse().unwrap()) } else { (0, 0, 1920, 1080) };
                        let s = GetDC(null_mut());
                        let dc = CreateCompatibleDC(s);
                        let bmp = CreateCompatibleBitmap(s, cw, ch);
                        SelectObject(dc, bmp);
                        BitBlt(dc, 0, 0, cw, ch, s, x, y, SRCCOPY | CAPTUREBLT);
                        let mut bi: BITMAPINFO = std::mem::zeroed();
                        bi.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: cw, biHeight: ch, biPlanes: 1, biBitCount: 24, biCompression: BI_RGB, ..std::mem::zeroed() };
                        let st = ((cw * 3 + 3) / 4 * 4) as usize;
                        let mut px = vec![0u8; st * ch as usize];
                        GetDIBits(dc, bmp, 0, ch as u32, px.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
                        let mut o = b"BM".to_vec();
                        o.extend((54 + px.len() as u32).to_le_bytes()); o.extend(0u32.to_le_bytes()); o.extend(54u32.to_le_bytes()); o.extend(40u32.to_le_bytes()); o.extend(cw.to_le_bytes()); o.extend(ch.to_le_bytes()); o.extend(1u16.to_le_bytes()); o.extend(24u16.to_le_bytes()); o.extend([0u8; 24]);
                        o.extend(px);
                        std::fs::write(f[1], o).unwrap();
                        DeleteObject(bmp); DeleteDC(dc); ReleaseDC(null_mut(), s);
                    }
                    "exit" => { PostMessageW(hh as HWND, WM_CLOSE, 0, 0); return; }
                    x => log(&format!("не знаю команду {x}")),
                }
            }
        });
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
    }
}
