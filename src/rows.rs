//! Строки окна оценки: что показать, что выбрать по умолчанию и что отправить на трейд.
use crate::data::{Db, Gen, Hit, Num, Ty};
use crate::estimate::Look;
use crate::item::{Item, Rarity};
use crate::memory;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { Prop, Implicit, Enchant, Rune, Skill, Explicit, Fractured, Desecrated, Crafted, Pseudo, State }

/// Как строка уходит в запрос.
#[derive(Debug, Clone, PartialEq)]
pub enum Q {
    /// Числовой фильтр сайта: группа и имя
    Num(&'static str, &'static str),
    /// Выбор из списка: группа, имя, значение
    Opt(&'static str, &'static str, &'static str),
    /// Моды: подходит любой из номеров
    Stat(Vec<String>),
    /// Сумма нескольких модов: номера, число ступеней и доля одной ступени от искомой суммы. Взвешенную сумму трейд даёт только вошедшим
    /// в аккаунт, поэтому просим «не меньше n из условий: каждый мод от u, 2u … nu»: сработает n ступеней - значит, вместе не меньше n·u.
    Sum(Vec<String>, u8, f32),
    /// «Можно крафтить»: не порчен, не зеркальный, не освящён
    Modifiable,
    Info,
}

#[derive(Debug, Clone)]
pub struct Row {
    pub kind: Kind,
    pub sec: u8,
    pub label: String,
    pub text: String,
    pub tier: String,
    pub tier_gen: Gen,
    pub on: bool,
    pub hidden: bool,
    pub val: Option<f32>,
    pub lo: f32,
    pub hi: f32,
    pub min: Option<f32>,
    pub max: Option<f32>,
    /// true - чем меньше, тем лучше (границу ставим сверху)
    pub lower: bool,
    pub q: Q,
    /// Номер стата для оценки цены (u16::MAX, если это не мод)
    pub stat: u16,
    /// Во сколько раз строка меняет оценку цены; 1 - не влияет
    pub mult: f32,
    /// Обычный двойник фрактурного мода из предыдущей строки: виден, только пока фрактурный не выбран
    pub alt: bool,
    /// Уже учтено в свойствах или суммах: сам по себе в поиск не попадает
    pub covered: bool,
    /// Одинаковый мод и фрактурный, и обычный: строка отвечает только за фрактурную часть (1) или только за обычную (2)
    pub part: u8,
}

#[derive(Debug, Clone)]
pub struct Rows { pub list: Vec<Row>, pub base_on: bool, pub name_on: bool }

/// Строка «всего урона стихиями к атакам»: своей у трейда нет, а строителю всё равно, огонь это или молния.
pub const ELE: u16 = u16::MAX - 11;
/// На сколько порядков такое условие сужает поиск среди колец, перчаток и колчанов (снимок 27.12.2026).
const ELE_SEEN: [(f32, f32); 8] = [(8.0, 0.35), (15.0, 0.42), (20.0, 0.55), (30.0, 0.9), (40.0, 1.2), (50.0, 1.6), (60.0, 2.1), (80.0, 2.5)];
/// Как разложить сумму на ступени, чтобы и сама вещь нашлась, и гарантированная сумма была поближе к настоящей. `v` - урон каждого мода.
pub fn steps(v: &[f32]) -> (u8, f32) {
    let all: f32 = v.iter().sum();
    let mut best = (4u8, 0.0f32);
    if all <= 0.0 { return (4, 0.2); }
    // больше двенадцати условий (четыре ступени на три стихии) трейд без входа в аккаунт может и не принять
    for n in 2..=4u8 {
        let fits = |u: f32| v.iter().map(|p| ((p / u + 1e-3).floor() as u32).min(n as u32)).sum::<u32>() >= n as u32;
        let u = v.iter().flat_map(|p| (1..=n).map(move |k| p / k as f32)).filter(|u| *u > 0.0 && fits(*u)).fold(0.0, f32::max) / all;
        // при почти равной точности мельче ступени лучше: находится больше похожих вещей
        if u * n as f32 + 0.03 >= best.0 as f32 * best.1 { best = (n, u); }
    }
    best
}

/// Зачарование Headhunter с известным номером украденного мода: ищется ровно такая строка, а её число - не ролл, а номер.
pub fn coded(x: &Row) -> bool { x.kind == Kind::Enchant && x.val.is_some() && x.text.starts_with("When stealing ") }

impl Rows {
    /// Искать не ровно такую строку, а того же вида с любым украденным модом. false - искали и так без номера.
    pub fn any_stolen(&mut self) -> bool { let i = self.stolen(); if let Some(i) = i { self.enable(i + 1); } i.is_some() }
    /// Включённая точная строка, у которой есть двойник «любой мод».
    pub fn stolen(&self) -> Option<usize> { (1..self.list.len()).map(|i| i - 1).find(|&i| self.list[i].on && coded(&self.list[i]) && self.list[i + 1].alt) }
    pub fn shown(&self, i: usize) -> bool { !(self.list[i].alt && i > 0 && self.list[i - 1].on) }
    /// Клик по строке. Фрактурный мод и его обычный двойник одновременно не ищутся.
    pub fn toggle(&mut self, i: usize) {
        if matches!(self.list[i].q, Q::Info) { return; }
        if self.list[i].on { self.list[i].on = false; } else { self.enable(i); }
    }
    pub fn enable(&mut self, i: usize) {
        self.list[i].on = true;
        if self.list[i].alt && i > 0 { self.list[i - 1].on = false; }
        if self.list.get(i + 1).map_or(false, |r| r.alt) { self.list[i + 1].on = false; }
    }
    /// Сколько выбранных модов трейд может считать «не меньше стольких-то из».
    pub fn mods_on(&self) -> usize { let mut s: Vec<&str> = self.list.iter().filter(|r| r.on).filter_map(|r| match &r.q { Q::Stat(i) if i.len() == 1 => Some(i[0].as_str()), _ => None }).collect(); s.sort_unstable(); s.dedup(); s.len() }
    /// Можно ли искать без ещё одного мода: хоть что-то поиск ограничивать должно.
    pub fn can_miss(&self, miss: usize) -> bool {
        let n = self.mods_on();
        let other = self.base_on || self.name_on || self.list.iter().any(|r| r.on && matches!(r.q, Q::Num(..)) && !matches!(r.label.as_str(), "Item Level" | "Requires Level"));
        miss < n && (miss + 1 < n || other)
    }
}

macro_rules! known { ($($n:ident = $id:literal),* $(,)?) => {
    /// Номера модов, которые нужны поимённо.
    #[derive(Debug, Clone, Copy)] pub struct Known { $(pub $n: u16),* }
    impl Known { pub fn new(db: &Db) -> Known { Known { $($n: db.stat_id($id).unwrap_or(u16::MAX)),* } } }
} }
known! {
    life = "stat_3299347043", mana = "stat_1050105434", str_ = "stat_4080418644", dex = "stat_3261801346", int = "stat_328541901",
    attr = "stat_1379411836", attr2 = "stat_2897413282", str_dex = "stat_538848803", str_int = "stat_1535626285", dex_int = "stat_2300185227",
    fire = "stat_3372524247", cold = "stat_4220027924", light = "stat_1671376347", chaos = "stat_2923486259", ele = "stat_2901986750", all_res = "stat_3128852541",
    fire_cold = "stat_2915988346", cold_light = "stat_4277795662", fire_light = "stat_3441501978", fire_chaos = "stat_378817135", cold_chaos = "stat_3393628375", light_chaos = "stat_3465022881",
    ms = "stat_2250533757", phys_pct = "stat_1509134228", add_phys = "stat_1940865751", add_fire = "stat_709508406", add_cold = "stat_1037193709", add_light = "stat_3336890334", att_fire = "stat_1573130764", att_cold = "stat_4067062424", att_light = "stat_1754445556",
    las = "stat_210067635", lcrit = "stat_518292764", lcrit_pct = "stat_2375316951", spirit = "stat_3981240776", rarity = "stat_3917489142",
}

impl Known {
    /// Вклад мода в суммы: (стихийные резисты, хаос, жизнь, мана, атрибуты)
    pub fn sums(&self, s: u16) -> [f32; 5] {
        let x = |e: f32, c: f32, l: f32, m: f32, a: f32| [e, c, l, m, a];
        match s {
            _ if s == u16::MAX => [0.0; 5],
            _ if s == self.fire || s == self.cold || s == self.light => x(1.0, 0.0, 0.0, 0.0, 0.0),
            _ if s == self.ele => x(3.0, 0.0, 0.0, 0.0, 0.0),
            _ if s == self.all_res => x(3.0, 1.0, 0.0, 0.0, 0.0),
            _ if s == self.fire_cold || s == self.cold_light || s == self.fire_light => x(2.0, 0.0, 0.0, 0.0, 0.0),
            _ if s == self.fire_chaos || s == self.cold_chaos || s == self.light_chaos => x(1.0, 1.0, 0.0, 0.0, 0.0),
            _ if s == self.chaos => x(0.0, 1.0, 0.0, 0.0, 0.0),
            _ if s == self.life => x(0.0, 0.0, 1.0, 0.0, 0.0),
            _ if s == self.mana => x(0.0, 0.0, 0.0, 1.0, 0.0),
            // 1 сила = 2 жизни, 1 интеллект = 2 маны
            _ if s == self.str_ => x(0.0, 0.0, 2.0, 0.0, 1.0),
            _ if s == self.dex => x(0.0, 0.0, 0.0, 0.0, 1.0),
            _ if s == self.int => x(0.0, 0.0, 0.0, 2.0, 1.0),
            _ if s == self.attr || s == self.attr2 => x(0.0, 0.0, 2.0, 2.0, 3.0),
            _ if s == self.str_dex => x(0.0, 0.0, 2.0, 0.0, 2.0),
            _ if s == self.str_int => x(0.0, 0.0, 2.0, 2.0, 2.0),
            _ if s == self.dex_int => x(0.0, 0.0, 0.0, 2.0, 2.0),
            _ => [0.0; 5],
        }
    }
}

/// Число для показа: без лишних нулей, до двух знаков.
pub fn fmt(v: f32) -> String {
    let r = (v as f64 * 100.0).round() / 100.0;
    if r == r.trunc() { format!("{}", r as i64) } else { let s = format!("{r:.2}"); s.trim_end_matches('0').to_string() }
}

/// Подставляет новые числа в текст мода (для сложенных одинаковых модов).
pub fn with_nums(text: &str, nums: &[f32]) -> String {
    let b = text.as_bytes();
    let (mut o, mut i, mut k) = (String::new(), 0, 0);
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let mut e = i;
            while e < b.len() && (b[e].is_ascii_digit() || (b[e] == b'.' && b.get(e + 1).map_or(false, u8::is_ascii_digit))) { e += 1; }
            match nums.get(k) { Some(v) => o.push_str(&fmt(v.abs())), None => o.push_str(&text[i..e]) }
            k += 1;
            i = e;
        } else {
            let c = text[i..].chars().next().unwrap();
            o.push(c);
            i += c.len_utf8();
        }
    }
    o
}

