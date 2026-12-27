//! Запрос к официальному трейду, разбор ответа, соблюдение лимитов, цена по найденным лотам.
use crate::data::Db;
use crate::item::{Item, Rarity};
use crate::json::{quote, J};
use crate::rows::{Rows, Q};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opts { pub status: u8, pub listed: u8, pub currency: u8 }
/// Покупка сразу; сразу и лично; лично (онлайн); любые
pub const STATUS: [&str; 4] = ["securable", "available", "online", "any"];
pub const LISTED: [&str; 7] = ["", "1hour", "3hours", "1day", "3days", "1week", "2weeks"];
pub const CURRENCY: [&str; 4] = ["", "divine", "exalted", "chaos"];

fn num(v: f32) -> String { let s = format!("{:.2}", v); let s = s.trim_end_matches('0').trim_end_matches('.'); if s == "-0" { "0".into() } else { s.into() } }
fn range(min: Option<f32>, max: Option<f32>) -> String {
    let (min, max) = (min.filter(|v| v.is_finite()), max.filter(|v| v.is_finite()));
    let mut p = Vec::new();
    if let Some(v) = min { p.push(format!("\"min\":{}", num(v))); }
    if let Some(v) = max { p.push(format!("\"max\":{}", num(v))); }
    p.join(",")
}

