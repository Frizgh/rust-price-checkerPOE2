//! Вшитая база модов и поиск номера мода по строке предмета.
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Порядок совпадает с TYPES в tools/build_data.py
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Ty { Explicit, Implicit, Fractured, Crafted, Enchant, Rune, Desecrated, Sanctum, Skill, Pseudo }

impl Ty {
    pub fn name(self) -> &'static str {
        ["explicit", "implicit", "fractured", "crafted", "enchant", "rune", "desecrated", "sanctum", "skill", "pseudo"][self as usize]
    }
    pub fn bit(self) -> u16 { 1 << self as u16 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gen { None, Prefix, Suffix }

/// Быстрый хеш для коротких ключей (FNV-1a): SipHash тут не нужен, ключи свои.
#[derive(Default)]
pub struct Fnv(u64);
impl Hasher for Fnv {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, b: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf29ce484222325 } else { self.0 };
        for &c in b { h = (h ^ c as u64).wrapping_mul(0x100000001b3); }
        self.0 = h;
    }
}
pub type Map<K, V> = HashMap<K, V, BuildHasherDefault<Fnv>>;

pub struct Stat { pub id: &'static str, pub mask: u16, pub local: bool, pub lower: bool }

#[derive(Clone, Copy)]
struct Cand { stat: u16, neg: bool, konst: Option<f32>, lits: (u32, u8) }

/// Лучший тир мода на этом классе предметов.
#[derive(Clone, Copy, Debug)]
pub struct Best { pub max: f32, pub ilvl: u8, pub tiers: u8 }

pub struct Db {
    pub stats: Vec<Stat>,
    templ: Map<&'static str, (u32, u8)>,
    cands: Vec<Cand>,
    lits: Vec<(u8, f32)>,
    hints: Map<u16, &'static str>,
    pub classes: Vec<(&'static str, &'static str)>,
    pub bases: Map<&'static str, i8>,
    pub uniques: Vec<(&'static str, &'static str)>,
    best: Map<(u8, u16, u8), Best>,
    by_id: Map<&'static str, u16>,
}

/// Число из строки мода: значение и границы ролла, если игра их показала.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Num { pub v: f32, pub lo: f32, pub hi: f32, pub ranged: bool }

/// Строка мода без диапазонов + числа из неё.
#[derive(Debug, Clone, Default)]
pub struct Line { pub text: String, pub nf: String, pub nums: Vec<Num> }

/// Найденный номер мода и его значение в том виде, в каком его хранит трейд.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit { pub stat: u16, pub v: f32, pub lo: f32, pub hi: f32, pub has_value: bool, pub neg: bool }

/// Моды монстров, которые крадёт Headhunter, по номерам трейда от 1. В файлах игры этого списка в открытом виде нет: 27.12.2026 собран
/// поисками по каждому номеру. Пустая строка - на трейде пояса с таким номером не было.
pub const STOLEN: &[&str] = &[
    "Extra Fire Damage", "Extra Cold Damage", "Trail of Fire", "Hasted", "Extra Crits", "Stuns", "Armoured", "Evasive",
    "Extra Energy Shield", "Always Poisons", "Always Bleeds", "Periodically unleashes Fire", "Periodically unleashes Ice", "Periodically unleashes Lightning", "Increased Stun Threshold", "Stun Resistant",
    "Fire Resistant", "Cold Resistant", "Lightning Resistant", "Breaks Armour", "Accurate", "Extra Chaos Damage", "Regenerates Life", "Additional Projectiles",
    "Increased Area of Effect", "All Damage Ignites", "All Damage Chills", "Lightning Mirage When Hit", "Trail of Fire", "Trail of Ice", "Trail of Lightning", "Slow Resistant",
    "Crit Resistant", "Chaos Resistant", "Periodic Fire Explosions", "Periodic Cold Explosions", "Periodic Lightning Explosions", "Periodic Elemental Explosions", "Extra Physical Damage Aura", "Haste Aura",
    "Energy Shield Aura", "Elemental Resistance Aura", "Temporal Bubble", "Hinder Aura", "Prevents Recovery Above 50%", "Periodic Invulnerability Aura", "Siphons Mana and Deals Lightning Damage", "Heals Allies and Suppresses Foe Recovery",
    "Siphons Flask Charges", "Reviving Minions", "Damage Taken From Minions First", "Shroud Walker", "Periodically Enrages", "Explodes Nearby Corpses", "Lightning Mirage When Hit", "Magma Barrier",
    "Conjures Ice Prisons", "Conjures Flamewalls", "Conjures Lightning Storms", "Extra Energy Shield", "Volatile Plants", "Volatile Crag", "Proximal Tangibility", "Bombardier",
    "Soul Eater", "Empowered Periodic Invulnerability Aura", "Siphons Mana and Deals Lightning Damage", "Empowered Reviving Minions", "Shroud Walker", "Enraged", "Lightning Mirages When Hit", "Empowering Volatile Plants",
    "Empowering Volatile Crag",
];
/// Номера украденного мода в строке «When stealing Periodically Enrages, instead gain…». Бывает и два: «Trail of Fire» у монстров разной силы
/// называется одинаково, и по поясу не понять, который из них. Пусто - такого названия в списке нет.
pub fn stolen_all(text: &str) -> Vec<f32> {
    let Some(rest) = text.strip_prefix("When stealing ") else { return Vec::new() };
    let Some(name) = rest.find(", instead ").map(|i| rest[..i].trim()) else { return Vec::new() };
    STOLEN.iter().enumerate().filter(|(_, n)| !n.is_empty() && n.eq_ignore_ascii_case(name)).map(|(i, _)| i as f32 + 1.0).collect()
}
pub fn stolen(text: &str) -> Option<f32> { stolen_all(text).first().copied() }
/// Зачарования Headhunter: «When stealing Periodically Enrages, instead gain a random…»: на месте решётки у трейда не число, а название
/// украденного мода монстра. И «Greater Forgemark»: у трейда в скобках стоит вид вещи.
fn worded(l: &Line, cat: &str) -> Option<Line> {
    if l.nf.ends_with("forgemark") {
        let kind = match cat.split('.').next()? { "armour" => "armour", "weapon" => "weapons", "accessory" => "jewellery", "jewel" => "jewel", _ => return None };
        return Some(Line { text: l.text.clone(), nf: format!("{} ({kind})", l.nf), nums: Vec::new() });
    }
    let rest = l.nf.strip_prefix("when stealing ")?;
    let i = rest.find(", instead ")?;
    let mut nums = l.nums.get(rest[..i].matches('#').count()..)?.to_vec();
    nums.insert(0, Num { v: 0.0, lo: 0.0, hi: 0.0, ranged: false });
    Some(Line { text: l.text.clone(), nf: format!("when stealing #{}", &rest[i..]), nums })
}

static PACK: &[u8] = include_bytes!("../data/pack.bin");

fn num_at(s: &[u8], mut i: usize) -> Option<usize> {
    // [+-]?\d+(\.\d+)?
    if matches!(s.get(i)?, b'+' | b'-') { i += 1; }
    if !s.get(i)?.is_ascii_digit() { return None; }
    while i < s.len() && s[i].is_ascii_digit() { i += 1; }
    if i + 1 < s.len() && s[i] == b'.' && s[i + 1].is_ascii_digit() {
        i += 1;
        while i < s.len() && s[i].is_ascii_digit() { i += 1; }
    }
    Some(i)
}

/// «173(170-179)% increased Physical Damage» -> текст «173% increased…», шаблон «#% increased…», число с границами.
pub fn read_line(src: &str) -> Line {
    let src = src.trim();
    let b = src.as_bytes();
    let mut l = Line::default();
    l.text.reserve(b.len());
    l.nf.reserve(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'(' && src[i..].starts_with("(...)") { i += 5; continue; }
        if b[i] == b'(' && src[i..].starts_with("()") { i += 2; continue; }
        if let Some(mut e) = num_at(b, i) {
            // «1,043»: разделитель тысяч
            let mut t = String::from(&src[i..e]);
            while e + 3 < b.len() + 0 && b[e] == b',' && b[e + 1..].len() >= 3 && b[e + 1..e + 4].iter().all(u8::is_ascii_digit) && b.get(e + 4).map_or(true, |c| !c.is_ascii_digit()) {
                t.push_str(&src[e + 1..e + 4]);
                e += 4;
            }
            let v: f32 = t.parse().unwrap_or(0.0);
            let mut n = Num { v, lo: v, hi: v, ranged: false };
            if b.get(e) == Some(&b'(') {
                if let Some(c) = src[e..].find(')') {
                    let inner = &src[e + 1..e + c];
                    let ib = inner.as_bytes();
                    if let Some(k) = num_at(ib, 0) {
                        let lo: Option<f32> = inner[..k].parse().ok();
                        if k == ib.len() {
                            if let Some(lo) = lo { n.lo = lo; n.hi = lo; e += c + 1; }
                        } else if ib[k] == b'-' && num_at(ib, k + 1) == Some(ib.len()) {
                            if let (Some(lo), Ok(hi)) = (lo, inner[k + 1..].parse::<f32>()) {
                                n.lo = lo.min(hi); n.hi = lo.max(hi); n.ranged = n.lo != n.hi; e += c + 1;
                            }
                        }
                    }
                }
            }
            l.text.push_str(&t);
            l.nf.push('#');
            l.nums.push(n);
            i = e;
        } else {
            let c = src[i..].chars().next().unwrap();
            if c != '\r' {
                l.text.push(c);
                if c == ' ' || c == '\t' { if !l.nf.ends_with(' ') { l.nf.push(' '); } } else { l.nf.extend(c.to_lowercase()); }
            }
            i += c.len_utf8();
        }
    }
    l
}

impl Db {
    pub fn embedded() -> Db {
        let n = u32::from_le_bytes(PACK[..4].try_into().unwrap()) as usize;
        let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&PACK[4..], n).expect("база повреждена");
        Db::from_text(Box::leak(String::from_utf8(raw).expect("база повреждена").into_boxed_str()))
    }