/// Свойства предмета при качестве 20%, как их считает трейд.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats20 { pub pdps: f32, pub edps: f32, pub cdps: f32, pub dps: f32, pub ar: f32, pub ev: f32, pub es: f32, pub ward: f32 }

pub fn at20(i: &Item) -> Stats20 {
    // проверено на лотах: порченые вещи трейд не пересчитывает, качество выше 20 не урезает
    let k = if !i.corrupted && i.quality < 20 { 1.2 / (1.0 + i.quality as f32 / 100.0) } else { 1.0 };
    let avg = |r: (f32, f32)| (r.0 + r.1) / 2.0;
    // трейд округляет минимум и максимум по отдельности
    let ph = (((i.phys.0 * k).round()) + (i.phys.1 * k).round()) / 2.0;
    let pdps = ph * i.aps;
    let edps = i.ele.iter().map(|r| avg(*r)).sum::<f32>() * i.aps;
    let cdps = avg(i.chaos) * i.aps;
    Stats20 { pdps, edps, cdps, dps: pdps + edps + cdps, ar: (i.armour * k).round(), ev: (i.evasion * k).round(), es: (i.es * k).round(), ward: (i.ward * k).round() }
}

struct Acc { kind: Kind, hits: Vec<Hit>, nums: Vec<Num>, text: String, v: f32, lo: f32, hi: f32, tier: Option<u8>, gen: Gen, n: u32, /// Фрактурная часть, если она есть: текст, значение, границы, тир, сторона
    frac: Option<(String, Hit, Option<u8>, Gen)>, /// Обычная часть рядом с фрактурной: текст, числа, сумма, границы, лучший тир, сторона
    rest: Option<(String, Vec<Num>, f32, f32, f32, Option<u8>, Gen)> }

/// Номера для запроса. Поиск по explicit.* на трейде сам находит расколотые, осквернённые и крафтовые варианты
/// (проверено: «fractured X и не explicit X» даёт ноль лотов), поэтому одного номера достаточно.
fn ids(db: &Db, hits: &[Hit], ty: Ty) -> Vec<String> {
    let mut v = Vec::new();
    for h in hits {
        let s = &db.stats[h.stat as usize];
        let order = [Ty::Explicit, Ty::Fractured, Ty::Desecrated, Ty::Crafted, Ty::Implicit, Ty::Enchant, Ty::Rune];
        if let Some(t) = std::iter::once(&ty).chain(&order).find(|t| s.mask & t.bit() != 0) { v.push(format!("{}{}.{}", if h.neg != hits[0].neg && h.has_value { "-" } else { "" }, t.name(), s.id)); }
    }
    v
}