/// Тело запроса ровно в том виде, какой шлёт сайт трейда. `miss` - сколько любых выбранных модов может не хватать:
/// трейд умеет искать «не меньше четырёх из пяти» одним запросом, поэтому перебирать моды по очереди не нужно.
pub fn query(it: &Item, r: &Rows, db: &Db, o: Opts, miss: usize) -> String {
    let mut and: Vec<String> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    let mut fl: Vec<(&str, Vec<String>)> = Vec::new();
    let mut set = |g: &'static str, s: String| match fl.iter_mut().find(|x| x.0 == g) { Some(x) => x.1.push(s), None => fl.push((g, vec![s])) };
    // Одинаковый мод и фрактурный, и обычный трейд хранит одним числом - суммой. Поэтому выбранные части складываем:
    // «164% фрактурный и 78% обычный» - это фрактурный от 164 и всего от 242.
    let bare = |x: &crate::rows::Row| match &x.q { Q::Stat(s) if s.len() == 1 && x.part > 0 && (x.min.is_some() || x.max.is_some()) => s[0].split_once('.').map(|p| p.1.to_string()), _ => None };
    let whole = |id: &String| {
        let parts: Vec<_> = r.list.iter().filter(|y| y.on && bare(y).as_ref() == Some(id)).collect();
        let sum = |f: fn(&crate::rows::Row) -> Option<f32>| parts.iter().map(|y| f(y)).sum::<Option<f32>>();
        // снизу складываем, что задано; сверху граница есть, только если она есть у каждой части
        (Some(parts.iter().filter_map(|y| y.min).sum::<f32>()).filter(|_| parts.iter().any(|y| y.min.is_some())), sum(|y| y.max))
    };
    let mut added: Vec<String> = Vec::new();
    for x in r.list.iter().filter(|x| x.on) {
        if x.kind != crate::rows::Kind::Fractured {
            if let Some(id) = bare(x) {
                if !added.contains(&id) { let (a, b) = whole(&id); and.push(format!("{{\"id\":{},\"value\":{{{}}}}}", quote(&format!("explicit.{id}")), range(a, b))); added.push(id); }
                continue;
            }
        }
        match &x.q {
            Q::Num(g, id) => { let v = range(x.min, x.max); if !v.is_empty() { set(g, format!("\"{id}\":{{{v}}}")); } }
            Q::Opt(g, id, v) => set(g, format!("\"{id}\":{{\"option\":\"{v}\"}}")),
            Q::Modifiable => for id in ["corrupted", "mirrored", "sanctified"] { set("misc_filters", format!("\"{id}\":{{\"option\":\"false\"}}")); },
            Q::Stat(ids) if ids.len() > 1 && crate::rows::coded(x) => {
                let f: Vec<String> = crate::data::stolen_all(&x.text).iter().map(|n| format!("{{\"id\":{},\"value\":{{\"min\":{n},\"max\":{n}}}}}", quote(&ids[0]))).collect();
                groups.push(format!("{{\"type\":\"count\",\"value\":{{\"min\":1}},\"filters\":[{}]}}", f.join(",")));
            }
            Q::Stat(ids) => {
                let v = range(x.min, x.max);
                // «-номер»: у этого варианта мода трейд хранит число с противоположным знаком
                let back = range(x.max.map(|v| -v), x.min.map(|v| -v));
                let f = |id: &String| if let Some(id) = id.strip_prefix('-') { if back.is_empty() { format!("{{\"id\":{}}}", quote(id)) } else { format!("{{\"id\":{},\"value\":{{{back}}}}}", quote(id)) } } else if v.is_empty() { format!("{{\"id\":{}}}", quote(id)) } else { format!("{{\"id\":{},\"value\":{{{v}}}}}", quote(id)) };
                match ids.len() {
                    0 => {}
                    1 => and.push(f(&ids[0])),
                    _ => groups.push(format!("{{\"type\":\"count\",\"value\":{{\"min\":1}},\"filters\":[{}]}}", ids.iter().map(f).collect::<Vec<_>>().join(","))),
                }
            }
            Q::Sum(ids, n, part) => {
                let u = x.min.unwrap_or(0.0) * part;
                // поле пустое - просто «любой из этих модов»
                if u <= 0.0 { groups.push(format!("{{\"type\":\"count\",\"value\":{{\"min\":1}},\"filters\":[{}]}}", ids.iter().map(|id| format!("{{\"id\":{}}}", quote(id))).collect::<Vec<_>>().join(","))); continue; }
                // границу чуть ослабляем при округлении, иначе вещь не попала бы в собственный поиск
                let f: Vec<String> = ids.iter().flat_map(|id| (1..=*n).map(move |k| format!("{{\"id\":{},\"value\":{{\"min\":{}}}}}", quote(id), ((u * k as f32 * 100.0).floor() / 100.0)))).collect();
                groups.push(format!("{{\"type\":\"count\",\"value\":{{\"min\":{n}}},\"filters\":[{}]}}", f.join(",")));
            }
            Q::Info => {}
        }
    }
    let cat = it.category(db);
    if !r.base_on && !cat.is_empty() { set("type_filters", format!("\"category\":{{\"option\":\"{cat}\"}}")); }
    // без выбранной редкости уники только мешают
    if it.rarity != Rarity::Unique && !matches!(it.rarity, Rarity::Gem | Rarity::Currency) && !r.list.iter().any(|x| x.on && matches!(x.q, Q::Opt(_, "rarity", _))) { set("type_filters", "\"rarity\":{\"option\":\"nonunique\"}".into()); }
    if it.rarity == Rarity::Unique && !r.name_on { set("type_filters", "\"rarity\":{\"option\":\"unique\"}".into()); }
    let cur = CURRENCY[o.currency as usize];
    if !cur.is_empty() { set("trade_filters", format!("\"price\":{{\"option\":\"{cur}\"}}")); }
    let ls = LISTED[o.listed as usize];
    if !ls.is_empty() { set("trade_filters", format!("\"indexed\":{{\"option\":\"{ls}\"}}")); }

    let mut s = format!("{{\"query\":{{\"status\":{{\"option\":\"{}\"}}", STATUS[o.status as usize]);
    if r.name_on && !it.name.is_empty() { s += &format!(",\"name\":{}", quote(&it.name)); }
    if r.base_on || (r.name_on && !it.base.is_empty()) { s += &format!(",\"type\":{}", quote(&it.base)); }
    let need = and.len().saturating_sub(miss);
    if miss > 0 && need < and.len() {
        if need > 0 { groups.push(format!("{{\"type\":\"count\",\"value\":{{\"min\":{need}}},\"filters\":[{}]}}", and.join(","))); }
        and.clear();
    }
    s += &format!(",\"stats\":[{{\"type\":\"and\",\"filters\":[{}]}}", and.join(","));
    for g in groups { s.push(','); s += &g; }
    s.push(']');
    if !fl.is_empty() { s += &format!(",\"filters\":{{{}}}", fl.iter().map(|(g, v)| format!("\"{g}\":{{\"filters\":{{{}}}}}", v.join(","))).collect::<Vec<_>>().join(",")); }
    s += "},\"sort\":{\"price\":\"asc\"}}";
    s
}

