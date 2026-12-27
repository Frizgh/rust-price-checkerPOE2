//! Общая база: что уходит от тех, кто согласился делиться проверками, и что приходит взамен.
//! Уходит вещь, выбранные моды, найденные лоты с ценами и случайный номер установки. Продавцы, ники и аккаунт - нет.
use crate::json::{quote, J};
use crate::memory::{hash, Note, Num, Sign};
use crate::trade::Verdict;

/// Набор условий без чисел: по нему приёмник находит такие же вопросы.
pub fn kind(s: &Sign) -> u32 { hash(&s.nums.iter().map(|n| format!("{:08x}{}", n.id, (n.tight) as u8)).collect::<String>()) }

fn edge(v: f32) -> String { if v.is_finite() { format!("{v:.2}") } else { "null".into() } }
/// JSON обратно в текст: берём только перечисленные поля.
fn dump(j: &J, o: &mut String) {
    match j {
        J::Null => o.push_str("null"), J::Bool(b) => o.push_str(if *b { "true" } else { "false" }), J::Num(n) => o.push_str(&n.to_string()), J::Str(s) => o.push_str(&quote(s)),
        J::Arr(a) => { o.push('['); for (i, v) in a.iter().enumerate() { if i > 0 { o.push(','); } dump(v, o); } o.push(']'); }
        J::Obj(a) => { o.push('{'); for (i, (k, v)) in a.iter().enumerate() { if i > 0 { o.push(','); } o.push_str(&quote(k)); o.push(':'); dump(v, o); } o.push('}'); }
    }
}
const ITEM: [&str; 23] = ["name", "typeLine", "baseType", "rarity", "ilvl", "identified", "corrupted", "sanctified", "fractured", "desecrated", "mirrored", "duplicated", "properties",
    "requirements", "sockets", "grantedSkills", "explicitMods", "implicitMods", "fracturedMods", "desecratedMods", "craftedMods", "runeMods", "enchantMods"];
/// Лоты из ответа трейда: номер, цена, время и сама вещь. Всё о продавце остаётся здесь.
pub fn slim(body: &str) -> String {
    let mut o = String::from("[");
    if let Some(j) = J::parse(body) {
        for x in j.get("result").arr() {
            let (l, i) = (x.get("listing"), x.get("item"));
            if l.get("price").is_null() || i.is_null() { continue; }
            if o.len() > 1 { o.push(','); }
            // номер лота - только отпечатком: одинаковые узнать можно, найти по нему продавца на сайте - нет
            let id = x.get("id").str().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
            o.push_str(&format!("{{\"id\":\"{id:016x}\",\"price\":")); dump(l.get("price"), &mut o);
            // когда выставлен - только день: по минутам лот легко найти на сайте
            o.push_str(&format!(",\"indexed\":{},\"item\":{{", quote(l.get("indexed").str().get(..10).unwrap_or(""))));
            let mut first = true;
            for k in ITEM { let v = i.get(k); if v.is_null() { continue; } if !first { o.push(','); } first = false; o.push_str(&quote(k)); o.push(':'); dump(v, &mut o); }
            o.push_str("}}");
        }
    }
    o.push(']');
    o
}
/// Текст вещи без строки с ценой игрока: по ней вещь можно было бы связать с его лотом.
pub fn text(t: &str) -> String { t.lines().filter(|l| !l.starts_with("Note:")).collect::<Vec<_>>().join("\n") }

/// Что игрок искал: предложение программы и его собственный выбор, строка за строкой.
pub struct Choice { pub key: String, pub auto: bool, pub on: bool }

/// Одна проверка для приёмника.
#[allow(clippy::too_many_arguments)]
pub fn check(time: u64, league: &str, s: &Sign, p: &Verdict, total: u32, good: bool, item: &str, query: &str, choice: &[Choice], lots: &str) -> String {
    let more = format!("{{\"l\":{},\"item\":{},\"q\":{},\"rows\":[{}],\"lots\":{}}}", quote(league), quote(&text(item)), quote(query),
        choice.iter().map(|c| format!("[{},{},{}]", quote(&c.key), c.auto as u8, c.on as u8)).collect::<Vec<_>>().join(","), if lots.is_empty() { "[]" } else { lots });
    let x = crate::trade::b64url(&miniz_oxide::deflate::compress_to_vec(more.as_bytes(), 9));
    // время округляем до пяти минут: для возраста цены хватает, а узнать по секундам чужую проверку нельзя
    let time = time / 300 * 300;
    format!("{{\"t\":{time},\"w\":{},\"k\":{},\"n\":[{}],\"p\":[{:.4},{:.4},{:.4},{},{}],\"total\":{total},\"good\":{},\"x\":\"{}\"}}", s.what, kind(s),
        s.nums.iter().map(|n| format!("[{},{},{}]", edge(n.lo), edge(n.hi), n.tight as u8)).collect::<Vec<_>>().join(","), p.div, p.lo.min(p.div), p.hi.max(p.div), p.conf.min(2), p.stale as u8, good as u8, if x.len() <= 40_000 { x } else { String::new() })
}
pub fn parcel(id: &str, list: &[String]) -> String { format!("{{\"id\":{},\"v\":{},\"list\":[{}]}}", quote(id), quote(crate::update::VERSION), list.join(",")) }

