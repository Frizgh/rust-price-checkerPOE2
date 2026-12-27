//! Как часто на вещах каждого вида встречается мод и насколько сильный: по этим частотам прикидываем, сколько лотов найдёт поиск.
//! Считается по снимку рынка: `dev freq снимок.txt data/freq.bin`.
use crate::data::{Db, Map};
use crate::rows::{Kind, Row, Rows};

/// Один мод на одном виде вещей: на скольких вещах встретился и его значения от худшего к лучшему (до девяти опорных точек).
#[derive(Debug, Clone, Default)]
pub struct Seen { pub cnt: u32, /// Из них на вещах с бронёй, уклонением, щитом: «% брони на стихийный урон» бывает только на первых
    pub def: [u32; 3], pub steps: Vec<f32> }
#[derive(Debug, Clone, Default)]
pub struct Cat { pub n: u32, pub def: [u32; 3], pub keys: Map<String, Seen> }
#[derive(Debug, Clone, Default)]
pub struct Freq { pub cats: Map<String, Cat> }

/// Чем строка фильтра отличается от других: вид и номер мода. None - такое не считаем (уровень вещи, состояние).
pub fn key(x: &Row, db: &Db) -> Option<String> {
    let id = || db.stats.get(x.stat as usize).map(|s| s.id);
    match x.kind {
        Kind::Prop => matches!(x.label.as_str(), "DPS" | "Physical DPS" | "Elemental DPS" | "Armour" | "Evasion Rating" | "Energy Shield" | "Spirit" | "Rune Sockets").then(|| format!("d{}", x.label)),
        Kind::Pseudo if x.stat < u16::MAX && x.stat > u16::MAX - 10 => Some(format!("p{}", u16::MAX - x.stat)),
        Kind::Fractured => id().map(|i| format!("f{i}")),
        Kind::Implicit => id().map(|i| format!("i{i}")),
        Kind::Enchant => id().map(|i| format!("e{i}")),
        Kind::Skill => id().map(|i| format!("s{i}")),
        Kind::Explicit | Kind::Desecrated | Kind::Crafted => id().map(|i| format!("a{i}")),
        _ => None,
    }
}
/// Защита, по которой ищем: моды сильно зависят от неё, поэтому и частоты берём среди вещей с такой же.
pub fn kind(r: &Rows) -> Option<usize> { DEF.iter().position(|d| r.list.iter().any(|x| x.on && x.kind == Kind::Prop && x.label == *d)) }
const DEF: [&str; 3] = ["Armour", "Evasion Rating", "Energy Shield"];
/// Значение так, чтобы больше всегда значило лучше.
fn good(x: &Row, v: f32) -> f32 { if x.lower { -v } else { v } }

impl Seen {
    /// Доля вещей с этим модом, у которых он не хуже `b`.
    fn share(&self, b: f32) -> f32 {
        let s = &self.steps;
        let Some(&top) = s.last() else { return 1.0 };
        let b = b - b.abs() * 1e-3;
        if b <= s[0] || !b.is_finite() { return 1.0; }
        if b > top || s.len() < 2 { return 0.0; }
        let i = s.partition_point(|q| *q < b).max(1);
        let (a, c) = (s[i - 1], s[i]);
        1.0 - (i as f32 - 1.0 + if c > a { (b - a) / (c - a) } else { 1.0 }) / (s.len() - 1) as f32
    }
}
impl Cat {
    /// Доля вещей этого вида, которые проходят условие; `prior` - мнение по тиру, пока примеров мало.
    pub fn pass(&self, x: &Row, db: &Db, def: Option<usize>, prior: f32) -> Option<f32> {
        let k = key(x, db)?;
        // сама защита считается среди всех вещей вида, остальное - среди вещей с такой же защитой
        let def = def.filter(|&d| self.def[d] >= 20 && !(x.kind == Kind::Prop && x.label == DEF[d]));
        let n = def.map_or(self.n, |d| self.def[d]) as f32;
        let c = self.keys.get(&k).map_or(0.0, |s| {
            let b = if x.lower { x.max } else { x.min };
            def.map_or(s.cnt, |d| s.def[d]) as f32 * match (b, x.val) { (Some(b), Some(_)) => s.share(good(x, b)), _ => 1.0 }
        });
        Some(((c + 20.0 * prior) / (n + 20.0)).clamp(0.0, 1.0))
    }
}