pub fn b64url(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut o = String::with_capacity(b.len() * 4 / 3 + 3);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() { o.push(T[(n >> (18 - 6 * i)) as usize & 63] as char); }
    }
    o
}
fn crc32(b: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in b { c ^= x as u32; for _ in 0..8 { c = if c & 1 != 0 { c >> 1 ^ 0xEDB88320 } else { c >> 1 }; } }
    !c
}
pub fn url_part(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

/// Ссылка на сайт трейда с теми же фильтрами: сайт хранит запрос прямо в адресе (gzip + base64url).
pub fn site_link(league: &str, body: &str) -> String {
    let mut z = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    // сайт кладёт в адрес только сам запрос, без сортировки
    let q = body.strip_prefix("{\"query\":").and_then(|s| s.strip_suffix(",\"sort\":{\"price\":\"asc\"}}")).unwrap_or(body);
    z.extend(miniz_oxide::deflate::compress_to_vec(q.as_bytes(), 9));
    z.extend(crc32(q.as_bytes()).to_le_bytes());
    z.extend((q.len() as u32).to_le_bytes());
    format!("https://pathofexile2.com/trade/search/poe2/{}/{}", url_part(league), b64url(&z))
}

/// Ссылка на сайт трейда, где найдётся ровно этот лот: база, продавец, уровень и цена. Там же и кнопка «Travel to Hideout».
/// Сам перенос делает только сайт под входом игрока: прямой запрос из программы потребовал бы его сессию, а правила GGG это запрещают.
pub fn lot_link(league: &str, o: &Lot, status: u8) -> String {
    let mut f = vec![format!("\"account\":{{\"input\":{}}}", quote(&o.account))];
    if ["exalted", "divine", "chaos", "aug", "transmute", "regal", "vaal", "alch", "annul", "mirror"].contains(&o.currency.as_str()) && o.amount > 0.0 {
        f.push(format!("\"price\":{{\"option\":\"{0}\",\"min\":{1},\"max\":{1}}}", o.currency, num(o.amount)));
    }
    let base = if o.plain.is_empty() { &o.base } else { &o.plain };
    let mut q = format!("{{\"status\":{{\"option\":\"{}\"}}", STATUS[status as usize]);
    if o.rarity == 3 && !o.name.is_empty() { q += &format!(",\"name\":{}", quote(&o.name)); }
    q += &format!(",\"type\":{},\"stats\":[{{\"type\":\"and\",\"filters\":[{}]}}],\"filters\":{{", quote(base), o.mods.iter().map(|m| format!("{{\"id\":{}}}", quote(m))).collect::<Vec<_>>().join(","));
    if o.ilvl > 0 && o.gem_level == 0 { q += &format!("\"type_filters\":{{\"filters\":{{\"ilvl\":{{\"min\":{0},\"max\":{0}}}}}}},", o.ilvl); }
    q += &format!("\"trade_filters\":{{\"filters\":{{{}}}}}}}}}", f.join(","));
    site_link(league, &q)
}

#[derive(Debug, Clone, Default)]
pub struct Found { pub id: String, pub total: u32, pub ids: Vec<String> }

pub fn parse_search(s: &str) -> Option<Found> {
    let j = J::parse(s)?;
    let id = j.get("id").str().to_string();
    if id.is_empty() { return None; }
    // номера лотов уходят в адрес следующего запроса - пропускаем только безопасные
    let ids = j.get("result").arr().iter().map(|x| x.str()).filter(|s| !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric())).map(String::from).collect();
    Some(Found { id, total: j.get("total").num().unwrap_or(0.0) as u32, ids })
}

/// Строка таблицы результатов.
#[derive(Debug, Clone, Default)]
pub struct Lot {
    pub amount: f32, pub currency: String, pub ilvl: u32, pub quality: u32, pub account: String, pub age_min: i64, pub corrupted: bool,
    pub name: String, pub base: String, pub rarity: u8, pub lines: Vec<(u8, String, String)>, pub stack: u32, pub gem_level: u32,
    /// Цена в дивайнах; 0 - валюта неизвестна
    pub div: f32,
    /// База без аффиксов - для ссылки на лот; сообщение продавцу - для сделки лично
    pub plain: String, pub whisper: String,
    /// Игрок уже открывал этот лот на сайте
    pub visited: bool,
    /// Номера модов лота: по ним ссылка отличит его от соседних вещей того же продавца
    pub mods: Vec<String>,
}

