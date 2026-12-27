//! Память о поисках игрока. Цена: то, что уже искали, второй раз гадать незачем. Выбор: какие моды игрок сам включает
//! и выключает на вещах каждого вида. И то и другое восстанавливается из файла проверок, поэтому переживает замену программы.
use crate::data::{Db, Map};
use crate::item::{Item, Rarity};
use crate::json::J;
use crate::rows::{Kind, Row, Rows, Q};
use crate::trade::Verdict;

/// Короткий номер строки: в памяти лежат тысячи номеров модов, целиком они не нужны.
pub const fn hash(s: &str) -> u32 {
    let (b, mut h, mut i) = (s.as_bytes(), 0x811c_9dc5u32, 0);
    while i < b.len() { h = (h ^ b[i] as u32).wrapping_mul(0x0100_0193); i += 1; }
    h
}
/// Числа, где и единица - уже другая вещь: тир карты, уровень камня умения, уровень области.
const TIER: u32 = hash("map_filters.map_tier");
const GEM: u32 = hash("misc_filters.gem_level");
const AREA: u32 = hash("misc_filters.area_level");
fn exact(id: u32) -> bool { matches!(id, TIER | GEM | AREA) || coded(id) }
/// Зачарования Headhunter: число в них - номер украденного мода. Без номера искали любой.
const STEAL: [u32; 5] = [hash("enchant.stat_1263439668"), hash("enchant.stat_507999380"), hash("enchant.stat_4029996157"), hash("enchant.stat_1030618737"), hash("enchant.stat_3139889462")];
fn coded(id: u32) -> bool { STEAL.contains(&id) }
/// Числа, которые делают цену карты: Monster Effectiveness и Monster Rarity. Поиск с 13 ничего не говорит о карте с 45: цена растёт в десятки раз.
const EFF: u32 = hash("map_filters.map_magic_monsters");
const RARE: u32 = hash("map_filters.map_rare_monsters");
/// Во сколько раз слабее могло быть число в прежнем поиске, чтобы его цена ещё о чём-то говорила.
fn slack(id: u32) -> f32 { if matches!(id, EFF | RARE) { 0.74 } else { 0.5 } }
fn same(a: f32, b: f32) -> bool { a == b || a.is_nan() && b.is_nan() }

/// Вопрос к трейду без оформления: что ищем (вид, база, редкость, настройки списка) и какие числа требуем.
#[derive(Debug, Clone, Default)]
pub struct Sign { pub what: u32, /// Какие условия без чисел заданы: имя, база, «без порчи»
    pub flags: Vec<u32>, pub nums: Vec<Num>, /// Разрешали ли не хватать модам: такой ответ к точному вопросу не относится
    pub partial: bool }
/// Условие с числами; NaN - границы нет. `tight` - урон, защита и прочие свойства: 10% тут уже заметная разница в цене.
#[derive(Debug, Clone, Copy)]
pub struct Num { pub id: u32, pub lo: f32, pub hi: f32, pub tight: bool }

/// Один и тот же вопрос с теми же числами.
impl PartialEq for Sign { fn eq(&self, o: &Sign) -> bool { self.near(o) == Some(0.0) } }