    pub fn from_text(s: &'static str) -> Db {
        let sec: Vec<&'static str> = s.split('\x1d').collect();
        let rows = |i: usize| sec[i].split('\n').filter(|l| !l.is_empty());
        let mut db = Db { stats: Vec::with_capacity(5000), templ: Map::default(), cands: Vec::with_capacity(8000), lits: Vec::new(), hints: Map::default(),
            classes: Vec::new(), bases: Map::default(), uniques: Vec::new(), best: Map::default(), by_id: Map::default() };
        for l in rows(0) {
            let mut f = l.split('\t');
            let id = f.next().unwrap();
            let mask = u16::from_str_radix(f.next().unwrap_or("0"), 16).unwrap_or(0);
            db.by_id.insert(id, db.stats.len() as u16);
            db.stats.push(Stat { id, mask, local: f.next() == Some("L"), lower: f.next() == Some("-") });
        }
        db.templ.reserve(8000);
        for l in rows(1) {
            let Some((nf, cs)) = l.split_once('\t') else { continue };
            let start = db.cands.len() as u32;
            for c in cs.split(';') {
                let (head, lits) = c.split_once('@').unwrap_or((c, ""));
                let (head, konst) = match head.split_once('=') { Some((h, k)) => (h, k.parse().ok()), None => (head, None) };
                let (num, neg) = match head.strip_suffix('~') { Some(h) => (h, true), None => (head, false) };
                let ls = db.lits.len() as u32;
                for p in lits.split(',').filter(|p| !p.is_empty()) {
                    if let Some((a, v)) = p.split_once(':') { db.lits.push((a.parse().unwrap_or(0), v.parse().unwrap_or(0.0))); }
                }
                db.cands.push(Cand { stat: num.parse().unwrap_or(0), neg, konst, lits: (ls, (db.lits.len() as u32 - ls) as u8) });
            }
            let n = (db.cands.len() as u32 - start) as u8;
            // перевод строки внутри шаблона записан как \n из двух знаков
            let key: &'static str = if nf.contains("\\n") { Box::leak(nf.replace("\\n", "\n").into_boxed_str()) } else { nf };
            db.templ.insert(key, (start, n));
        }
        for l in rows(2) { if let Some((i, v)) = l.split_once('\t') { db.hints.insert(i.parse().unwrap_or(0), v); } }
        db.classes = rows(3).filter_map(|l| l.split_once('\t')).collect();
        db.bases.reserve(4000);
        for l in rows(4) { if let Some((b, c)) = l.split_once('\t') { db.bases.insert(b, c.parse().unwrap_or(-1)); } }
        db.uniques = rows(5).filter_map(|l| l.split_once('\t')).collect();
        for l in rows(6) {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() == 6 {
                let g = if f[2] == "P" { 1 } else { 2 };
                db.best.insert((f[0].parse().unwrap_or(0), f[1].parse().unwrap_or(0), g), Best { max: f[3].parse().unwrap_or(0.0), ilvl: f[4].parse().unwrap_or(0), tiers: f[5].parse().unwrap_or(0) });
            }
        }
        db
    }

