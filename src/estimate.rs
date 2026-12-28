//! Оценка цены без запроса: модель обучена на снимке настоящих лотов и считается прямо на компьютере.
//! Состав: линейная часть (вес каждого мода) + деревья решений поверх неё. Результат - log2 цены в дивайнах.
use crate::data::{Db, Gen, Map, Ty};
use crate::item::{Item, Rarity};
use crate::rows::{at20, Known};

/// Группа похожих предметов со своей моделью.
pub const GROUPS: [(&str, &[&str]); 10] = [
    ("martial", &["weapon.bow", "weapon.crossbow", "weapon.spear", "weapon.onemace", "weapon.twomace", "weapon.warstaff", "weapon.talisman", "weapon.twosword", "weapon.onesword", "weapon.dagger", "weapon.oneaxe", "weapon.twoaxe", "weapon.claw", "weapon.flail", "weapon.trap"]),
    ("caster", &["weapon.wand", "weapon.staff", "weapon.sceptre"]),
    ("armour", &["armour.chest", "armour.helmet", "armour.gloves", "armour.boots", "armour.towershield", "armour.shield", "armour.targe", "armour.crestshield", "armour.buckler", "armour.focus"]),
    ("quiver", &["armour.quiver"]),
    ("amulet", &["accessory.amulet"]),
    ("ring", &["accessory.ring"]),
    ("belt", &["accessory.belt"]),
    ("jewel", &["jewel"]),
    ("tablet", &["map.tablet"]),
    ("waystone", &["map.waystone"]),
];
/// Карты появились в 1.1.12. Прежние версии ждут в файле оценки ровно столько групп, сколько было до них, поэтому в базе карты лежат отдельно.
pub const WAY: usize = 9;
/// Числа карты: название в окне и место среди признаков. Чем больше любое из них, тем карта не дешевле.
pub const NUMBERS: [(&str, usize); 5] = [("Monster Effectiveness", T_CRIT), ("Monster Rarity", T_BLOCK), ("Item Rarity", T_MANA), ("Pack Size", T_ATTR), ("Waystone Drop Chance", T_USES)];
/// Какое это число карты, если строка окна - одно из них. «Item Rarity» у карты две: ещё так называется редкость самой вещи.
pub fn number(r: &crate::rows::Row) -> Option<usize> { if !matches!(r.q, crate::rows::Q::Num("map_filters", _)) { return None; } NUMBERS.iter().position(|n| n.0 == r.label) }
/// Номера чисел карты среди частей цены: у модов таких номеров не бывает.
pub const PART: u16 = 0xFFF0;
pub const BASE: usize = 30;
pub const REFS: usize = 7;
/// Плотные признаки линейной части: урон, защита, суммы, число хороших модов
pub const DENSE: usize = 9;

const CAL: &[u8] = b"CAL1";

pub fn group_of(cat: &str) -> Option<usize> { GROUPS.iter().position(|g| g.1.contains(&cat)) }

#[derive(Debug, Clone)]
pub struct Group {
    /// Опорные значения по классу: дпс, скорость, броня, уклонение, щит, вард, дух
    pub refs: Vec<(u8, [f32; REFS])>,
    pub class_bias: Vec<(u8, f32)>,
    pub stats: Vec<u16>,
    /// Сколько раз мод встретился в снимке: по редким модам оценке верить нельзя
    pub seen: Vec<u16>,
    pub lin: Vec<f32>,
    pub lin0: f32,
    pub dense: [f32; DENSE],
    /// Узлы деревьев подряд: признак (0xFFFF - лист), порог или значение, правый потомок (левый - следующий узел)
    pub nodes: Vec<(u16, f32, u16)>,
    pub roots: Vec<u32>,
    pub bias: f32,
    /// Обычная ошибка (в степенях двойки) по полосам предсказанной цены
    pub err: [f32; 6],
    /// Самые дорогие вещи снимка (log2): дальше оценка была бы выдумкой
    pub top: f32,
    pub count: u32,
    /// Поправка оценки к настоящим поискам: цена = a + b * оценка (в удвоениях). Оценка учится на случайных лотах, а их цены - пожелания
    /// продавцов: дешёвые вещи в поиске находятся в разы дешевле. Выбор модов идёт по прежней оценке, поправляется только цена.
    pub cal: (f32, f32),
}

impl Default for Group {
    fn default() -> Self { Group { refs: Vec::new(), class_bias: Vec::new(), stats: Vec::new(), seen: Vec::new(), lin: Vec::new(), lin0: 0.0, dense: [0.0; DENSE], nodes: Vec::new(), roots: Vec::new(), bias: 0.0, err: [0.0; 6], top: 0.0, count: 0, cal: (0.0, 1.0) } }
}
#[derive(Debug, Clone, Default)]
pub struct Model { pub groups: Vec<Group>, pub day: u32, /// Частоты модов на вещах каждого вида
    pub freq: crate::freq::Freq }
