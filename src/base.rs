//! База цен отдельным файлом: оценка, частоты модов и общий выбор модов. Приходит с GitHub чаще, чем выходят новые версии,
//! и заменяет вшитую в программу. Не прочиталась или выглядит странно - остаётся вшитая.
use crate::data::Db;
use crate::estimate::{Model, GROUPS};
use crate::freq::Freq;
use crate::memory::Taste;

const MAGIC: &[u8] = b"PCB1";
/// Больше такого файла не бывает: на диске он вдвое меньше картинки окна.
pub const MOST: usize = 4 << 20;

/// Собирает файл: номер (часы от начала эпохи, растёт всегда) и части по именам. Незнакомые части программа пропускает.
pub fn write(id: u32, parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut o = MAGIC.to_vec();
    o.extend(id.to_le_bytes());
    for (n, b) in parts { o.push(n.len() as u8); o.extend(n.as_bytes()); o.extend((b.len() as u32).to_le_bytes()); o.extend(*b); }
    o
}
/// Номер файла, не читая остального.
pub fn id(b: &[u8]) -> Option<u32> { if b.len() > MOST || !b.starts_with(MAGIC) { return None; } Some(u32::from_le_bytes(b.get(4..8)?.try_into().ok()?)) }
fn parts(b: &[u8]) -> Option<Vec<(&str, &[u8])>> {
    id(b)?;
    let (mut i, mut o) = (8usize, Vec::new());
    while i < b.len() {
        let n = *b.get(i)? as usize;
        let name = std::str::from_utf8(b.get(i + 1..i + 1 + n)?).ok()?;
        let l = u32::from_le_bytes(b.get(i + 1 + n..i + 5 + n)?.try_into().ok()?) as usize;
        i += 5 + n;
        o.push((name, b.get(i..i.checked_add(l)?)?));
        i += l;
    }
    Some(o)
}
/// Читает файл. Проверяет, что оценка есть хотя бы для пяти видов вещей, а частоты - для большинства: обрезанная база хуже вшитой.
pub fn read(b: &[u8], db: &Db) -> Option<(Model, Taste)> {
    let p = parts(b)?;
    let get = |n: &str| p.iter().find(|x| x.0 == n).map(|x| x.1);
    let mut m = Model::read(get("model").filter(|m| m.len() >= 8)?, db)?;
    let good = |v: f32| v.is_finite() && v.abs() < 50.0;
    let whole = m.groups.len() == GROUPS.len() && m.groups.iter().filter(|g| g.count > 0 && !g.roots.is_empty()).count() >= 5
        && m.groups.iter().all(|g| good(g.bias) && good(g.lin0) && good(g.top) && g.err.iter().chain(&g.lin).chain(&g.dense).all(|v| good(*v)) && g.nodes.iter().all(|n| if n.0 == 0xFFFF { good(n.1) } else { n.1.is_finite() }) && g.refs.iter().all(|r| r.1.iter().all(|v| *v == 0.0 || (0.01..1e6).contains(v))) && g.class_bias.iter().all(|c| good(c.1)));
    if !whole { return None; }
    m.freq = Freq::read(get("freq")?).filter(|f| GROUPS.iter().flat_map(|g| g.1).filter(|c| f.cats.contains_key(**c)).count() >= 15)?;
    let taste = get("taste").and_then(|t| std::str::from_utf8(t).ok()).map_or_else(Taste::default, Taste::load);
    Some((m, taste))
}

#[cfg(test)]
mod tests {
    use super::*;
    const M: &[u8] = include_bytes!("../data/model.bin");
    const F: &[u8] = include_bytes!("../data/freq.bin");

    #[test]
    fn good_file_is_read_and_broken_is_refused() {
        let db = Db::embedded();
        let t = "map.tablet\tastat_1\t3.00\t0.00\t3.000\n";
        let b = write(500_000, &[("model", M), ("новое", b"???"), ("freq", F), ("taste", t.as_bytes())]);
        assert_eq!(id(&b), Some(500_000));
        let (m, taste) = read(&b, &db).expect("файл целый");
        assert!(m.groups.len() == GROUPS.len() && m.freq.cats.len() >= 15 && taste.map.len() == 1);
        // без общего выбора модов тоже годится, без частот или оценки - нет
        assert!(read(&write(1, &[("model", M), ("freq", F)]), &db).is_some());
        assert!(read(&write(1, &[("model", M)]), &db).is_none() && read(&write(1, &[("freq", F)]), &db).is_none() && read(&write(1, &[("model", b""), ("freq", F)]), &db).is_none());
        // оборванный в любом месте файл не читается и ничего не роняет
        for n in (0..b.len() - t.len() - 10).step_by(997).chain([0, 1, 4, 7, 8, 9, 13]) { assert!(read(&b[..n], &db).is_none(), "обрыв на {n}"); }
        // испорченный байт: либо отказ, либо годная база, но не падение
        for i in (0..b.len()).step_by(701) { let mut c = b.clone(); c[i] ^= 0x5A; let _ = read(&c, &db); }
        assert!(id(b"MZ").is_none() && id(&vec![0; MOST + 1]).is_none());
    }
}
