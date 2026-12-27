//! Оболочка Windows: горячая клавиша, буфер обмена, окно поверх игры, трей, сеть, файлы.
use pricecheck::app::{App, Checked, Cmd, Config, LEAGUE};
use pricecheck::canvas::Canvas;
use pricecheck::item::{looks_like_item, Rarity};
use pricecheck::lang::Lang;
use pricecheck::ninja::Ninja;
use pricecheck::ui::{Act, HistRow, Page, Phase, Strip, GAP, W_FLY, W_MAIN, W_SIDE};
use pricecheck::update::{self, VERSION};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_NET: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_AGAIN: u32 = WM_APP + 3;
const WM_FRONT: u32 = WM_APP + 4;
const WM_UPD: u32 = WM_APP + 5;
const WM_OLD: u32 = WM_APP + 6;
const BASE: &str = "base.bin";
/// Метка «сейчас читаем скачанную базу»: осталась с прошлого запуска - значит, на ней программа и упала.
const BASE_TRY: &str = "base.try";
/// Прежние проверки и лоты к ним, прочитанные в стороне.
static OLD_CHECKS: std::sync::Mutex<Option<(String, Vec<(u32, String)>)>> = std::sync::Mutex::new(None);
const HK_MAIN: i32 = 1;
const HK_MINI: i32 = 2;
const HK_ESC: i32 = 3;
const HK_ALT: i32 = 4;
const HK_SHIFT: i32 = 5;
const HK_KEYS: i32 = 100;
const T_COPY: usize = 1;
const T_PUMP: usize = 2;
const T_WATCH: usize = 3;
const T_TAG: usize = 4;
const T_FIRST: usize = 5;
const T_POLL: usize = 6;
const T_LATE: usize = 7;
const T_SWAP: usize = 8;
const T_CLEAN: usize = 9;
const T_AGAIN: usize = 10;
const CF_TEXT: u32 = 13; // CF_UNICODETEXT
const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(PartialEq, Clone, Copy)]
enum Show { None, Window, Tag }

struct Shell {
    app: App, main: HWND, pop: HWND, game: HWND, dir: PathBuf, show: Show, /// Желаемый масштаб и тот, с которым окно нарисовано на самом деле
    scale: f32, eff: f32, /// Сдвиг главного окна внутри картинки (слева - боковая панель)
    left: f32, max_h: f32, pos: (i32, i32), size: (i32, i32), moved: Option<(i32, i32)>, drag: Option<(i32, i32)>,
    pending: Option<bool>, saved_clip: Option<String>, capture: bool, tracking: bool, tag_at: (i32, i32), tag_until: u64, misses: u32, taskbar_msg: u32, buttons: bool, keys_on: bool, esc_on: bool, /// Поход в браузер: 0 - нет, 1 - ссылка открыта, 2 - окно спрятано и ждёт возвращения в игру
    parked: u8, seq: u32, icon: HICON, last_front: usize, /// Когда последний раз нажимали клавишу проверки; скачанная новая версия
    used: u64, update: Option<Fresh>, /// Сколько раз подряд не получилось узнать о новой версии
    fails: u32,
}

thread_local! { static S: RefCell<Option<Shell>> = const { RefCell::new(None) }; }

fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

/// Сообщения окна могут прийти, пока предыдущее ещё обрабатывается: тогда просто пропускаем вложенное.
fn with<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> { S.with(|s| s.try_borrow_mut().ok().and_then(|mut b| b.as_mut().map(f))) }

// ---------- клавиши

/// «Shift+`» -> модификаторы и код клавиши
fn parse_key(s: &str) -> Option<(u32, u32)> {
    let mut m = 0;
    let mut k = 0;
    let parts: Vec<&str> = if s.ends_with("++") { let mut v: Vec<&str> = s[..s.len() - 2].split('+').collect(); v.push("+"); v } else { s.split('+').collect() };
    for p in parts {
        match p {
            "Shift" => m |= MOD_SHIFT, "Ctrl" => m |= MOD_CONTROL, "Alt" => m |= MOD_ALT, "-" | "" => return None,
            "`" => k = unsafe { MapVirtualKeyW(0x29, MAPVK_VSC_TO_VK) }.max(0), // клавиша слева от «1» на любой раскладке
            _ if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => k = p.as_bytes()[0].to_ascii_uppercase() as u32,
            _ if p.starts_with('F') && p[1..].parse::<u32>().map_or(false, |n| (1..=24).contains(&n)) => k = VK_F1 as u32 + p[1..].parse::<u32>().unwrap() - 1,
            _ if p.starts_with("VK") => k = p[2..].parse().ok()?,
            _ => return None,
        }
    }
    if k == 0 { if s.contains('`') { k = VK_OEM_3 as u32 } else { return None; } }
    // своё же Ctrl+C снова запускало бы проверку без конца
    if k == b'C' as u32 && m & MOD_CONTROL != 0 { return None; }
    Some((m, k))
}
fn key_name(vk: u32, m: u32) -> Option<String> {
    let k = match vk {
        _ if vk == unsafe { MapVirtualKeyW(0x29, MAPVK_VSC_TO_VK) } || vk == VK_OEM_3 as u32 => "`".to_string(),
        0x30..=0x39 | 0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x10..=0x12 | 0x5B | 0x5C | 0x14 | 0x90 | 0xA0..=0xA5 | 0x1B | 0x0D => return None,
        _ => format!("VK{vk}"),
    };
    let name = format!("{}{}{}{k}", if m & MOD_CONTROL != 0 { "Ctrl+" } else { "" }, if m & MOD_ALT != 0 { "Alt+" } else { "" }, if m & MOD_SHIFT != 0 { "Shift+" } else { "" });
    parse_key(&name).map(|_| name)
}
fn held(vk: u16) -> bool { unsafe { GetAsyncKeyState(vk as i32) < 0 } }

/// Ровно одно Ctrl+C на одно нажатие игрока. Зажатые Shift/Alt отпускаем: с ними игра копирует иначе.
/// Обратно их не нажимаем: если игрок успел отпустить клавишу сам, она осталась бы «залипшей».
fn send_copy() {
    let mut v: Vec<INPUT> = Vec::with_capacity(12);
    let mut key = |vk: u16, up: bool| {
        let sc = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
        v.push(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: sc, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 } } });
    };
    let mods: Vec<u16> = [VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_RMENU].into_iter().filter(|&k| held(k)).collect();
    // если Ctrl уже отпущен, нажимаем его сами: одиночная C открыла бы в игре окно персонажа
    let ctrl = held(VK_CONTROL);
    for &m in &mods { key(m, true); }
    if !ctrl { key(VK_LCONTROL, false); }
    key(b'C' as u16, false);
    key(b'C' as u16, true);
    if !ctrl { key(VK_LCONTROL, true); }
    unsafe {
        let n = SendInput(v.len() as u32, v.as_ptr(), size_of::<INPUT>() as i32);
        // система приняла не всё - отпускаем то, что могли оставить нажатым
        if n > 0 && (n as usize) < v.len() { let up: Vec<INPUT> = v.iter().filter(|i| i.Anonymous.ki.dwFlags & KEYEVENTF_KEYUP != 0 && i.Anonymous.ki.wVk != 0).copied().collect(); SendInput(up.len() as u32, up.as_ptr(), size_of::<INPUT>() as i32); }
    }
}

// ---------- буфер обмена

/// Картинки и файлы в буфере не трогаем: вернуть умеем только текст.
fn clip_get(owner: HWND) -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_TEXT) == 0 { return None; }
        // буфер может на миг держать другая программа
        let mut ok = false;
        for _ in 0..6 { if OpenClipboard(owner) != 0 { ok = true; break; } Sleep(4); }
        if !ok { return None; }
        let h = GetClipboardData(CF_TEXT);
        let mut r = None;
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let cap = (GlobalSize(h) / 2).min(4 << 20);
                let mut n = 0;
                while n < cap && *p.add(n) != 0 { n += 1; }
                r = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        r
    }
}
/// Возвращает прежний текст, если за это время никто не положил в буфер своё (`seq` - номер версии буфера).
fn clip_set(owner: HWND, s: &str, seq: u32) {
    unsafe {
        let t = w(s);
        let h = GlobalAlloc(GMEM_MOVEABLE, t.len() * 2);
        if h.is_null() { return; }
        let p = GlobalLock(h) as *mut u16;
        if p.is_null() { GlobalFree(h); return; }
        std::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
        GlobalUnlock(h);
        let mut open = false;
        for _ in 0..8 { if OpenClipboard(owner) != 0 { open = true; break; } Sleep(4); }
        if !open { GlobalFree(h); return; }
        if GetClipboardSequenceNumber() == seq && EmptyClipboard() != 0 { if SetClipboardData(CF_TEXT, h).is_null() { GlobalFree(h); } } else { GlobalFree(h); }
        CloseClipboard();
    }
}

// ---------- сеть: WinHTTP из самой Windows, поэтому exe маленький и учитывает системный прокси