/// Что известно о вещах того же вида: обученная оценка и частоты модов
#[derive(Clone, Copy, Default)]
pub struct Look<'a> { pub g: Option<&'a Group>, pub f: Option<&'a crate::freq::Cat>, /// Что на таких вещах обычно выбирает сам игрок
    pub own: Option<&'a crate::memory::Taste>, /// Что выбирают другие: из общей базы
    pub all: Option<&'a crate::memory::Taste> }

#[derive(Debug, Clone, Default)]
pub struct Guess { pub div: f32, pub lo: f32, pub hi: f32, pub conf: u8, /// На вещи есть моды, которых в снимке почти не было
    pub rare: bool, /// Вещь сильнее всего, что было в снимке: цена - «от»
    pub over: bool, /// (номер аффикса на предмете, во сколько раз меняет цену)
    pub parts: Vec<(u16, f32)> }

/// Предмет в числах: то, от чего зависит цена. Моды одного стата сложены.
#[derive(Debug, Clone, Default)]
pub struct Facts { pub class: u8, pub x: [f32; BASE], pub stats: Vec<(u16, f32)> }

const T_ILVL: usize = 0; const T_Q: usize = 1; const T_SOCK: usize = 2; const T_CORR: usize = 3; const T_NP: usize = 4; const T_NS: usize = 5;
const T_T1: usize = 6; const T_T2: usize = 7; const T_T3: usize = 8; const T_SUM: usize = 9; const T_DPS: usize = 10; const T_PDPS: usize = 11; const T_EDPS: usize = 12;
const T_CRIT: usize = 13; const T_APS: usize = 14; const T_AR: usize = 15; const T_EV: usize = 16; const T_ES: usize = 17; const T_WARD: usize = 18; const T_BLOCK: usize = 19; const T_SPIRIT: usize = 20;
const T_RES: usize = 21; const T_CHAOS: usize = 22; const T_LIFE: usize = 23; const T_MANA: usize = 24; const T_ATTR: usize = 25; const T_FRAC: usize = 26; const T_VEIL: usize = 27; const T_USES: usize = 28; const T_RAR: usize = 29;