pub fn build(it: &Item, db: &Db, k: &Known) -> Rows {
    let mut r: Vec<Row> = Vec::with_capacity(24);
    let cat = it.category(db);
    let weapon = cat.starts_with("weapon.");
    let armour = db.is_armour(it.class);
    let unique = it.rarity == Rarity::Unique;
    let gear = matches!(it.rarity, Rarity::Normal | Rarity::Magic | Rarity::Rare | Rarity::Unique);
    let blank = |kind, sec, label: &str, text: String| Row { kind, sec, label: label.into(), text, tier: String::new(), tier_gen: Gen::None, on: false, hidden: false, val: None, lo: 0.0, hi: 0.0, min: None, max: None, lower: false, q: Q::Info, stat: u16::MAX, mult: 1.0, alt: false, covered: false, part: 0 };
    let prop = |sec, label: &str, v: f32, suffix: &str, g, id| {
        let mut x = blank(Kind::Prop, sec, label, format!("{}{}", fmt(v), suffix));
        // урон и защиту трейд округляет чуть иначе: берём целую часть, чтобы сама вещь точно попадала в свой поиск
        x.val = Some(v); x.min = Some(if v >= 20.0 { v.floor() } else { v }); x.q = Q::Num(g, id);
        x
    };

    // --- шапка
    if gear && !unique {
        let (n, o) = match it.rarity { Rarity::Magic => ("Magic", "magic"), Rarity::Rare => ("Rare", "rare"), _ => ("Normal", "normal") };
        let mut x = blank(Kind::Prop, 0, "Item Rarity", n.into());
        x.q = Q::Opt("type_filters", "rarity", o);
        x.on = true;
        r.push(x);
    }
    if let Some(l) = it.ilvl.filter(|_| gear) {
        let mut x = prop(0, "Item Level", l as f32, "", "type_filters", "ilvl");
        // уровень важен для основ под крафт: пустых и почти пустых
        x.on = it.rarity == Rarity::Normal && l >= 65 && !cat.starts_with("map.");
        r.push(x);
    }
    if let Some(l) = it.req_level.filter(|_| gear) {
        let mut x = blank(Kind::Prop, 0, "Requires Level", l.to_string());
        x.val = Some(l as f32); x.max = Some(l as f32); x.lower = true; x.q = Q::Num("req_filters", "lvl");
        r.push(x);
    }
    if it.sockets > 0 && (weapon || armour) {
        let mut x = prop(1, "Rune Sockets", it.sockets as f32, "", "equipment_filters", "rune_sockets");
        let usual = if cat == "armour.chest" || matches!(cat, "weapon.bow" | "weapon.crossbow" | "weapon.twomace" | "weapon.warstaff" | "weapon.twosword" | "weapon.twoaxe" | "weapon.staff" | "weapon.talisman") { 2 } else { 1 };
        x.on = it.sockets > usual;
        r.push(x);
    }

    // --- свойства
    if it.quality > 0 { r.push(prop(2, "Quality", it.quality as f32, "%", "type_filters", "quality")); let x = r.last_mut().unwrap(); x.text = format!("+{}%", it.quality); x.on = it.quality > 20 && it.rarity == Rarity::Normal; }
    let s = at20(it);
    if weapon && s.dps > 0.0 {
        r.push(prop(2, "DPS", s.dps, "", "equipment_filters", "dps"));
        if s.pdps > 0.0 && (s.edps > 0.0 || s.cdps > 0.0 || !unique) { r.push(prop(2, "Physical DPS", s.pdps, "", "equipment_filters", "pdps")); }
        if s.edps > 0.0 { r.push(prop(2, "Elemental DPS", s.edps, "", "equipment_filters", "edps")); }
        if it.crit > 0.0 { let mut x = prop(2, "Critical Hit Chance", it.crit, "%", "equipment_filters", "crit"); x.text = format!("{:.2}%", it.crit); r.push(x); }
        let mut x = prop(2, "Attacks per Second", it.aps, "", "equipment_filters", "aps"); x.text = format!("{:.2}", it.aps); r.push(x);
        if it.reload > 0.0 { let mut x = prop(2, "Reload Time", it.reload, "", "equipment_filters", "reload_time"); x.text = format!("{:.2}", it.reload); x.lower = true; x.max = x.min.take(); r.push(x); }
    }
    if armour {
        for (n, v, id) in [("Armour", s.ar, "ar"), ("Evasion Rating", s.ev, "ev"), ("Energy Shield", s.es, "es"), ("Runic Ward", s.ward, "ward"), ("Block chance", it.block, "block")] {
            if v > 0.0 { r.push(prop(2, n, v, if id == "block" { "%" } else { "" }, "equipment_filters", id)); }
        }
    }
    if it.spirit > 0.0 && weapon { r.push(prop(2, "Spirit", it.spirit, "", "equipment_filters", "spirit")); }
    if cat == "map.waystone" {
        if it.way.tier > 0 { let mut x = prop(2, "Waystone Tier", it.way.tier as f32, "", "map_filters", "map_tier"); x.max = x.min; x.on = true; r.push(x); }
        if let Some(v) = it.way.revives { r.push(prop(2, "Revives Available", v as f32, "", "map_filters", "map_revives")); }
        for (n, v, id) in [("Item Rarity", it.way.rarity, "map_iir"), ("Pack Size", it.way.pack, "map_packsize"), ("Monster Rarity", it.way.monster_rarity, "map_rare_monsters"), ("Monster Effectiveness", it.way.effectiveness, "map_magic_monsters"), ("Waystone Drop Chance", it.way.drop, "map_bonus")] {
            // в поиск идут только заметно хорошие числа камня
            let good = match id { "map_packsize" | "map_magic_monsters" => 20, "map_bonus" => 100, _ => 40 };
            if v > 0 { let mut x = prop(2, n, v as f32, "%", "map_filters", id); x.text = format!("+{v}%"); x.on = v >= good; r.push(x); }
        }
        // Число модов: 7 и 8 бывает только после порчи. Проверено 27.12.2026: с теми же Effectiveness 31 и Monster Rarity 41 карта с восемью
        // модами стоит 0.82 див, с шестью - 0.19; с Effectiveness 45 - 0.64 против 0.30.
        let n = it.count(Gen::Prefix) + it.count(Gen::Suffix);
        if n > 0 { let mut x = blank(Kind::Prop, 2, "Modifiers", n.to_string()); x.val = Some(n as f32); x.min = x.val; x.on = n >= 7; x.q = Q::Stat(vec!["pseudo.pseudo_number_of_affix_mods".into()]); r.push(x); }
    }
    if let Some(l) = it.gem_level.filter(|_| cat.starts_with("gem.")) { let mut x = prop(2, "Level", l as f32, "", "misc_filters", "gem_level"); x.on = l >= 18; r.push(x); }
    if cat.starts_with("gem.") && it.sockets > 0 { let mut x = prop(2, "Sockets", it.sockets as f32, "", "misc_filters", "gem_sockets"); x.on = it.sockets >= 4; r.push(x); }
    if let Some(l) = it.area_level { let mut x = prop(2, "Area Level", l as f32, "", "misc_filters", "area_level"); x.on = true; r.push(x); }

    // --- моды: одинаковые складываем, как это делает трейд
    let mut acc: Vec<Acc> = Vec::new();
    for m in &it.mods {
        if m.hits.is_empty() { continue; }
        let frac = if m.ty == Ty::Fractured { Some((m.text.clone(), m.hits[0], m.tier, m.gen)) } else { None };
        let kind = match m.ty { Ty::Implicit => Kind::Implicit, Ty::Enchant => Kind::Enchant, Ty::Rune => Kind::Rune, Ty::Skill => Kind::Skill, Ty::Fractured => Kind::Fractured, Ty::Desecrated => Kind::Desecrated, Ty::Crafted => Kind::Crafted, _ => Kind::Explicit };
        let affix = |k: Kind| matches!(k, Kind::Explicit | Kind::Fractured | Kind::Desecrated | Kind::Crafted);
        if let Some(a) = acc.iter_mut().find(|a| (a.kind == kind || (affix(a.kind) && affix(kind))) && a.hits.len() == m.hits.len() && a.hits.iter().zip(&m.hits).all(|(x, y)| x.stat == y.stat) && m.hits[0].has_value) {
            let h = m.hits[0];
            a.v += h.v; a.lo += h.lo; a.hi += h.hi; a.n += 1;
            for (x, y) in a.nums.iter_mut().zip(&m.nums) { x.v += y.v; }
            if m.tier.unwrap_or(99) < a.tier.unwrap_or(99) { a.tier = m.tier; a.gen = m.gen; }
            if frac.is_some() { a.frac = frac; } else {
                match &mut a.rest {
                    None => a.rest = Some((m.text.clone(), m.nums.clone(), h.v, h.lo, h.hi, m.tier, m.gen)),
                    Some(r) => { for (x, y) in r.1.iter_mut().zip(&m.nums) { x.v += y.v; } r.0 = with_nums(&r.0, &r.1.iter().map(|n| n.v).collect::<Vec<_>>()); r.2 += h.v; r.3 += h.lo; r.4 += h.hi; if m.tier.unwrap_or(99) < r.5.unwrap_or(99) { r.5 = m.tier; r.6 = m.gen; } }
                }
            }
            continue;
        }
        let h = m.hits[0];
        acc.push(Acc { kind, hits: m.hits.clone(), nums: m.nums.clone(), text: m.text.clone(), v: h.v, lo: h.lo, hi: h.hi, tier: m.tier, gen: m.gen, n: 1, rest: if frac.is_some() { None } else { Some((m.text.clone(), m.nums.clone(), h.v, h.lo, h.hi, m.tier, m.gen)) }, frac });
    }

    // --- суммы: резисты, жизнь, мана, атрибуты (руны в них входят, как и на трейде)
    let mut sum = [0.0f32; 5];
    let mut best: [(Option<u8>, Gen); 5] = [(None, Gen::None); 5];
    let mut has = [false; 5];
    let sums_on = !matches!(cat, "map.tablet" | "map.waystone" | "jewel" | "sanctum.relic" | "flask.charm" | "flask.life" | "flask.mana");
    if sums_on {
        for a in &acc {
            if a.kind == Kind::Skill || a.hits.len() != 1 { continue; }
            let c = k.sums(a.hits[0].stat);
            for j in 0..5 {
                if c[j] == 0.0 { continue; }
                sum[j] += c[j] * a.v;
                // жизнь и ману показываем, только если есть сам мод, а не одна сила
                has[j] |= match j { 2 => a.hits[0].stat == k.life, 3 => a.hits[0].stat == k.mana, _ => true };
                if a.tier.unwrap_or(99) < best[j].0.unwrap_or(99) { best[j] = (a.tier, a.gen); }
            }
        }
    }

    // урон стихиями к атакам: каждый мод со своей стихией, а ищут обычно их сумму
    let ele = |a: &Acc| !weapon && matches!(a.kind, Kind::Explicit | Kind::Fractured | Kind::Desecrated | Kind::Crafted) && a.hits.len() == 1 && [k.att_fire, k.att_cold, k.att_light].contains(&a.hits[0].stat);
    let el: Vec<(f32, f32, f32, Option<u8>, Gen)> = acc.iter().filter(|a| ele(a)).map(|a| (a.v, a.nums.first().map_or(a.v, |n| n.v), a.nums.get(1).map_or(a.v, |n| n.v), a.tier, a.gen)).collect();

    for a in acc {
        let in_ele = ele(&a);
        let id = a.hits[0].stat;
        let ty = match a.kind { Kind::Implicit => Ty::Implicit, Kind::Enchant => Ty::Enchant, Kind::Rune => Ty::Rune, Kind::Skill => Ty::Skill, _ => if cat == "sanctum.relic" { Ty::Sanctum } else { Ty::Explicit } };
        let sec = match a.kind { Kind::Enchant | Kind::Rune => 3, Kind::Implicit | Kind::Skill => 4, _ => 5 };
        let text = if a.n > 1 { with_nums(&a.text, &a.nums.iter().map(|n| n.v).collect::<Vec<_>>()) } else { a.text.clone() };
        let mut x = blank(a.kind, sec, "", text);
        x.stat = id;
        x.lo = a.lo; x.hi = a.hi;
        x.tier_gen = a.gen;
        x.q = Q::Stat(ids(db, &a.hits, ty));
        if a.hits[0].has_value {
            x.val = Some(a.v);
            let st = &db.stats[id as usize];
            // «-15% to Fire Resistance» хуже нуля: чем больше число, тем лучше, даже если оно отрицательное
            x.lower = st.lower || (a.hits[0].neg && a.v < 0.0 && !good_when_positive(&a.text));
            if x.lower { x.max = Some(a.v); } else { x.min = Some(a.v); }
        }
        let side = |g: Gen, t: Option<u8>| match g { Gen::Prefix => format!("P{}", t.map_or(String::new(), |t| t.to_string())), Gen::Suffix => format!("S{}", t.map_or(String::new(), |t| t.to_string())), _ => String::new() };
        x.tier = if unique && x.hi > x.lo && a.v.is_finite() && a.kind == Kind::Explicit {
            let p = if x.lower { (x.hi - a.v) / (x.hi - x.lo) } else { (a.v - x.lo) / (x.hi - x.lo) };
            format!("{}%", (p.clamp(0.0, 1.0) * 100.0).round())
        } else {
            side(a.gen, a.tier)
        };
        // то, что уже видно в свойствах или в сумме, прячем
        let nf = a.text.to_ascii_lowercase();
        let local = db.stats[id as usize].local;
        let affix = matches!(a.kind, Kind::Explicit | Kind::Fractured | Kind::Desecrated | Kind::Crafted);
        if weapon && local && s.dps > 0.0 && (nf.contains("physical damage") || (nf.starts_with("adds ") && nf.ends_with(" damage")) || nf.ends_with("attack speed") || nf.contains("to critical hit chance") || nf.ends_with("increased critical hit chance")) && !nf.contains("leech") { x.hidden = true; }
        if weapon && s.dps > 0.0 && (id == k.phys_pct || id == k.add_phys || id == k.add_fire || id == k.add_cold || id == k.add_light) { x.hidden = true; }
        if armour && local && (nf.ends_with("armour") || nf.ends_with("evasion rating") || nf.ends_with("evasion") || nf.ends_with("energy shield") || nf.ends_with("runic ward") || nf.ends_with("block chance")) { x.hidden = true; }
        if weapon && local && nf.ends_with(" spirit") { x.hidden = true; }
        if sums_on && a.hits.len() == 1 {
            let c = k.sums(id);
            if (0..5).any(|j| c[j] != 0.0 && has[j]) && affix { x.hidden = true; }
        }
        if matches!(a.kind, Kind::Rune) || (cat == "map.waystone" && affix) { x.hidden = true; }
        if a.kind == Kind::Implicit && cat == "map.tablet" { x.q = Q::Info; x.min = None; x.val = None; x.text = x.text.split('\n').next().unwrap_or("").trim().to_string(); }
        if a.kind == Kind::Skill && matches!(x.val, None) { x.q = Q::Info; }
        if in_ele { x.hidden = true; }
        x.covered = x.hidden;
        // порчу и помазание прятать нельзя: это отдельный вид модов, и за него платят отдельно
        if a.kind == Kind::Enchant { x.hidden = false; }
        // фрактурный мод показываем сам по себе (жёлтым) и рядом - его обычного двойника
        if let Some((text, h, t, g)) = a.frac.filter(|f| db.stats[f.1.stat as usize].mask & Ty::Fractured.bit() != 0) {
            let mut f = x.clone();
            f.kind = Kind::Fractured; f.text = text; f.hidden = false;
            // в сумме урона стихий учтён и он, но за саму фрактурность платят отдельно
            if in_ele { f.covered = false; }
            f.q = Q::Stat(vec![format!("fractured.{}", db.stats[h.stat as usize].id)]);
            f.lo = h.lo; f.hi = h.hi; f.tier = side(g, t); f.tier_gen = g;
            if h.has_value { f.val = Some(h.v); f.min = None; f.max = None; if f.lower { f.max = Some(h.v) } else { f.min = Some(h.v) } }
            let both = a.rest.is_some();
            if both { f.part = 1; }
            r.push(f.clone());
            // мод бывает только фрактурным - обычного двойника у него нет
            if a.hits.iter().all(|h| db.stats[h.stat as usize].mask & Ty::Explicit.bit() == 0) { continue; }
            x.kind = Kind::Explicit; x.alt = true; x.hidden = in_ele;
            // Такой же мод есть и обычным: показываем оба порознь, как в игре. Трейд хранит их одной суммой, складывает их уже запрос.
            if let Some((text, _, v, lo, hi, t, g)) = a.rest {
                let mut two = x.clone();
                x.text = f.text; x.val = f.val; x.min = f.min; x.max = f.max; x.lo = f.lo; x.hi = f.hi; x.tier = f.tier; x.tier_gen = f.tier_gen; x.part = 1;
                r.push(x);
                two.alt = false; two.part = 2; two.text = text; two.lo = lo; two.hi = hi; two.tier = side(g, t); two.tier_gen = g;
                two.val = Some(v); two.min = None; two.max = None; if two.lower { two.max = Some(v) } else { two.min = Some(v) }
                r.push(two);
                continue;
            }
        }
        // «When stealing Periodically Enrages…»: рядом - такая же строка с любым украденным модом, она видна, когда точная выключена
        if x.kind == Kind::Enchant && x.text.starts_with("When stealing ") {
            let mut any = x.clone();
            (any.alt, any.val, any.min, any.max) = (true, None, None, None);
            if let Some(i) = any.text.find(", instead ") { any.text = format!("When stealing any modifier{}", &any.text[i..]); }
            // номера этого мода не знаем: свою строку просто показываем, а искать можно только любую такую же
            if x.val.is_none() { x.q = Q::Info; any.alt = false; }
            // у названия два номера: тот же мод записан дважды, числа подставит запрос
            else if let Q::Stat(ids) = &mut x.q { let n = crate::data::stolen_all(&x.text).len(); if n > 1 && ids.len() == 1 { *ids = vec![ids[0].clone(); n]; } }
            x.max = x.val;
            r.push(x); r.push(any);
            continue;
        }
        r.push(x);
    }
    if !el.is_empty() {
        let (n, part) = steps(&el.iter().map(|e| e.0).collect::<Vec<_>>());
        let mut x = blank(Kind::Pseudo, 5, "", format!("Adds {} to {} total Elemental Damage to Attacks", fmt(el.iter().map(|e| e.1).sum()), fmt(el.iter().map(|e| e.2).sum())));
        x.val = Some(el.iter().map(|e| e.0).sum()); x.min = x.val;
        x.q = Q::Sum(["stat_1573130764", "stat_4067062424", "stat_1754445556"].map(|s| format!("explicit.{s}")).to_vec(), n, part);
        let top = el.iter().min_by_key(|e| e.3.unwrap_or(99)).map_or((None, Gen::None), |e| (e.3, e.4));
        x.tier_gen = top.1;
        x.tier = match top { (Some(t), Gen::Prefix) => format!("P{t}"), (Some(t), Gen::Suffix) => format!("S{t}"), _ => String::new() };
        x.stat = ELE;
        r.push(x);
    }
    if sums_on {
        for (j, t, id) in [(2usize, "total maximum Life", "pseudo_total_life"), (3, "total maximum Mana", "pseudo_total_mana"), (0, "total Elemental Resistance", "pseudo_total_elemental_resistance"), (1, "total to Chaos Resistance", "pseudo_total_chaos_resistance"), (4, "total to Attributes", "pseudo_total_attributes")] {
            if !has[j] || sum[j] == 0.0 { continue; }
            let mut x = blank(Kind::Pseudo, 5, "", format!("+{}{} {}", fmt(sum[j]), if j < 2 { "%" } else { "" }, t));
            x.val = Some(sum[j]); x.min = Some(sum[j]);
            x.q = Q::Stat(vec![format!("pseudo.{id}")]);
            x.tier_gen = best[j].1;
            x.tier = match best[j].1 { Gen::Prefix => format!("P{}", best[j].0.unwrap_or(0)), Gen::Suffix => format!("S{}", best[j].0.unwrap_or(0)), _ => String::new() };
            x.stat = u16::MAX - 1 - j as u16;
            r.push(x);
        }
    }
    if let Some(u) = it.uses {
        let mut x = blank(Kind::Implicit, 4, "", format!("{u} uses remaining"));
        x.val = Some(u as f32); x.min = Some(u as f32); x.on = true; x.stat = u16::MAX - 10;
        x.q = Q::Stat(vec!["pseudo.pseudo_number_of_uses_remaining".into()]);
        r.push(x);
    }
    for (n, name, id) in [(it.veiled.0, "Unrevealed Prefix Modifiers", "pseudo_number_of_unrevealed_prefix_mods"), (it.veiled.1, "Unrevealed Suffix Modifiers", "pseudo_number_of_unrevealed_suffix_mods")] {
        if n > 0 { let mut x = blank(Kind::Pseudo, 5, "", format!("{n} {name}")); x.val = Some(n as f32); x.min = Some(n as f32); x.on = true; x.q = Q::Stat(vec![format!("pseudo.{id}")]); r.push(x); }
    }
    // свободные места под аффиксы
    if matches!(it.rarity, Rarity::Magic | Rarity::Rare) && !it.unidentified && it.modifiable() && cat != "map.waystone" && !it.mods.iter().all(|m| m.gen == Gen::None) {
        let cap = if it.rarity == Rarity::Magic { 1 } else if matches!(cat, "jewel" | "map.tablet" | "sanctum.relic") { 2 } else { 3 };
        for (g, name, id) in [(Gen::Prefix, "Empty Prefix Modifiers", "pseudo_number_of_empty_prefix_mods"), (Gen::Suffix, "Empty Suffix Modifiers", "pseudo_number_of_empty_suffix_mods")] {
            let n = cap as i32 - it.count(g) as i32;
            if n > 0 { let mut x = blank(Kind::Pseudo, 5, "", format!("{n} {name}")); x.val = Some(n as f32); x.min = Some(n as f32); x.hidden = true; x.tier_gen = g; x.q = Q::Stat(vec![format!("pseudo.{id}")]); r.push(x); }
        }
    }
    // состояние
    if gear {
        if it.modifiable() {
            let mut x = blank(Kind::State, 6, "", "Modifiable".into());
            x.q = Q::Modifiable; x.on = !unique && !it.unidentified;
            if !unique { r.push(x); }
        } else {
            for (f, t, id) in [(it.twice, "Twice Corrupted", "twice_corrupted"), (it.corrupted && !it.twice, "Corrupted", "corrupted"), (it.mirrored, "Mirrored", "mirrored"), (it.sanctified, "Sanctified", "sanctified")] {
                if f { let mut x = blank(Kind::State, 6, "", t.into()); x.q = Q::Opt("misc_filters", id, "true"); r.push(x); }
            }
        }
        if it.unidentified {
            let mut x = blank(Kind::State, 6, "", it.unid_tier.map_or("Unidentified".into(), |t| format!("Unidentified (Tier {t})")));
            x.q = Q::Opt("misc_filters", "identified", "false"); x.on = true;
            r.push(x);
        }
    }
    r.sort_by_key(|x| x.sec);
    let by_base = unique || matches!(it.rarity, Rarity::Normal | Rarity::Currency | Rarity::Gem) || it.unidentified || matches!(cat, "map.tablet" | "sanctum.relic" | "flask.charm" | "flask.life" | "flask.mana") || cat.is_empty();
    // у магической вещи с незнакомой базой в имени остались аффиксы: по такой строке трейд ничего не найдёт
    let known_base = it.rarity != Rarity::Magic || db.bases.contains_key(it.base.as_str());
    let mut rows = Rows { list: r, base_on: by_base && known_base && cat != "map.waystone", name_on: unique && !it.unidentified };
    choose(&mut rows, it, db);
    rows
}

