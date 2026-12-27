//! Готовые цены с poe.ninja: валюта, руны, омены, уники, таблетки. Скачиваются раз в час и лежат на диске.
use crate::json::J;
use crate::trade::{detag, url_part};
use crate::ui::Quote;

/// Валютные разделы и разделы вещей
pub const EXCHANGE: [&str; 14] = ["Currency", "Fragments", "Abyss", "UncutGems", "LineageSupportGems", "Essences", "SoulCores", "Idols", "Runes", "Ritual", "Expedition", "Delirium", "Breach", "Verisium"];
pub const STASH: [&str; 8] = ["UniqueWeapons", "UniqueArmours", "UniqueAccessories", "UniqueFlasks", "UniqueCharms", "UniqueJewels", "UniqueTablets", "UniqueSanctumRelics"];
pub const TABLETS: &str = "PrecursorTablets";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line { pub name: String, pub base: String, pub variant: String, pub corrupted: bool, pub div: f32, pub change: f32, pub lots: u32, pub spark: Vec<f32> }

#[derive(Debug, Clone, Default)]
pub struct Ninja { pub league: String, pub time: u64, pub ex: f32, pub chaos: f32, pub lines: Vec<Line> }

pub fn urls(league: &str) -> Vec<String> {
    let l = url_part(league);
    let mut v: Vec<String> = EXCHANGE.iter().map(|t| format!("https://poe.ninja/poe2/api/economy/exchange/current/overview?league={l}&type={t}")).collect();
    v.extend(STASH.iter().chain([&TABLETS]).map(|t| format!("https://poe.ninja/poe2/api/economy/stash/current/item/overview?league={l}&type={t}")));
    v
}

impl Ninja {
    /// Добавляет один ответ; false - ответ не разобрался.
    pub fn add(&mut self, body: &str) -> bool {
        let Some(j) = J::parse(body) else { return false };
        let core = j.get("core");
        let r = core.get("rates");
        let f = |x: &J, k: &str| x.get(k).num().unwrap_or(0.0) as f32;
        // курсы даны за одну основную валюту; какая она - решает сайт, поэтому пересчитываем в дивайны сами
        let primary = core.get("primary").str().to_string();
        let per = |k: &str| if primary == k { 1.0 } else { f(r, k) };
        let k = if primary.is_empty() { 1.0 } else if per("divine") > 0.0 { per("divine") } else { match primary.as_str() { "exalted" if self.ex > 0.0 => 1.0 / self.ex, "chaos" if self.chaos > 0.0 => 1.0 / self.chaos, _ => 0.0 } };
        if per("divine") > 0.0 { if per("exalted") > 0.0 { self.ex = per("exalted") / per("divine"); } if per("chaos") > 0.0 { self.chaos = per("chaos") / per("divine"); } }
        let items = j.get("items").arr();
        for l in j.get("lines").arr() {
            let id = l.get("id");
            let it = items.iter().find(|i| !id.is_null() && i.get("id") == id);
            let name = it.map_or(l.get("name").str(), |i| i.get("name").str());
            let div = f(l, "primaryValue") * k;
            if name.is_empty() || div <= 0.0 { continue; }
            let s = if l.get("sparkline").is_null() { l.get("sparkLine") } else { l.get("sparkline") };
            self.lines.push(Line { name: detag(name), base: detag(l.get("baseType").str()), variant: l.get("variant").str().into(), corrupted: l.get("corrupted").bool(), div, change: f(s, "totalChange"), lots: f(l, "listingCount") as u32,
                spark: s.get("data").arr().iter().filter_map(|v| v.num()).map(|v| v as f32).take(8).collect() });
        }
        true
    }
    fn quote(l: &Line) -> Quote { Quote { div: l.div, change: l.change, spark: l.spark.clone(), lots: l.lots } }
    pub fn currency(&self, name: &str) -> Option<Quote> {
        if name == "Divine Orb" { return self.lines.iter().find(|l| l.name == "Exalted Orb" && l.base.is_empty()).map(|e| Quote { div: 1.0, change: if e.change > -99.0 { (100.0 / (1.0 + e.change / 100.0)) - 100.0 } else { 0.0 }, spark: e.spark.iter().map(|v| -v).collect(), lots: 0 }); }
        self.lines.iter().find(|l| l.base.is_empty() && l.name == name).map(Self::quote)
    }
    /// Уник: та же база важнее, порченый вариант - только если других нет.
    pub fn unique(&self, name: &str, base: &str, corrupted: bool) -> Option<Quote> {
        let v: Vec<&Line> = self.lines.iter().filter(|l| l.name == name && !l.base.is_empty() && l.variant.is_empty()).collect();
        v.iter().find(|l| l.base == base && l.corrupted == corrupted).or_else(|| v.iter().find(|l| l.base == base)).or_else(|| v.first()).map(|l| Self::quote(l))
    }
    pub fn tablet(&self, base: &str, rarity: &str) -> Option<Quote> { self.lines.iter().find(|l| l.base == base && l.variant == rarity).map(Self::quote) }
    pub fn by_base(&self, base: &str) -> Vec<(String, f32)> {
        let mut v: Vec<(String, f32)> = Vec::new();
        for l in self.lines.iter().filter(|l| l.base == base && l.variant.is_empty() && l.name != l.base) { if !v.iter().any(|x| x.0 == l.name) { v.push((l.name.clone(), l.div)); } }
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    }
    /// Цена валюты по её обозначению на трейде, в дивайнах.
    pub fn rate(&self, id: &str) -> f32 {
        let name = match id { "divine" => return 1.0, "exalted" => return if self.ex > 0.0 { 1.0 / self.ex } else { 0.0 }, "chaos" => return if self.chaos > 0.0 { 1.0 / self.chaos } else { 0.0 },
            "aug" => "Orb of Augmentation", "transmute" => "Orb of Transmutation", "regal" => "Regal Orb", "vaal" => "Vaal Orb", "alch" => "Orb of Alchemy", "annul" => "Orb of Annulment", "mirror" => "Mirror of Kalandra", _ => return 0.0 };
        self.lines.iter().find(|l| l.name == name && l.base.is_empty()).map_or(0.0, |l| l.div)
    }

    pub fn save(&self) -> String {
        let mut s = format!("1\t{}\t{}\t{}\t{}\n", self.league, self.time, self.ex, self.chaos);
        for l in &self.lines { s += &format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", l.name, l.base, l.variant, l.corrupted as u8, l.div, l.change, l.lots, l.spark.iter().map(|v| format!("{v:.1}")).collect::<Vec<_>>().join(",")); }
        s
    }
    pub fn load(s: &str) -> Option<Ninja> {
        let mut it = s.lines();
        let h: Vec<&str> = it.next()?.split('\t').collect();
        if h.len() != 5 || h[0] != "1" { return None; }
        let mut n = Ninja { league: h[1].into(), time: h[2].parse().ok()?, ex: h[3].parse().ok()?, chaos: h[4].parse().ok()?, lines: Vec::new() };
        for l in it {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() != 8 { continue; }
            n.lines.push(Line { name: f[0].into(), base: f[1].into(), variant: f[2].into(), corrupted: f[3] == "1", div: f[4].parse().unwrap_or(0.0), change: f[5].parse().unwrap_or(0.0), lots: f[6].parse().unwrap_or(0), spark: f[7].split(',').filter_map(|v| v.parse().ok()).collect() });
        }
        Some(n)
    }
}