/// Признаки предмета; `skip` - аффиксы, которых «как будто нет» (чтобы узнать, сколько они стоят).
pub fn facts(it: &Item, db: &Db, k: &Known, skip: &[u16]) -> Facts {
    let mut f = Facts { class: it.class.unwrap_or(0), ..Facts::default() };
    let x = &mut f.x;
    // Цену карты делают её числа и число модов, а не сами моды: по ним карты и ищут. Свои места среди признаков у карт не заняты.
    if it.way.tier > 0 {
        let w = &it.way;
        let v = [w.effectiveness, w.monster_rarity, w.rarity, w.pack, w.drop];
        for (i, v) in v.into_iter().enumerate() { if !skip.contains(&(PART + i as u16)) { x[NUMBERS[i].1] = v as f32; } }
        x[T_Q] = w.tier as f32;
        x[T_CORR] = it.corrupted as u8 as f32;
        let mut ids: Vec<u16> = it.mods.iter().filter(|m| m.gen != Gen::None).map(|m| m.group).collect();
        ids.sort_unstable(); ids.dedup();
        x[T_SOCK] = ids.len() as f32;
        // добыча растёт от всех чисел сразу, они перемножаются
        x[T_SUM] = NUMBERS[..4].iter().map(|n| (1.0 + x[n.1] / 100.0).log2()).sum();
        return f;
    }
    let mut s = at20(it);
    let (mut crit, mut aps) = (it.crit, it.aps);
    // качество, с которым посчитаны урон и защита в at20
    let q = if !it.corrupted { 1.2f32.max(1.0 + it.quality as f32 / 100.0) } else { 1.0 + it.quality as f32 / 100.0 };
    // убираем аффиксы по одному, каждый раз пересчитывая урон и защиту того, что осталось
    for (n, &g) in skip.iter().enumerate() {
        let gone = &skip[..n];
        let live = |m: &&crate::item::Mod| !m.hits.is_empty() && !gone.contains(&m.group);
        let sum = |id: u16| -> f32 { it.mods.iter().filter(live).filter(|m| m.hits[0].stat == id).map(|m| m.hits[0].v).sum() };
        let pt = sum(k.phys_pct);
        // сначала плоские прибавки, потом проценты: у гибридного мода есть и то и другое
        let mut own: Vec<&crate::item::Mod> = it.mods.iter().filter(live).filter(|m| m.group == g).collect();
        own.sort_by_key(|m| m.text.contains('%'));
        for m in own {
            let (h, t) = (m.hits[0], m.text.to_ascii_lowercase());
            if h.stat == k.phys_pct { s.pdps *= (100.0 + pt - h.v) / (100.0 + pt); }
            else if h.stat == k.add_phys { s.pdps = (s.pdps - h.v * (1.0 + pt / 100.0) * q * aps).max(0.0); }
            else if h.stat == k.add_fire || h.stat == k.add_cold || h.stat == k.add_light { s.edps = (s.edps - h.v * aps).max(0.0); }
            else if h.stat == k.las { let a = sum(k.las); let c = (100.0 + a - h.v) / (100.0 + a); aps *= c; s.pdps *= c; s.edps *= c; s.cdps *= c; }
            else if h.stat == k.lcrit { crit = (crit - h.v * (1.0 + sum(k.lcrit_pct) / 100.0)).max(0.0); }
            else if h.stat == k.lcrit_pct { let c = sum(k.lcrit_pct); crit *= (100.0 + c - h.v) / (100.0 + c); }
            else if db.is_armour(it.class) && db.stats[h.stat as usize].local {
                // общая сумма «% защиты» - по всем строкам с тем же видом защиты
                for (name, v) in [("armour", &mut s.ar), ("evasion", &mut s.ev), ("energy shield", &mut s.es), ("runic ward", &mut s.ward)] {
                    if !t.contains(name) || *v <= 0.0 { continue; }
                    let tot: f32 = it.mods.iter().filter(live).filter(|m| db.stats[m.hits[0].stat as usize].local && m.text.contains('%') && m.text.to_ascii_lowercase().contains(name)).map(|m| m.hits[0].v).sum();
                    if t.contains('%') { *v *= (100.0 + tot - h.v) / (100.0 + tot); } else { *v = (*v - h.v * (1.0 + tot / 100.0) * q).max(0.0); }
                }
            }
        }
        s.dps = s.pdps + s.edps + s.cdps;
    }
    x[T_ILVL] = it.ilvl.unwrap_or(0) as f32;
    x[T_Q] = it.quality as f32;
    x[T_SOCK] = it.sockets as f32;
    x[T_CORR] = it.corrupted as u8 as f32;
    x[T_VEIL] = it.veiled.0 as f32 + it.veiled.1 as f32;
    x[T_USES] = it.uses.unwrap_or(0) as f32;
    x[T_RAR] = match it.rarity { Rarity::Normal => 0.0, Rarity::Magic => 1.0, _ => 2.0 };
    x[T_DPS] = s.dps; x[T_PDPS] = s.pdps; x[T_EDPS] = s.edps; x[T_CRIT] = crit; x[T_APS] = aps;
    x[T_AR] = s.ar; x[T_EV] = s.ev; x[T_ES] = s.es; x[T_WARD] = s.ward; x[T_BLOCK] = it.block; x[T_SPIRIT] = it.spirit;
    let mut groups: Vec<(u16, Gen, u8, bool)> = Vec::new();
    for m in &it.mods {
        if skip.contains(&m.group) { continue; }
        let affix = matches!(m.ty, Ty::Explicit | Ty::Fractured | Ty::Desecrated | Ty::Crafted);
        if affix && m.gen != Gen::None && !groups.iter().any(|g| g.0 == m.group) { groups.push((m.group, m.gen, m.tier.unwrap_or(9), m.ty == Ty::Fractured)); }
        let Some(h) = m.hits.first() else { continue };
        let c = k.sums(h.stat);
        for j in 0..5 { x[[T_RES, T_CHAOS, T_LIFE, T_MANA, T_ATTR][j]] += c[j] * h.v; }
        if m.ty == Ty::Rune || m.ty == Ty::Skill { continue; }
        // доля от лучшего возможного ролла на этом классе; для модов без чисел - просто «есть»
        let b = db.best(f.class, h.stat, m.gen).map_or(0.0, |b| b.max);
        let v = if !h.has_value { 1.0 } else if b > 0.0 { h.v.abs() / b } else { (h.v.abs() / m.nums.first().map_or(1.0, |n| n.hi.abs().max(1.0))).min(1.0) };
        let id = if affix { h.stat } else { h.stat | 0x8000 }; // имплицит и порча - отдельные признаки
        x[T_SUM] += if affix { v.min(1.2) } else { 0.0 };
        match f.stats.iter_mut().find(|s| s.0 == id) { Some(s) => s.1 += v, None => f.stats.push((id, v)) }
    }
    for (_, g, t, fr) in &groups {
        if *g == Gen::Prefix { x[T_NP] += 1.0 } else { x[T_NS] += 1.0 }
        if *t <= 1 { x[T_T1] += 1.0; } if *t <= 2 { x[T_T2] += 1.0; } if *t <= 3 { x[T_T3] += 1.0; }
        if *fr { x[T_FRAC] = if *t <= 2 { 2.0 } else { 1.0 }; }
    }
    f
}