impl Sign {
    pub fn read(league: &str, body: &str) -> Option<Sign> {
        // До версии 1.1.5 у двух модов табличек число уходило с лишним минусом, и находились вещи с любым роллом.
        // Поэтому и читаем такие поиски как «от худшего ролла»: 10 у Effectiveness и 15 у Verisium.
        let mut fixed = String::new();
        for (id, low) in [("stat_2065500219", "10"), ("stat_3520418269", "15")] {
            let bad = format!("{id}\",\"value\":{{\"min\":-");
            while let Some(i) = (if fixed.is_empty() { body } else { &fixed }).find(&bad) {
                if fixed.is_empty() { fixed = body.to_string(); }
                let a = i + bad.len() - 1;
                let n = 1 + fixed[a + 1..].bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
                fixed.replace_range(a..a + n, low);
            }
        }
        let j = J::parse(if fixed.is_empty() { body } else { &fixed })?;
        let q = j.get("query");
        if q.is_null() { return None; }
        let mut what: Vec<String> = vec![league.into(), format!("s={}", q.get("status").get("option").str())];
        for k in ["name", "type"] { if !q.get(k).str().is_empty() { what.push(format!("{k}={}", q.get(k).str())); } }
        let mut s = Sign { flags: ["name", "type"].iter().filter(|k| !q.get(k).str().is_empty()).map(|k| hash(k)).collect(), ..Sign::default() };
        let edge = |v: &J, k: &str| v.get(k).num().map(|n| n as f32).filter(|n| n.is_finite()).unwrap_or(f32::NAN);
        for g in q.get("stats").arr() {
            let one = g.get("type").str() == "and";
            // «любой из номеров одного мода» - это один мод; «не меньше стольких-то из» - уже послабление
            let alt = !one && g.get("value").get("min").num() == Some(1.0) && g.get("filters").arr().iter().map(|f| tail(f.get("id").str())).all(|t| t == tail(g.get("filters").arr()[0].get("id").str()));
            let f = g.get("filters").arr();
            // «сумма ступенями» (`rows::Q::Sum`): каждый мод встречается столько раз, сколько ступеней должно сработать
            let n = g.get("value").get("min").num().unwrap_or(0.0) as usize;
            let mut who: Vec<&str> = Vec::new();
            for x in f { let id = x.get("id").str(); if !who.contains(&id) { who.push(id); } }
            let v: Vec<f64> = f.iter().filter_map(|x| x.get("value").get("min").num()).collect();
            let (low, top) = v.iter().fold((f64::MAX, 0.0f64), |a, v| (a.0.min(*v), a.1.max(*v)));
            let even = who.iter().all(|w| f.iter().filter(|x| x.get("id").str() == *w).count() == n);
            if !one && n >= 2 && who.len() >= 2 && even && v.len() == f.len() && f.len() == n * who.len() && (top / low / n as f64 - 1.0).abs() < 0.05 {
                let top = top as f32;
                s.nums.push(Num { id: hash(&sum_id(&who)), lo: top, hi: f32::NAN, tight: false });
                continue;
            }
            if !one && !alt { s.partial = true; }
            let mut add = |id: &str, v: &J| s.nums.push(Num { id: hash(id), lo: edge(v, "min"), hi: edge(v, "max"), tight: false });
            if alt { if let Some(x) = f.first() { add(&any_id(&f.iter().map(|x| x.get("id").str()).collect::<Vec<_>>()), x.get("value")); } } else { for x in f { add(x.get("id").str(), x.get("value")); } }
        }
        if let J::Obj(o) = q.get("filters") { for (g, v) in o.iter() { if let J::Obj(o) = v.get("filters") { for (k, v) in o.iter() {
            let name = format!("{g}.{k}");
            if v.get("option").is_null() { s.nums.push(Num { id: hash(&name), lo: edge(v, "min"), hi: edge(v, "max"), tight: true }); } else { s.flags.push(hash(&name)); what.push(format!("{name}={}", v.get("option").str())); }
        } } } }
        what.sort_unstable();
        s.what = hash(&what.join("\n"));
        s.nums.sort_by(|a, b| a.id.cmp(&b.id).then(a.lo.total_cmp(&b.lo)));
        Some(s)
    }
    /// Тот же ли это вопрос. None - другой; иначе насколько отличаются числа: 0 - ровно такие же, 0.12 - на 12%.
    pub fn near(&self, o: &Sign) -> Option<f32> {
        if self.what != o.what || self.partial != o.partial || self.nums.len() != o.nums.len() { return None; }
        let mut d = 0.0f32;
        for (a, b) in self.nums.iter().zip(&o.nums) {
            if a.id != b.id || exact(a.id) && !(same(a.lo, b.lo) && same(a.hi, b.hi)) { return None; }
            for (x, y) in [(a.lo, b.lo), (a.hi, b.hi)] {
                if x.is_nan() && y.is_nan() { continue; }
                if x.is_nan() || y.is_nan() { return None; }
                let m = x.abs().max(y.abs());
                // «2 духа» и «3 духа», «+3» и «+4» к умениям - разные вещи по цене
                if m <= 8.0 && x.fract() == 0.0 && y.fract() == 0.0 { if x != y { return None; } continue; }
                let r = (x - y).abs() / m.max(1e-3);
                if r > if a.tight { 0.07 } else { 0.13 } { return None; }
                d = d.max(r);
            }
        }
        Some(d)
    }
}
/// «explicit.stat_1» и «desecrated.stat_1» - один и тот же мод.
fn tail(id: &str) -> &str { id.trim_start_matches('-').split_once('.').map_or(id, |p| p.1) }