/// Ответы ждут здесь, окну приходит только сигнал: чужая программа не сможет подсунуть нам указатель.
static INBOX: std::sync::Mutex<Vec<Reply>> = std::sync::Mutex::new(Vec::new());
static MAIN: AtomicIsize = AtomicIsize::new(0);
fn deliver(r: Reply) { INBOX.lock().unwrap_or_else(|e| e.into_inner()).push(r); unsafe { PostMessageW(MAIN.load(Ordering::Relaxed) as HWND, WM_NET, 0, 0); } }

struct Reply { id: u32, status: u32, heads: Vec<(&'static str, String)>, body: String }
struct Sess(*mut core::ffi::c_void);
unsafe impl Send for Sess {}
unsafe impl Sync for Sess {}
static SESS: std::sync::OnceLock<Sess> = std::sync::OnceLock::new();

fn session() -> *mut core::ffi::c_void {
    SESS.get_or_init(|| unsafe {
        let ua = w(&format!("PoE2PriceCheck/{VERSION}"));
        let mut s = WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
        if s.is_null() { s = WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0); }
        WinHttpSetTimeouts(s, 5000, 5000, 10000, 15000);
        for (o, v) in [(WINHTTP_OPTION_DECOMPRESSION, WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE), (WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL, WINHTTP_PROTOCOL_FLAG_HTTP2)] { WinHttpSetOption(s, o, &v as *const u32 as *const _, 4); }
        Sess(s)
    }).0
}

fn http(url: &str, body: Option<&str>) -> (u32, Vec<(&'static str, String)>, String) { // ответ общей базы - пара килобайт, больше оттуда не берём
    let (st, heads, b) = fetch(url, body, if url.contains("pathofexile.com") || url.contains("poe.ninja") { 8 << 20 } else { 64 << 10 }); (st, heads, String::from_utf8_lossy(&b).into_owned()) }
/// Один запрос целиком; `most` - больше стольких байт не берём. Код 0 - связи нет или ответ оборвался.
fn fetch(url: &str, body: Option<&str>, most: usize) -> (u32, Vec<(&'static str, String)>, Vec<u8>) {
    let bad = (0, Vec::new(), Vec::new());
    let (mut port, mut safe) = (443u16, WINHTTP_FLAG_SECURE);
    // проверки под Linux раздают обновление с этого же компьютера; в сборку для людей эта ветка не попадает
    #[cfg(feature = "dev")]
    let local = url.strip_prefix("http://127.0.0.1:").and_then(|r| r.split_once('/')).and_then(|(p, r)| Some((p.parse::<u16>().ok()?, format!("127.0.0.1/{r}"))));
    #[cfg(feature = "dev")]
    if let Some((p, _)) = &local { port = *p; safe = 0; }
    #[cfg(feature = "dev")]
    let url = local.as_ref().map_or(url.to_string(), |l| format!("https://{}", l.1));
    let Some(rest) = url.strip_prefix("https://") else { return bad };
    let (_, _) = (&mut port, &mut safe);
    let (host, path) = rest.split_once('/').map_or((rest, String::from("/")), |(h, p)| (h, format!("/{p}")));
    unsafe {
        let c = WinHttpConnect(session(), w(host).as_ptr(), port, 0);
        if c.is_null() { return bad; }
        let verb = w(if body.is_some() { "POST" } else { "GET" });
        let r = WinHttpOpenRequest(c, verb.as_ptr(), w(&path).as_ptr(), null(), null(), null(), safe | WINHTTP_FLAG_ESCAPE_DISABLE);
        let mut out = bad;
        if !r.is_null() {
            // часть провайдеров рвёт соединение с Cloudflare после первых килобайт: общей базе даём каждый раз новое
            if host.ends_with(".workers.dev") { WinHttpSetOption(r, WINHTTP_OPTION_DISABLE_FEATURE, &WINHTTP_DISABLE_KEEP_ALIVE as *const u32 as *const _, 4); }
            let hd = w("Content-Type: application/json\r\nAccept: application/json\r\n");
            let b = body.unwrap_or("").as_bytes();
            let ok = WinHttpSendRequest(r, hd.as_ptr(), u32::MAX, if b.is_empty() { null() } else { b.as_ptr() as *const _ }, b.len() as u32, b.len() as u32, 0) != 0 && WinHttpReceiveResponse(r, null_mut()) != 0;
            if ok {
                let (mut st, mut n) = (0u32, 4u32);
                WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut st as *mut u32 as *mut _, &mut n, null_mut());
                let mut heads = Vec::new();
                for k in ["X-Rate-Limit-Ip", "X-Rate-Limit-Ip-State", "Retry-After"] {
                    let mut buf = [0u16; 256];
                    let mut n = 512u32;
                    if WinHttpQueryHeaders(r, WINHTTP_QUERY_CUSTOM, w(k).as_ptr(), buf.as_mut_ptr() as *mut _, &mut n, null_mut()) != 0 { heads.push((k, String::from_utf16_lossy(&buf[..n as usize / 2]))); }
                }
                let mut data: Vec<u8> = Vec::new();
                let mut whole = true;
                loop {
                    let mut buf = [0u8; 16384];
                    let mut n = 0u32;
                    if WinHttpReadData(r, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n) == 0 { whole = false; break; }
                    if n == 0 { break; }
                    data.extend_from_slice(&buf[..n as usize]);
                    if data.len() > most { whole = false; break; }
                }
                if whole { out = (st, heads, data); }
            }
            WinHttpCloseHandle(r);
        }
        WinHttpCloseHandle(c);
        out
    }
}

// ---------- обновление

/// Скачанная и проверенная новая версия.
struct Fresh { version: String, file: PathBuf, size: usize, sha: [u8; 32] }
/// Как называются соседние файлы на время замены. Имена приметные, чтобы не задеть чужое.
const NEW: &str = "new-version";
const OLD: &str = "old-version";
const BAD: &str = "bad-version";
/// Сигнал «новая версия работает»: у каждой замены свой.
fn ready_name(pid: u32) -> String { format!("Local\\PoE2PriceCheck.Ready.{pid}") }
/// Повторяет попытку две секунды: только что закрытый файл бывает ещё занят.
fn again(f: impl Fn() -> bool) -> bool { (0..20).any(|i| { if i > 0 { unsafe { Sleep(100); } } f() }) }
/// Файл целиком, если он ровно такого размера.
fn read_exact(p: &Path, size: usize) -> Option<Vec<u8>> { if std::fs::metadata(p).ok()?.len() != size as u64 { return None; } std::fs::read(p).ok().filter(|b| b.len() == size) }
/// С чем вернулся поход на GitHub: удалось ли узнать, какая версия последняя, и что скачано.
struct Got { hand: bool, ok: bool, /// Чем кончилось: для журнала
    why: String, version: String, /// Адрес общей базы из сводки
    hub: String, /// Новая база цен, уже сверенная с подписанной сводкой
    base: Option<Vec<u8>>, fresh: Option<Fresh>, /// Новая версия есть, но папка с программой закрыта для записи
    stuck: bool, /// GitHub ответил сводкой прошлого выпуска
    late: bool }
static GOT: std::sync::Mutex<Option<Got>> = std::sync::Mutex::new(None);
static ASKING: AtomicBool = AtomicBool::new(false);
/// Замок «программа уже запущена»: на время замены его отпускаем.
static LOCK: AtomicIsize = AtomicIsize::new(0);
fn take_lock() -> bool { unsafe { let m = CreateMutexW(null(), 0, w("Local\\PoE2PriceCheck").as_ptr()); let busy = GetLastError() == ERROR_ALREADY_EXISTS; LOCK.store(m as isize, Ordering::Relaxed); !m.is_null() && !busy } }

fn sha256(b: &[u8]) -> Option<[u8; 32]> { let mut o = [0u8; 32]; let n = u32::try_from(b.len()).ok()?; (unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, b.as_ptr(), n, o.as_mut_ptr(), 32) } == 0).then_some(o) }
/// Подпись ECDSA P-256 под сводкой; считает сама Windows.
fn signed(msg: &[u8], sig: &[u8; 64]) -> bool {
    let Some(h) = sha256(msg) else { return false };
    let mut blob = Vec::with_capacity(72);
    blob.extend(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes()); blob.extend(32u32.to_le_bytes()); blob.extend(update::KEY);
    unsafe {
        let (mut alg, mut key) = (null_mut(), null_mut());
        if BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_ECDSA_P256_ALGORITHM, null(), 0) != 0 { return false; }
        let mut ok = false;
        if BCryptImportKeyPair(alg, null_mut(), BCRYPT_ECCPUBLIC_BLOB, &mut key, blob.as_ptr(), blob.len() as u32, 0) == 0 {
            ok = BCryptVerifySignature(key, null(), h.as_ptr(), 32, sig.as_ptr(), 64, 0) == 0;
            BCryptDestroyKey(key);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        ok
    }
}
/// Где лежит сводка и откуда можно качать файлы.
fn feed() -> (String, String) {
    #[cfg(feature = "dev")]
    if let Ok(u) = std::env::var("PRICECHECK_FEED") { let from = u.rsplit_once('/').map_or(String::new(), |x| format!("{}/", x.0)); return (u, from); }
    (update::FEED.into(), format!("{}/releases/download/", update::HOME))
}
/// В отдельном потоке: читает сводку и, если версия новее, скачивает её рядом с настройками. Всё сверяется с подписью и отпечатком.
fn look_for_update(dir: &Path, bad: &str, hand: bool, base: u32, nobase: u32) -> Got {
    let mut g = Got { hand, ok: false, why: String::new(), version: String::new(), hub: String::new(), base: None, fresh: None, stuck: false, late: false };
    let (url, from) = feed();
    let (code, _, b) = fetch(&url, None, 64 << 10);
    if code != 200 { g.why = format!("сводка: ответ {code}"); return g; }
    let Some(f) = String::from_utf8(b).ok().and_then(|t| update::read(&t, &from, &signed)) else { g.why = "сводка: подпись не сошлась".into(); return g };
    g.why = format!("последняя версия {}", f.version);
    // Первые минуты после выпуска GitHub вразнобой отдаёт и прошлую сводку. Она старее нас самих, верить ей нельзя: спросим чуть позже.
    if update::newer(VERSION, &f.version) { g.why += ": сводка запаздывает"; g.late = true; return g; }
    g.ok = true;
    g.version = f.version.clone();
    g.hub = f.share.clone();
    if let Some((id, e)) = f.base.as_ref().filter(|b| b.0 > base && b.0 != nobase && b.1.size <= pricecheck::base::MOST) {
        let (code, _, b) = fetch(&e.url, None, e.size);
        if code == 200 && b.len() == e.size && sha256(&b) == Some(e.sha) && pricecheck::base::id(&b) == Some(*id) { g.base = Some(b); g.why += ", новая база цен"; } else { g.why += &format!(", база цен не скачалась: {code}"); }
    }
    // версию, которая однажды не запустилась, снова ставим только по просьбе
    if !update::newer(&f.version, VERSION) || (f.version == bad && !hand) { return g; }
    let Some(e) = f.exe else { return g };
    // не качаем зря, если положить новый файл рядом со старым всё равно не дадут
    let probe = std::env::current_exe().unwrap_or_default().with_extension(NEW);
    g.stuck = std::fs::write(&probe, b"").is_err();
    let _ = std::fs::remove_file(&probe);
    if g.stuck { g.why += ", папка закрыта для записи"; return g; }
    let d = dir.join("update");
    let _ = std::fs::create_dir_all(&d);
    let file = d.join(format!("PriceCheck-{}.exe", f.version));
    let good = |b: &[u8]| b.len() == e.size && sha256(b) == Some(e.sha);
    if !read_exact(&file, e.size).map_or(false, |b| good(&b)) {
        let (code, _, b) = fetch(&e.url, None, e.size);
        g.why = format!("версия {}: ответ {code}, {} из {} байт", f.version, b.len(), e.size);
        if code != 200 { g.ok = false; return g; }
        let t = file.with_extension("part");
        if !good(&b) || std::fs::write(&t, &b).is_err() || std::fs::rename(&t, &file).is_err() { g.ok = false; return g; }
    }
    g.fresh = Some(Fresh { version: f.version, file, size: e.size, sha: e.sha });
    g
}