/// Какие базовые признаки только повышают цену (для обучения).
pub fn rising(i: usize) -> bool { !matches!(i, T_Q | T_CORR | T_NP | T_NS | T_VEIL | T_RAR) }

impl Group {
    /// Полный вектор признаков: базовые, поправка класса, линейная часть, моды.
    pub fn vector(&self, f: &Facts, lin_override: Option<f32>, out: &mut Vec<f32>) {
        out.clear();
        out.extend_from_slice(&f.x);
        if let Some(r) = self.refs.iter().find(|r| r.0 == f.class) {
            for (i, d) in [(T_DPS, 0), (T_PDPS, 0), (T_EDPS, 0), (T_APS, 1), (T_AR, 2), (T_EV, 3), (T_ES, 4), (T_WARD, 5), (T_SPIRIT, 6)] { if r.1[d] > 0.0 { out[i] /= r.1[d]; } }
        }
        out.push(self.class_bias.iter().find(|c| c.0 == f.class).map_or(0.0, |c| c.1));
        out.push(lin_override.unwrap_or_else(|| self.linear(f)));
        let n = out.len();
        out.resize(n + self.stats.len(), 0.0);
        for (s, v) in &f.stats { if let Some(i) = self.stats.iter().position(|x| x == s) { out[n + i] = *v; } }
    }
    pub fn dense_of(&self, f: &Facts) -> [f32; DENSE] {
        let r = self.refs.iter().find(|r| r.0 == f.class).map_or([0.0; REFS], |r| r.1);
        // цена растёт с уроном и защитой лавиной, поэтому берём логарифм доли от лучших вещей класса
        let part = |v: f32, r: f32| if r > 0.0 && v > 0.0 { v / r } else { 0.0 };
        let lg = |x: f32| if x > 0.0 { (x.max(0.05)).log2().max(-3.0) } else { 0.0 };
        let def = part(f.x[T_AR], r[2]).powi(2) + part(f.x[T_EV], r[3]).powi(2) + part(f.x[T_ES], r[4]).powi(2);
        let dps = part(f.x[T_DPS], r[0]);
        [lg(dps), (dps - 0.8).max(0.0) * 4.0, lg(def.sqrt()), f.x[T_RES] / 100.0, f.x[T_CHAOS] / 30.0, f.x[T_LIFE] / 150.0, f.x[T_T1], f.x[T_CORR], (f.x[T_NP] + f.x[T_NS] - 5.0) / 3.0]
    }
    pub fn linear(&self, f: &Facts) -> f32 { self.lin0 + self.dense_of(f).iter().zip(&self.dense).map(|(a, b)| a * b).sum::<f32>() + f.stats.iter().map(|(s, v)| self.stats.iter().position(|x| x == s).map_or(0.0, |i| self.lin[i] * v.min(1.5))).sum::<f32>() }
    /// Линейная часть лежит в векторе сразу после базовых признаков; деревья добавляют к ней поправку.
    pub fn predict(&self, v: &[f32]) -> f32 {
        let mut y = self.bias + v[BASE + 1];
        for &r in &self.roots {
            let mut i = r as usize;
            loop {
                let (f, t, right) = self.nodes[i];
                if f == 0xFFFF { y += t; break; }
                i = if v[f as usize] <= t { i + 1 } else { r as usize + right as usize };
            }
        }
        y
    }
}

pub fn band(y: f32) -> usize { if y < -7.0 { 0 } else if y < -4.0 { 1 } else if y < -1.5 { 2 } else if y < 1.0 { 3 } else if y < 3.5 { 4 } else { 5 } }

impl Model {
    pub fn embedded(db: &Db) -> Model { let mut m = Model::read(include_bytes!("../data/model.bin"), db).unwrap_or_default(); m.freq = crate::freq::Freq::embedded(); m }
    pub fn look(&self, it: &Item, db: &Db) -> Look<'_> { Look { g: self.group(it, db), f: self.freq.cats.get(it.category(db)), own: None, all: None } }