/// Один поиск игрока и что он нашёл.
#[derive(Debug, Clone)]
pub struct Note { /// Секунды от начала эпохи
    pub time: u64, /// Номер текста вещи
    pub text: u32, pub ask: Sign, pub price: Verdict, pub total: u32, /// Цене можно верить: модов хватало, лотов не слишком много и не единицы
    pub good: bool, /// Числа ослабляла программа, а не игрок
    pub wide: bool }

#[derive(Debug, Clone)]
pub struct Memory { notes: Vec<Note>, /// Сколько секунд цена ещё о чём-то говорит
    pub keep: u64 }
impl Default for Memory { fn default() -> Self { Memory { notes: Vec::new(), keep: FRESH } } }

const KEEP: usize = 1500;
/// Дольше трёх суток цена уже ни о чём не говорит
pub const FRESH: u64 = 3 * 86_400;

impl Memory {
    pub fn add(&mut self, n: Note) {
        // тот же вопрос спросили снова: прежний ответ больше не нужен
        self.notes.retain(|o| o.text != n.text || o.ask.near(&n.ask) != Some(0.0));
        self.notes.push(n);
        if self.notes.len() > KEEP { self.notes.remove(0); }
    }
    pub fn clear(&mut self) { self.notes.clear(); }
    /// Сразу много записей, уже без повторов: таблица из базы цен.
    pub fn fill(&mut self, n: Vec<Note>) { self.notes = n; }
    pub fn len(&self) -> usize { self.notes.len() }
    pub fn is_empty(&self) -> bool { self.notes.is_empty() }
    /// Самый подходящий прежний поиск с такими же модами: свежий важнее, но и числа должны быть ближе. Время - в секундах.
    pub fn find(&self, ask: &Sign, now: u64) -> Option<&Note> {
        let mut best: Option<(f32, &Note)> = None;
        // запись «из будущего» - сбитые часы: свежей её не считаем
        for n in self.notes.iter().filter(|n| n.good && n.time <= now + 600 && now.saturating_sub(n.time) < self.keep) {
            let Some(d) = n.ask.near(ask) else { continue };
            // 5% разницы в числах - всё равно что три часа возраста
            let cost = now.saturating_sub(n.time) as f32 / 3600.0 + d * 60.0;
            if best.map_or(true, |b| cost <= b.0) { best = Some((cost, n)); }
        }
        best.map(|b| b.1)
    }
    /// Поиски, под которые вещь подходит целиком: все их моды на ней есть, и числа не хуже. `rows` - номер строки, её число и правда ли,
    /// что меньше - лучше. Вещь стоит не меньше, чем нашлось по любому из таких поисков.
    pub fn met<'a>(&'a self, rows: &'a [(u32, Option<f32>, bool)], now: u64) -> impl Iterator<Item = &'a Note> {
        // поиск, где лотов больше, чем трейд умеет сравнить, нижней цены не даёт
        self.notes.iter().rev().filter(move |n| n.good && n.total < crate::trade::CAP && !n.ask.partial && !n.ask.nums.is_empty() && n.time <= now + 600 && now.saturating_sub(n.time) < self.keep && n.ask.nums.iter().all(|q| {
            rows.iter().any(|r| r.0 == q.id && match r.1 {
                None => q.lo.is_nan() && q.hi.is_nan(),
                // семь сотых - это округления и «почти тот же ролл»
                Some(v) if matches!(q.id, EFF | RARE) && q.lo < v * slack(q.id) => false,
                Some(v) => { let k = if exact(q.id) { 0.0 } else { 0.07 }; (q.lo.is_nan() || v >= q.lo - q.lo.abs() * k) && (q.hi.is_nan() || v <= q.hi + q.hi.abs() * k) }
            })
        }))
    }
    /// Поиск по тем же модам, но с числами не строже нынешних: его цена - нижняя. Из нескольких берём самый близкий по числам.
    /// Второе значение - заметно ли слабее были числа.
    pub fn below(&self, ask: &Sign, now: u64) -> Option<(&Note, bool)> {
        let mut best: Option<(f32, &Note)> = None;
        for n in self.notes.iter().filter(|n| n.good && n.total < crate::trade::CAP && n.ask.what == ask.what && !n.ask.partial && !ask.partial && n.ask.nums.len() == ask.nums.len() && n.time <= now + 600 && now.saturating_sub(n.time) < self.keep) {
            let mut near = 1.0f32;
            let fits = n.ask.nums.iter().zip(&ask.nums).all(|(q, a)| {
                // искали такую же строку с любым украденным модом: для пояса с одним из них это нижняя цена
                if q.id == a.id && coded(q.id) && q.lo.is_nan() && q.hi.is_nan() { near = near.min(0.9); return true; }
                if q.id != a.id || q.lo.is_nan() != a.lo.is_nan() || q.hi.is_nan() != a.hi.is_nan() || exact(q.id) && !(same(q.lo, a.lo) && same(q.hi, a.hi)) { return false; }
                if !a.lo.is_nan() { let r = q.lo / a.lo; if a.lo > 0.0 { if !(slack(q.id)..=1.07).contains(&r) { return false; } near = near.min(r); } else if q.lo != a.lo { return false; } }
                if !a.hi.is_nan() { let r = a.hi / q.hi; if a.hi > 0.0 { if !(0.5..=1.07).contains(&r) { return false; } near = near.min(r); } else if q.hi != a.hi { return false; } }
                true
            });
            // десятая доля разницы в числах - всё равно что сутки возраста
            let score = near.min(1.0) - now.saturating_sub(n.time) as f32 / 864_000.0;
            if fits && best.map_or(true, |b| score >= b.0) { best = Some((score, n)); }
        }
        best.map(|b| { let n = b.1; (n, n.ask.nums.iter().zip(&ask.nums).any(|(q, a)| q.lo < a.lo * 0.87 || a.hi < q.hi * 0.87 || q.lo.is_nan() && !a.lo.is_nan())) })
    }
    pub fn iter(&self) -> impl Iterator<Item = &Note> { self.notes.iter() }
    /// Последний поиск ровно этой же вещи.
    pub fn same_item(&self, text: &str) -> Option<&Note> { let h = hash(text); self.notes.iter().rev().find(|n| n.text == h) }
}

