//! Разбор текста предмета, который игра кладёт в буфер по Ctrl+C.
use crate::data::{read_line, Db, Gen, Hit, Line, Ty};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rarity { #[default] Normal, Magic, Rare, Unique, Currency, Gem }

/// Один мод: одна или несколько строк, для которых нашёлся номер (или не нашёлся).
#[derive(Debug, Clone)]
pub struct Mod {
    pub ty: Ty,
    pub gen: Gen,
    pub name: String,
    pub tier: Option<u8>,
    pub tags: String,
    pub text: String,
    pub nums: Vec<crate::data::Num>,
    pub hits: Vec<Hit>,
    /// Порядковый номер аффикса на предмете: у гибридных модов несколько строк с одним номером.
    pub group: u16,
    /// Зачарование оставила порча: игра пишет «Corruption Enhancement», а у обычных - просто «Enhancement».
    pub corr: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Item {
    pub class_name: String,
    pub class: Option<u8>,
    pub rarity: Rarity,
    /// Имя редкого/уника (пусто, если его нет) и база без приставок.
    pub name: String,
    pub base: String,
    pub ilvl: Option<u32>,
    pub req_level: Option<u32>,
    pub quality: u32,
    pub quality_tag: String,
    pub phys: (f32, f32),
    pub ele: [(f32, f32); 3],
    pub chaos: (f32, f32),
    pub crit: f32,
    pub aps: f32,
    pub reload: f32,
    pub armour: f32,
    pub evasion: f32,
    pub es: f32,
    pub ward: f32,
    pub block: f32,
    pub spirit: f32,
    pub sockets: u32,
    pub stack: Option<(u32, u32)>,
    pub gem_level: Option<u32>,
    pub area_level: Option<u32>,
    pub uses: Option<u32>,
    pub way: Waystone,
    pub trials: Option<u32>,
    pub ultimatum: &'static str,
    pub mods: Vec<Mod>,
    pub unknown: Vec<String>,
    pub note: String,
    pub unidentified: bool,
    pub unid_tier: Option<u32>,
    pub corrupted: bool,
    pub twice: bool,
    pub mirrored: bool,
    pub sanctified: bool,
    pub unmodifiable: bool,
    pub fractured: bool,
    pub veiled: (u8, u8),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Waystone { pub tier: u32, pub revives: Option<u32>, pub rarity: u32, pub pack: u32, pub monster_rarity: u32, pub effectiveness: u32, pub drop: u32 }

#[derive(Debug, Clone, PartialEq)]
pub enum Fail { NotItem, OtherLanguage(&'static str) }

const OTHER_LANG: [(&str, &str); 9] = [("Редкость: ", "русском"), ("Rareté: ", "французском"), ("Seltenheit: ", "немецком"), ("Raridade: ", "португальском"), ("Rareza: ", "испанском"),
    ("아이템 희귀도: ", "корейском"), ("稀有度: ", "китайском"), ("レアリティ: ", "японском"), ("ชนิดไอเทม: ", "тайском")];

/// Быстрая проверка «похоже ли это на предмет», чтобы не трогать чужой текст в буфере.
pub fn looks_like_item(t: &str) -> bool {
    let h = &t[..t.char_indices().nth(400).map_or(t.len(), |x| x.0)];
    h.contains("Rarity: ") || OTHER_LANG.iter().any(|l| h.contains(l.0))
}

fn first_num(s: &str) -> f32 {
    let t: String = s.trim_start().trim_start_matches('+').chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '\u{a0}')).filter(|c| c.is_ascii_digit() || *c == '.').take(12).collect();
    t.parse().unwrap_or(0.0)
}
fn range(s: &str) -> (f32, f32) {
    let s = s.split('(').next().unwrap_or("").trim();
    match s.split_once('-') { Some((a, b)) => (first_num(a), first_num(b)), None => { let v = first_num(s); (v, v) } }
}

struct Head { ty: Ty, gen: Gen, name: String, tier: Option<u8>, tags: String, incr: f32, enchant: bool, corr: bool }

/// `{ Fractured Prefix Modifier "Name" (Tier: 2) — Damage, Fire — 20% Increased }`
fn header(l: &str) -> Option<Head> {
    let s = l.strip_prefix('{')?.strip_suffix('}')?.trim();
    let mut parts = s.split('—').map(str::trim);
    let main = parts.next()?;
    let mut h = Head { ty: Ty::Explicit, gen: Gen::None, name: String::new(), tier: None, tags: String::new(), incr: 0.0, enchant: false, corr: false };
    for p in parts {
        if let Some(x) = p.strip_suffix("% Increased") { h.incr = x.trim().parse().unwrap_or(0.0); } else { h.tags = p.to_string(); }
    }
    let mut kind = main;
    if let Some(q) = main.find('"') {
        kind = main[..q].trim();
        let rest = &main[q + 1..];
        // имя может само содержать кавычки, поэтому закрывающую ищем с конца
        if let Some(e) = rest.rfind('"') { h.name = rest[..e].to_string(); }
    }
    if let Some(t) = main.rfind("(Tier: ") { h.tier = main[t + 7..].split(')').next().and_then(|x| x.trim().parse().ok()); }
    let k = kind;
    if k.contains("Prefix") { h.gen = Gen::Prefix } else if k.contains("Suffix") { h.gen = Gen::Suffix }
    if k.contains("Enhancement") || k.contains("Corrupt") { h.ty = Ty::Enchant; h.enchant = true; h.corr = k.contains("Corrupt"); }
    else if k.contains("Implicit") { h.ty = Ty::Implicit; }
    else if k.starts_with("Fractured") || k.starts_with("Forgemark") { h.ty = Ty::Fractured; }
    else if k.starts_with("Desecrated") { h.ty = Ty::Desecrated; }
    else if k.starts_with("Crafted") { h.ty = Ty::Crafted; }
    Some(h)
}

const TAILS: [(&str, Ty); 9] = [(" (added rune)", Ty::Rune), (" (rune)", Ty::Rune), (" (enchant)", Ty::Enchant), (" (implicit)", Ty::Implicit), (" (fractured)", Ty::Fractured),
    (" (desecrated)", Ty::Desecrated), (" (crafted)", Ty::Crafted), (" (scourge)", Ty::Explicit), (" (sanctified)", Ty::Explicit)];

fn tail(l: &str) -> (&str, Option<Ty>) {
    for (t, ty) in TAILS { if let Some(s) = l.strip_suffix(t) { return (s, Some(ty)); } }
    (l, None)
}

impl Item {
    pub fn category(&self, db: &Db) -> &'static str { self.class.map_or("", |c| db.classes[c as usize].1) }
    /// Можно ли ещё менять предмет сферами.
    pub fn modifiable(&self) -> bool { !(self.corrupted || self.mirrored || self.sanctified || self.unmodifiable) }
    pub fn count(&self, g: Gen) -> usize {
        let mut v: Vec<u16> = self.mods.iter().filter(|m| m.gen == g).map(|m| m.group).collect();
        v.dedup();
        v.len() + if g == Gen::Prefix { self.veiled.0 as usize } else { self.veiled.1 as usize }
    }

    pub fn parse(src: &str, db: &Db) -> Result<Item, Fail> {
        // настоящий предмет занимает 1-3 КБ; длинный текст в буфере - точно не он
        if src.len() > 40_000 { return Err(Fail::NotItem); }
        let clean = src.replace(['\r', '\u{200b}', '\u{feff}'], "");
        let mut secs: Vec<Vec<&str>> = vec![vec![]];
        for l in clean.split('\n') {
            if l.trim_end() == "--------" { secs.push(vec![]); } else if !l.trim().is_empty() { secs.last_mut().unwrap().push(l.trim()); }
        }
        secs.retain(|s| !s.is_empty());
        if secs.is_empty() { return Err(Fail::NotItem); }
        for (p, n) in OTHER_LANG { if secs[0].iter().take(3).any(|l| l.starts_with(p)) { return Err(Fail::OtherLanguage(n)); } }

        let mut it = Item::default();
        let mut top: Vec<&str> = secs.remove(0);
        // «You cannot use this item. Its stats will be ignored» уводит имя в следующую секцию
        if top.iter().any(|l| l.starts_with("You cannot use this item")) {
            top.retain(|l| !l.starts_with("You cannot use this item"));
            if top.iter().all(|l| l.starts_with("Item Class: ") || l.starts_with("Rarity: ")) && !secs.is_empty() { top.extend(secs.remove(0)); }
        }
        let mut names = Vec::new();
        let mut seen = false;
        for l in top {
            if let Some(c) = l.strip_prefix("Item Class: ") { it.class_name = c.to_string(); }
            else if let Some(r) = l.strip_prefix("Rarity: ") {
                seen = true;
                it.rarity = match r { "Magic" => Rarity::Magic, "Rare" => Rarity::Rare, "Unique" => Rarity::Unique, "Currency" => Rarity::Currency, "Gem" => Rarity::Gem, _ => Rarity::Normal };
            } else { names.push(strip_markup(l)); }
        }
        if !seen || names.is_empty() { return Err(Fail::NotItem); }
        it.class = db.class(&it.class_name);
        if it.rarity == Rarity::Gem && it.class.is_none() { it.class = db.class("Skill Gems"); }

        // разделы, которые узнаём по первой строке
        let mut modsecs: Vec<Vec<&str>> = Vec::new();
        let mut plain: Vec<Vec<&str>> = Vec::new();
        for s in &secs {
            let f = s[0];
            if let Some(l) = s.iter().find_map(|l| l.strip_prefix("Item Level: ")) { it.ilvl = Some(first_num(l) as u32); continue; }
            if f.starts_with("Requires: ") { it.requires(f); continue; }
            if f == "Requirements:" { for l in s { if let Some(v) = l.strip_prefix("Level: ") { it.req_level = Some(first_num(v) as u32); } } continue; }
            if let Some(v) = f.strip_prefix("Sockets: ") { it.sockets = v.chars().filter(|c| c.is_ascii_uppercase()).count() as u32; continue; }
            if let Some(v) = f.strip_prefix("Note: ") { it.note = v.to_string(); continue; }
            if f.starts_with("Unidentified") { it.unidentified = true; it.unid_tier = f.split("(Tier").nth(1).map(|v| first_num(v) as u32); continue; }
            let mut flag = true;
            for l in s {
                match *l {
                    "Corrupted" => it.corrupted = true, "Twice Corrupted" => { it.corrupted = true; it.twice = true }
                    "Mirrored" => it.mirrored = true, "Sanctified" => it.sanctified = true, "Unmodifiable" => it.unmodifiable = true,
                    "Fractured Item" => it.fractured = true, "Split" | "Foil Unique" | "Duplicated" => {}
                    _ => { flag = false; break; }
                }
            }
            if flag { continue; }
            if s.iter().any(|l| header(l).is_some() || tail(l).1.is_some() || l.starts_with("Grants Skill: ") || *l == "Desecrated Prefix" || *l == "Desecrated Suffix") { modsecs.push(s.clone()); continue; }
            if it.props(s) { continue; }
            plain.push(s.clone());
        }
        for n in names.iter_mut() { if n.chars().count() > 90 { *n = n.chars().take(90).collect(); } }
        it.names(&names, db);

        let mut group = 0u16;
        for s in &modsecs { it.read_mods(s, db, &mut group); }
        // старый формат без заголовков: берём разделы, где узнаётся хоть одна строка
        if modsecs.iter().all(|s| s.iter().all(|l| header(l).is_none())) && matches!(it.rarity, Rarity::Magic | Rarity::Rare | Rarity::Unique) && !it.unidentified {
            for s in &plain {
                let mut h = Vec::new();
                if s.iter().any(|l| { db.find(&read_line(l), Ty::Explicit, Gen::None, "", it.class, &mut h); !h.is_empty() }) { it.read_mods(s, db, &mut group); }
            }
        }
        Ok(it)
    }

    fn requires(&mut self, l: &str) {
        if let Some(p) = l.find("Level") { self.req_level = Some(first_num(&l[p + 5..]) as u32).filter(|v| *v > 0); }
    }

    fn props(&mut self, s: &[&str]) -> bool {
        let mut any = false;
        for l in s {
            let Some((k, v)) = l.split_once(": ") else {
                if let Some(t) = l.strip_prefix("Waystone Tier: ") { self.way.tier = first_num(t) as u32; any = true; }
                if l.ends_with(" uses remaining") || l.ends_with(" use remaining") { self.uses = Some(first_num(l) as u32); any = true; }
                if l.starts_with("Currently has ") || l.starts_with("Consumes ") || l.starts_with("Recovers ") { any = true; }
                continue;
            };
            let n = first_num(v);
            let known = match k {
                "Quality" => { self.quality = n as u32; true }
                "Physical Damage" => { self.phys = range(v); true }
                "Fire Damage" => { self.ele[0] = range(v); true }
                "Cold Damage" => { self.ele[1] = range(v); true }
                "Lightning Damage" => { self.ele[2] = range(v); true }
                "Chaos Damage" => { self.chaos = range(v); true }
                "Elemental Damage" => {
                    for (i, p) in v.split(", ").enumerate() {
                        let e = if p.contains("(fire)") { 0 } else if p.contains("(cold)") { 1 } else if p.contains("(lightning)") { 2 } else { i.min(2) };
                        self.ele[e] = range(p);
                    }
                    true
                }
                "Critical Hit Chance" => { self.crit = n; true }
                "Attacks per Second" => { self.aps = n; true }
                "Reload Time" => { self.reload = n; true }
                "Armour" => { self.armour = n; true }
                "Evasion Rating" | "Evasion" => { self.evasion = n; true }
                "Energy Shield" => { self.es = n; true }
                "Runic Ward" | "Ward" => { self.ward = n; true }
                "Block chance" | "Block Chance" | "Chance to Block" => { self.block = n; true }
                "Spirit" => { self.spirit = n; true }
                "Stack Size" => {
                    let d: String = v.chars().filter(|c| c.is_ascii_digit() || *c == '/').collect();
                    let (a, b) = d.split_once('/').unwrap_or((&d, "0"));
                    self.stack = Some((a.parse().unwrap_or(1), b.parse().unwrap_or(0)));
                    true
                }
                "Level" => { self.gem_level = Some(n as u32); true }
                "Area Level" => { self.area_level = Some(n as u32); true }
                "Number of Trials" => { self.trials = Some(n as u32); true }
                "Waystone Tier" => { self.way.tier = n as u32; true }
                "Revives Available" => { self.way.revives = Some(n as u32); true }
                "Item Rarity" => { self.way.rarity = n as u32; true }
                "Pack Size" => { self.way.pack = n as u32; true }
                "Monster Rarity" | "Rare Monsters" => { self.way.monster_rarity = n as u32; true }
                "Monster Effectiveness" | "Magic Monsters" => { self.way.effectiveness = n as u32; true }
                "Waystone Drop Chance" => { self.way.drop = n as u32; true }
                "Monster Level" | "Reservation" | "Charm Slots" | "Radius" | "Limited to" | "Cost" | "Tier" => true,
                _ if k.starts_with("Quality (") => { self.quality = n as u32; self.quality_tag = k[9..].trim_end_matches(')').to_string(); true }
                _ => false,
            };
            any |= known;
        }
        any
    }

    fn names(&mut self, n: &[String], db: &Db) {
        let strip = |s: &str| -> String {
            let mut s = s;
            for p in ["Superior ", "Exceptional "] { if let Some(x) = s.strip_prefix(p) { s = x; } }
            s.to_string()
        };
        match self.rarity {
            Rarity::Rare | Rarity::Unique if n.len() >= 2 => { self.name = n[0].clone(); self.base = strip(&n[1]); }
            _ => { self.base = strip(n.last().unwrap()); }
        }
        // «Waystone (Tier 15)»
        if let Some(p) = self.base.find("(Tier ") { if self.base.starts_with("Waystone") { self.way.tier = first_num(&self.base[p + 6..]) as u32; } }
        // у магических имя базы спрятано между аффиксами: ищем самую длинную базу внутри имени
        if !db.bases.contains_key(self.base.as_str()) && matches!(self.rarity, Rarity::Magic | Rarity::Normal | Rarity::Rare) {
            let words: Vec<&str> = self.base.split(' ').collect();
            let mut best: Option<String> = None;
            'o: for len in (1..=words.len()).rev() {
                for i in 0..=words.len() - len {
                    let c = words[i..i + len].join(" ");
                    if let Some(&k) = db.bases.get(c.as_str()) {
                        if self.class.is_none() || k < 0 || k as u8 == self.class.unwrap() || self.class_same(db, k as u8) { best = Some(c); break 'o; }
                    }
                }
            }
            if let Some(b) = best { self.base = b; }
        }
        if self.class.is_none() {
            if let Some(&c) = db.bases.get(self.base.as_str()) { if c >= 0 { self.class = Some(c as u8); } }
        }
    }
    fn class_same(&self, db: &Db, k: u8) -> bool { self.class.map_or(true, |c| db.classes[c as usize].1.split('.').next() == db.classes[k as usize].1.split('.').next()) }

    fn read_mods(&mut self, s: &[&str], db: &Db, group: &mut u16) {
        let mut head = Head { ty: Ty::Explicit, gen: Gen::None, name: String::new(), tier: None, tags: String::new(), incr: 0.0, enchant: false, corr: false };
        let mut headed = false;
        let mut i = 0;
        let mut reminder = false;
        // больше 60 модов или строка в полкилобайта - это уже не предмет из игры
        while i < s.len() && self.mods.len() < 60 && self.unknown.len() < 12 {
            if s[i].len() > 500 { i += 1; continue; }
            if let Some(mut h) = header(s[i]) {
                // у редких и магических вещей обычный мод - всегда префикс или суффикс. Заголовок без стороны,
                // который мы не знаем (игра добавит новый вид порчи), - это добавка поверх аффиксов: на трейде она enchant
                if h.ty == Ty::Explicit && h.gen == Gen::None && matches!(self.rarity, Rarity::Rare | Rarity::Magic) { h.ty = Ty::Enchant; h.enchant = true; }
                head = h; headed = true; *group += 1; i += 1; continue;
            }
            // пояснения в скобках, иногда на несколько строк
            if s[i].starts_with('(') { reminder = true; }
            if reminder { if s[i].ends_with(')') { reminder = false; } i += 1; continue; }
            match s[i] {
                "Desecrated Prefix" => { self.veiled.0 = self.veiled.0.saturating_add(1); i += 1; continue; }
                "Desecrated Suffix" => { self.veiled.1 = self.veiled.1.saturating_add(1); i += 1; continue; }
                _ => {}
            }
            if let Some(n) = s.get(i + 1).filter(|n| n.ends_with(" uses remaining") || n.ends_with(" use remaining")) { self.uses = Some(first_num(n) as u32); }
            if s[i].ends_with(" uses remaining") || s[i].ends_with(" use remaining") { self.uses = Some(first_num(s[i]) as u32); i += 1; continue; }
            if !headed { *group += 1; }
            // самый длинный кусок строк, который узнаётся целиком
            let end = (i + 1..s.len()).find(|&k| header(s[k]).is_some()).unwrap_or(s.len()).min(i + 6);
            let mut done = false;
            let mut hits = Vec::new();
            for e in (i + 1..=end).rev() {
                let (mut txt, mut ty, mut fixed) = (String::new(), None, false);
                for (k, l) in s[i..e].iter().enumerate() {
                    fixed |= l.contains(" — Unscalable Value");
                    let l = l.strip_suffix(" — Unscalable Value").unwrap_or(l);
                    let (l, t) = tail(l);
                    let l = l.strip_suffix(" — Unscalable Value").unwrap_or(l);
                    if t.is_some() { ty = t; }
                    if k > 0 { txt.push('\n'); }
                    txt.push_str(l);
                }
                let mut ty = match (ty, head.ty) {
                    (Some(t), _) if !headed || head.ty == Ty::Explicit => t,
                    (_, h) => h,
                };
                if txt.starts_with("Grants Skill: ") { ty = Ty::Skill; }
                if self.category(db) == "sanctum.relic" && matches!(ty, Ty::Explicit) { ty = Ty::Sanctum; }
                let mut line = read_line(&txt);
                self.lookup(&line, ty, &head, db, &mut hits);
                if hits.is_empty() && e > i + 1 { continue; }
                // усиление аффикса качеством: игра пишет исходный ролл, а трейд хранит усиленный (дробные - до сотых)
                let boost = head.incr > 0.0 && !fixed;
                if boost { for n in line.nums.iter_mut() { let k = if n.v.fract() != 0.0 || n.lo.fract() != 0.0 || n.hi.fract() != 0.0 { 100.0 } else { 1.0 }; for x in [&mut n.v, &mut n.lo, &mut n.hi] { *x = ((x.abs() * (1.0 + head.incr / 100.0) * k + 1e-3).trunc() / k).copysign(*x); } }
                    // показываем то же число, что видно в игре, а не исходный ролл из буфера
                    line.text = crate::rows::with_nums(&line.text, &line.nums.iter().map(|n| n.v).collect::<Vec<_>>());
                }
                if hits.is_empty() {
                    if ty == Ty::Skill { line.text = txt.clone(); } else if ty != Ty::Rune { self.unknown.push(line.text.clone()); }
                } else if boost { self.lookup(&line, ty, &head, db, &mut hits); }
                self.mods.push(Mod { ty, gen: head.gen, name: head.name.clone(), tier: head.tier, tags: head.tags.clone(), text: line.text, nums: line.nums, hits: std::mem::take(&mut hits), corr: head.corr, group: *group });
                i = e;
                done = true;
                break;
            }
            if !done { i += 1; }
        }
    }

    fn lookup(&self, l: &Line, ty: Ty, h: &Head, db: &Db, out: &mut Vec<Hit>) {
        db.find(l, ty, h.gen, &h.name, self.class, out);
        // порченый имплицит игра подписывает «Corruption Enhancement», на трейде он enchant; у части вещей наоборот
        if out.is_empty() && h.enchant { db.find(l, Ty::Implicit, h.gen, &h.name, self.class, out); }
        if out.is_empty() && ty == Ty::Rune { db.find(l, Ty::Enchant, h.gen, &h.name, self.class, out); }
    }
}

/// «<<set:MS>>Имя» и подобная разметка
fn strip_markup(l: &str) -> String {
    let mut s = l;
    while let Some(p) = s.rfind(">>") { s = &s[p + 2..]; }
    s.trim().to_string()
}