/// Что нашли другие: ответы приёмника за этот запуск.
#[derive(Debug, Clone, Default)]
pub struct Common { asked: Vec<(u32, u32, u64)>, notes: Vec<(u32, u32, Note)> }

impl Common {
    pub fn clear(&mut self) { *self = Common::default(); }
    /// Пора ли спросить: об одном и том же - не чаще раза в десять минут. Время в секундах.
    pub fn need(&mut self, s: &Sign, now: u64) -> bool {
        let q = (s.what, kind(s));
        self.asked.retain(|a| now.saturating_sub(a.2) < 600);
        if s.partial || s.nums.is_empty() || self.asked.iter().any(|a| (a.0, a.1) == q) { return false; }
        self.asked.push((q.0, q.1, now));
        true
    }
    /// Ответ приёмника: [[время, кто по счёту, числа, цена, лотов], ...]. Номера модов берём из своего вопроса.
    pub fn answer(&mut self, s: &Sign, body: &str) {
        let Some(j) = J::parse(body) else { return };
        let k = kind(s);
        self.notes.retain(|n| !(n.2.ask.what == s.what && n.1 == k));
        for r in j.get("r").arr().iter().take(24) {
            let [t, who, nums, p, total] = r.arr() else { continue };
            if nums.arr().len() != s.nums.len() { continue; }
            let f = |j: &J| j.num().map(|v| v as f32).filter(|v| v.is_finite());
            let n: Vec<Num> = s.nums.iter().zip(nums.arr()).map(|(a, b)| Num { id: a.id, tight: a.tight, lo: b.arr().first().and_then(f).unwrap_or(f32::NAN), hi: b.arr().get(1).and_then(f).unwrap_or(f32::NAN) }).collect();
            let [Some(div), Some(lo), Some(hi), Some(conf), Some(stale)] = [0, 1, 2, 3, 4].map(|i| p.arr().get(i).and_then(f)) else { continue };
            if !(div > 0.0 && lo > 0.0 && lo <= div && hi >= div && hi < 1e6) { continue; }
            let stale = stale > 0.0;
            self.notes.push((who.num().unwrap_or(0.0) as u32, k, Note { time: t.num().unwrap_or(0.0).max(0.0) as u64, text: 0, ask: Sign { nums: n, ..s.clone() }, total: total.num().unwrap_or(0.0) as u32, good: true, wide: false,
                price: Verdict { div, lo, hi, conf: conf.clamp(0.0, 2.0) as u8, stale, quick: lo * if stale { 0.85 } else { 0.97 }, ..Verdict::default() } }));
        }
        if self.notes.len() > 2000 { self.notes.drain(..500); }
    }
    /// Сколько лотов нашли по этому вопросу в последний раз.
    pub fn total(&self, s: &Sign) -> u32 { let k = kind(s); self.notes.iter().filter(|n| n.1 == k && n.2.ask.what == s.what).max_by_key(|n| n.2.time).map_or(0, |n| n.2.total) }
    /// Цена от других: самый свежий и близкий ответ, сколько ему секунд и сколько разных людей с ним согласны.
    /// Одному человеку верим наполовину: ошибиться или обмануть он может, а двое разных - уже вряд ли.
    pub fn find(&self, s: &Sign, now: u64) -> Option<(Verdict, u64, u32)> {
        let k = kind(s);
        let mut l: Vec<(f32, u32, &Note)> = self.notes.iter().filter(|n| n.1 == k && n.2.time <= now + 600 && now.saturating_sub(n.2.time) < crate::memory::FRESH)
            .filter_map(|n| n.2.ask.near(s).map(|d| (now.saturating_sub(n.2.time) as f32 / 3600.0 + d * 60.0, n.0, &n.2))).collect();
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        // от каждого человека - один, самый подходящий ответ
        let mut who: Vec<u32> = Vec::new();
        l.retain(|n| { let new = !who.contains(&n.1); if new { who.push(n.1); } new });
        // если первый по счёту выбивается из остальных, берём того, с кем согласно большинство
        let with = |v: f32| l.iter().filter(|n| { let r = n.2.price.div / v; (0.62..=1.6).contains(&r) }).count() as u32;
        let best = l.iter().map(|n| with(n.2.price.div)).max()?;
        let n = l.iter().find(|n| with(n.2.price.div) == best)?;
        let mut p = n.2.price;
        p.conf = if best >= 2 { p.conf.max(1) } else { p.conf.min(1) };
        Some((p, now.saturating_sub(n.2.time), best))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sign(lo: f32) -> Sign { Sign { what: 7, flags: vec![], nums: vec![Num { id: 1, lo, hi: f32::NAN, tight: false }, Num { id: 2, lo: 2.0, hi: f32::NAN, tight: false }], partial: false } }
    fn price(div: f32) -> Verdict { Verdict { div, lo: div * 0.9, hi: div * 1.2, conf: 2, ..Verdict::default() } }
    fn row(t: u64, who: u32, lo: f32, div: f32) -> String { format!("[{t},{who},[[{lo},null,0],[2,null,0]],[{div},{},{},2,0],80]", div * 0.9, div * 1.2) }

    #[test]
    fn others_price_needs_agreement() {
        let (now, s) = (1_000_000u64, sign(33.0));
        let mut c = Common::default();
        assert!(c.need(&s, now) && !c.need(&s, now + 60) && c.need(&s, now + 700), "об одном и том же - раз в десять минут");
        c.answer(&s, &format!("{{\"r\":[{}]}}", row(now - 600, 0, 31.0, 10.0)));
        let (p, age, n) = c.find(&s, now).unwrap();
        assert_eq!((p.div, p.conf, age, n), (10.0, 1, 600, 1));
        // двое согласны, третий прислал ерунду последним: верим двоим
        c.answer(&s, &format!("{{\"r\":[{},{},{}]}}", row(now - 10, 0, 33.0, 500.0), row(now - 600, 1, 33.0, 10.0), row(now - 900, 2, 33.0, 11.0)));
        let (p, _, n) = c.find(&s, now).unwrap();
        assert_eq!((p.div, p.conf, n), (10.0, 2, 2));
        // один человек, повторивший цену сто раз, остаётся одним человеком
        c.answer(&s, &format!("{{\"r\":[{}]}}", (0..20).map(|i| row(now - i, 0, 33.0, 500.0)).collect::<Vec<_>>().join(",")));
        assert_eq!(c.find(&s, now).unwrap().2, 1);
        // другие числа, старьё, мусор
        c.answer(&s, &format!("{{\"r\":[{},{}]}}", row(now - 10, 0, 20.0, 5.0), row(now - 400_000, 1, 33.0, 5.0)));
        assert!(c.find(&s, now).is_none());
        for bad in ["", "{}", "{\"r\":5}", "{\"r\":[[1,2]]}", "{\"r\":[[1,0,[[1,null,0]],[1,1,1,1,1],5]]}", "{\"r\":[[1,0,[[1,null,0],[2,null,0]],[0,0,0,0,0],5]]}", "{\"r\":[[\"x\",null,[[1],[2]],[\"a\"],{}]]}"] { c.answer(&s, bad); assert!(c.find(&s, now).is_none(), "{bad}"); }
    }

    #[test]
    fn parcel_has_no_names() {
        let body = r#"{"result":[{"id":"abc","listing":{"account":{"name":"Seller#1234","online":true},"whisper":"@Seller hi","hideout_token":"tok","indexed":"2026-12-27T10:00:00Z","price":{"type":"~b/o","amount":9.5,"currency":"divine"}},"item":{"name":"X","baseType":"Overseer Tablet","ilvl":81,"note":"~b/o 9 divine","explicitMods":[{"description":"a \"b\"","hash":"stat.explicit.stat_1"}]}},null,{"id":"gone"}]}"#;
        let s = slim(body);
        assert!(!s.contains("Seller") && !s.contains("whisper") && !s.contains("tok") && !s.contains("note") && s.contains("Overseer Tablet") && s.contains("9.5"));
        assert!(J::parse(&s).unwrap().arr().len() == 1 && slim("не json") == "[]");
        let c = check(5, "L", &sign(33.0), &price(10.0), 81, true, "Item Class: Tablet\nA\nNote: ~b/o 12 divine\nB", "{\"query\":{}}", &[Choice { key: "a1".into(), auto: true, on: false }], &s);
        let p = parcel("0123456789abcdef", &[c]);
        let j = J::parse(&p).unwrap();
        let l = &j.get("list").arr()[0];
        assert!(l.get("n").arr()[0].arr()[1].is_null() && l.get("p").arr().len() == 5 && l.get("good").num() == Some(1.0));
        // подробности сжаты, распаковываются обратно, цены игрока в них нет
        let raw = miniz_oxide::inflate::decompress_to_vec(&unb64(l.get("x").str())).unwrap();
        let raw = String::from_utf8(raw).unwrap();
        assert!(J::parse(&raw).is_some() && raw.contains("Item Class: Tablet") && !raw.contains("12 divine") && raw.contains("[\"a1\",1,0]"), "{raw}");
    }
    fn unb64(s: &str) -> Vec<u8> { let v = |c: u8| match c { b'A'..=b'Z' => c - 65, b'a'..=b'z' => c - 71, b'0'..=b'9' => c + 4, b'-' => 62, _ => 63 } as u32; s.as_bytes().chunks(4).flat_map(|c| { let n = c.iter().fold(0, |n, c| n << 6 | v(*c)) << (6 * (4 - c.len())); (0..c.len() - 1).map(move |i| (n >> (16 - 8 * i)) as u8) }).collect() }
}