    /// Новый мод из свежего справочника трейда. true - такого ещё не было.
    pub fn add_trade(&mut self, id: &str, text: &str) -> bool {
        let Some((ty, suf)) = id.split_once('.') else { return false };
        let names = ["explicit", "implicit", "fractured", "crafted", "enchant", "rune", "desecrated", "sanctum", "skill"];
        let Some(bit) = names.iter().position(|n| *n == ty).map(|i| 1u16 << i) else { return false };
        if let Some(&i) = self.by_id.get(suf) {
            let s = &mut self.stats[i as usize];
            let new = s.mask & bit == 0;
            s.mask |= bit;
            return new;
        }
        if self.stats.len() >= 0x7FF0 || suf.len() > 120 { return false; }
        // таких модов единицы за обновление игры, поэтому строки просто остаются в памяти
        let suf: &'static str = Box::leak(suf.to_string().into_boxed_str());
        let i = self.stats.len() as u16;
        self.by_id.insert(suf, i);
        let local = text.ends_with(" (Local)");
        self.stats.push(Stat { id: suf, mask: bit, local, lower: false });
        let mut nf = String::new();
        let mut lits: Vec<(u8, f32)> = Vec::new();
        // «#» в тексте трейда - переменная, обычное число - часть текста
        let l = read_line(&text.trim_end_matches(" (Local)").replace("+#", "#").replace('#', "\u{1}"));
        let mut k = 0usize;
        let mut nums = l.nums.iter();
        for c in l.nf.chars() { match c { '\u{1}' => { nf.push('#'); k += 1; } '#' => { if let Some(n) = nums.next() { lits.push((k as u8, n.v)); } nf.push('#'); k += 1; } c => nf.push(c) } }
        let ls = self.lits.len() as u32;
        self.lits.extend(&lits);
        let c = Cand { stat: i, neg: false, konst: None, lits: (ls, lits.len() as u8) };
        // к шаблону с теми же словами добавляем ещё одного кандидата
        if self.templ.get(nf.as_str()).map_or(false, |x| x.1 >= 250) { return false; }
        let old: Vec<Cand> = self.templ.get(nf.as_str()).map_or(Vec::new(), |&(s, n)| self.cands[s as usize..s as usize + n as usize].to_vec());
        let start = self.cands.len() as u32;
        self.cands.extend(old); self.cands.push(c);
        let n = (self.cands.len() as u32 - start) as u8;
        self.templ.insert(Box::leak(nf.into_boxed_str()), (start, n));
        true
    }