    /// Оценка редкого или магического предмета; None - для такого класса модели нет.
    /// Что известно о вещах того же вида, если для них есть обученная оценка.
    pub fn group(&self, it: &Item, db: &Db) -> Option<&Group> { self.groups.get(group_of(it.category(db))?).filter(|g| g.count > 0) }
    pub fn guess(&self, it: &Item, db: &Db, k: &Known) -> Option<Guess> {
        if !matches!(it.rarity, Rarity::Rare | Rarity::Magic) || it.unidentified { return None; }
        let gi = group_of(it.category(db))?;
        // магическое оружие и броню покупают как основу под крафт: модель училась на редких и тут соврёт
        if it.rarity == Rarity::Magic && !matches!(GROUPS[gi].0, "jewel" | "tablet") { return None; }
        let g = self.groups.get(gi).filter(|g| !g.roots.is_empty())?;
        let mut v = Vec::with_capacity(128);
        g.vector(&facts(it, db, k, &[]), None, &mut v);
        let raw = g.predict(&v);
        if !raw.is_finite() { return None; }
        // за пределами увиденных цен ничего не предсказываем: «не меньше N», а не «2000 дивайнов»
        let over = raw > g.top;
        let cal = |v: f32| g.cal.0 + g.cal.1 * v;
        let y = cal(raw.min(g.top));
        // у карты цену делят между собой её числа, у вещи - моды
        let way = gi == WAY;
        let mut ids: Vec<u16> = if way { let w = &it.way; [w.effectiveness, w.monster_rarity, w.rarity, w.pack, w.drop].iter().zip(PART..).filter(|v| *v.0 > 0).map(|v| v.1).collect() } else { it.mods.iter().filter(|m| m.gen != Gen::None).map(|m| m.group).collect() };
        ids.dedup();
        let parts = ids.iter().map(|&m| { g.vector(&facts(it, db, k, &[m]), None, &mut v); let d = raw - g.predict(&v); (m, if d.is_finite() { d.clamp(-5.0, 5.0).exp2() } else { 1.0 }) }).collect();
        // мод, которого в снимке почти не было, может стоить сколько угодно: честно раздвигаем верхнюю границу
        let few = it.mods.iter().filter(|m| !way && m.gen != Gen::None && !crate::rows::junk(&m.text)).filter(|m| m.hits.first().map_or(true, |h| g.stats.iter().position(|s| *s == h.stat).map_or(true, |i| g.seen[i] < 5))).count();
        let e = g.err[band(y)].max(0.4);
        let up = e + few.min(2) as f32 * 0.5;
        let conf = if over || few > 0 || e > 2.0 { 0 } else if e > 1.2 { 1 } else { 2 };
        Some(Guess { div: y.exp2(), lo: if over { y.exp2() } else { (y - e).exp2() }, hi: (y + up).min(cal(g.top).max(y) + 1.0).exp2(), conf, rare: few > 0 || over, over, parts })
    }

    /// Во сколько раз дешевле была бы вещь без всех этих аффиксов сразу. Перемножать их по отдельности нельзя: урон складывается из всех.
    pub fn without(&self, it: &Item, db: &Db, k: &Known, groups: &[u16]) -> f32 {
        let Some(g) = group_of(it.category(db)).and_then(|i| self.groups.get(i)).filter(|g| !g.roots.is_empty()) else { return 1.0 };
        let mut v = Vec::with_capacity(128);
        g.vector(&facts(it, db, k, &[]), None, &mut v);
        let y = g.predict(&v);
        g.vector(&facts(it, db, k, groups), None, &mut v);
        let d = y - g.predict(&v);
        if d.is_finite() { d.clamp(-6.6, 6.6).exp2() } else { 1.0 }
    }