pub fn detag(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut r = s;
    while let Some(a) = r.find('[') {
        o.push_str(&r[..a]);
        match r[a..].find(']') {
            Some(e) => { let t = &r[a + 1..a + e]; o.push_str(t.rsplit_once('|').map_or(t, |x| x.1)); r = &r[a + e + 1..]; }
            None => { o.push_str(&r[a..]); return o; }
        }
    }
    o.push_str(r);
    o
}

/// «2026-12-17T00:50:29Z» -> минуты от начала эпохи
pub fn iso_min(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d, h, mi) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?);
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Some(days * 1440 + h * 60 + mi)
}

pub fn parse_lots(s: &str, now_min: i64, rate: impl Fn(&str) -> f32) -> Option<Vec<Lot>> {
    let j = J::parse(s)?;
    if j.get("result").is_null() { return None; }
    let mut v = Vec::new();
    for x in j.get("result").arr() {
        let (l, i) = (x.get("listing"), x.get("item"));
        let p = l.get("price");
        if l.is_null() || p.is_null() { continue; }
        let mut o = Lot { amount: p.get("amount").num().unwrap_or(0.0) as f32, currency: p.get("currency").str().into(), account: l.get("account").get("name").str().into(),
            ilvl: i.get("ilvl").num().unwrap_or(0.0) as u32, corrupted: i.get("corrupted").bool(), name: i.get("name").str().into(), base: i.get("typeLine").str().into(), stack: i.get("stackSize").num().unwrap_or(1.0) as u32, ..Lot::default() };
        if !o.amount.is_finite() { o.amount = 0.0; }
        o.div = o.amount * rate(&o.currency);
        if !o.div.is_finite() { o.div = 0.0; }
        o.plain = i.get("baseType").str().into();
        o.whisper = l.get("whisper").str().into();
        o.age_min = iso_min(l.get("indexed").str()).map_or(0, |t| (now_min - t).max(0));
        o.rarity = match i.get("rarity").str() { "Magic" => 1, "Rare" => 2, "Unique" => 3, _ => 0 };
        for p in i.get("properties").arr() {
            let n = detag(p.get("name").str());
            let v = p.get("values").arr().first().map_or("", |v| v.arr().first().map_or("", |x| x.str()));
            if n == "Quality" || n.starts_with("Quality (") { o.quality = v.trim_matches(['+', '%']).parse().unwrap_or(0); }
            if n == "Level" { o.gem_level = v.split(' ').next().unwrap_or("").parse().unwrap_or(0); }
            if !v.is_empty() { let vals: Vec<&str> = p.get("values").arr().iter().map(|v| v.arr().first().map_or("", |x| x.str())).collect(); o.lines.push((0, format!("{n}: {}", vals.join(", ")), String::new())); }
        }
        for (k, c) in [("enchantMods", 2u8), ("runeMods", 7), ("implicitMods", 6), ("fracturedMods", 3), ("explicitMods", 1), ("desecratedMods", 4), ("craftedMods", 5)] {
            for m in i.get(k).arr() {
                let t = if let J::Str(s) = m { s.to_string() } else { m.get("description").str().to_string() };
                let f = m.get("flags");
                let c = if f.get("fractured").bool() { 3 } else if f.get("desecrated").bool() { 4 } else if f.get("crafted").bool() { 5 } else { c };
                let tier = m.get("mods").arr().first().map_or(String::new(), |x| x.get("tier").str().to_string());
                if let Some(id) = m.get("hash").str().strip_prefix("stat.") {
                    let ok = ["explicit.stat_", "fractured.stat_", "desecrated.stat_", "crafted.stat_"].iter().any(|p| id.starts_with(p)) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._|".contains(&b));
                    if ok && o.mods.len() < 8 { o.mods.push(id.to_string()); }
                }
                if !t.is_empty() { o.lines.push((c, detag(&t), tier)); }
            }
        }
        v.push(o);
    }
    Some(v)
}