// ---------- файлы

fn data_dir() -> PathBuf {
    let d = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("PoE2PriceCheck");
    let _ = std::fs::create_dir_all(&d);
    d
}
/// Сначала пишем рядом, потом подменяем: обрыв питания не оставит полфайла.
/// Дописывает в конец; разросшийся файл становится «.old», прежний «.old» удаляется.
fn append(p: PathBuf, b: &[u8], max: u64) {
    use std::io::Write;
    if b.is_empty() { return; }
    if std::fs::metadata(&p).map_or(false, |m| m.len() > max) { let _ = std::fs::rename(&p, p.with_extension("old")); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) { let _ = f.write_all(b); }
}
/// Последние `n` байт текстового файла с начала целой строки.
fn tail(p: &Path, n: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(p) else { return String::new() };
    let len = f.metadata().map_or(0, |m| m.len());
    if len > n && f.seek(SeekFrom::Start(len - n)).is_err() { return String::new(); }
    let mut b = Vec::new();
    if f.take(n).read_to_end(&mut b).is_err() { return String::new(); }
    let s = String::from_utf8_lossy(&b).into_owned();
    if len > n { s.split_once('\n').map_or(String::new(), |x| x.1.to_string()) } else { s }
}
fn write(p: PathBuf, s: &str) { let t = p.with_extension("tmp"); if std::fs::write(&t, s).is_ok() { let _ = std::fs::rename(&t, &p); } }