    /// `part` - какие группы писать: в общей базе карты лежат отдельно от остальных.
    pub fn write(&self, db: &Db, part: std::ops::Range<usize>) -> Vec<u8> {
        let groups = &self.groups[part];
        let mut o = Vec::new();
        let f = |o: &mut Vec<u8>, v: f32| o.extend(v.to_le_bytes());
        let n = |o: &mut Vec<u8>, v: usize| o.extend((v as u32).to_le_bytes());
        n(&mut o, self.day as usize);
        n(&mut o, groups.len());
        for g in groups {
            n(&mut o, g.count as usize); f(&mut o, g.lin0); f(&mut o, g.bias);
            for e in g.dense { f(&mut o, e); }
            for e in g.err { f(&mut o, e); }
            f(&mut o, g.top);
            n(&mut o, g.refs.len());
            for r in &g.refs { o.push(r.0); for v in r.1 { f(&mut o, v); } }
            n(&mut o, g.class_bias.len());
            for r in &g.class_bias { o.push(r.0); f(&mut o, r.1); }
            n(&mut o, g.stats.len());
            for ((s, w), c) in g.stats.iter().zip(&g.lin).zip(&g.seen) {
                // храним имя, а не номер строки: база модов может обновиться отдельно от модели
                // мод мог исчезнуть из игры после обучения: пустое имя при чтении снова станет «незнакомым»
                let id = db.stats.get((s & 0x7FFF) as usize).map_or(&b""[..], |s| s.id.as_bytes());
                o.push((s >> 15) as u8); o.push(id.len() as u8); o.extend(id); f(&mut o, *w); o.extend(c.to_le_bytes());
            }
            n(&mut o, g.nodes.len());
            for t in &g.nodes { o.extend(t.0.to_le_bytes()); f(&mut o, t.1); o.extend(t.2.to_le_bytes()); }
            n(&mut o, g.roots.len());
            for r in &g.roots { n(&mut o, *r as usize); }
        }
        // в конце, после всех групп: версии до 1.1.7 читают файл до этого места и поправку просто не замечают
        o.extend(CAL);
        for g in groups { f(&mut o, g.cal.0); f(&mut o, g.cal.1); }
        let mut z = (o.len() as u32).to_le_bytes().to_vec();
        z.extend(miniz_oxide::deflate::compress_to_vec(&o, 9));
        z
    }

    pub fn read(z: &[u8], db: &Db) -> Option<Model> {
        let len = u32::from_le_bytes(z.get(..4)?.try_into().ok()?) as usize;
        // настоящая оценка разворачивается в полмегабайта; больше шестнадцати - это уже не она
        if len > 16 << 20 { return None; }
        let b = miniz_oxide::inflate::decompress_to_vec_with_limit(&z[4..], len).ok()?;
        let mut i = 0usize;
        let mut take = |n: usize| { let s = b.get(i..i + n); i += n; s };
        macro_rules! n { () => { u32::from_le_bytes(take(4)?.try_into().ok()?) as usize } }
        macro_rules! f { () => { f32::from_le_bytes(take(4)?.try_into().ok()?) } }
        let mut m = Model { day: n!() as u32, ..Model::default() };
        for _ in 0..n!() {
            let mut g = Group { count: n!() as u32, lin0: f!(), bias: f!(), ..Group::default() };
            for e in 0..DENSE { g.dense[e] = f!(); }
            for e in 0..6 { g.err[e] = f!(); }
            g.top = f!();
            for _ in 0..n!() { let c = take(1)?[0]; let mut r = [0.0; REFS]; for v in r.iter_mut() { *v = f!(); } g.refs.push((c, r)); }
            for _ in 0..n!() { let c = take(1)?[0]; g.class_bias.push((c, f!())); }
            for _ in 0..n!() {
                let hi = take(1)?[0] as u16; let l = take(1)?[0] as usize;
                let id = std::str::from_utf8(take(l)?).ok()?;
                g.stats.push(db.stat_id(id).map_or(0x7FFF, |s| s | hi << 15));
                g.lin.push(f!());
                g.seen.push(u16::from_le_bytes(take(2)?.try_into().ok()?));
            }
            for _ in 0..n!() { let a = u16::from_le_bytes(take(2)?.try_into().ok()?); let t = f!(); let r = u16::from_le_bytes(take(2)?.try_into().ok()?); g.nodes.push((a, t, r)); }
            for _ in 0..n!() { g.roots.push(n!() as u32); }
            // испорченный файл не должен увести за границы массива
            if g.stats.len() > 3000 || g.refs.len() > 255 || g.class_bias.len() > 255 { return None; }
            let nf = BASE + 2 + g.stats.len();
            if g.nodes.iter().any(|t| t.0 != 0xFFFF && t.0 as usize >= nf) || g.roots.iter().any(|&r| r as usize >= g.nodes.len()) { return None; }
            if g.roots.windows(2).any(|w| w[0] >= w[1]) { return None; }
            for (j, &r) in g.roots.iter().enumerate() {
                let end = g.roots.get(j + 1).map_or(g.nodes.len(), |&e| e as usize);
                for q in r as usize..end { let t = g.nodes[q]; if t.0 != 0xFFFF && (q + 1 >= end || r as usize + t.2 as usize >= end || r as usize + t.2 as usize <= q) { return None; } }
            }
            m.groups.push(g);
        }
        if take(4) == Some(CAL) {
            for g in m.groups.iter_mut() { let c = (f!(), f!()); if !(c.0.abs() < 20.0 && (0.3..=3.0).contains(&c.1)) { return None; } g.cal = c; }
        }
        // в прежних файлах карт нет
        while m.groups.len() < GROUPS.len() { m.groups.push(Group::default()); }
        Some(m)
    }
}