/// Лимиты трейда. Свои запросы знаем точно, а сколько насчитано всего на адрес - вместе с сайтом в браузере и другими программами -
/// трейд сообщает в каждом ответе. Чужие запросы считаем размазанными по окну: если думать, что все они сделаны только что,
/// выходит пауза почти в пять минут там, где место освобождается каждые несколько секунд.
#[derive(Debug, Clone, Default)]
pub struct Limiter { rules: Vec<(u32, u64, u64)>, hits: Vec<u64>, other: Vec<u64>, pub until: u64 }

impl Limiter {
    pub fn new(default: &str) -> Limiter { let mut l = Limiter::default(); l.rules = Self::parse(default); l }
    fn parse(s: &str) -> Vec<(u32, u64, u64)> {
        s.split(',').filter_map(|p| { let mut i = p.trim().split(':').map(|x| x.parse::<u64>().ok()); Some((i.next()??.min(1_000_000) as u32, i.next()??.min(604_800), i.next()??.min(604_800))) }).collect()
    }
    /// Сколько запросов разрешаем себе из `max`. Счёт сервера свежий, поэтому запас маленький: один запрос, а где наказание долгое - десятая часть.
    fn cap(max: u32, ban: u64) -> usize { (max - if ban >= 300 { (max / 10).max(2) } else { 1 }.min(max)).max(1) as usize }
    fn count(v: &[u64], now: u64, sec: u64) -> usize { v.iter().filter(|&&h| h + sec * 1000 > now).count() }
    fn used(&self, now: u64, sec: u64) -> usize { Self::count(&self.hits, now, sec) + Self::count(&self.other, now, sec) }
    /// Сколько миллисекунд подождать перед следующим запросом.
    pub fn wait(&mut self, now: u64) -> u64 {
        let longest = self.rules.iter().map(|r| r.1).max().unwrap_or(0) * 1000;
        self.hits.retain(|&h| h + longest > now); self.other.retain(|&h| h + longest > now);
        let mut w = self.until.saturating_sub(now);
        for &(max, sec, ban) in &self.rules {
            let cap = Self::cap(max, ban);
            let mut win: Vec<u64> = self.hits.iter().chain(&self.other).copied().filter(|&h| h + sec * 1000 > now).collect();
            win.sort_unstable();
            if win.len() >= cap { w = w.max(win[win.len() - cap] + sec * 1000 + 250 - now); }
        }
        w
    }
    /// Сколько запросов осталось до заметной паузы. Окно в 10 секунд не считаем: оно проходит само, пока смотришь на цены.
    pub fn left(&self, now: u64) -> usize { if self.until > now { return 0; } self.rules.iter().filter(|r| r.1 > 10 && r.1 <= 600).map(|&(m, s, b)| Self::cap(m, b).saturating_sub(self.used(now, s))).min().unwrap_or(9) }
    /// Свободно ли настолько, что можно тратить запросы на автоматическое ослабление поиска.
    pub fn roomy(&self, now: u64) -> bool {
        self.until <= now && self.rules.iter().all(|&(m, s, b)| { let (u, c) = (self.used(now, s), Self::cap(m, b)); if s <= 10 { u + 1 < c } else if s <= 600 { u * 2 < c } else { u * 10 < c * 9 } })
    }
    pub fn sent(&mut self, now: u64) { self.hits.push(now); }
    /// Сколько запросов за пять минут сделали мы и сколько - сайт или другая программа на этом же адресе.
    pub fn who(&self, now: u64) -> (usize, usize) { (Self::count(&self.hits, now, 300), Self::count(&self.other, now, 300)) }
    /// Обновить по ответу: `rules` - X-Rate-Limit-Ip, `state` - X-Rate-Limit-Ip-State, `retry` - Retry-After (сек).
    pub fn answer(&mut self, now: u64, rules: &str, state: &str, retry: Option<u64>) {
        let r = Self::parse(rules);
        if !r.is_empty() { self.rules = r; }
        let mut st: Vec<(u64, u32, u64)> = Self::parse(state).iter().map(|s| (s.1, s.0, s.2)).collect();
        st.sort_unstable();
        // счёт сервера точнее наших догадок: чужие запросы каждый раз раскладываем заново
        if !st.is_empty() { self.other.clear(); }
        let mut shorter = 0;
        for (sec, used, ban) in st {
            if ban > 0 { self.until = self.until.max(now + ban * 1000); }
            // чего сервер насчитал сверх известного, случилось раньше, чем началось окно покороче, - ровным слоем
            let n = (used.min(2000) as usize).saturating_sub(self.used(now, sec)) as u64;
            let span = sec.saturating_sub(shorter) * 1000;
            // место кончилось совсем, следующий запрос - блокировка: тут уже считаем худшее, что чужие запросы свежие
            let full = self.rules.iter().any(|r| r.1 == sec && used >= r.0);
            for i in 0..n { self.other.push(now.saturating_sub(shorter * 1000 + if full { 0 } else { (2 * i + 1) * span / (2 * n) })); }
            shorter = sec;
        }
        if let Some(t) = retry { self.until = self.until.max(now + t.min(21_600) * 1000 + 500); }
    }
}