impl Freq {
    pub fn embedded() -> Freq { Freq::read(include_bytes!("../data/freq.bin")).unwrap_or_default() }
    pub fn add(&mut self, cat: &str, r: &Rows, db: &Db) {
        let c = self.cats.entry(cat.to_string()).or_default();
        c.n += 1;
        let has: Vec<bool> = DEF.iter().map(|d| r.list.iter().any(|x| x.kind == Kind::Prop && x.label == *d)).collect();
        for d in 0..3 { c.def[d] += has[d] as u32; }
        let mut done: Vec<String> = Vec::new();
        for x in &r.list {
            // двойник фрактурного мода трейд находит и обычным поиском, поэтому считаем и его; части одного мода - нет
            if x.alt && x.part != 0 { continue; }
            let Some(k) = key(x, db) else { continue };
            if done.contains(&k) { continue; }
            let s = c.keys.entry(k.clone()).or_default();
            s.cnt += 1; for d in 0..3 { s.def[d] += has[d] as u32; }
            if let Some(v) = x.val { s.steps.push(good(x, v)); }
            done.push(k);
        }
    }
    pub fn write(&self) -> Vec<u8> {
        let mut o = Vec::new();
        let name = |o: &mut Vec<u8>, s: &str| { o.push(s.len() as u8); o.extend(s.as_bytes()); };
        let mut cats: Vec<_> = self.cats.iter().collect(); cats.sort_by(|a, b| a.0.cmp(b.0));
        for (n, c) in cats {
            name(&mut o, n); o.extend(c.n.to_le_bytes()); for d in c.def { o.extend(d.to_le_bytes()); }
            let mut keys: Vec<_> = c.keys.iter().collect(); keys.sort_by(|a, b| a.0.cmp(b.0));
            o.extend((keys.len() as u16).to_le_bytes());
            for (k, s) in keys {
                let mut v = s.steps.clone(); v.sort_by(f32::total_cmp);
                let v: Vec<f32> = if v.len() <= 9 { v } else { (0..9).map(|i| v[i * (v.len() - 1) / 8]).collect() };
                name(&mut o, k); for q in [s.cnt, s.def[0], s.def[1], s.def[2]] { o.extend((q.min(65535) as u16).to_le_bytes()); } o.push(v.len() as u8);
                for q in v { o.extend(q.to_le_bytes()); }
            }
        }
        miniz_oxide::deflate::compress_to_vec(&o, 9)
    }
    pub fn read(b: &[u8]) -> Option<Freq> {
        let d = miniz_oxide::inflate::decompress_to_vec_with_limit(b, 8 << 20).ok()?;
        let mut p = 0usize;
        let mut take = |n: usize| -> Option<&[u8]> { let r = d.get(p..p.checked_add(n)?)?; p += n; Some(r) };
        let mut f = Freq::default();
        while let Some(l) = take(1) {
            let l = l[0] as usize;
            let name = String::from_utf8(take(l)?.to_vec()).ok()?;
            let mut c = Cat { n: u32::from_le_bytes(take(4)?.try_into().ok()?), ..Cat::default() };
            let c_n = c.n;
            for d in 0..3 { c.def[d] = u32::from_le_bytes(take(4)?.try_into().ok()?); }
            for _ in 0..u16::from_le_bytes(take(2)?.try_into().ok()?) {
                let l = take(1)?[0] as usize;
                let k = String::from_utf8(take(l)?.to_vec()).ok()?;
                let mut q = [0u32; 4];
                for v in q.iter_mut() { *v = u16::from_le_bytes(take(2)?.try_into().ok()?) as u32; }
                let m = take(1)?[0] as usize;
                let steps: Vec<f32> = take(m * 4)?.chunks(4).map(|q| f32::from_le_bytes([q[0], q[1], q[2], q[3]])).collect();
                if steps.iter().any(|v| !v.is_finite() || v.abs() > 1e7) || q.iter().any(|c| *c > c_n.max(65535)) || steps.windows(2).any(|w| w[0] > w[1]) { return None; }
                c.keys.insert(k, Seen { cnt: q[0], def: [q[1], q[2], q[3]], steps });
            }
            f.cats.insert(name, c);
        }
        Some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shares() {
        let s = Seen { cnt: 10, def: [0; 3], steps: vec![10.0, 20.0, 30.0, 40.0, 50.0] };
        assert_eq!((s.share(5.0), s.share(10.0), s.share(51.0)), (1.0, 1.0, 0.0));
        assert!((s.share(30.0) - 0.5).abs() < 0.02 && (s.share(45.0) - 0.125).abs() < 0.03 && s.share(50.0) < 0.02);
        assert_eq!((Seen { cnt: 1, def: [0; 3], steps: vec![7.0] }).share(7.0), 1.0);
        // вшитые частоты читаются, и в них есть то, что видно любому игроку: скорость бега - почти на всех ботинках
        let f = Freq::embedded();
        assert!(f.cats.len() >= 20, "{}", f.cats.len());
        let b = &f.cats["armour.boots"];
        assert!(b.keys["astat_2250533757"].cnt as f32 / b.n as f32 > 0.5);
    }
}
