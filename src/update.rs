//! Обновления: сводка последнего выпуска на GitHub, подпись под ней и решение, нужно ли что-то ставить.
//! Сводку подписывает автор. Закрытого ключа нет ни в программе, ни на GitHub, поэтому даже украденный аккаунт
//! не позволит разослать людям чужую сборку: программа её не примет.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Включено ли обновление: пока страницы на GitHub нет, спрашивать некого.
pub const ON: bool = true;
pub const HOME: &str = "https://github.com/Frizgh/rust-price-checkerPOE2";
/// Сводка последнего выпуска: какая версия, где файл, его размер и отпечаток.
pub const FEED: &str = "https://github.com/Frizgh/rust-price-checkerPOE2/releases/latest/download/feed.txt";
/// Что изменилось в этой версии: показываем один раз после обновления.
pub const NEWS: [&str; 2] = ["Таблетки оцениваются вдвое точнее, ваши прошлые поиски находятся увереннее", "Tablet estimates are twice as accurate, your past searches are found more reliably"];
/// Открытая часть ключа: точка P-256, X и Y.
pub const KEY: [u8; 64] = [
    0x09, 0x99, 0xfe, 0x52, 0xaf, 0xc2, 0x17, 0xa6, 0x93, 0xce, 0xde, 0xa9, 0x4a, 0x5d, 0x83, 0x84,
    0x4c, 0xa3, 0xbe, 0xff, 0x72, 0x63, 0x5c, 0x10, 0xb4, 0xee, 0xa0, 0x81, 0x46, 0x9b, 0x4f, 0x19,
    0xea, 0x47, 0xdb, 0x70, 0x50, 0xf1, 0x2f, 0xd6, 0x0c, 0x1f, 0xfe, 0xb7, 0x05, 0x80, 0xad, 0x12,
    0x42, 0xc0, 0x61, 0xc6, 0xe0, 0xbd, 0x9a, 0xba, 0x04, 0x99, 0x61, 0xd6, 0x01, 0x16, 0xdf, 0xad,
];

#[derive(Debug, Clone, PartialEq)]
pub struct File { pub url: String, pub size: usize, pub sha: [u8; 32] }
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Feed { pub version: String, pub exe: Option<File>, /// База цен: номер (дата) и файл
    pub base: Option<(u32, File)>, /// Куда отправлять проверки тем, кто согласился делиться; пусто - общей базы пока нет
    pub share: String }

fn hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let b = s.as_bytes();
    if b.len() != N * 2 { return None; }
    let d = |c: u8| (c as char).to_digit(16);
    let mut o = [0u8; N];
    for i in 0..N { o[i] = (d(b[2 * i])? << 4 | d(b[2 * i + 1])?) as u8; }
    Some(o)
}

/// Разбирает сводку: строки «имя=значение», последняя - подпись всего, что выше неё. `check` проверяет подпись,
/// `from` - откуда разрешено качать файлы.
pub fn read(text: &str, from: &str, check: &dyn Fn(&[u8], &[u8; 64]) -> bool) -> Option<Feed> {
    let at = text.rfind("\nsig=")? + 1;
    let sig = hex::<64>(text[at + 4..].trim_end())?;
    if !check(text[..at].as_bytes(), &sig) { return None; }
    let mut l = text[..at].lines();
    if l.next()? != "PriceCheck feed 1" { return None; }
    let v: Vec<(&str, &str)> = l.filter_map(|l| l.split_once('=')).collect();
    let get = |k: &str| v.iter().find(|x| x.0 == k).map_or("", |x| x.1);
    let file = |p: &str| -> Option<File> {
        let url = get(&format!("{p}_url")).to_string();
        // подпись уже сошлась, но качаем всё равно только со своей страницы
        if !url.starts_with(from) || url.contains("..") || url.bytes().any(|b| b <= b' ' || b == b'"') { return None; }
        Some(File { url, size: get(&format!("{p}_size")).parse().ok().filter(|n| (1..=32 << 20).contains(n))?, sha: hex(get(&format!("{p}_sha256")))? })
    };
    let share = get("share");
    parts(get("version"))?;
    Some(Feed { version: get("version").into(), exe: file("exe"), base: get("base").parse().ok().zip(file("base")), share: if share.starts_with("https://") { share.into() } else { String::new() } })
}

