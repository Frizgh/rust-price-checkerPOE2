//! База цен отдельным файлом: оценка, частоты модов и общий выбор модов. Приходит с GitHub чаще, чем выходят новые версии,
//! и заменяет вшитую в программу. Не прочиталась или выглядит странно - остаётся вшитая.
use crate::data::Db;
use crate::estimate::{Model, GROUPS};
use crate::freq::Freq;
use crate::memory::{Memory, Note, Num, Sign, Taste};
use crate::trade::Verdict;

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
/// Таблица «набор модов - цена»: поиски сборщика и тех, кто делится проверками. Без имён и вещей, только вопрос и ответ.
pub fn pack_asks(m: &Memory) -> Vec<u8> {
    let mut o = Vec::new();
    for n in m.iter() {
        o.extend((n.time as u32).to_le_bytes()); o.extend(n.ask.what.to_le_bytes()); o.extend(n.total.to_le_bytes());
        for v in [n.price.div, n.price.lo, n.price.hi] { o.extend(v.to_le_bytes()); }
        o.push(n.price.conf | (n.price.stale as u8) << 7); o.push(n.ask.nums.len() as u8);
        for q in &n.ask.nums { o.extend(q.id.to_le_bytes()); o.extend(q.lo.to_le_bytes()); o.extend(q.hi.to_le_bytes()); o.push(q.tight as u8); }
    }
    miniz_oxide::deflate::compress_to_vec(&o, 9)
}
fn asks(b: &[u8]) -> Option<Memory> {
    let d = miniz_oxide::inflate::decompress_to_vec_with_limit(b, 4 << 20).ok()?;
    let mut p = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> { let r = d.get(p..p.checked_add(n)?)?; p += n; Some(r) };
    let mut m = Memory::default();
    m.keep = 8 * 86_400;
    let mut all: Vec<Note> = Vec::new();
    while let Some(t) = take(4) {
        let u = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let time = u(t) as u64;
        let (what, total) = (u(take(4)?), u(take(4)?));
        let (div, lo, hi) = (f(take(4)?), f(take(4)?), f(take(4)?));
        let (c, n) = { let b = take(2)?; (b[0], b[1] as usize) };
        let mut nums = Vec::with_capacity(n);
        for _ in 0..n { nums.push(Num { id: u(take(4)?), lo: f(take(4)?), hi: f(take(4)?), tight: take(1)?[0] == 1 }); }
        // одна странная запись - не повод выбрасывать остальные
        if !(div > 0.0 && lo > 0.0 && lo <= div && hi >= div && hi < 1e6) || nums.iter().any(|q| q.lo.is_infinite() || q.hi.is_infinite()) { continue; }
        let stale = c & 0x80 != 0;
        all.push(Note { time, text: 0, ask: Sign { what, nums, ..Sign::default() }, total, good: true, wide: false, price: Verdict { div, lo, hi, conf: (c & 0x7F).min(2), stale, quick: lo * if stale { 0.85 } else { 0.97 }, ..Verdict::default() } });
        if all.len() > 20_000 { return None; }
    }
    m.fill(all);
    Some(m)
}
/// Читает файл. Проверяет, что оценка есть хотя бы для пяти видов вещей, а частоты - для большинства: обрезанная база хуже вшитой.
pub fn read(b: &[u8], db: &Db) -> Option<(Model, Taste, Memory)> {
    let p = parts(b)?;
    let get = |n: &str| p.iter().find(|x| x.0 == n).map(|x| x.1);
    let mut m = Model::read(get("model").filter(|m| m.len() >= 8)?, db)?;
    let good = |v: f32| v.is_finite() && v.abs() < 50.0;
    let whole = m.groups.len() == GROUPS.len() && m.groups.iter().filter(|g| g.count > 0 && !g.roots.is_empty()).count() >= 5
        && m.groups.iter().all(|g| good(g.bias) && good(g.lin0) && good(g.top) && g.err.iter().chain(&g.lin).chain(&g.dense).all(|v| good(*v)) && g.nodes.iter().all(|n| if n.0 == 0xFFFF { good(n.1) } else { n.1.is_finite() }) && g.refs.iter().all(|r| r.1.iter().all(|v| *v == 0.0 || (0.01..1e6).contains(v))) && g.class_bias.iter().all(|c| good(c.1)));
    if !whole { return None; }
    m.freq = Freq::read(get("freq")?).filter(|f| GROUPS.iter().flat_map(|g| g.1).filter(|c| f.cats.contains_key(**c)).count() >= 15)?;
    let taste = get("taste").and_then(|t| std::str::from_utf8(t).ok()).map_or_else(Taste::default, Taste::load);
    // таблица поисков - отдельная польза: испорченная она не повод отказываться от всей базы, но и сама тогда не нужна
    Some((m, taste, get("asks").and_then(asks).unwrap_or_default()))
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
        let (m, taste, _) = read(&b, &db).expect("файл целый");
        assert!(m.groups.len() == GROUPS.len() && m.freq.cats.len() >= 15 && taste.map.len() == 1);
        // без общего выбора модов тоже годится, без частот или оценки - нет
        assert!(read(&write(1, &[("model", M), ("freq", F)]), &db).is_some());
        assert!(read(&write(1, &[("model", M)]), &db).is_none() && read(&write(1, &[("freq", F)]), &db).is_none() && read(&write(1, &[("model", b""), ("freq", F)]), &db).is_none());
        // оборванный в любом месте файл не читается и ничего не роняет
        for n in (0..b.len() - t.len() - 10).step_by(997).chain([0, 1, 4, 7, 8, 9, 13]) { assert!(read(&b[..n], &db).is_none(), "обрыв на {n}"); }
        // испорченный байт: либо отказ, либо годная база, но не падение
        for i in (0..b.len()).step_by(701) { let mut c = b.clone(); c[i] ^= 0x5A; let _ = read(&c, &db); }
        assert!(id(b"MZ").is_none() && id(&vec![0; MOST + 1]).is_none());
        // таблица поисков возвращается такой же, обрезанная - не читается вовсе
        let mut s = Memory::default();
        for i in 0..50u32 { s.add(Note { time: 1000 + i as u64, text: 0, ask: Sign { what: i, nums: vec![Num { id: 7, lo: i as f32, hi: f32::NAN, tight: i % 2 == 0 }], ..Sign::default() }, total: i, good: true, wide: false, price: Verdict { div: 2.0, lo: 1.5, hi: 3.0, conf: 1, stale: i % 3 == 0, ..Verdict::default() } }); }
        let a = pack_asks(&s);
        let t = read(&write(1, &[("model", M), ("freq", F), ("asks", &a)]), &db).unwrap().2;
        assert!(t.len() == 50 && t.keep > crate::memory::FRESH && t.iter().zip(s.iter()).all(|(x, y)| x.ask.what == y.ask.what && x.ask.nums[0].lo == y.ask.nums[0].lo && x.price.stale == y.price.stale && x.total == y.total));
        assert!(read(&write(1, &[("model", M), ("freq", F), ("asks", &a[..a.len() / 2])]), &db).unwrap().2.is_empty());
    }

    #[test]
    fn price_correction_lives_at_the_end_of_the_model() {
        let db = Db::embedded();
        // прежний файл поправки не знает: оценка остаётся как была
        let old = Model::read(include_bytes!("../tests/model/model.bin"), &db).unwrap();
        assert!(old.groups.iter().all(|g| g.cal == (0.0, 1.0)));
        let mut new = old.clone();
        for (i, g) in new.groups.iter_mut().enumerate() { g.cal = (-1.5, 1.0 + i as f32 / 10.0); }
        let new = Model::read(&new.write(&db), &db).unwrap();
        assert!(new.groups[2].cal == (-1.5, 1.2) && new.groups.len() == old.groups.len() && new.groups[8].roots.len() == old.groups[8].roots.len());
        // цена поправлена ровно по прямой, а вклад модов тот же: выбор модов от поправки не зависит
        let it = crate::item::Item::parse(include_str!("../tests/items/AzmeriTablet.txt"), &db).unwrap();
        let k = crate::rows::Known::new(&db);
        let (a, b) = (old.guess(&it, &db, &k).unwrap(), new.guess(&it, &db, &k).unwrap());
        assert!((b.div.log2() - (-1.5 + 1.8 * a.div.log2())).abs() < 0.01 && a.parts == b.parts && b.lo <= b.div && b.hi >= b.div);
        // испорченная поправка - испорченный файл
        let mut bad = old.clone();
        bad.groups[0].cal = (f32::NAN, 1.0);
        assert!(Model::read(&bad.write(&db), &db).is_none());
    }
}