/// Моды, за которые почти не платят: сами по себе в поиск не попадают.
pub fn junk(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    ["accuracy rating", "light radius", "attribute requirements", "stun threshold", "stun buildup", "thorns", "per enemy killed", "life regeneration", "mana regeneration", "flask charges", "charm charges", "freeze buildup", "armour break", "stun duration", "bleeding on you", "duration on you", "life per enemy hit"].iter().any(|x| t.contains(x))
}

/// Насколько обычно ценят лучший ролл мода: по опыту торговли, пока своей оценки для вещи нет.
fn wanted(t: &str, small: bool) -> f32 {
    if junk(t) { return 0.0; }
    let t = t.to_ascii_lowercase();
    let has = |a: &[&str]| a.iter().any(|a| t.contains(a));
    if has(&["to level of all"]) { return 2.5; }
    if has(&["movement speed"]) && !small { return 2.0; }
    if has(&["also applies to elemental damage", "also grants elemental damage reduction"]) { return 1.3; }
    if has(&["flammability", "exposure effect", "chance to shock", "projectile range", "pierce", "total to attributes", "bolt speed"]) { return 0.1; }
    if has(&["to spirit", "increased spirit", "additional arrow", "additional projectile", "damage as extra"]) { return 1.5; }
    if has(&["rarity of items"]) { return 1.3; }
    // дополнительные духи, эссенции, алтари на карте - то, ради чего таблетку и берут
    if small && has(&["additional", "pack size"]) { return 1.0; }
    if small && has(&["experience"]) { return 0.3; }
    if small && has(&["duration", "presence area", "ailment threshold", "chance to blind", "exposure"]) { return 0.2; }
    if has(&["critical", "cast speed", "attack speed", "skill speed", "penetrate", "quantity of items"]) { return 1.0; }
    if has(&["maximum energy shield", "maximum life", "maximum resistance", "from mana before life"]) || (small && has(&["magnitude"])) { return 0.9; }
    if has(&["chaos resistance", "all elemental resistance", "spell damage", "total elemental resistance", "charm slot", "quality of all skills"]) { return 0.7; }
    if has(&["damage", "adds ", "area of effect", "recoup", "minion"]) { return 0.5; }
    if has(&["resistance", "maximum mana", "armour", "evasion", "energy shield", "to all attributes"]) { return 0.4; }
    if small { 0.35 } else { 0.25 }
}
/// Цена строки в удвоениях: вес мода на долю от лучшего ролла. По ней выбираем, что искать, если своей оценки нет.
fn worth(x: &Row, it: &Item, db: &Db, small: bool) -> f32 {
    let v = x.val.map_or(1.0, f32::abs);
    // суммы: сколько считается очень хорошим числом на одном украшении
    let best = if x.kind == Kind::Pseudo { let t = &x.text; if t.contains("Elemental Resistance") { 90.0 } else if t.contains("Chaos") { 27.0 } else if t.contains("Life") { 150.0 } else if t.contains("Mana") { 200.0 } else { 60.0 } }
        else { it.class.and_then(|c| db.best(c, x.stat, x.tier_gen)).map_or(x.hi.abs(), |b| b.max.abs()) };
    wanted(&x.text, small) * if x.val.is_none() || best <= 0.0 { 1.0 } else { (v / best).clamp(0.0, 1.2) }
}