/// Одна проверка игрока: группа, оценка и настоящая цена (log2), день. Цена относится не к вещи целиком, а к набору модов, по которому
/// искали, поэтому помним именно его: что требовали и насколько сильным оно было.
#[derive(Debug, Clone, PartialEq)]
pub struct Rec { pub g: u8, /// Вид вещи: лук и арбалет из одной группы, но цены у них свои
    pub class: u8, pub y: f32, pub real: f32, pub day: u32, /// Условия поиска: мод (номер стата) или свойство (`PROP` + место среди признаков) и его сила
    pub ask: Vec<(u16, f32)>, /// Искали только такую базу; 0 - любую
    pub base: u32 }
const PROP: u16 = 0xFF00;
/// Поправка по собственным проверкам: насколько трейд расходился с оценкой на таких вещах.
#[derive(Debug, Default, Clone)]
pub struct Learned { pub rec: Vec<Rec> }
#[derive(Debug, Default, Clone, Copy)]
pub struct Fix { /// На сколько удвоений сдвинуть оценку
    pub shift: f32, /// Сколько поисков по таким же модам за этим стоит и насколько расходились их цены
    pub near: f32, pub spread: f32 }

/// Что из вещи было условием поиска: включённые строки окна в числах оценки. None - среди условий есть такое, которого оценка не знает:
/// молча забыть его нельзя, иначе цена полного набора досталась бы вещам без него.
pub fn asked(r: &crate::rows::Rows, f: &Facts, k: &Known) -> Option<Vec<(u16, f32)>> {
    use crate::rows::{Kind, Q};
    let mut o: Vec<(u16, f32)> = Vec::new();
    for x in r.list.iter().filter(|x| x.on && matches!(x.q, Q::Stat(_) | Q::Num(..) | Q::Sum(..))) {
        // уровень, гнёзда, качество и число использований на цену набора модов почти не влияют
        if matches!(x.label.as_str(), "Item Level" | "Requires Level" | "Rune Sockets" | "Quality" | "Sockets" | "Level") || x.stat == u16::MAX - 10 { continue; }
        // «всего урона стихиями» оценка знает по частям: какие стихии на вещи есть, те и требовали
        if x.stat == crate::rows::ELE {
            let part = match (x.min, x.val) { (Some(m), Some(v)) if v > 0.0 => (m / v).clamp(0.0, 1.0), _ => 1.0 };
            for s in [k.att_fire, k.att_cold, k.att_light] { let v = have(f, s) * part; if v > 0.0 && v.is_finite() && !o.iter().any(|q| q.0 == s) { o.push((s, v)); } }
            continue;
        }
        let code = match (x.kind, x.label.as_str()) {
            (Kind::Prop, l) => match l { "DPS" => PROP | T_DPS as u16, "Physical DPS" => PROP | T_PDPS as u16, "Elemental DPS" => PROP | T_EDPS as u16, "Armour" => PROP | T_AR as u16, "Evasion Rating" => PROP | T_EV as u16, "Energy Shield" => PROP | T_ES as u16, "Spirit" => PROP | T_SPIRIT as u16, _ => return None },
            (Kind::Pseudo, _) if x.stat >= u16::MAX - 5 && x.stat < u16::MAX => PROP | (T_RES as u16 + (u16::MAX - 1 - x.stat)),
            (Kind::Explicit | Kind::Fractured | Kind::Desecrated | Kind::Crafted, _) if x.stat < 0x7FFF => x.stat,
            (Kind::Implicit | Kind::Enchant, _) if x.stat < 0x7FFF => x.stat | 0x8000,
            _ => return None,
        };
        // игрок мог потребовать меньше, чем есть на вещи: цена относится к тому, что просили
        let part = match (x.min, x.val) { (Some(m), Some(v)) if v > 0.0 && !x.lower => (m / v).clamp(0.0, 1.0), _ => 1.0 };
        let v = have(f, code) * part;
        if !(v > 0.0 && v.is_finite()) { return None; }
        if !o.iter().any(|q| q.0 == code) { o.push((code, v)); }
    }
    o.sort_by_key(|q| q.0);
    if o.is_empty() { None } else { Some(o) }
}
fn have(f: &Facts, code: u16) -> f32 { if code >= PROP { f.x.get((code & 0xFF) as usize).copied().unwrap_or(0.0) } else { f.stats.iter().find(|s| s.0 == code).map_or(0.0, |s| s.1) } }