fn load_cfg(d: &PathBuf) -> Config {
    let mut c = Config::default();
    let s = std::fs::read_to_string(d.join("settings.ini")).unwrap_or_default();
    for l in s.lines() {
        let Some((k, v)) = l.split_once('=') else { continue };
        match k.trim() {
            "league" if !v.is_empty() && v.len() < 100 => c.league = v.into(), "auto" => c.auto = v == "1", "lang" => c.lang = if v == "en" { Lang::En } else { Lang::Ru }, "scale" => c.scale = v.parse().unwrap_or(1.0f32).clamp(0.6, 2.0),
            "restore" => c.restore = v == "1", "autostart" => c.autostart = v == "1", "focus" => c.focus = v == "1", "side" => c.side = v != "0", "missing" => c.relax = v == "1", "wait" => c.wait_until = v.parse().unwrap_or(0), "update" => c.update = v != "0", "nobase" => c.nobase = v.parse().unwrap_or(0), "bad" if v.len() < 20 => c.bad = v.into(), "last" if v.len() < 20 => c.last = v.into(), "share" => c.share = v.parse().ok().filter(|n| *n < 3).unwrap_or(0), "id" if v.len() == 16 && v.bytes().all(|b| b.is_ascii_hexdigit()) => c.id = v.into(), "hub" if hub_ok(v) => c.hub = v.into(), "gone" => c.gone = v.split(',').filter(|g| g.len() == 16 && g.bytes().all(|b| b.is_ascii_hexdigit())).take(1000).map(String::from).collect(), "days" => if let Some((a, b)) = v.split_once(',') { c.day = (a.parse().unwrap_or(0), b.parse().unwrap_or(0)); }, "key" if parse_key(v).is_some() => c.key = v.into(), "mini" if v == "-" || parse_key(v).is_some() => c.mini = v.into(),
            "opts" => { let n: Vec<u8> = v.split(',').filter_map(|x| x.parse().ok()).collect(); if n.len() == 3 && n[0] < 4 && n[1] < 7 && n[2] < 4 { c.opts.status = n[0]; c.opts.listed = n[1]; c.opts.currency = n[2]; } }
            _ => {}
        }
    }
    // согласие без номера - испорченный файл: спросим заново
    if c.share == 1 && c.id.is_empty() { c.share = 0; }
    c
}
/// Годится ли адрес общей базы. Для проверок под Linux разрешён и этот же компьютер.
fn hub_ok(v: &str) -> bool { v.len() < 200 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:/".contains(&b)) && (v.starts_with("https://") || cfg!(feature = "dev") && v.starts_with("http://127.0.0.1:")) }

impl Shell {
    fn save(&self, what: u8) {
        let (a, c) = (&self.app, &self.app.cfg);
        let b = |v: bool| v as u8;
        let esc = |s: &str| s.replace('\\', "\\\\").replace('\r', "").replace('\n', "\\n").replace('\t', " ");
        if what & 1 != 0 { write(self.dir.join("settings.ini"), &format!("league={}\nkey={}\nmini={}\nauto={}\nlang={}\nscale={}\nrestore={}\nautostart={}\nfocus={}\nside={}\nmissing={}\nwait={}\nupdate={}\nnobase={}\nbad={}\nlast={}\nshare={}\nid={}\nhub={}\ngone={}\ndays={},{}\nopts={},{},{}\n", c.league, c.key, c.mini, b(c.auto), if c.lang == Lang::En { "en" } else { "ru" }, c.scale, b(c.restore), b(c.autostart), b(c.focus), b(c.side), b(c.relax), c.wait_until, b(c.update), c.nobase, c.bad, c.last, c.share, c.id, c.hub, c.gone.join(","), c.day.0, c.day.1, c.opts.status, c.opts.listed, c.opts.currency)); }
        if what & 2 != 0 {
            write(self.dir.join("history.txt"), &a.history.iter().take(100).map(|h| format!("{}\t{}\t{}\t{}\t{}\t{}\n", h.time, h.row.div, h.row.traded as u8, h.row.rarity as u8, h.row.name.replace(['\t', '\n'], " "), esc(&h.text))).collect::<String>());
        }
        if what & 16 != 0 { write(self.dir.join("picks.txt"), &a.taste.save()); }
        if what & 4 != 0 && a.ninja.time > 0 { write(self.dir.join("prices.txt"), &a.ninja.save()); }
        if what & 8 != 0 { write(self.dir.join("newmods.txt"), &a.extra.iter().map(|e| format!("{}\t{}\n", e.0, esc(&e.1))).collect::<String>()); }
    }
    fn load(&mut self) {
        self.app.restore(now());
        let read = |n: &str| std::fs::read_to_string(self.dir.join(n)).unwrap_or_default();
        if let Some(n) = Ninja::load(&read("prices.txt")) { if n.league == self.app.cfg.league { self.app.ninja = n; } }
        for l in read("newmods.txt").lines() { if let Some((i, t)) = l.split_once('\t') { self.app.load_extra(i, &t.replace("\\n", "\n")); } }
        // Скачанная база цен вместо вшитой, если она новее. Строго после новых модов: оценка ссылается и на них.
        // Метка с номером осталась с прошлого раза - на этой базе программа упала: выбрасываем и больше не качаем.
        let (base, mark) = (self.dir.join(BASE), self.dir.join(BASE_TRY));
        if let Ok(m) = std::fs::read_to_string(&mark) { self.app.cfg.nobase = m.trim().parse().unwrap_or(0); self.save(1); let _ = std::fs::remove_file(&base); let _ = std::fs::remove_file(&mark); }
        if let Some(b) = std::fs::metadata(&base).ok().filter(|m| m.len() <= pricecheck::base::MOST as u64).and_then(|_| std::fs::read(&base).ok()) {
            let id = pricecheck::base::id(&b).unwrap_or(0);
            let _ = std::fs::write(&mark, id.to_string());
            if id <= self.app.embedded_id() || !self.app.load_base(&b) { let _ = std::fs::remove_file(&base); }
        }
        for l in read("history.txt").lines() {
            let f: Vec<&str> = l.splitn(6, '\t').collect();
            if f.len() != 6 { continue; }
            let r = match f[3] { "1" => Rarity::Magic, "2" => Rarity::Rare, "3" => Rarity::Unique, "4" => Rarity::Currency, "5" => Rarity::Gem, _ => Rarity::Normal };
            self.app.history.push(Checked { text: f[5].replace("\\n", "\n").replace("\\\\", "\\"), time: f[0].parse().unwrap_or(0), row: HistRow { name: f[4].into(), div: f[1].parse().unwrap_or(0.0), traded: f[2] == "1", age_min: 0, rarity: r } });
        }
    }
    /// Прошлые проверки игрока: цены, поправки, привычки. Шестьсот штук разбираются за пару сотых секунды.
    fn recall(&mut self) {
        // хватает последних нескольких сотен проверок, поэтому с диска берём только хвост
        let mut t = tail(&self.dir.join("checks.txt"), 2 << 20);
        if t.len() < 1 << 20 { t = tail(&self.dir.join("checks.old"), 1 << 20) + &t; }
        let f = self.dir.join("picks.txt");
        let picks = f.exists().then(|| tail(&f, 1 << 20));
        self.app.relearn(&t, picks.as_deref());
        if picks.is_none() { self.save(16); }
    }

    // ---------- горячие клавиши живут, только пока впереди игра

    /// Впереди игра или наше окно поверх неё.
    fn front(&self) -> bool { let h = unsafe { GetForegroundWindow() }; is_game(h) || (h == self.pop && self.app.cfg.focus) }

    fn hotkeys(&mut self, on: bool) {
        unsafe {
            for id in [HK_MAIN, HK_MINI, HK_ALT, HK_SHIFT] { UnregisterHotKey(self.main, id); }
            if !on { return; }
            // одинаковые сочетания: важнее основная клавиша
            let mini = parse_key(&self.app.cfg.mini).filter(|m| Some(*m) != parse_key(&self.app.cfg.key));
            if let Some((m, k)) = mini { RegisterHotKey(self.main, HK_MINI, m | MOD_NOREPEAT, k); }
            if let Some((m, k)) = parse_key(&self.app.cfg.key) {
                RegisterHotKey(self.main, HK_MAIN, m | MOD_NOREPEAT, k);
                // игроки часто держат Alt, чтобы видеть тиры модов: клавиша должна работать и так
                for (id, x) in [(HK_ALT, MOD_ALT), (HK_SHIFT, MOD_SHIFT)] { if m & x == 0 && mini != Some((m | x, k)) { RegisterHotKey(self.main, id, m | x | MOD_NOREPEAT, k); } }
            }
        }
    }
    /// Esc и цифры нужны, только когда открыто окно и впереди игра: в других программах они работают как обычно.
    fn temp_keys(&mut self, front: bool) {
        let win = front && self.show == Show::Window && !self.capture;
        if win != self.esc_on { self.esc_on = win; unsafe { if win { RegisterHotKey(self.main, HK_ESC, 0, VK_ESCAPE as u32); } else { UnregisterHotKey(self.main, HK_ESC); } } }
        let edit = win && self.app.view.as_ref().map_or(false, |v| v.edit.is_some());
        self.number_keys(edit);
    }
    fn number_keys(&mut self, on: bool) {
        if on == self.keys_on { return; }
        self.keys_on = on;
        for (i, k) in number_keys().iter().enumerate() { unsafe { if on { RegisterHotKey(self.main, HK_KEYS + i as i32, 0, k.0 as u32); } else { UnregisterHotKey(self.main, HK_KEYS + i as i32); } } }
    }

    fn foreground(&mut self, h: HWND) {
        if h == self.pop && !h.is_null() { return; }
        let game = is_game(h);
        if game { self.game = h; }
        self.hotkeys(game);
        self.temp_keys(game);
        // ушли из игры, не дождавшись ответа, - ответ уже не нужен
        if !game { self.pending = None; self.saved_clip = None; unsafe { KillTimer(self.main, T_COPY); } }
        // игра свёрнута или впереди другое окно - ничего не рисуем поверх чужих программ
        if self.parked > 0 && self.show == Show::Window {
            unsafe {
                if game { self.parked = 0; self.draw(); SetTimer(self.main, T_WATCH, 60, None); } else { self.parked = 2; ShowWindow(self.pop, SW_HIDE); KillTimer(self.main, T_WATCH); }
            }
            return;
        }
        if !game && self.show != Show::None && !(self.show == Show::Window && self.app.view.as_ref().map_or(false, |v| v.page != Page::Item)) { self.hide(); }
    }

    // ---------- проверка предмета

    fn hotkey(&mut self, mini: bool) {
        // пока сообщение шло, игрок мог переключиться в другую программу
        if !self.front() { return; }
        self.used = unsafe { GetTickCount64() };
        // в режиме «забирать фокус» впереди наше окно: копировать должна игра
        if unsafe { GetForegroundWindow() } == self.pop { unsafe { SetForegroundWindow(self.game); for _ in 0..10 { if GetForegroundWindow() == self.game { break; } Sleep(5); } Sleep(40); } }
        // копируем только в игру: если фокус так и не вернулся к ней, чужой программе Ctrl+C не шлём
        if !is_game(unsafe { GetForegroundWindow() }) { return; }
        if self.show == Show::Tag { self.hide(); }
        if self.app.cfg.restore && self.pending.is_none() { self.saved_clip = clip_get(self.main).filter(|t| !looks_like_item(t)); }
        self.pending = Some(mini);
        self.seq = unsafe { GetClipboardSequenceNumber() };
        send_copy();
        unsafe { SetTimer(self.main, T_COPY, 600, None); }
    }
    fn clipboard(&mut self) {
        let Some(mini) = self.pending else { return };
        if unsafe { GetClipboardSequenceNumber() } == self.seq { return; }
        let seq = unsafe { GetClipboardSequenceNumber() };
        let Some(t) = clip_get(self.main) else { return };
        if !looks_like_item(&t) { return; }
        self.pending = None;
        self.misses = 0;
        unsafe { KillTimer(self.main, T_COPY); }
        if let Some(s) = self.saved_clip.take() { clip_set(self.main, &s, seq); }
        self.check(&t, mini);
    }
    fn check(&mut self, t: &str, mini: bool) {
        self.parked = 0;
        let t = t.replace('\r', "");
        // вторая проверка той же вещи - сразу поиск на трейде
        let cmds = if !mini && self.show == Show::Window && self.app.same_item(&t) { self.app.hotkey_again(now()) } else { self.moved = self.moved.filter(|_| self.show == Show::Window); self.app.on_item(&t, now()) };
        self.place(mini);
        if mini { self.show = Show::Tag; let mut p = POINT { x: 0, y: 0 }; unsafe { GetCursorPos(&mut p); SetTimer(self.main, T_TAG, 90, None); } self.tag_at = (p.x, p.y); self.tag_until = unsafe { GetTickCount64() } + 3500; }
        else if self.app.view.is_some() { self.show = Show::Window; }
        unsafe { if mini { KillTimer(self.main, T_WATCH); } else { KillTimer(self.main, T_TAG); if self.show == Show::Window { SetTimer(self.main, T_WATCH, 60, None); } } }
        self.run(cmds);
    }
    fn miss(&mut self) {
        self.pending = None;
        self.saved_clip = None;
        if self.show != Show::None { self.hide(); return; }
        self.misses += 1;
        // подсказываем, а не молчим: иначе непонятно, работает ли программа
        self.place(true);
        let mut p = POINT { x: 0, y: 0 };
        unsafe { GetCursorPos(&mut p); SetTimer(self.main, T_TAG, 90, None); }
        self.tag_at = (p.x, p.y);
        self.tag_until = unsafe { GetTickCount64() } + if self.misses > 2 { 4000 } else { 1400 };
        self.show = Show::Tag;
        let c = self.app.note(self.misses > 2, self.scale);
        self.pos = (p.x + (18.0 * self.scale) as i32, (p.y - (44.0 * self.scale) as i32).max(0));
        self.blit(&c, true);
    }

    /// Место окна: вплотную к сумке или сундуку, чтобы их не закрывать.
    fn place(&mut self, mini: bool) {
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            let mut o = POINT { x: 0, y: 0 };
            if self.game.is_null() || IsWindow(self.game) == 0 || GetClientRect(self.game, &mut r) == 0 || r.bottom < 300 || ClientToScreen(self.game, &mut o) == 0 {
                r = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
                o = POINT { x: 0, y: 0 };
            }
            let (gw, gh) = (r.right as f32, r.bottom as f32);
            self.scale = (gh / 1080.0 * self.app.cfg.scale).clamp(0.7, 3.5);
            self.max_h = (gh / self.scale - 56.0).max(420.0);
            let mut c = POINT { x: 0, y: 0 };
            GetCursorPos(&mut c);
            if mini { return; }
            let panel = gh * 0.6135;
            let full = (W_MAIN + W_FLY) * self.scale;
            let cx = (c.x - o.x) as f32;
            // панель «что влияет на цену» ставим с противоположной от вещей стороны
            let extra = (W_SIDE + GAP) * self.scale;
            let x = if cx > gw / 2.0 { (gw - panel - full - 6.0).max(0.0) } else { (panel + 8.0).min((gw - full - extra).max(0.0)) };
            // если с этой стороны места нет, переносим её на другую
            self.app.side = if cx > gw / 2.0 { if x >= extra { -1 } else { 1 } } else if x + full + extra <= gw { 1 } else { -1 };
            self.pos = self.moved.unwrap_or((o.x + x as i32, o.y + (gh * 0.028) as i32));
        }
    }

    fn run(&mut self, cmds: Vec<Cmd>) {
        let mut redraw = false;
        for c in cmds {
            match c {
                Cmd::Http { id, url, body } => {
                    let ok = std::thread::Builder::new().stack_size(256 << 10).spawn(move || { let (status, heads, body) = http(&url, body.as_deref()); deliver(Reply { id, status, heads, body }); }).is_ok();
                    if !ok { deliver(Reply { id, status: 0, heads: vec![], body: String::new() }); }
                }
                Cmd::Redraw => redraw = true,
                Cmd::Hide => { self.hide(); return; }
                Cmd::Copy(s) => clip_set(self.main, &s, unsafe { GetClipboardSequenceNumber() }),
                // уходим в браузер ненадолго: окно вернётся вместе с игрой, чтобы можно было сразу взяться за следующий лот
                Cmd::Open(u) => if u.starts_with("https://") {
                    let ok = unsafe { ShellExecuteW(null_mut(), w("open").as_ptr(), w(&u).as_ptr(), null(), null(), SW_SHOWNORMAL) } as isize > 32;
                    self.parked = (ok && self.show == Show::Window) as u8;
                },
                Cmd::Keep(lots, check) => { append(self.dir.join("lots.bin"), &lots, 40 << 20); append(self.dir.join("checks.txt"), check.as_bytes(), 20 << 20); }
                Cmd::Log(l) => append(self.dir.join("trade.log"), l.as_bytes(), 200 << 10),
                Cmd::Forget => for f in ["checks.txt", "checks.old", "picks.txt"] { let _ = std::fs::remove_file(self.dir.join(f)); },
                Cmd::Save(k) => { self.save(k); if k & 1 != 0 { let f = self.front() && !self.capture; self.hotkeys(f); } }
                Cmd::Keys(_) => {}
                Cmd::CaptureKey => { self.capture = true; redraw = true; self.hotkeys(false); unsafe { SetForegroundWindow(self.pop); SetFocus(self.pop); } }
                Cmd::Autostart(on) => autostart(on),
                Cmd::Tag => {}
                Cmd::Update(hand) => self.ask_update(hand),
                Cmd::Backfill => self.gather(),
            }
        }
        if redraw { self.draw(); }
        // какие клавиши держать, решаем по итоговому состоянию окна, а не по отдельным командам
        let f = self.front();
        self.temp_keys(f);
        unsafe { if self.app.waiting() { SetTimer(self.main, T_PUMP, 250, None); } else { KillTimer(self.main, T_PUMP); } }
    }

    fn draw(&mut self) {
        if self.parked == 2 { return; }
        match self.show {
            Show::None => {}
            Show::Tag => { let s = self.scale; if let Some(c) = self.app.tag(s) { let (x, y) = (self.tag_at.0 + (20.0 * s) as i32, self.tag_at.1 - (58.0 * s) as i32); self.pos = (x, y.max(0)); self.blit(&c, true); } }
            Show::Window => {
                let (s, m) = (self.scale, self.max_h);
                if let Some((c, k)) = self.app.draw(s, m) { self.eff = k; self.blit(&c, false); }
            }
        }
    }

    fn blit(&mut self, c: &Canvas, through: bool) {
        unsafe {
            let first = IsWindowVisible(self.pop) == 0;
            let ex = GetWindowLongPtrW(self.pop, GWL_EXSTYLE) as u32;
            let want = if through { ex | WS_EX_TRANSPARENT } else { ex & !WS_EX_TRANSPARENT };
            if want != ex { SetWindowLongPtrW(self.pop, GWL_EXSTYLE, want as isize); }
            let screen = GetDC(null_mut());
            let dc = CreateCompatibleDC(screen);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: c.w, biHeight: -c.h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..std::mem::zeroed() };
            let mut bits: *mut core::ffi::c_void = null_mut();
            let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if !bmp.is_null() && !bits.is_null() {
                std::ptr::copy_nonoverlapping(c.px.as_ptr(), bits as *mut u32, c.px.len());
                let old = SelectObject(dc, bmp);
                self.left = c.ox;
                let (pt, sz, src) = (POINT { x: self.pos.0 - (c.ox * c.s).round() as i32, y: self.pos.1 }, SIZE { cx: c.w, cy: c.h }, POINT { x: 0, y: 0 });
                let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                UpdateLayeredWindow(self.pop, screen, &pt, &sz, dc, &src, 0, &bf, ULW_ALPHA);
                SelectObject(dc, old);
            }
            if !bmp.is_null() { DeleteObject(bmp); }
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            self.size = (c.w, c.h);
            if self.app.cfg.focus && !through && first && is_game(GetForegroundWindow()) { SetForegroundWindow(self.pop); }
            if first {
                SetWindowPos(self.pop, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                self.buttons = true;
            }
        }
    }

    fn hide(&mut self) {
        self.show = Show::None;
        self.parked = 0;
        self.pending = None;
        self.saved_clip = None;
        self.capture = false;
        self.drag = None;
        self.moved = None;
        self.temp_keys(false);
        self.app.hide();
        unsafe {
            let had = GetForegroundWindow() == self.pop;
            ShowWindow(self.pop, SW_HIDE);
            if had && !self.game.is_null() && IsWindow(self.game) != 0 { SetForegroundWindow(self.game); }
            for t in [T_COPY, T_WATCH, T_TAG] { KillTimer(self.main, t); }
            if !self.app.waiting() { KillTimer(self.main, T_PUMP); }
            // отдаём игре память, занятую картинкой окна и буквами
            SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    /// Пока окно открыто: клик мимо него закрывает окно, как в обычном меню.
    fn watch(&mut self) {
        let down = held(VK_LBUTTON) || held(VK_RBUTTON);
        if down && !self.buttons && self.show == Show::Window && !self.capture {
            let mut p = POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut p); }
            let (x, y) = ((p.x - self.pos.0) as f32 / self.eff, (p.y - self.pos.1) as f32 / self.eff);
            if !self.app.inside(x, y) { self.hide(); return; }
        }
        self.buttons = down;
    }

    /// Согласились делиться: собираем проверки, накопленные раньше. Читаем в стороне, окно не ждёт.
    fn gather(&mut self) {
        let dir = self.dir.clone();
        let run = move || {
            let checks = tail(&dir.join("checks.old"), 1 << 20) + &tail(&dir.join("checks.txt"), 2 << 20);
            // своя база пишется записями подряд, с середины её не прочесть: берём файл целиком, он не больше 40 МБ
            let pages = std::fs::read(dir.join("lots.bin")).map_or(Vec::new(), |b| pricecheck::trade::unpack(&b[..b.len().min(41 << 20)]));
            let n = pages.len().saturating_sub(400);
            *OLD_CHECKS.lock().unwrap_or_else(|e| e.into_inner()) = Some((checks, pages.into_iter().skip(n).collect()));
            unsafe { PostMessageW(MAIN.load(Ordering::Relaxed) as HWND, WM_OLD, 0, 0); }
        };
        let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(run);
    }
    /// Спрашивает GitHub о новой версии. Вторая проверка, пока идёт первая, не нужна.
    fn ask_update(&mut self, hand: bool) {
        if !update::ON || ASKING.swap(true, Ordering::Relaxed) { return; }
        let (dir, bad, base, no) = (self.dir.clone(), self.app.cfg.bad.clone(), self.app.base.max(self.app.embedded_id()), self.app.cfg.nobase);
        let run = move || { let g = look_for_update(&dir, &bad, hand, base, no); *GOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(g); unsafe { PostMessageW(MAIN.load(Ordering::Relaxed) as HWND, WM_UPD, 0, 0); } };
        if std::thread::Builder::new().stack_size(256 << 10).spawn(run).is_err() { ASKING.store(false, Ordering::Relaxed); }
    }
    fn update_answer(&mut self) {
        let Some(g) = GOT.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        ASKING.store(false, Ordering::Relaxed);
        append(self.dir.join("update.log"), format!("{}\t{VERSION}\t{}\n", now() / 1000, g.why).as_bytes(), 50 << 10);
        // новая база цен работает сразу, перезапуск не нужен; поправки игрока считаем к ней заново
        if let Some(b) = &g.base {
            // метку ставим до первой пробы: упадём - при следующем запуске эту базу уже не возьмём
            let _ = std::fs::write(self.dir.join(BASE_TRY), pricecheck::base::id(b).unwrap_or(0).to_string());
            if self.app.load_base(b) { self.recall(); let t = self.dir.join("base.part"); if std::fs::write(&t, b).is_ok() { let _ = std::fs::rename(&t, self.dir.join(BASE)); } }
            unsafe { SetTimer(self.main, T_CLEAN, 6000, None); }
        }
        // сеть моргнула - повторяем через 20 секунд и через минуту, дальше уже через полчаса
        if g.ok { self.fails = 0; if g.hub.is_empty() || hub_ok(&g.hub) { let c = self.app.set_hub(&g.hub); self.run(c); } } else {
            self.fails += 1;
            self.app.update_failed(now());
            // запоздавшая сводка обычно меняется минуты за три, поэтому для неё попыток больше
            if self.fails <= if g.late { 6 } else { 2 } { unsafe { SetTimer(self.main, T_AGAIN, if self.fails == 1 { 20_000 } else { 60_000 }, None); } }
        }
        let ru = self.app.cfg.lang == Lang::Ru;
        if g.hand {
            let s = match (&g.fresh, g.ok, ru) {
                (None, true, true) if g.stuck => format!("Вышла версия {}, но в эту папку программа записать не может", g.version), (None, true, false) if g.stuck => format!("Version {} is out, but this folder is read-only", g.version),
                (Some(f), _, true) => format!("Ставлю версию {}, это пара секунд", f.version), (Some(f), _, false) => format!("Installing {}, a couple of seconds", f.version),
                (None, true, true) => format!("У вас последняя версия: {VERSION}"), (None, true, false) => format!("You have the latest version: {VERSION}"),
                (None, false, true) if g.late => format!("У вас самая новая версия: {VERSION}"), (None, false, false) if g.late => format!("You have the latest version: {VERSION}"),
                (None, false, true) => "Не получилось: нет связи с GitHub".into(), (None, false, false) => "GitHub is unreachable".into(),
            };
            self.balloon(&s);
        }
        if g.stuck { self.app.strip = Strip::Manual(g.version); }
        if g.fresh.is_some() { self.update = g.fresh; if g.hand { self.used = 0; if self.show != Show::None { self.hide(); } } unsafe { SetTimer(self.main, T_SWAP, if g.hand { 1500 } else { 5000 }, None); } }
    }
    /// Пора ли ставить: окно закрыто и клавишу полминуты не нажимали. Иначе проверим чуть позже.
    fn try_swap(&mut self) {
        unsafe { KillTimer(self.main, T_SWAP); }
        if self.update.is_none() { return; }
        let quiet = self.show == Show::None && self.pending.is_none() && !self.capture && unsafe { GetTickCount64() } > self.used + 30_000;
        if quiet { self.swap(); } else { unsafe { SetTimer(self.main, T_SWAP, 15_000, None); } }
    }
    /// Ставит скачанную версию: свой файл откладывает рядом, запускает новый и ждёт, пока тот скажет, что работает.
    /// Не сказал или упал - прежний файл возвращается на место, а эта копия работает дальше.
    fn swap(&mut self) {
        let Some(f) = self.update.take() else { return };
        let Ok(exe) = std::env::current_exe() else { return };
        let (new, old, dead) = (exe.with_extension(NEW), exe.with_extension(OLD), exe.with_extension(BAD));
        // пока ждали удобной минуты, скачанный файл могли испортить: сверяем ещё раз
        let Some(b) = read_exact(&f.file, f.size).filter(|b| sha256(b) == Some(f.sha)) else { let _ = std::fs::remove_file(&f.file); return };
        let _ = std::fs::remove_file(&old);
        let put = || -> std::io::Result<()> { use std::io::Write; let mut h = std::fs::File::create(&new)?; h.write_all(&b)?; h.sync_all() };
        let moved = put().is_ok() && std::fs::rename(&exe, &old).is_ok();
        if !moved || std::fs::rename(&new, &exe).is_err() {
            if moved { again(|| std::fs::rename(&old, &exe).is_ok()); }
            let _ = std::fs::remove_file(&new);
            // папка закрыта для записи: говорим об этом в окне, дальше решает игрок
            self.app.strip = Strip::Manual(f.version);
            return;
        }
        // Файл уже на месте. Держим его открытым без права записи для других и сверяем именно то, что сейчас запустим:
        // подменить его между проверкой и запуском нельзя.
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&exe);
        let same = held.as_ref().ok().map_or(false, |mut h| { use std::io::Read; let mut v = Vec::with_capacity(f.size); (&mut h).take(f.size as u64 + 1).read_to_end(&mut v).is_ok() && v.len() == f.size && sha256(&v) == Some(f.sha) });
        self.save(1 | 2 | 16);
        let mut works = false;
        if same {
            unsafe {
                let pid = GetCurrentProcessId();
                let ready = CreateEventW(null(), 1, 0, w(&ready_name(pid)).as_ptr());
                let ours = !ready.is_null() && GetLastError() != ERROR_ALREADY_EXISTS;
                self.hotkeys(false);
                Shell_NotifyIconW(NIM_DELETE, &self.tray());
                CloseHandle(LOCK.swap(0, Ordering::Relaxed) as HANDLE);
                if ours {
                    if let Ok(mut c) = std::process::Command::new(&exe).arg("--after").arg(pid.to_string()).spawn() {
                        let h = [ready, c.as_raw_handle() as HANDLE];
                        works = WaitForMultipleObjects(2, h.as_ptr(), 0, 20_000) == WAIT_OBJECT_0;
                        if !works { let _ = c.kill(); let _ = c.wait(); }
                    }
                }
                if !ready.is_null() { CloseHandle(ready); }
                if works { for p in [&f.file, &self.dir.join(BASE_TRY)] { let _ = std::fs::remove_file(p); } ExitProcess(0); }
            }
        }
        // не заработала: прежний файл - на место. Антивирус может придержать файл, поэтому пробуем несколько раз
        drop(held);
        let _ = std::fs::remove_file(&dead);
        again(|| std::fs::rename(&exe, &dead).is_ok() || !exe.exists());
        let back = again(|| std::fs::rename(&old, &exe).is_ok()) || again(|| std::fs::copy(&old, &exe).is_ok());
        for p in [&dead, &f.file] { let _ = std::fs::remove_file(p); }
        self.app.cfg.bad = f.version.clone();
        if !back { self.app.strip = Strip::Manual(f.version); }
        self.save(1);
        // пока меняли файлы, могли запустить вторую копию: тогда уступаем ей
        if !take_lock() { unsafe { ExitProcess(0); } }
        self.tray_add();
        let on = self.front();
        self.hotkeys(on);
    }

    fn balloon(&mut self, s: &str) { let mut n = self.tray(); n.uFlags = NIF_INFO; put(&mut n.szInfo, s); put(&mut n.szInfoTitle, "PriceCheck"); n.dwInfoFlags = NIIF_NONE | NIIF_NOSOUND; unsafe { Shell_NotifyIconW(NIM_MODIFY, &n); } }
    fn tray(&self) -> NOTIFYICONDATAW { let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() }; n.cbSize = size_of::<NOTIFYICONDATAW>() as u32; n.hWnd = self.main; n.uID = 1; n }
    fn tray_add(&self) {
        let mut n = self.tray();
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = WM_TRAY;
        n.hIcon = self.icon;
        put(&mut n.szTip, &format!("PriceCheck: {}", self.app.cfg.key));
        unsafe { Shell_NotifyIconW(NIM_ADD, &n); }
    }
    fn page(&mut self, history: bool) {
        self.parked = 0;
        self.place(false);
        if history { self.app.open_history(now()); } else { self.app.open_settings(); }
        self.show = Show::Window;
        unsafe { KillTimer(self.main, T_TAG); SetTimer(self.main, T_WATCH, 60, None); }
        self.draw();
        self.temp_keys(is_game(unsafe { GetForegroundWindow() }));
    }
}