/// Моды, где отрицательное число - минус для владельца («15% reduced Attack Speed»).
fn good_when_positive(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    !(t.contains(" on you") || t.contains("requirements") || t.contains("against you") || t.contains("charges used") || t.contains("per use") || t.contains("penalty") || t.contains("cost") || t.contains("taken") || t.contains("projectile range"))
}

/// Выбор по умолчанию, когда оценки модов ещё нет: главные свойства и хорошие тиры.
pub fn choose(r: &mut Rows, it: &Item, db: &Db) {
    let cat = it.category(db);
    let unique = it.rarity == Rarity::Unique;
    let small = matches!(cat, "map.tablet" | "jewel" | "sanctum.relic" | "flask.charm" | "flask.life" | "flask.mana");
    if it.unidentified { return; }
    let dps = r.list.iter().find(|x| x.label == "DPS").and_then(|x| x.val).unwrap_or(0.0);
    let s = at20(it);
    let caster = matches!(cat, "weapon.wand" | "weapon.staff" | "weapon.sceptre");
    let def = [s.ar, s.ev, s.es].into_iter().fold(0.0f32, f32::max);
    for x in r.list.iter_mut() {
        match (&x.kind, x.label.as_str()) {
            (Kind::Prop, "DPS") if !unique && !caster => x.on = true,
            (Kind::Prop, "Physical DPS") if !unique && !caster => x.on = x.val.unwrap_or(0.0) > dps * 0.7 && s.edps > 0.0,
            (Kind::Prop, "Elemental DPS") if !unique && !caster => x.on = x.val.unwrap_or(0.0) > dps * 0.7,
            (Kind::Prop, "Armour" | "Evasion Rating" | "Energy Shield") if !unique && it.rarity == Rarity::Rare => x.on = x.val.unwrap_or(0.0) >= def * 0.6,
            (Kind::Prop, "Spirit") => x.on = true,
            (Kind::Prop, "Quality") if cat.starts_with("gem.") => x.on = it.quality >= 15,
            (Kind::Fractured, _) => {}
            (Kind::Explicit | Kind::Desecrated | Kind::Crafted, _) if !x.hidden && !x.covered => {
                x.on = if unique { roll(x).map_or(!matches!(x.q, Q::Info) && x.val.is_none() && x.tier.is_empty() && false, |p| p >= 0.7) }
                    else if small { true }
                    else if junk(&x.text) { false } else { tier(x) <= 2 || (x.text.contains("to Level of all") && (tier(x) <= 3 || x.tier.len() < 2)) || x.text.contains("Movement Speed") };
            }
            (Kind::Pseudo, _) if !x.hidden && !unique => {
                let v = x.val.unwrap_or(0.0);
                if x.text.contains("Elemental Resistance") { x.on = v >= 40.0; }
                else if x.text.contains("Chaos Resistance") { x.on = v >= 13.0; }
                else if x.text.contains("maximum Life") { x.on = v >= 70.0; }
            }
            (Kind::Skill, _) => x.on = !unique && caster && x.val.unwrap_or(0.0) >= 19.0,
            // порчу ищем, только если за неё платят; помазание новый хозяин сделает своё, а поиск по нему почти всегда пуст
            // зачарование Headhunter заметно в цене: 27.12.2026 пояс с ним от 280 див, без него от 269
            (Kind::Enchant, _) => x.on = !x.covered && !x.alt && !matches!(x.q, Q::Info) && !x.text.starts_with("Allocates") && (x.text.starts_with("When stealing ") || wanted(&x.text, small) >= 0.4),
            _ => {}
        }
    }
    if !unique { return pick(r, it, db, Look::default()); }
    // у уников оставляем пять лучших роллов
    let mut on: Vec<usize> = (0..r.list.len()).filter(|&i| r.list[i].on && matches!(r.list[i].kind, Kind::Explicit | Kind::Fractured | Kind::Desecrated | Kind::Crafted | Kind::Pseudo)).collect();
    if on.len() > 5 {
        on.sort_by_key(|&i| tier(&r.list[i]));
        for &i in &on[5..] { r.list[i].on = false; }
    }
}