// ---------- выбор модов

/// Чем строка окна отличается от других для памяти о выборе.
pub fn key(x: &Row, db: &Db) -> Option<String> {
    // «любой украденный мод» - запасной вопрос, а не привычка
    if x.alt && x.kind == Kind::Enchant { return None; }
    if x.stat == crate::rows::ELE { return Some("pele".into()); }
    crate::freq::key(x, db).or_else(|| match (&x.kind, &x.q) { (_, Q::Info) => None, (Kind::Prop | Kind::State, _) if !x.label.is_empty() => Some(format!("l{}", x.label)), (_, Q::Modifiable) => Some("lModifiable".into()), _ => None })
}
/// Для каких вещей выбор общий: у уников важны свои роллы, у остальных всё решает вид вещи.
pub fn kind(it: &Item, db: &Db) -> String { if it.rarity == Rarity::Unique { format!("u:{}", it.name) } else { it.category(db).to_string() } }

/// Сколько раз игрок захотел мод, сколько раз отказался и насколько сильным был мод, когда его включали.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Wish { pub up: f32, pub down: f32, pub force: f32 }
#[derive(Debug, Clone, Default)]
pub struct Taste { pub map: Map<String, Wish> }

/// С такого счёта мод включается или выключается сам: хватает одного раза, обратное действие его отменяет.
pub const SURE: f32 = 0.9;