impl Rec {
    /// Относится ли цена этого поиска к вещи: на ней должны быть все моды, по которым искали. 1 - с теми же числами, меньше - числа другие,
    /// 0 - какого-то мода нет или он вдвое слабее либо сильнее: это уже другая вещь.
    pub fn fits(&self, f: &Facts, base: u32, group: Option<&Group>) -> f32 {
        if self.ask.is_empty() || self.class != f.class || (self.base != 0 && self.base != base) { return 0.0; }
        let lin = |code: u16| group.and_then(|g| g.stats.iter().position(|s| *s == code).map(|i| g.lin[i].abs().min(3.0)));
        let (mut same, mut all) = (0.0, 0.0);
        for (code, v) in &self.ask {
            let u = have(f, *code);
            if !(u.is_finite() && v.is_finite() && u > 0.0) { return 0.0; }
            let r = u.min(*v) / u.max(*v).max(1e-6);
            if r < 0.5 { return 0.0; }
            // мод, который сильнее двигает цену, и сравниваем строже
            let w = 0.2 + if *code >= PROP { 1.5 } else { lin(*code).unwrap_or(0.6) };
            same += w * r; all += w;
        }
        // На вещи есть и другие моды, которые двигают цену, а в том поиске их не требовали: чем больше их вес, тем меньше он о ней говорит.
        let rest: f32 = f.stats.iter().filter(|s| !self.ask.iter().any(|q| q.0 == s.0)).map(|s| lin(s.0).map_or(0.0, |w| (w - 0.4).max(0.0))).sum();
        same / all * (all / (all + rest)).sqrt()
    }
    /// Один и тот же набор модов, сколько бы раз, с какими бы числами и на каких бы базах его ни искали.
    fn alike(&self, o: &Rec) -> bool { self.ask.len() == o.ask.len() && self.ask.iter().zip(&o.ask).all(|(a, b)| a.0 == b.0) }
}

impl Learned {
    pub fn add(&mut self, r: Rec) {
        // тот же вопрос с теми же числами задали снова: новая цена вместо прежней, а не два свидетельства вместо одного
        self.rec.retain(|o| o.g != r.g || o.base != r.base || o.class != r.class || !o.alike(&r) || o.ask.iter().zip(&r.ask).any(|(a, b)| (a.1 - b.1).abs() > 1e-4));
        self.rec.push(r);
        if self.rec.len() > 600 { self.rec.remove(0); }
    }
    /// Поиск по модам, которые есть и на этой вещи, двигает оценку почти целиком. Остальные поиски того же вида говорят только об общем уровне
    /// цен: каждый набор модов - один голос, берём средний из них, и влияет он слабо, пока разных наборов мало.
    pub fn fix(&self, g: u8, y: f32, day: u32, f: &Facts, base: u32, group: Option<&Group>) -> Fix {
        // уверенность даёт самый подходящий поиск, а не число повторов: `top` - его вес, `near` - сумма для среднего
        let (mut near, mut sum, mut sq, mut top) = (0.0f32, 0.0, 0.0, 0.0f32);
        let mut votes: Vec<(&Rec, f32, f32)> = Vec::new();
        for r in self.rec.iter().rev().filter(|r| r.g == g) {
            let age = 0.93f32.powi(day.saturating_sub(r.day).min(200) as i32);
            let s = r.fits(f, base, group);
            if s > 0.0 {
                let (k, d) = (s.powi(4) * age, (r.real - r.y).clamp(-5.0, 5.0));
                near += k; sum += k * d; sq += k * d * d; top = top.max(k);
            } else if !votes.iter().any(|v| v.0.alike(r)) {
                // от новых к старым: за набор говорит последняя проверка
                votes.push((r, (-(r.y - y).powi(2) / 4.5).exp() * age, (r.real - r.y).clamp(-3.0, 3.0)));
            }
        }
        votes.sort_by(|a, b| a.2.total_cmp(&b.2));
        let all: f32 = votes.iter().map(|v| v.1).sum();
        let mut half = all / 2.0;
        let mid = votes.iter().find(|v| { half -= v.1; half <= 0.0 }).map_or(0.0, |v| v.2);
        // об уровне цен вообще судим не раньше, чем проверены хотя бы три разных набора
        let broad = if votes.len() < 3 { 0.0 } else { mid * all / (all + 6.0) };
        if near <= 0.0 { return Fix { shift: broad, near: 0.0, spread: 0.0 }; }
        let c = top / (top + 0.15);
        let shift = c * sum / near + (1.0 - c) * broad;
        Fix { shift: if shift.is_finite() { shift } else { 0.0 }, near: top, spread: (sq / near - (sum / near).powi(2)).max(0.0).sqrt() }
    }
}

pub type Ids = Map<u16, usize>;