/// Сколько вещей этого вида сейчас на трейде и на сколько порядков их сужает одно условие (log10).
/// Частоты посчитаны по снимку рынка, итог сверен с семью десятками живых поисков (`dev tune`): обычная ошибка - в три-четыре раза.
fn market(cat: &str) -> f32 {
    match cat {
        "jewel" => 5.4,
        "map.tablet" => 5.85,
        "accessory.ring" => 4.8,
        "accessory.amulet" => 4.3,
        "accessory.belt" => 3.9,
        "armour.boots" | "armour.gloves" | "armour.chest" | "armour.helmet" => 4.7,
        "armour.quiver" => 4.3,
        c if c.starts_with("armour.") => 3.6,
        _ => 4.2,
    }
}
/// Хорошие моды чаще ходят вместе, чем порознь, поэтому каждое условие сужает поиск чуть слабее, чем само по себе.
const TOGETHER: f32 = 0.7;
fn by_tier(x: &Row, it: &Item, g: Option<&crate::estimate::Group>, small: bool) -> f32 {
    let line = |v: f32, t: &[(f32, f32)]| { let i = t.iter().position(|p| v < p.0).unwrap_or(t.len()); if i == 0 { t[0].1 } else if i == t.len() { t[i - 1].1 } else { let (a, b) = (t[i - 1], t[i]); a.1 + (b.1 - a.1) * (v - a.0) / (b.0 - a.0) } };
    if !matches!(x.q, Q::Num(..) | Q::Stat(_) | Q::Sum(..)) { return 0.0; }
    if x.text.contains("uses remaining") { return 0.05; }
    // считаем по выставленной границе: «шире на 10%» и число, введённое рукой, тоже меняют число лотов
    let b = if x.lower { x.max } else { x.min };
    let v = b.map_or(0.0, f32::abs);
    // во сколько раз граница строже самого числа: 1 - ровно как на вещи, меньше - шире
    let k = match (b, x.val) {
        (Some(b), Some(v)) => { let s = if x.lower { -1.0 } else { 1.0 }; let (b, v) = (b * s, v * s); if v > 0.0 { (b / v).max(0.0) } else if b < 0.0 { v / b } else { 1.0 } }
        (None, Some(_)) => 0.0,
        _ => 1.0,
    };
    let k = if k.is_finite() { k } else { 1.0 };
    let roll = |low: f32, c: f32| low + (c - low) * (1.0 - (1.0 - k) * 3.0).clamp(0.0, 2.0);
    // редкий мод редок и на низком тире: смотрим, часто ли он вообще встречался в снимке
    let odd = || g.filter(|g| g.count > 0).map_or(0.0, |g| { let n = g.stats.iter().position(|s| *s == x.stat).and_then(|i| g.seen.get(i)).map_or(0, |n| *n); (g.count as f32 / (n as f32 + 0.5)).log10().min(2.5) - if g.refs.iter().any(|r| r.1[2] + r.1[3] + r.1[4] > 0.0) { 1.4 } else { 0.8 } });
    match x.kind {
        Kind::Prop => {
            let j = match x.label.as_str() { "DPS" => 0, "Armour" => 2, "Evasion Rating" => 3, "Energy Shield" => 4, "Spirit" => 6, "Rune Sockets" => return 0.8, "Physical DPS" | "Elemental DPS" => return 0.2, _ => return 0.0 };
            // доля от хорошей вещи этого класса: лучше неё только каждая десятая
            let Some(r) = g.and_then(|g| g.refs.iter().find(|r| Some(r.0) == it.class)).map(|r| r.1[j]).filter(|r| *r > 0.0) else { return 0.7 };
            line(v / r, if j == 0 { &[(0.2, 0.0), (0.33, 0.1), (0.55, 0.25), (0.78, 0.45), (1.0, 0.7), (1.1, 1.0), (1.3, 1.6), (1.7, 2.6)] } else { &[(0.1, 0.1), (0.33, 0.3), (0.55, 0.45), (0.78, 0.6), (1.0, 0.75), (1.3, 1.2), (1.7, 1.9)] })
        }
        Kind::Pseudo => {
            let t = &x.text;
            if matches!(x.q, Q::Sum(..)) { line(v, &ELE_SEEN) }
            else if t.contains("Elemental Resistance") { line(v, &[(10.0, 0.1), (37.0, 0.3), (62.0, 0.68), (87.0, 1.18), (112.0, 1.8), (140.0, 2.6)]) }
            else if t.contains("Chaos") { line(v, &[(5.0, 0.85), (15.0, 1.0), (25.0, 1.75)]) }
            else if t.contains("Life") { line(v, &[(25.0, 0.34), (75.0, 0.44), (125.0, 0.55), (175.0, 0.9), (225.0, 1.35), (300.0, 2.2)]) }
            else if t.contains("Mana") { line(v, &[(25.0, 0.4), (125.0, 0.7), (175.0, 1.1), (300.0, 1.8)]) }
            else { line(v, &[(10.0, 0.42), (25.0, 0.64), (35.0, 1.0), (75.0, 1.4)]) }
        }
        // имплисит даёт сама база, а она уже почти определена уроном или бронёй
        Kind::Implicit => 0.5,
        Kind::Enchant | Kind::Skill => 1.5,
        // самоцветы с радиусом сами по себе редкие
        _ if small => if x.text.contains("in Radius") { roll(2.2, 2.5) } else { roll(1.2, 1.5) },
        // скорость бега есть почти на всех ботинках, которые вообще выставляют
        _ if x.text.contains("increased Movement Speed") => line(v, &[(10.0, 0.05), (20.0, 0.15), (30.0, 0.35), (35.0, 0.8)]) + if x.kind == Kind::Fractured { 1.3 } else { 0.0 },
        // фрактурных таких же модов ещё раз в двадцать меньше
        k => roll(0.48, [1.28f32, 1.28, 0.98, 0.78, 0.71, 0.63, 0.59, 0.55, 0.48, 0.48][tier(x).min(9) as usize]).max(odd()) + if k == Kind::Fractured { 1.3 } else { 0.0 },
    }
}
/// На сколько порядков условие сужает поиск. Главное - настоящая частота на вещах того же вида; мнение по тиру помогает, пока примеров мало.
pub fn narrow(x: &Row, it: &Item, db: &Db, g: Look, def: Option<usize>, small: bool) -> f32 {
    let t = by_tier(x, it, g.g, small);
    if x.text.contains("uses remaining") || !matches!(x.q, Q::Num(..) | Q::Stat(_) | Q::Sum(..)) { return t; }
    match g.f.and_then(|f| f.pass(x, db, def, 10f32.powf(-0.7 * t))) { Some(p) => -p.clamp(1e-5, 1.0).log10(), None => t }
}
/// Сколько лотов найдёт поиск по включённым условиям, log10.
pub fn expect(r: &Rows, it: &Item, db: &Db, g: Look) -> f32 {
    let cat = it.category(db);
    let small = is_small(cat);
    let def = crate::freq::kind(r);
    market(cat) - if r.base_on { 0.7 } else { 0.0 } - r.list.iter().filter(|x| x.on && x.stat != u16::MAX - 10).map(|x| narrow(x, it, db, g, def, small)).sum::<f32>() * TOGETHER
}