impl Taste {
    /// Больше нуля - игрок такой мод включает, меньше - выключает.
    pub fn score(&self, kind: &str, key: &str) -> f32 { self.map.get(&format!("{kind}\t{key}")).map_or(0.0, |w| ((w.up + 0.5) / (w.down + 0.5)).ln()) }
    /// Не слишком ли слаб мод, чтобы включать его по привычке: игрок ценил «140 жизни», а тут «20».
    pub fn strong(&self, kind: &str, key: &str, force: f32) -> bool { self.map.get(&format!("{kind}\t{key}")).map_or(false, |w| w.up > 0.0 && force >= 0.6 * w.force / w.up) }
    pub fn add(&mut self, kind: &str, key: &str, on: bool, force: f32, weight: f32) {
        let w = self.map.entry(format!("{kind}\t{key}")).or_default();
        if on { w.up += weight; w.force += weight * force; } else { w.down += weight; }
        // привычки меняются: старое понемногу забываем
        let sum = w.up + w.down;
        if sum > 6.0 { let k = 6.0 / sum; w.up *= k; w.down *= k; w.force *= k; }
    }
    pub fn save(&self) -> String {
        let mut v: Vec<String> = self.map.iter().map(|(k, w)| format!("{k}\t{:.2}\t{:.2}\t{:.3}\n", w.up, w.down, w.force)).collect();
        v.sort_unstable();
        v.concat()
    }
    pub fn load(s: &str) -> Taste {
        let mut t = Taste::default();
        for l in s.lines() {
            let f: Vec<&str> = l.split('\t').collect();
            let [a, b, u, d, q] = f[..] else { continue };
            let (Ok(up), Ok(down), Ok(force)) = (u.parse::<f32>(), d.parse::<f32>(), q.parse::<f32>()) else { continue };
            if ![up, down, force].iter().all(|v| v.is_finite() && (0.0..=100.0).contains(v)) { continue; }
            t.map.insert(format!("{a}\t{b}"), Wish { up, down, force });
        }
        t
    }
}

/// Насколько хорош ролл: доля от лучшего возможного на этой вещи, 1 - если числа у мода нет.
pub fn force(x: &Row, it: &Item, db: &Db) -> f32 {
    let Some(v) = x.val else { return 1.0 };
    let best = it.class.and_then(|c| db.best(c, x.stat, x.tier_gen)).map_or(0.0, |b| b.max.abs());
    if best > 0.0 { (v.abs() / best).min(1.2) } else { 1.0 }
}

/// Номер строки в вопросе к трейду; None - строка чисел не требует.
pub fn id(x: &Row) -> Option<String> { match &x.q { Q::Num(g, k) => Some(format!("{g}.{k}")), Q::Stat(ids) if !ids.is_empty() => Some(any_id(ids)), Q::Sum(ids, ..) => Some(sum_id(ids)), _ => None } }
/// Любой из номеров одного мода. Один и тот же номер дважды (два названия у Headhunter) - это просто он.
fn any_id<S: AsRef<str>>(ids: &[S]) -> String { if ids.iter().all(|i| i.as_ref() == ids[0].as_ref()) { ids[0].as_ref().to_string() } else { ids.iter().map(|i| i.as_ref()).collect::<Vec<_>>().join("|") } }
/// Сумма нескольких модов: чья она, видно по номерам, сколько в ней ступеней - уже подробности запроса.
fn sum_id<S: AsRef<str>>(ids: &[S]) -> String { format!("sum.{}", ids.iter().map(|i| i.as_ref()).collect::<Vec<_>>().join("+")) }