/// Буквы, которых нет во вшитых шрифтах (корейские, китайские, тайские ники), берём у Windows.
fn system_glyph(c: char, px: f32) -> Option<pricecheck::canvas::Glyph> {
    if c as u32 > 0xFFFF { return None; }
    let face = match c as u32 { 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => "Malgun Gothic", 0x3040..=0x30FF => "Yu Gothic UI", 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF => "Microsoft YaHei UI", 0x0E00..=0x0E7F => "Leelawadee UI", _ => "Segoe UI" };
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let f = CreateFontW(-(px.round() as i32).max(1), 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32, ANTIALIASED_QUALITY as u32, 0, w(face).as_ptr());
        let old = SelectObject(dc, f);
        let mut idx = 0xFFFFu16;
        GetGlyphIndicesW(dc, &(c as u16), 1, &mut idx, GGI_MARK_NONEXISTING_GLYPHS);
        let mut out = None;
        if idx != 0xFFFF {
            let m = MAT2 { eM11: FIXED { fract: 0, value: 1 }, eM12: FIXED { fract: 0, value: 0 }, eM21: FIXED { fract: 0, value: 0 }, eM22: FIXED { fract: 0, value: 1 } };
            let mut g: GLYPHMETRICS = std::mem::zeroed();
            let n = GetGlyphOutlineW(dc, c as u32, GGO_GRAY8_BITMAP, &mut g, 0, null_mut(), &m);
            if n != GDI_ERROR as u32 && n < 1 << 20 {
                let (gw, gh) = (g.gmBlackBoxX as usize, g.gmBlackBoxY as usize);
                let mut b = vec![0u8; n as usize];
                if n > 0 { GetGlyphOutlineW(dc, c as u32, GGO_GRAY8_BITMAP, &mut g, n, b.as_mut_ptr() as *mut _, &m); }
                // строки выровнены по 4 байта, серый - от 0 до 64
                let st = (gw + 3) & !3;
                let cov = if b.len() >= st * gh && n > 0 { (0..gh).flat_map(|y| b[y * st..y * st + gw].iter().map(|v| (*v as u32 * 255 / 64).min(255) as u8)).collect() } else { Vec::new() };
                let ok = !cov.is_empty();
                out = Some(pricecheck::canvas::Glyph { x: g.gmptGlyphOrigin.x, y: -g.gmptGlyphOrigin.y, w: if ok { gw as i32 } else { 0 }, h: if ok { gh as i32 } else { 0 }, cov, adv: g.gmCellIncX as f32 });
            }
        }
        SelectObject(dc, old);
        DeleteObject(f);
        DeleteDC(dc);
        out
    }
}