/// Заготовка под крафт: свободных мест много, а сам предмет ещё можно менять. Платят за основу, фрактурный мод и пустые места,
/// поэтому оценка по урону и модам для неё не годится: на снимке рынка она занижает цену такого оружия раза в три, брони - раз в десять.
pub fn blank_base(it: &Item, db: &Db) -> bool {
    let cat = it.category(db);
    if it.rarity != Rarity::Rare || it.unidentified || !it.modifiable() || !["weapon.", "armour.", "accessory."].iter().any(|c| cat.starts_with(c)) { return false; }
    let free = 6usize.saturating_sub(it.count(Gen::Prefix) + it.count(Gen::Suffix));
    let good = it.mods.iter().any(|m| m.ty == Ty::Fractured && m.tier.unwrap_or(9) <= 2 && !junk(&m.text));
    free >= if good { 2 } else { 3 }
}

/// Моды, которые программа может включить сама: насколько ценны и номер строки, от лучших к худшим.
fn candidates(r: &Rows, it: &Item, db: &Db, g: Look, small: bool) -> Vec<(f32, usize)> {
    let mut w: Vec<(f32, usize)> = Vec::new();
    // привычку включать мод слабому роллу не засчитываем, привычку выключать - всегда
    let own = |x: &Row| g.own.map_or(0.0, |t| memory::key(x, db).map_or(0.0, |k| { let kind = memory::kind(it, db); let s = t.score(&kind, &k); if s > 0.0 && !t.strong(&kind, &k, memory::force(x, it, db)) { 0.0 } else { s } }));
    // мнение остальных - только подсказка: сильнее, чем на одно удвоение цены, выбор не сдвигает
    let all = |x: &Row| g.all.map_or(0.0, |t| memory::key(x, db).map_or(0.0, |k| (0.6 * t.score(&memory::kind(it, db), &k)).clamp(-1.0, 1.0)));
    for (i, x) in r.list.iter().enumerate() {
        // обычный двойник выбранного фрактурного мода - тот же самый мод
        let twin = x.alt && i > 0 && r.list[i - 1].on;
        if !affix(x) || x.on || x.hidden || x.covered || twin { continue; }
        // урон от одного-двух слабых модов цены не делает: сам такой не отмечаем
        if x.stat == ELE && x.val.map_or(true, |v| v < 14.0) { continue; }
        // Снимок рынка маленький, и оценка порой хвалит любой мод первого тира. Поэтому чем меньше мод обычно ценят, тем меньше ей верим.
        w.push((x.mult.max(0.01).log2().clamp(-1.0, 6.0) * (wanted(&x.text, small) / 0.7).clamp(0.25, 1.0) + 0.5 * worth(x, it, db, small) + 0.9 * own(x) + all(x), i));
    }
    // такой же мод в имплисите ценят вместе с суффиксом: ставим его сразу следом
    if !small {
        for (i, x) in r.list.iter().enumerate() {
            if x.kind != Kind::Implicit || x.on || x.hidden || x.val.is_none() || !matches!(x.q, Q::Stat(_)) { continue; }
            if let Some(v) = w.iter().find(|c| r.list[c.1].stat == x.stat && r.list[c.1].kind != Kind::Pseudo).map(|c| c.0) { w.push((v - 0.01, i)); }
        }
    }
    w.sort_by(|a, b| b.0.total_cmp(&a.0));
    w
}
fn affix(x: &Row) -> bool { matches!(x.kind, Kind::Explicit | Kind::Desecrated | Kind::Crafted | Kind::Pseudo) && matches!(x.q, Q::Stat(_) | Q::Sum(..)) && x.stat != u16::MAX - 10 }
fn is_small(cat: &str) -> bool { matches!(cat, "map.tablet" | "jewel" | "sanctum.relic") }