    /// Текст каждого мода в виде шаблона - для обучения оценки.
    pub fn texts(&self) -> Vec<String> {
        let mut v = vec![String::new(); self.stats.len()];
        for (k, &(s, n)) in &self.templ { for c in &self.cands[s as usize..s as usize + n as usize] { let t = &mut v[c.stat as usize]; if !c.neg && (t.is_empty() || k.len() < t.len()) { *t = k.to_string(); } } }
        v
    }

    pub fn class(&self, name: &str) -> Option<u8> { self.classes.iter().position(|c| c.0 == name).map(|i| i as u8) }
    pub fn class_by_cat(&self, cat: &str) -> Option<u8> { self.classes.iter().position(|c| c.1 == cat).map(|i| i as u8) }
    pub fn stat_id(&self, id: &str) -> Option<u16> { self.by_id.get(id).copied() }
    pub fn best(&self, class: u8, stat: u16, gen: Gen) -> Option<Best> {
        match gen {
            Gen::None => self.best.get(&(class, stat, 1)).or_else(|| self.best.get(&(class, stat, 2))).copied(),
            g => self.best.get(&(class, stat, g as u8)).copied(),
        }
    }
    pub fn is_weapon(&self, class: Option<u8>) -> bool { class.map_or(false, |c| self.classes[c as usize].1.starts_with("weapon.")) }
    pub fn is_armour(&self, class: Option<u8>) -> bool { class.map_or(false, |c| { let t = self.classes[c as usize].1; t.starts_with("armour.") && t != "armour.quiver" }) }