fn put(d: &mut [u16], s: &str) { let t: Vec<u16> = s.encode_utf16().take(d.len() - 1).collect(); d[..t.len()].copy_from_slice(&t); d[t.len()] = 0; }

fn number_keys() -> Vec<(u16, char)> {
    let mut v: Vec<(u16, char)> = Vec::new();
    for i in 0..10u16 { v.push((0x30 + i, (b'0' + i as u8) as char)); v.push((VK_NUMPAD0 + i, (b'0' + i as u8) as char)); }
    v.extend([(VK_BACK, '\u{8}'), (VK_DELETE, '\u{8}'), (VK_RETURN, '\r'), (VK_TAB, '\t'), (VK_OEM_PERIOD, '.'), (VK_DECIMAL, '.'), (VK_OEM_COMMA, '.'), (VK_OEM_MINUS, '-'), (VK_SUBTRACT, '-')]);
    v
}

fn is_game(h: HWND) -> bool {
    if h.is_null() { return false; }
    let mut b = [0u16; 64];
    let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), 64) };
    String::from_utf16_lossy(&b[..n.max(0) as usize]) == "Path of Exile 2"
}

/// Нас запустила прежняя версия и ждёт знака, что всё в порядке. Подаём его, поработав секунду: окна созданы, проверки прочитаны, сообщения идут.
fn say_ready() {
    let mut a = std::env::args();
    let Some(pid) = a.find(|x| x == "--after").and_then(|_| a.next()).and_then(|p| p.parse().ok()) else { return };
    unsafe { let e = OpenEventW(EVENT_MODIFY_STATE, 0, w(&ready_name(pid)).as_ptr()); if !e.is_null() { SetEvent(e); CloseHandle(e); } }
}
/// Убирает следы замены: отложенный прежний файл и скачанные версии. Раз мы запустились, наш файл цел и запасной больше не нужен.
fn clean(idle: bool) {
    if let Ok(p) = std::env::current_exe() { if p.exists() { for e in [OLD, NEW, BAD] { let _ = std::fs::remove_file(p.with_extension(e)); } } }
    if idle && !ASKING.load(Ordering::Relaxed) { let _ = std::fs::remove_dir_all(data_dir().join("update")); }
}