/// Какие моды искать сразу, чтобы хватило одного запроса: самые ценные по оценке (mult) и по тому, что обычно покупают,
/// пока трейд, по нашим прикидкам, находит хотя бы пару десятков лотов. Со всеми модами он почти всегда не находит ничего,
/// а с одним-двумя обычными отдаёт тысячи дешёвых вещей. И то и другое - поиск, потраченный зря.
pub fn pick(r: &mut Rows, it: &Item, db: &Db, g: Look) {
    if it.unidentified || !matches!(it.rarity, Rarity::Rare | Rarity::Magic) { return; }
    let cat = it.category(db);
    if cat.starts_with("flask.") || cat == "map.waystone" { return; }
    let small = is_small(cat);
    prefer_fractured(r, it);
    for x in r.list.iter_mut() { if affix(x) || (!small && x.kind == Kind::Implicit) { x.on = false; } }
    if blank_base(it, db) {
        // Заготовку ищут как заготовку: такая же основа, тот же фрактурный мод и столько же пустых мест. Урон и прочее перекрафтят.
        r.base_on = true;
        for x in r.list.iter_mut() {
            if x.kind == Kind::Prop && matches!(x.label.as_str(), "DPS" | "Physical DPS" | "Elemental DPS" | "Armour" | "Evasion Rating" | "Energy Shield" | "Rune Sockets") { x.on = false; }
            // пустых мест просим по большей стороне: три свободных суффикса ценят, один свободный префикс есть у многих
            if x.text.contains(" Empty ") { x.hidden = false; x.on = x.val.unwrap_or(0.0) >= 2.0; }
        }
        if !r.list.iter().any(|x| x.on && x.kind == Kind::Fractured) {
            // фрактурного мода нет - значит, платят за сами моды, что уже стоят
            let best: Vec<usize> = candidates(r, it, db, g, small).iter().map(|x| x.1).filter(|&i| !junk(&r.list[i].text)).take(2).collect();
            for i in best { r.list[i].on = true; }
        }
        return;
    }
    // остались включены урон, защита, дух, фрактурный мод, порча, умение
    let bare = !r.list.iter().any(|x| x.on && x.stat != u16::MAX - 10 && matches!(x.q, Q::Num(..) | Q::Stat(_) | Q::Sum(..)) && !matches!(x.label.as_str(), "Item Level" | "Requires Level" | "Rune Sockets" | "Quality"));
    // готовую вещь покупают ради её модов, а не ради фрактурности: если с ней почти ничего не найдётся, ищем обычный мод
    if expect(r, it, db, g) < ENOUGH + 0.3 { for x in r.list.iter_mut() { if x.kind == Kind::Fractured { x.on = false; } } }
    let mut w = candidates(r, it, db, g, small);
    // свет, меткость и подобное сами не включаем, если есть хоть что-то полезное
    if !bare || w.iter().any(|x| !junk(&r.list[x.1].text)) { w.retain(|x| !junk(&r.list[x.1].text)); }
    let def = crate::freq::kind(r);
    let (mut left, mut n, most) = (expect(r, it, db, g), 0, if cat == "map.tablet" { 2 } else { 5 });
    for (v, i) in w.iter() {
        let c = narrow(&r.list[*i], it, db, g, def, small) * TOGETHER;
        if (n == 0 && bare) || (*v >= 0.12 && n < most && left - c >= ENOUGH) { r.list[*i].on = true; left -= c; n += 1; }
    }
    implicit(r, it, db, g, small, left);
    // искать совсем не по чему - ищем хотя бы такую же базу, а не все вещи этого вида
    if bare && w.is_empty() { r.base_on = true; }
}
/// Привычки игрока поверх обычного выбора: что он сам выключает на таких вещах - снимаем, что включает - включаем,
/// если с этим ещё хоть что-то найдётся.
pub fn habit(r: &mut Rows, it: &Item, db: &Db, g: Look) {
    let Some(t) = g.own.filter(|t| !t.map.is_empty()) else { return };
    if it.unidentified { return; }
    let kind = memory::kind(it, db);
    let small = is_small(it.category(db));
    let score = |x: &Row| memory::key(x, db).map_or(0.0, |k| t.score(&kind, &k));
    let bare = |r: &Rows| !r.name_on && !r.list.iter().any(|x| x.on && matches!(x.q, Q::Num(..) | Q::Stat(_) | Q::Sum(..)) && x.stat != u16::MAX - 10 && !matches!(x.label.as_str(), "Item Level" | "Requires Level" | "Rune Sockets" | "Quality"));
    let before: Vec<bool> = r.list.iter().map(|x| x.on).collect();
    for x in r.list.iter_mut().filter(|x| x.on) { if score(x) <= -memory::SURE { x.on = false; } }
    // искать прикидка умеет только редкие вещи; для остальных ограничения нет
    let count = |r: &Rows| if it.rarity == Rarity::Rare && g.f.is_some() { expect(r, it, db, g) } else { 9.0 };
    // раньше стихии включали по одной; теперь их место занимает общая строка, и старая привычка включила бы спрятанный мод вдобавок к ней
    let whole = r.list.iter().any(|x| x.stat == ELE);
    let part = |x: &Row| whole && x.covered && x.text.ends_with("damage to Attacks");
    let mut want: Vec<(f32, usize)> = (0..r.list.len()).filter(|&i| !r.list[i].on && !part(&r.list[i]) && !matches!(r.list[i].q, Q::Info) && !(r.list[i].alt && i > 0 && r.list[i - 1].on)).map(|i| (score(&r.list[i]), i))
        .filter(|c| c.0 >= memory::SURE && memory::key(&r.list[c.1], db).map_or(false, |k| t.strong(&kind, &k, memory::force(&r.list[c.1], it, db)))).collect();
    want.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, i) in want {
        let def = crate::freq::kind(r);
        if count(r) - narrow(&r.list[i], it, db, g, def, small) * TOGETHER >= 0.4 { r.enable(i); }
    }
    let known = it.rarity != Rarity::Magic || db.bases.contains_key(it.base.as_str());
    match t.score(&kind, "base") { s if s >= memory::SURE && known => r.base_on = true, s if s <= -memory::SURE && it.rarity != Rarity::Unique => r.base_on = false, _ => {} }
    // всё снято - искать было бы не по чему: возвращаем обычный выбор
    if bare(r) { for (x, on) in r.list.iter_mut().zip(before) { x.on = on; } }
}
/// Ценный имплисит («% брони действует на стихийный урон», дух на амулете) включаем вслед за модами, если лотов ещё хватает.
/// Искать имплисит и такой же суффикс суммой трейд без входа в аккаунт не даёт: «запрос слишком сложный».
fn implicit(r: &mut Rows, it: &Item, db: &Db, g: Look, small: bool, mut left: f32) {
    if small { return; }
    let def = crate::freq::kind(r);
    for i in 0..r.list.len() {
        let x = &r.list[i];
        if x.kind != Kind::Implicit || x.on || x.hidden || x.val.is_none() || !matches!(x.q, Q::Stat(_)) || wanted(&x.text, false) < 0.9 { continue; }
        let c = narrow(x, it, db, g, def, small) * TOGETHER;
        if left - c >= 1.3 { r.list[i].on = true; left -= c; }
    }
}
/// Сколько лотов (log10) должно остаться по прикидке. Она ошибается раза в три, поэтому метим в пару десятков, а не в пяток.
const ENOUGH: f32 = 1.4;

/// Лотов нашлось слишком много: самые дешёвые из них хуже нашей вещи, и цена занижена. Добавляет следующие по ценности моды,
/// опираясь уже на настоящее число лотов. false - добавить нечего, поиск и так достаточно точный.
pub fn refine(r: &mut Rows, it: &Item, db: &Db, g: Look, total: u32) -> bool {
    if total < 60 || it.rarity != Rarity::Rare || it.unidentified { return false; }
    let small = is_small(it.category(db));
    // больше десяти тысяч трейд не считает: на деле их обычно вдвое-втрое больше
    let def = crate::freq::kind(r);
    let (mut left, mut n) = (if total >= 10_000 { 4.4 } else { (total as f32).log10() }, 0);
    for (v, i) in candidates(r, it, db, g, small) {
        let c = narrow(&r.list[i], it, db, g, def, small) * TOGETHER;
        if v >= 0.3 && !junk(&r.list[i].text) && n < 3 && left - c >= 1.0 { r.list[i].on = true; left -= c; n += 1; }
    }
    if n > 0 { implicit(r, it, db, g, small, left); }
    n > 0
}

/// Хороший фрактурный мод на вещи, которую ещё можно крафтить, ищем именно фрактурным: за основу под крафт платят больше.
fn prefer_fractured(r: &mut Rows, it: &Item) {
    for i in 1..r.list.len() {
        if !r.list[i].alt || r.list[i].kind == Kind::Enchant { continue; }
        let good = it.modifiable() && tier(&r.list[i - 1]) <= 2 && !junk(&r.list[i - 1].text);
        r.list[i - 1].on = good;
        if good { r.list[i].on = false; }
    }
}

fn tier(x: &Row) -> u32 { x.tier.trim_start_matches(['P', 'S']).trim_end_matches('%').parse().unwrap_or(9) }
/// Насколько хорош ролл уника: 0..1
pub fn roll(x: &Row) -> Option<f32> { x.tier.strip_suffix('%').and_then(|t| t.parse::<f32>().ok()).map(|v| v / 100.0) }

/// Пересчитать границы под выбранный режим: 0 - точно, 0.1 - «шире на 10%» и т. д.
pub fn spread(r: &mut Rows, p: f32) {
    for x in r.list.iter_mut() {
        let Some(v) = x.val else { continue };
        if coded(x) || matches!(x.label.as_str(), "Item Level" | "Rune Sockets" | "Waystone Tier" | "Modifiers" | "Requires Level" | "Sockets" | "Level") || x.stat == u16::MAX - 10 { continue; }
        let d = v.abs() * p;
        // Крупные числа округляем в безопасную сторону. Мелкие целые («+4 к уровню умений», «2 духа») дробными не бывают:
        // на 10% слабее, чем +4, - это всё те же +4, а не 3.6
        let whole = v.fract() == 0.0;
        let r2 = |v: f32, up: bool| { if v.abs() >= 20.0 { if up { v.ceil() } else { v.floor() } } else if p == 0.0 { v } else if whole { if up { v.floor() } else { v.ceil() } } else if up { (v * 10.0).ceil() / 10.0 } else { (v * 10.0).floor() / 10.0 } };
        if x.lower { if x.max.is_some() || x.min.is_none() { x.max = Some(r2(v + d, true)); } } else if x.min.is_some() || x.max.is_none() { x.min = Some(r2(v - d, false)); }
    }
}