/// Запись своей базы лотов: минута (u32), длина (u32), сжатый ответ трейда как есть.
pub fn pack(min: u32, body: &str) -> Vec<u8> {
    let z = miniz_oxide::deflate::compress_to_vec(body.as_bytes(), 6);
    let mut o = Vec::with_capacity(z.len() + 8);
    o.extend(min.to_le_bytes()); o.extend((z.len() as u32).to_le_bytes()); o.extend(z);
    o
}
pub fn unpack(mut b: &[u8]) -> Vec<(u32, String)> {
    let mut o = Vec::new();
    while b.len() >= 8 {
        let (m, n) = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]), u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize);
        let Some(z) = b.get(8..8usize.saturating_add(n)) else { break };
        if let Some(s) = miniz_oxide::inflate::decompress_to_vec_with_limit(z, 16 << 20).ok().and_then(|v| String::from_utf8(v).ok()) { o.push((m, s)); }
        b = &b[8 + n..];
    }
    o
}

/// Итог по лотам трейда.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Verdict { pub div: f32, pub lo: f32, pub hi: f32, pub conf: u8, pub sellers: u32, pub baits: u32, pub stale: bool, pub quick: f32 }

/// Больше стольких лотов трейд не считает и выдаёт дешёвые не из всех, а из первых попавшихся. Проверено 27.12.2026: карты
/// с восемью модами трейд показал от 0.17 див, а с условием «не дороже 0.1» нашёл их же ещё десять тысяч по 0.03.
pub const CAP: u32 = 10_000;