fn parts(v: &str) -> Option<[u32; 3]> {
    let mut i = v.split('.').map(|p| p.parse::<u32>().ok());
    let r = [i.next()??, i.next()??, i.next()??];
    if i.next().is_some() { None } else { Some(r) }
}
/// Новее ли `a`, чем `b`: 1.10.0 новее 1.9.2. Непонятная запись - не новее, чтобы не поставить что попало.
pub fn newer(a: &str, b: &str) -> bool { matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b) }

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(extra: &str) -> String { format!("PriceCheck feed 1\nversion=1.2.0\nexe_url={HOME}/releases/download/v1.2.0/PriceCheck.exe\nexe_size=1500000\nexe_sha256={}\n{extra}", "ab".repeat(32)) }
    fn signed(s: &str) -> String { format!("{s}sig={}\n", "01".repeat(64)) }
    fn from() -> String { format!("{HOME}/releases/download/") }

    #[test]
    fn feed_is_read_only_when_the_signature_fits() {
        let text = feed("base=20261227\nshare=https://x.example/v1\n");
        // подписано ровно то, что выше подписи, до последнего байта
        let ok = |m: &[u8], s: &[u8; 64]| m == text.as_bytes() && s == &[1u8; 64];
        let f = read(&signed(&text), &from(), &ok).unwrap();
        assert_eq!((f.version.as_str(), f.exe.as_ref().unwrap().size, f.exe.as_ref().unwrap().sha[31], f.share.as_str()), ("1.2.0", 1_500_000, 0xab, "https://x.example/v1"));
        assert!(f.base.is_none(), "номер базы без файла ни о чём не говорит");
        assert!(read(&signed(&text), &from(), &|_, _| false).is_none());
        assert!(read(&signed(&text.replace("1.2.0", "9.9.9")), &from(), &ok).is_none());
        // без подписи, с обрезанной подписью, с припиской после подписи
        assert!(read(&text, &from(), &|_, _| true).is_none() && read(&format!("{text}sig=01\n"), &from(), &|_, _| true).is_none() && read(&(signed(&text) + "version=9.9.9\n"), &from(), &|_, _| true).is_none());
        assert!(read("", &from(), &|_, _| true).is_none() && read("\nsig=", &from(), &|_, _| true).is_none());
    }

    #[test]
    fn files_come_only_from_our_page() {
        for bad in ["https://github.com/Other/poe2-price-check/releases/download/v1/PriceCheck.exe", "http://github.com/Frizgh/rust-price-checkerPOE2/releases/download/v1/a.exe", "https://github.com/Frizgh/rust-price-checkerPOE2/releases/download/../../../../Other/x/a.exe", ""] {
            let t = feed("").replace(&format!("{HOME}/releases/download/v1.2.0/PriceCheck.exe"), bad);
            assert!(read(&signed(&t), &from(), &|_, _| true).unwrap().exe.is_none(), "{bad}");
        }
        for bad in ["exe_size=0", "exe_size=99999999999", "exe_size=-1", "exe_size=x"] { assert!(read(&signed(&feed("").replace("exe_size=1500000", bad)), &from(), &|_, _| true).unwrap().exe.is_none(), "{bad}"); }
        assert!(read(&signed(&feed("share=http://x.example\n")), &from(), &|_, _| true).unwrap().share.is_empty());
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("1.10.0", "1.9.2") && newer("2.0.0", "1.99.99") && newer("1.0.1", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0") && !newer("1.0.0", "1.0.1") && !newer("", "1.0.0") && !newer("1.0", "0.9.0") && !newer("1.0.0-beta", "0.9.0") && !newer("1.0.0.1", "1.0.0"));
        assert!(parts(VERSION).is_some());
    }
}