fn autostart(on: bool) {
    unsafe {
        let mut k: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w("Software\\Microsoft\\Windows\\CurrentVersion\\Run").as_ptr(), 0, KEY_SET_VALUE, &mut k) != 0 { return; }
        let name = w("PoE2PriceCheck");
        if on { if let Ok(p) = std::env::current_exe() { let v = w(&format!("\"{}\"", p.display())); RegSetValueExW(k, name.as_ptr(), 0, REG_SZ, v.as_ptr() as *const u8, (v.len() * 2) as u32); } } else { RegDeleteValueW(k, name.as_ptr()); }
        RegCloseKey(k);
    }
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if with(|s| s.foreground(h)).is_none() { PostMessageW(MAIN.load(Ordering::Relaxed) as HWND, WM_FRONT, 0, 0); }
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_HOTKEY => {
            with(|s| match wp as i32 {
                HK_MAIN | HK_ALT | HK_SHIFT => s.hotkey(false), HK_MINI => s.hotkey(true),
                HK_ESC => { if s.app.view.as_ref().map_or(false, |v| v.edit.is_some()) { let c = s.app.typed('\u{1b}', now()); s.run(c); } else { s.hide(); } }
                i => { if let Some(k) = number_keys().get((i - HK_KEYS) as usize) { let c = s.app.typed(k.1, now()); s.run(c); } }
            });
            0
        }
        WM_CLIPBOARDUPDATE => { with(|s| s.clipboard()); 0 }
        WM_TIMER => {
            with(|s| match wp {
                T_COPY => { KillTimer(h, T_COPY); if s.pending.is_some() { s.miss(); } }
                T_PUMP => { let c = s.app.pump(now()); s.run(c); }
                T_WATCH => s.watch(),
                T_TAG if s.show == Show::Tag => { let mut p = POINT { x: 0, y: 0 }; GetCursorPos(&mut p); let d = (p.x - s.tag_at.0).abs().max((p.y - s.tag_at.1).abs()); if d > (36.0 * s.scale) as i32 || GetTickCount64() > s.tag_until { s.hide(); } }
                T_POLL => { let f = GetForegroundWindow(); if f as usize != s.last_front { s.last_front = f as usize; s.foreground(f); } }
                T_SWAP => s.try_swap(),
                T_AGAIN => { KillTimer(h, T_AGAIN); s.ask_update(false); }
                T_CLEAN => { KillTimer(h, T_CLEAN); clean(s.update.is_none()); let _ = std::fs::remove_file(s.dir.join(BASE_TRY)); }
                T_LATE => { KillTimer(h, T_LATE); PostMessageW(h, WM_NET, 0, 0); }
                T_FIRST => { KillTimer(h, T_FIRST); let c = s.app.refresh(now()); s.run(c); say_ready(); }
                _ => {}
            });
            0
        }
        WM_NET => {
            with(|s| {
                let v = std::mem::take(&mut *INBOX.lock().unwrap_or_else(|e| e.into_inner()));
                for r in v { let c = s.app.reply(r.id, r.status, &|k| r.heads.iter().find(|h| h.0 == k).map_or(String::new(), |h| h.1.clone()), &r.body, now()); s.run(c); }
            }).unwrap_or_else(|| { SetTimer(h, T_LATE, 50, None); });
            0
        }
        WM_OLD => { with(|s| { if let Some((c, p)) = OLD_CHECKS.lock().unwrap_or_else(|e| e.into_inner()).take() { let c = s.app.backfill(&c, p); s.run(c); } }); 0 }
        WM_UPD => { with(|s| s.update_answer()).unwrap_or_else(|| { PostMessageW(h, WM_UPD, 0, 0); }); 0 }
        WM_FRONT => { with(|s| s.foreground(GetForegroundWindow())); 0 }
        WM_TRAY => {
            match lp as u32 {
                WM_LBUTTONUP => { with(|s| if s.show == Show::Window { s.hide() } else { s.page(false) }); }
                WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(h),
                _ => {}
            }
            0
        }
        WM_AGAIN => { with(|s| s.page(false)); 0 }
        WM_DESTROY => { with(|s| { s.save(3); let _ = std::fs::remove_file(s.dir.join(BASE_TRY)); let n = s.tray(); Shell_NotifyIconW(NIM_DELETE, &n); }); PostQuitMessage(0); 0 }
        _ => {
            if with(|s| if m == s.taskbar_msg && m != 0 { s.tray_add(); true } else { false }) == Some(true) { return 0; }
            DefWindowProcW(h, m, wp, lp)
        }
    }
}