    /// Все номера, которые может значить эта строка. Пусто - мод неизвестен.
    /// Если после всех подсказок осталось несколько номеров - вернём все: искать надо «любой из».
    pub fn find(&self, l: &Line, ty: Ty, gen: Gen, mod_name: &str, class: Option<u8>, out: &mut Vec<Hit>) {
        self.find_as(l, ty, gen, mod_name, class, false, out);
        if out.is_empty() { self.find_as(l, ty, gen, mod_name, class, true, out); }
        if out.is_empty() {
            let Some(w) = worded(l, class.map_or("", |c| self.classes[c as usize].1)) else { return };
            self.find_as(&w, ty, gen, mod_name, class, false, out);
            // мод монстра трейд хранит номером: знаем номер - найдём ровно такую строку, не знаем - любую этого вида
            let n = stolen(&l.text);
            for h in out.iter_mut() { let v = n.unwrap_or(0.0); *h = Hit { v, lo: v, hi: v, has_value: n.is_some(), ..*h }; }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn find_as(&self, l: &Line, ty: Ty, gen: Gen, mod_name: &str, class: Option<u8>, flip: bool, out: &mut Vec<Hit>) {
        out.clear();
        let mut key = if flip { None } else { self.templ.get(l.nf.as_str()) };
        if flip {
            // у трейда записан только один вариант («increased»), а на вещи противоположный: то же число с другим знаком
            for (a, b) in [("# reduced ", "# increased "), ("#% reduced ", "#% increased "), ("#% increased ", "#% reduced "), ("#% less ", "#% more "), ("#% more ", "#% less ")] {
                if l.nf.contains(a) { key = self.templ.get(l.nf.replacen(a, b, 1).as_str()); if key.is_some() { break; } }
            }
        }
        let Some(&(start, n)) = key else { return };
        for c in &self.cands[start as usize..start as usize + n as usize] {
            let lits = &self.lits[c.lits.0 as usize..c.lits.0 as usize + c.lits.1 as usize];
            if lits.iter().any(|&(p, v)| l.nums.get(p as usize).map_or(true, |x| x.v != v)) { continue; }
            let m = self.stats[c.stat as usize].mask;
            // расколотые, осквернённые и скрафченные моды - это обычные аффиксы: подходит и explicit
            let ok = m & ty.bit() != 0 || (matches!(ty, Ty::Fractured | Ty::Desecrated | Ty::Crafted) && m & Ty::Explicit.bit() != 0);
            if !ok { continue; }
            let vars: Vec<&Num> = l.nums.iter().enumerate().filter(|(i, _)| !lits.iter().any(|x| x.0 as usize == *i)).map(|x| x.1).collect();
            let (mut v, mut lo, mut hi, mut has) = (0.0, 0.0, 0.0, true);
            if let Some(k) = c.konst { v = k; lo = k; hi = k; }
            else if vars.is_empty() { has = false; }
            else if vars.len() == 2 { v = (vars[0].v + vars[1].v) / 2.0; lo = (vars[0].lo + vars[1].lo) / 2.0; hi = (vars[0].hi + vars[1].hi) / 2.0; }
            else { v = vars[0].v; lo = vars[0].lo; hi = vars[0].hi; }
            let neg = c.neg != flip;
            if neg { let t = lo; v = -v; lo = -hi; hi = -t; }
            let h = Hit { stat: c.stat, v, lo, hi, has_value: has, neg };
            // один номер мог прийти и из текста трейда, и из файлов игры: точнее тот, где известно значение
            match out.iter_mut().find(|x| x.stat == h.stat) {
                Some(o) => { if (h.has_value && !o.has_value) || h.neg { *o = h; } }
                None => out.push(h),
            }
        }
        if out.len() < 2 { return; }
        // 1) по имени аффикса: «Azmeri's» и «of Wisps» - разные моды с одинаковым текстом
        if gen != Gen::None && !mod_name.is_empty() {
            let tag = if gen == Gen::Prefix { b'P' } else { b'S' };
            let named = |s: u16| self.hints.get(&s).map_or(false, |h| h.split('|').any(|x| x.as_bytes()[0] == tag && &x[1..] == mod_name));
            if out.iter().any(|h| named(h.stat)) { out.retain(|h| named(h.stat)); }
            if out.len() < 2 { return; }
            // имени нет в базе (новый аффикс), но сторона известна
            let side = |s: u16| self.hints.get(&s).map_or(false, |h| h.split('|').any(|x| x.as_bytes()[0] == tag));
            if out.iter().any(|h| side(h.stat)) && !out.iter().any(|h| self.stats[h.stat as usize].local) { out.retain(|h| side(h.stat)); }
            if out.len() < 2 { return; }
        }
        // 2) бывает ли такой мод на этом классе вообще - знаем из таблицы тиров
        if let (Some(c), true) = (class, gen != Gen::None) {
            let n = out.iter().filter(|h| self.best(c, h.stat, gen).is_some()).count();
            if n > 0 && n < out.len() { out.retain(|h| self.best(c, h.stat, gen).is_some()); }
            if out.len() < 2 { return; }
        }
        // 3) мод самого предмета (урон оружия, броня вещи) или общий
        let local = |h: &Hit| self.stats[h.stat as usize].local;
        if out.iter().any(local) && !out.iter().all(local) {
            let own = class.map_or(false, |c| { let t = self.classes[c as usize].1; !(t.starts_with("accessory.") || t == "armour.quiver" || t == "jewel") });
            out.retain(|h| local(h) == own);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn line() {
        let l = read_line("173(170-179)% increased Physical Damage");
        assert_eq!((l.text.as_str(), l.nf.as_str()), ("173% increased Physical Damage", "#% increased physical damage"));
        assert_eq!(l.nums, vec![Num { v: 173.0, lo: 170.0, hi: 179.0, ranged: true }]);
        let l = read_line("-15(-20--10)% to Fire Resistance");
        assert_eq!((l.nf.as_str(), l.nums[0].lo, l.nums[0].hi), ("#% to fire resistance", -20.0, -10.0));
        let l = read_line("48(50-46)% reduced Duration of Bleeding on You");
        assert_eq!((l.nums[0].lo, l.nums[0].hi), (46.0, 50.0));
        let l = read_line("Legacy of Gold(...)");
        assert_eq!(l.nf, "legacy of gold");
        let l = read_line("Commanded leadership over 14,592 warriors under Kaom");
        assert_eq!((l.nf.as_str(), l.nums[0].v), ("commanded leadership over # warriors under kaom", 14592.0));
        let l = read_line("Leeches 7.59(7-7.9)% of Physical Damage as Mana");
        assert_eq!((l.nums[0].v, l.nums[0].hi), (7.59, 7.9));
        assert_eq!(read_line("Привет (мир").nf, "привет (мир");
    }
    #[test]
    fn new_mods_after_a_patch() {
        let mut db = Db::embedded();
        let mut h = Vec::new();
        let l = read_line("+12(10-15)% to Brand New Resistance per 5 Levels");
        db.find(&l, Ty::Explicit, Gen::None, "", None, &mut h);
        assert!(h.is_empty());
        assert!(db.add_trade("explicit.stat_1", "+#% to Brand New Resistance per 5 Levels"));
        assert!(!db.add_trade("explicit.stat_1", "+#% to Brand New Resistance per 5 Levels"));
        db.find(&l, Ty::Explicit, Gen::None, "", None, &mut h);
        assert_eq!((h.len(), h[0].v, db.stats[h[0].stat as usize].id), (1, 12.0, "stat_1"));
        db.find(&read_line("+12% to Brand New Resistance per 6 Levels"), Ty::Explicit, Gen::None, "", None, &mut h);
        assert!(h.is_empty(), "другое число в тексте - другой мод");
        // противоположное слово
        db.find(&read_line("15% reduced Rarity of Items found"), Ty::Explicit, Gen::None, "", None, &mut h);
        assert_eq!(h[0].v, -15.0);
    }
    #[test]
    fn azmeri() {
        // случай из жалобы: два разных мода с одинаковым текстом
        let db = Db::embedded();
        let c = db.class("Tablet");
        let mut h = Vec::new();
        let mut id = |t: &str, g, n: &str| { db.find(&read_line(t), Ty::Explicit, g, n, c, &mut h); h.iter().map(|x| (db.stats[x.stat as usize].id, x.v)).collect::<Vec<_>>() };
        assert_eq!(id("Map contains 1 additional Azmeri Spirit", Gen::Prefix, "Azmeri's"), [("stat_358129101", 1.0)]);
        assert_eq!(id("Map contains 2(1-2) additional Azmeri Spirits", Gen::Suffix, "of Wisps"), [("stat_775597083", 2.0)]);
        assert_eq!(id("Map contains an additional Azmeri Spirit", Gen::Suffix, "of Wisps"), [("stat_775597083", 1.0)]);
        // без имени аффикса честно оставляем оба варианта
        assert_eq!(id("Map contains 2 additional Azmeri Spirits", Gen::None, "").len(), 2);
    }
}