/// Возвращает окну галочки и числа из прежнего вопроса к трейду. `nums` - брать ли и числа.
pub fn put_back(r: &mut Rows, ask: &Sign, nums: bool) {
    let at = |id: &str| ask.nums.iter().find(|n| n.id == hash(id));
    let flag = |id: &str| ask.flags.contains(&hash(id));
    let lo = |n: Option<&Num>| n.map_or(f32::NAN, |n| n.lo);
    // В таблице из базы цен условий без чисел нет, только общий отпечаток вопроса. Тогда редкость, базу и «без порчи» оставляем как в окне:
    // так и спрашивает сборщик, а если вопрос был другим, отпечаток не сойдётся.
    let known = !ask.flags.is_empty();
    if known { r.name_on = flag("name"); r.base_on = flag("type"); }
    for x in r.list.iter_mut() {
        let id = match &x.q {
            Q::Num(g, k) => format!("{g}.{k}"),
            Q::Stat(ids) if !ids.is_empty() => any_id(ids),
            Q::Sum(ids, ..) => sum_id(ids),
            Q::Modifiable => { if known { x.on = flag("misc_filters.mirrored"); } continue }
            Q::Opt(g, k, _) => { if known { x.on = flag(&format!("{g}.{k}")); } continue }
            _ => continue,
        };
        let Some(n) = at(&id) else { x.on = false; continue };
        // у зачарования Headhunter две строки с одним номером: точная и «любой мод»; какую искали, видно по числу
        if coded(n.id) { x.on = if x.val.is_some() { x.val == Some(n.lo) } else { n.lo.is_nan() || !x.alt }; continue; }
        x.on = true;
        // В вопросе стоит сумма, которую ступени гарантируют, а в окне - та, что искали: переводим обратно, иначе порог сползал бы с каждым разом.
        if let Q::Sum(_, n, part) = &x.q {
            if nums && !lo(at(&id)).is_nan() {
                let v = lo(at(&id)) / (*n as f32 * part);
                x.min = Some(x.val.filter(|w| (v - w).abs() < w * 0.015).unwrap_or((v * 10.0).round() / 10.0));
            }
            continue;
        }
        // у мода с обратным знаком и у мода из двух частей число в вопросе не то, что в окне
        if nums && x.part == 0 && !id.starts_with('-') { if !n.lo.is_nan() || !n.hi.is_nan() { x.min = Some(n.lo).filter(|v| !v.is_nan()); x.max = Some(n.hi).filter(|v| !v.is_nan()); } }
    }
    // Одинаковый мод из двух частей ушёл на трейд одной суммой. Какие части были выбраны, видно по ней: своя, вторая или обе.
    for i in 1..r.list.len() {
        let Some(two) = r.list.get(i + 1..).and_then(|l| l.iter().position(|x| x.part == 2 && x.q == r.list[i].q)).map(|k| i + 1 + k).filter(|_| r.list[i].alt && r.list[i].part == 1) else { continue };
        let Some(sum) = (if let Q::Stat(ids) = &r.list[i].q { at(&ids.join("|")) } else { None }).map(|n| n.lo).filter(|v| !v.is_nan()) else { continue };
        let (a, b) = (r.list[i].val.unwrap_or(0.0), r.list[two].val.unwrap_or(0.0));
        if r.list[i - 1].on { continue; }
        let miss = |v: f32| (v - sum).abs();
        (r.list[i].on, r.list[two].on) = if miss(a + b) <= miss(a).min(miss(b)) { (true, true) } else if miss(a) <= miss(b) { (true, false) } else { (false, true) };
    }
    // двойник фрактурного мода и сам фрактурный вместе не ищутся
    for i in 1..r.list.len() { if r.list[i].alt && r.list[i - 1].on { r.list[i].on = false; } }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn body(min: f32, spirits: u32, extra: &str) -> String { format!(r#"{{"query":{{"status":{{"option":"securable"}},"stats":[{{"type":"and","filters":[{{"id":"explicit.stat_1","value":{{"min":{min}}}}},{{"id":"explicit.stat_2","value":{{"min":{spirits}}}}}{extra}]}}],"filters":{{"type_filters":{{"filters":{{"category":{{"option":"map.tablet"}},"rarity":{{"option":"nonunique"}}}}}}}}}},"sort":{{"price":"asc"}}}}"#) }
    fn sign(b: &str) -> Sign { Sign::read("L", b).unwrap() }
    fn note(time: u64, b: &str, div: f32) -> Note { Note { time, text: 1, ask: sign(b), price: Verdict { div, lo: div * 0.9, hi: div * 1.2, conf: 2, ..Verdict::default() }, total: 80, good: true, wide: false } }

    #[test]
    fn same_question_is_recognised() {
        let a = sign(&body(33.0, 2, ""));
        assert_eq!(a.near(&a), Some(0.0));
        // 33 и 31 - почти одно и то же, 33 и 24 - уже нет
        assert!(a.near(&sign(&body(31.0, 2, ""))).unwrap() > 0.0 && a.near(&sign(&body(24.0, 2, ""))).is_none());
        // число духов, лишний мод и другая лига - другой вопрос
        assert!(a.near(&sign(&body(33.0, 1, ""))).is_none() && a.near(&sign(&body(33.0, 2, r#",{"id":"explicit.stat_3"}"#))).is_none());
        assert!(a.near(&Sign::read("M", &body(33.0, 2, "")).unwrap()).is_none());
        // «не меньше одного из двух» - послабление, точному вопросу не ровня
        let loose = body(33.0, 2, "").replace(r#""type":"and""#, r#""type":"count","value":{"min":1}"#);
        assert!(sign(&loose).partial && a.near(&sign(&loose)).is_none());
        assert!(Sign::read("L", "не json").is_none() && Sign::read("L", "{}").is_none());
    }

    #[test]
    fn fresh_and_close_search_wins() {
        let mut m = Memory::default();
        let now = 1_000_000;
        m.add(note(now - 80_000, &body(33.0, 2, ""), 7.0));
        m.add(note(now - 3_600, &body(31.0, 2, ""), 10.0));
        // вчерашний точный проигрывает часовому похожему
        assert_eq!(m.find(&sign(&body(33.0, 2, "")), now).unwrap().price.div, 10.0);
        // а при равном возрасте берём точный
        m.add(note(now - 3_500, &body(33.0, 2, ""), 9.0));
        assert_eq!(m.find(&sign(&body(33.0, 2, "")), now).unwrap().price.div, 9.0);
        assert!(m.find(&sign(&body(33.0, 1, "")), now).is_none() && m.find(&sign(&body(33.0, 2, "")), now + FRESH).is_none());
        // повтор того же вопроса о той же вещи заменяет ответ, а не копит
        m.add(note(now, &body(33.0, 2, ""), 11.0));
        assert_eq!((m.len(), m.find(&sign(&body(33.0, 2, "")), now).unwrap().price.div), (2, 11.0));
    }

    #[test]
    fn choice_is_learned_and_unlearned() {
        let mut t = Taste::default();
        assert_eq!(t.score("map.tablet", "a1"), 0.0);
        t.add("map.tablet", "a1", true, 1.0, 1.0);
        assert!(t.score("map.tablet", "a1") >= SURE && t.score("jewel", "a1") == 0.0);
        assert!(t.strong("map.tablet", "a1", 0.7) && !t.strong("map.tablet", "a1", 0.4));
        t.add("map.tablet", "a1", false, 1.0, 1.0);
        assert!(t.score("map.tablet", "a1").abs() < 0.1);
        t.add("map.tablet", "a1", false, 1.0, 1.0);
        t.add("map.tablet", "a1", false, 1.0, 1.0);
        assert!(t.score("map.tablet", "a1") <= -0.8);
        // запись и чтение ничего не теряют, мусор в файле пропускается
        let s = t.save();
        assert_eq!(Taste::load(&s).save(), s);
        assert!(Taste::load("a\tb\tNaN\t1\t1\nx\ny\tz\t1\t2\n").map.is_empty());
        // тысяча повторов не делают привычку вечной
        for _ in 0..1000 { t.add("map.tablet", "a1", true, 1.0, 1.0); }
        for _ in 0..4 { t.add("map.tablet", "a1", false, 1.0, 1.0); }
        assert!(t.score("map.tablet", "a1") < SURE);
    }
}