unsafe fn tray_menu(h: HWND) {
    let ru = with(|s| s.app.cfg.lang == Lang::Ru).unwrap_or(true);
    let m = CreatePopupMenu();
    for (i, (a, b)) in [("Проверить предмет из буфера", "Check item from clipboard"), ("Проверенные вещи", "Checked items"), ("Настройки", "Settings"), ("Проверить обновление", "Check for updates"), ("", ""), ("Выход", "Exit")].into_iter().enumerate() {
        if i == 3 && !update::ON { continue; }
        if a.is_empty() { AppendMenuW(m, MF_SEPARATOR, 0, null()); } else { AppendMenuW(m, MF_STRING, i + 1, w(if ru { a } else { b }).as_ptr()); }
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    SetForegroundWindow(h);
    let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
    DestroyMenu(m);
    match c {
        1 => { with(|s| match clip_get(s.main).filter(|t| looks_like_item(t)) { Some(t) => s.check(&t, false), None => s.balloon(if ru { "В буфере нет предмета: наведите на вещь в игре и нажмите Ctrl+C" } else { "No item in the clipboard" }) }); }
        2 => { with(|s| s.page(true)); }
        3 => { with(|s| s.page(false)); }
        4 => { with(|s| s.ask_update(true)); }
        6 => { DestroyWindow(h); }
        _ => {}
    }
}

unsafe extern "system" fn pop_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pt = |s: &Shell| ((lp & 0xFFFF) as i16 as f32 / s.eff - s.left, (lp >> 16 & 0xFFFF) as i16 as f32 / s.eff);
    match m {
        // игра остаётся активным окном: клики по окну оценки не забирают у неё фокус
        WM_MOUSEACTIVATE => if with(|s| s.app.cfg.focus) == Some(true) { MA_ACTIVATE as LRESULT } else { MA_NOACTIVATE as LRESULT },
        WM_SETCURSOR => { SetCursor(LoadCursorW(null_mut(), with(|s| if matches!(s.app.view.as_ref().map_or(Act::None, |v| v.hover), Act::None | Act::Drag | Act::Lots) { IDC_ARROW } else { IDC_HAND }).unwrap_or(IDC_ARROW))); 1 }
        WM_MOUSEMOVE => {
            with(|s| {
                if let Some((dx, dy)) = s.drag {
                    let mut p = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut p);
                    s.pos = (p.x - dx, p.y - dy); s.moved = Some(s.pos);
                    SetWindowPos(h, null_mut(), s.pos.0 - (s.left * s.eff).round() as i32, s.pos.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    return;
                }
                if !s.tracking { s.tracking = true; let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }; TrackMouseEvent(&mut t); }
                let (x, y) = pt(s);
                if s.app.hover(x, y) { s.draw(); }
            });
            0
        }
        WM_MOUSELEAVE => { with(|s| { s.tracking = false; if s.show == Show::Window && s.app.hover(-1.0, -1.0) { s.draw(); } }); 0 }
        WM_LBUTTONDOWN => {
            with(|s| {
                let (x, y) = pt(s);
                if s.app.act_at(x, y) == Act::Drag { let mut p = POINT { x: 0, y: 0 }; GetCursorPos(&mut p); s.drag = Some((p.x - s.pos.0, p.y - s.pos.1)); SetCapture(h); return; }
                let old = s.app.cfg.scale;
                let c = s.app.click(x, y, now());
                if s.app.cfg.scale != old { let keep = s.pos; s.place(false); s.pos = keep; }
                s.run(c);
            });
            0
        }
        WM_LBUTTONUP => { with(|s| s.drag = None); ReleaseCapture(); 0 }
        WM_MOUSEWHEEL => { with(|s| { let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: (lp >> 16 & 0xFFFF) as i16 as i32 }; ScreenToClient(h, &mut p); let (x, y) = (p.x as f32 / s.eff - s.left, p.y as f32 / s.eff); let c = s.app.wheel(x, y, (wp >> 16) as i16 > 0, now()); s.run(c); }); 0 }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            with(|s| {
                if !s.capture { return; }
                let m = if held(VK_CONTROL) { MOD_CONTROL } else { 0 } | if held(VK_MENU) { MOD_ALT } else { 0 } | if held(VK_SHIFT) { MOD_SHIFT } else { 0 };
                if wp as u16 == VK_ESCAPE { s.capture = false; s.app.open_settings(); s.draw(); }
                else if let Some(n) = key_name(wp as u32, m) { s.capture = false; let c = s.app.key_chosen(&n); s.run(c); }
                else { return; }
                if !s.game.is_null() && IsWindow(s.game) != 0 { SetForegroundWindow(s.game); }
                s.hotkeys(is_game(GetForegroundWindow()));
            });
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

pub fn run() {
    unsafe {
        let started = GetTickCount64();
        // вторая копия не нужна: просим первую показать настройки
        if !take_lock() { let h = FindWindowW(w("PriceCheckMain").as_ptr(), null()); if !h.is_null() { AllowSetForegroundWindow(ASFW_ANY); PostMessageW(h, WM_AGAIN, 0, 0); } return; }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(null());
        let mut icon = LoadImageW(inst, 1 as *const u16, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0) as HICON;
        if icon.is_null() { icon = LoadIconW(null_mut(), IDI_APPLICATION); }
        let (cm, cp) = (w("PriceCheckMain"), w("PriceCheckPopup"));
        for (n, p) in [(&cm, main_proc as WNDPROC_), (&cp, pop_proc as WNDPROC_)] { let c = WNDCLASSW { style: 0, lpfnWndProc: Some(p), cbClsExtra: 0, cbWndExtra: 0, hInstance: inst, hIcon: icon, hCursor: null_mut(), hbrBackground: null_mut(), lpszMenuName: null(), lpszClassName: n.as_ptr() }; RegisterClassW(&c); }
        let main = CreateWindowExW(WS_EX_TOOLWINDOW, cm.as_ptr(), w("PriceCheck").as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
        let pop = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, cp.as_ptr(), w("PriceCheck").as_ptr(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), inst, null());
        if main.is_null() || pop.is_null() { return; }
        MAIN.store(main as isize, Ordering::Relaxed);
        let dir = data_dir();
        let fresh = !dir.join("settings.ini").exists();
        let mut s = Shell { app: App::new(load_cfg(&dir)), main, pop, game: null_mut(), dir, show: Show::None, scale: 1.0, eff: 1.0, left: 0.0, max_h: 900.0, pos: (0, 0), size: (0, 0), moved: None, drag: None, pending: None, saved_clip: None, capture: false, tracking: false, tag_at: (0, 0), tag_until: 0, misses: 0,
            taskbar_msg: RegisterWindowMessageW(w("TaskbarCreated").as_ptr()), buttons: false, keys_on: false, esc_on: false, parked: 0, seq: 0, icon, last_front: 0, used: 0, update: None, fails: 0 };
        s.app.fonts.ext = Some(system_glyph);
        let mut seed = [0u8; 8];
        BCryptGenRandom(null_mut(), seed.as_mut_ptr(), 8, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
        s.app.seed = u64::from_le_bytes(seed);
        s.load();
        s.recall();
        s.tray_add();
        // после обновления один раз говорим, что нового
        if s.app.cfg.last != VERSION { if !fresh { s.app.strip = Strip::News; } s.app.cfg.last = VERSION.into(); s.save(1); }
        if fresh { s.save(1); let k = s.app.cfg.key.clone(); s.balloon(&if s.app.cfg.lang == Lang::Ru { format!("Готово. В игре наведите курсор на вещь и нажмите {k}") } else { format!("Ready. Hover an item in game and press {k}") }); }
        AddClipboardFormatListener(main);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        s.foreground(GetForegroundWindow());
        S.with(|c| *c.borrow_mut() = Some(s));
        // цены poe.ninja берём через секунду после старта, чтобы первая проверка уже была с ними
        SetTimer(main, T_FIRST, 1200, None);
        // Wine не сообщает о смене активного окна - для проверок под Linux есть опрос; в Windows он не включается
        if std::env::var_os("PRICECHECK_POLL").is_some() { SetTimer(main, T_POLL, 100, None); }
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        if std::env::var_os("PRICECHECK_LOG").is_some() { let _ = std::fs::write(data_dir().join("start.txt"), format!("{}", GetTickCount64() - started)); }
        SetTimer(main, T_CLEAN, 6000, None);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 { TranslateMessage(&m); DispatchMessageW(&m); }
        let _ = (Phase::Idle, LEAGUE);
    }
}
#[allow(non_camel_case_types)]
type WNDPROC_ = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