/// Цена по лотам, отсортированным от дешёвых: приманки отбрасываем, опираемся на разных продавцов.
pub fn verdict(l: &[Lot], total: u32) -> Option<Verdict> {
    let mut seen: Vec<&str> = Vec::new();
    let mut p: Vec<(f32, i64)> = Vec::new();
    for x in l { if x.div > 0.0 && !seen.contains(&x.account.as_str()) { seen.push(&x.account); p.push((x.div, x.age_min)); } }
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    if p.is_empty() { return None; }
    // настоящую цену держат хотя бы трое разных продавцов рядом; одиночки вдвое дешевле них - приманки
    let mut b = 0;
    if let Some(i) = (0..p.len().saturating_sub(2).min(4)).find(|&i| p[i + 2].0 <= p[i].0 * 1.6) {
        b = p[..i].iter().filter(|x| x.0 < p[i].0 * 0.55).count();
    }
    let q = &p[b..];
    let k = q.len().min(5);
    let near = &q[..k];
    // продать можно примерно за цену второго снизу продавца: первый часто случайный, а верх списка никто не берёт
    let mid = near[if k >= 3 { 1 } else { 0 }].0;
    let lo = near[0].0;
    let hi = q[(q.len() * 3 / 4).min(q.len() - 1)].0.max(mid);
    // самые дешёвые висят днями - значит, за столько не берут
    let mut ages: Vec<i64> = near.iter().map(|x| x.1).collect();
    ages.sort_unstable();
    let stale = k >= 3 && ages[k / 2] > 3 * 1440;
    let tight = hi / lo.max(1e-6);
    let conf = if q.len() >= 6 && tight < 1.8 { 2 } else if q.len() >= 3 && tight < 4.0 { 1 } else { 0 };
    let conf = if total >= CAP { conf.min(1) } else { conf };
    Some(Verdict { div: mid, lo, hi, conf, sellers: q.len() as u32, baits: b as u32, stale, quick: if stale { lo * 0.85 } else { lo * 0.97 } })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limiter() {
        let mut l = Limiter::new("5:10:60,15:60:300");
        for i in 0..4 { assert_eq!(l.wait(1000 + i), 0); l.sent(1000 + i); }
        let w = l.wait(1010);
        assert!(w > 9000 && w < 10500, "{w}");
        // сервер видит больше запросов, чем мы: ждём по его счёту
        let t = 1_000_000_000;
        let mut l = Limiter::new("5:10:60");
        l.sent(t);
        l.answer(t + 100, "5:10:60,15:60:300", "4:10:0,14:60:0", None);
        let w = l.wait(t + 200);
        assert!(w > 4_000 && w < 15_000, "ждём, пока освободится место, а не всю минуту: {w}");
        // Случай игрока: две проверки, а на адресе уже 42 страницы лотов за пять минут от другой программы. Раньше выходила пауза 4:30
        let mut l = Limiter::new("12:4:10,16:12:300,50:300:300");
        l.sent(t); l.sent(t + 8_000);
        l.answer(t + 8_300, "12:4:10,16:12:300,50:300:300", "1:4:0,2:12:0,42:300:0", None);
        assert_eq!(l.wait(t + 9_000), 0, "место ещё есть");
        l.answer(t + 9_300, "12:4:10,16:12:300,50:300:300", "1:4:0,2:12:0,47:300:0", None);
        let w = l.wait(t + 9_400);
        assert!(w > 5_000 && w < 40_000, "{w}");
        // сервер насчитал меньше, чем мы думали, - верим серверу
        l.answer(t + 30_000, "12:4:10,16:12:300,50:300:300", "1:4:0,1:12:0,20:300:0", None);
        assert_eq!(l.wait(t + 30_100), 0);
        // счёт за 6 часов не должен тормозить ближайшие секунды
        let mut l = Limiter::new("5:10:60,15:60:300,30:300:1800");
        l.sent(1_000_000);
        l.answer(1_000_100, "5:10:60,15:60:300,30:300:1800,600:21600:3600", "1:10:0,2:60:0,6:300:0,250:21600:0", None);
        assert_eq!(l.wait(1_000_200), 0);
        assert!(l.roomy(1_000_200) && l.left(1_000_200) >= 3);
        l.answer(1_000_300, "5:10:60,15:60:300,30:300:1800,600:21600:3600", "1:10:0,2:60:0,6:300:0,599:21600:0", None);
        assert!(l.wait(1_000_400) > 60_000, "6-часовой лимит почти выбран");
        // один-два поиска подряд - не повод пугать игрока паузой, а перед настоящей предупреждаем
        let mut l = Limiter::new("5:10:60,15:60:300,30:300:1800");
        l.sent(0); l.sent(100);
        assert_eq!(l.left(200), 11);
        for i in 0..7 { l.sent(200 + i * 5000); }
        assert_eq!(l.left(40_000), 4);
        assert_eq!((l.left(70_000), l.left(100_000)), (13 - 5, 13));
        // 429: ждём ровно сколько сказали
        let mut l = Limiter::new("5:10:60");
        l.answer(0, "", "", Some(600));
        assert!(l.wait(1000) >= 599_000);
        assert_eq!(l.wait(700_000), 0);
    }
    #[test]
    fn time() {
        assert_eq!(iso_min("1970-01-02T00:01:00Z"), Some(1441));
        assert_eq!(iso_min("2026-12-26T21:30:00Z").unwrap(), 1798320600 / 60);
        assert_eq!(iso_min("мусор"), None);
    }
    #[test]
    fn price() {
        let lot = |d: f32, a: &str, age| Lot { div: d, account: a.into(), age_min: age, ..Lot::default() };
        // приманка за 0.1 среди пятёрок; два лота одного продавца считаются один раз
        let v = verdict(&[lot(0.1, "a", 5), lot(5.0, "b", 60), lot(5.0, "b", 60), lot(5.2, "c", 90), lot(5.5, "d", 100), lot(6.0, "e", 200), lot(6.0, "f", 10), lot(7.0, "g", 10)], 40).unwrap();
        assert_eq!((v.baits, v.sellers, v.lo, v.conf), (1, 6, 5.0, 2));
        assert!(v.div > 5.0 && v.div < 6.1);
        // редкая вещь, цены разбросаны: ориентируемся на низ списка, а не на середину
        let v = verdict(&[lot(17.0, "a", 1), lot(30.0, "b", 1), lot(43.0, "c", 1), lot(50.0, "d", 1), lot(140.0, "e", 1)], 5).unwrap();
        assert_eq!((v.lo, v.div, v.hi, v.conf), (17.0, 30.0, 50.0, 1));
        assert!(verdict(&[], 0).is_none());
        assert!(verdict(&[lot(1.0, "a", 9000), lot(1.1, "b", 9000), lot(1.2, "c", 9000)], 3).unwrap().stale);
        // лот за 7 рядом с десятками - не приманка, а лот за 1 - приманка
        let v = verdict(&[lot(1.0, "a", 1), lot(7.0, "b", 1), lot(10.0, "c", 1), lot(12.0, "d", 1), lot(13.0, "e", 1)], 5).unwrap();
        assert_eq!((v.baits, v.lo), (1, 7.0));
        // дешёвый, но не одинокий лот - не приманка
        assert_eq!(verdict(&[lot(1.0, "a", 1), lot(1.1, "b", 1), lot(3.0, "c", 1), lot(3.1, "d", 1)], 4).unwrap().baits, 0);
    }
    #[test]
    fn tags() { assert_eq!(detag("Adds 1 to 2 [Fire|Fire] Damage to [Attack] [x"), "Adds 1 to 2 Fire Damage to Attack [x"); }
    #[test]
    fn link_to_one_lot() {
        let o = Lot { account: "Lokerty#4644".into(), plain: "Overseer Tablet".into(), amount: 16.0, currency: "divine".into(), ilvl: 73, rarity: 2, name: "Cosmic Invocation".into(), mods: vec!["explicit.stat_358129101".into()], ..Lot::default() };
        let u = lot_link("Conquerors of Wraeclast", &o, 0);
        // разворачиваем ссылку обратно: внутри должен быть правильный запрос
        let b64 = u.rsplit('/').next().unwrap();
        let v: Vec<u8> = b64.bytes().map(|c| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_".iter().position(|x| *x == c).unwrap() as u8).collect();
        let raw: Vec<u8> = v.chunks(4).flat_map(|c| { let n = c.iter().fold(0u32, |a, x| a << 6 | *x as u32) << (6 * (4 - c.len())); (0..c.len() - 1).map(move |i| (n >> (16 - 8 * i)) as u8).collect::<Vec<_>>() }).collect();
        let j = String::from_utf8(miniz_oxide::inflate::decompress_to_vec(&raw[10..raw.len() - 8]).unwrap()).unwrap();
        let q = J::parse(&j).expect("правильный JSON");
        let t = q.get("filters").get("trade_filters").get("filters");
        assert_eq!((q.get("type").str(), t.get("account").get("input").str(), t.get("price").get("min").num(), t.get("price").get("option").str()), ("Overseer Tablet", "Lokerty#4644", Some(16.0), "divine"));
        assert_eq!(q.get("stats").arr()[0].get("filters").arr()[0].get("id").str(), "explicit.stat_358129101");
        assert!(q.get("name").is_null(), "имя редкой вещи трейд не ищет");
        assert_eq!(q.get("filters").get("type_filters").get("filters").get("ilvl").get("max").num(), Some(73.0));
    }
    #[test]
    fn link() {
        // ссылка раскрывается обратно в тот же запрос
        let u = site_link("Conquerors of Wraeclast", "{\"query\":{\"status\":{\"option\":\"any\"}},\"sort\":{\"price\":\"asc\"}}");
        assert!(u.starts_with("https://pathofexile2.com/trade/search/poe2/Conquerors%20of%20Wraeclast/H4sI"), "{u}");
        assert!(!u.contains('='));
    }
}
