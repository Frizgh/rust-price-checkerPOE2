//! Окно оценки: раскладка, рисование и места для клика. Ничего не знает о Windows, поэтому проверяется картинками.
use crate::canvas::{Canvas, Font, Fonts, Image, Rgba};
use crate::data::{Gen, Ty};
use crate::estimate::{number, Guess, NUMBERS, PART};
use crate::item::{Item, Rarity};
use crate::lang::{t, Lang, W};
use crate::rows::{fmt, Kind, Rows, Q};
use crate::trade::{Lot, Opts, Verdict};

pub const W_MAIN: f32 = 424.0;
pub const W_FLY: f32 = 128.0;
pub const W_PREVIEW: f32 = 380.0;
/// Боковая панель «что влияет на цену» и отступ до неё
pub const W_SIDE: f32 = 270.0;
pub const GAP: f32 = 6.0;

// цвета окна
const BG: Rgba = 0xF2020201; const TITLE: Rgba = 0xF5171513; const BODY: Rgba = 0xF210110E; const EDGE: Rgba = 0xFF21211F; const INPUT: Rgba = 0xFF171513; const IEDGE: Rgba = 0xFF45443D;
const TXT: Rgba = 0xFFC9C6BC; const DIM: Rgba = 0xFF85837A; const FAINT: Rgba = 0xFF62615B; const WHITE: Rgba = 0xFFFFFFFF; const LBL: Rgba = 0xFF85847F; const MOD: Rgba = 0xFF8E8CF0;
/// Цвета строк с экрана игры
const FRACTURED: Rgba = 0xFFB8A56E; const CRAFTED: Rgba = 0xFFCBF1FB; const ENCHANT: Rgba = 0xFFC5DAE8; const RUNE: Rgba = 0xFFA9C4E8;
const SEL: Rgba = 0xFF373735; /// То же на шапке: металл под плашкой темнее карточки и с рисунком, поэтому она светлее
const PICKED: Rgba = 0xFF4A4A47; const OFF: Rgba = 0xFF2C2D2A; const GREEN: Rgba = 0xFF3FCB4F; const RED: Rgba = 0xFFD9634F; const ORANGE: Rgba = 0xFFF08A3C;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act { None, Drag, Close, Gear, League, History, Row(usize), Base, Name, Hidden, Mode(u8), Relax, DropNext, EstOpen, Apply, Search, Again, Site, Drop(u8), Refine, Pick(u8, u8), Input(usize, bool), Lot(usize), /// Перейти к покупке лота
    Buy(usize), Lots, Set(u8), Hist(usize), HistClear, Back, /// Кнопка в полосе внизу окна: да или нет
    Strip(bool) }

pub type Rect = (f32, f32, f32, f32);

#[derive(Debug, Clone, PartialEq)]
pub enum Phase { Idle, Busy, Wait(u32), Fail(String), Done }

/// Цена готового товара с poe.ninja: валюта, уники, таблетки.
#[derive(Debug, Clone, Default)]
pub struct Quote { pub div: f32, pub change: f32, pub spark: Vec<f32>, pub lots: u32 }

#[derive(Debug, Clone, Default)]
pub struct Edit { pub row: usize, pub max: bool, pub text: String }

#[derive(Debug, Clone)]
pub struct HistRow { pub name: String, pub div: f32, pub traded: bool, pub age_min: u32, pub rarity: Rarity }

#[derive(Debug, Clone, PartialEq)]
pub enum Page { Item, Settings, History, Message(String) }

/// Полоса внизу окна: программа обновилась; вышла версия, которую сама поставить не смогла.
#[derive(Debug, Clone, PartialEq)]
pub enum Strip { None, News, Manual(String), /// Делиться ли проверками с общей базой
    Ask }

pub struct Settings { pub key: String, pub waiting_key: bool, pub mini: String, pub auto: bool, pub scale: f32, pub autostart: bool, pub restore: bool, pub focus: bool, pub update: bool, /// None - общей базы нет, и спрашивать не о чем
    pub share: Option<bool>, pub lang: Lang }

pub struct View {
    pub page: Page, pub strip: Strip, pub item: Item, pub rows: Rows, pub mode: u8, pub show_hidden: bool, pub est_open: bool, pub guess: Option<Guess>, pub learned: bool,
    pub quote: Option<Quote>, /// Цены poe.ninja ещё не скачаны
    pub waiting: bool, pub candidates: Vec<(String, f32)>, pub verdict: Option<Verdict>, pub verdict_age: Option<u32>, pub phase: Phase, pub total: u32, pub lots: Vec<Lot>, /// Сколько выбранных модов может не хватать; числа ослаблены на 10%
    pub miss: usize, pub widened: bool, /// Ждём, потому что попросил сам трейд, а не из-за своего запаса
    pub ban: bool, /// Лимит на адресе заняли сайт или другая программа, а не мы
    pub crowd: bool, /// Поисков осталось до паузы трейда
    pub left: usize, /// Убирать моды самому, если ничего не нашлось; можно ли убрать ещё
    pub relax: bool, pub can_drop: bool, /// Лотов слишком много, а ценные моды не выбраны: цена по самым дешёвым занижена
    pub loose: bool, /// Заготовка под крафт: своей оценки для неё нет
    pub craft: bool, /// Сколько лотов найдёт поиск по прикидке (log10); видно до запроса
    pub expect: Option<f32>, /// Что было выбрано, когда окно открылось или после прошлого поиска; игрок уже искал; поиск ничего не нашёл
    pub auto: Vec<bool>, /// Что предложила программа: с этим сравнивает общая база
    pub offer: Vec<bool>, /// Известная цена - нижняя: на вещи есть ценные моды, которых в том поиске не было
    pub least: bool, pub auto_base: bool, pub noted: bool, pub empty: bool, /// Цена из прежнего поиска по этим же модам, сколько минут назад он был и сколько людей её нашли; 0 - вы сами
    pub known: Option<(Verdict, u32, u32)>,
    pub opts: Opts, pub menu: Option<u8>, pub edit: Option<Edit>, pub hover: Act, pub fly: bool, pub scroll: f32, pub league: String, pub leagues: Vec<String>, pub lang: Lang,
    /// Экзалтов и хаосов в одном дивайне
    pub ex: f32, pub chaos: f32, pub settings: Settings, pub history: Vec<HistRow>, pub copied: bool, pub hist_scroll: f32,
    /// С какой стороны боковая панель: -1 слева, 1 справа. Главное окно при этом не сдвигается
    pub side: i8,
    /// Что на самом деле закрашено: клик мимо этих прямоугольников - это клик в игру
    pub panels: Vec<Rect>,
    /// Размеры, посчитанные первым проходом
    pub item_height: f32, pub est_height: f32, pub side_height: f32, pub max_h: f32,
}

pub struct Icons { pub div: Image, pub ex: Image, pub chaos: Image }
impl Icons {
    pub fn embedded() -> Icons {
        // три значка 48x48 RGBA подряд, сжатые
        let b = miniz_oxide::inflate::decompress_to_vec(include_bytes!("../data/icons.bin")).unwrap_or_default();
        let n = 48 * 48 * 4;
        let g = |i: usize| Image { w: 48, h: 48, px: b.get(i * n..(i + 1) * n).map_or(vec![0; n], |s| s.to_vec()) };
        Icons { div: g(0), ex: g(1), chaos: g(2) }
    }
}

/// Рисует или только измеряет: раскладка и картинка не могут разойтись, потому что это один и тот же код.
pub struct Pen<'a> { pub cv: Option<&'a mut Canvas>, pub fs: &'a mut Fonts, pub ic: &'a Icons, pub hits: Vec<(Rect, Act)> }

impl Pen<'_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) { if let Some(v) = &mut self.cv { v.rect(x, y, w, h, c) } }
    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) { if let Some(v) = &mut self.cv { v.frame(x, y, w, h, c) } }
    fn grad(&mut self, r: Rect, a: Rgba, b: Rgba, v_: bool) { if let Some(v) = &mut self.cv { v.grad(r.0, r.1, r.2, r.3, a, b, v_) } }
    fn text(&mut self, f: Font, s: f32, x: f32, y: f32, c: Rgba, t: &str) -> f32 { if let Some(v) = &mut self.cv { v.text(self.fs, f, s, x, y, c, t) } else { self.fs.width(f, s, t) } }
    fn width(&mut self, f: Font, s: f32, t: &str) -> f32 { self.fs.width(f, s, t) }
    fn center(&mut self, f: Font, s: f32, cx: f32, y: f32, c: Rgba, t: &str) -> f32 { let w = self.width(f, s, t); self.text(f, s, cx - w / 2.0, y, c, t); w }
    fn right(&mut self, f: Font, s: f32, rx: f32, y: f32, c: Rgba, t: &str) -> f32 { let w = self.width(f, s, t); self.text(f, s, rx - w, y, c, t); w }
    fn line(&mut self, a: (f32, f32), b: (f32, f32), w: f32, c: Rgba) { if let Some(v) = &mut self.cv { v.line(a, b, w, c) } }
    fn path(&mut self, p: &[(f32, f32)], w: f32, c: Rgba) { if let Some(v) = &mut self.cv { v.path(p, w, c) } }
    fn poly(&mut self, p: &[(f32, f32)], c: Rgba) { if let Some(v) = &mut self.cv { v.poly(p, c) } }
    fn hit(&mut self, r: Rect, a: Act) { self.hits.push((r, a)); }
    /// Перенос строк по ширине.
    fn wrap(&mut self, f: Font, s: f32, w: f32, t: &str) -> Vec<String> {
        let mut o = Vec::new();
        for para in t.split('\n') {
            let mut l = String::new();
            for word in para.split(' ') {
                let n = if l.is_empty() { word.to_string() } else { format!("{l} {word}") };
                if !l.is_empty() && self.width(f, s, &n) > w { o.push(std::mem::replace(&mut l, word.to_string())); } else { l = n; }
            }
            o.push(l);
        }
        o
    }
    fn fit(&mut self, f: Font, s: f32, w: f32, t: &str) -> String {
        // в окно всё равно не влезет больше пары сотен букв, а мерить тысячи по одной долго
        let cut: String; let t = if t.len() > 1000 { cut = t.chars().take(250).collect(); &cut } else { t };
        if self.width(f, s, t) <= w { return t.to_string(); }
        let mut v: Vec<char> = t.chars().collect();
        while !v.is_empty() { v.pop(); let q: String = v.iter().collect::<String>().trim_end().to_string() + "…"; if self.width(f, s, &q) <= w { return q; } }
        String::new()
    }
    /// Золотистая черта с угасанием к краям.
    /// Разделитель между частями карточки, `c` - её середина.
    fn sep(&mut self, c: f32, y: f32) {
        self.grad((c - 74.0, y, 74.0, 1.0), 0x00A0683C, 0xFFA0703E, false); self.grad((c, y, 74.0, 1.0), 0xFFA0703E, 0x00A0683C, false);
        self.grad((c - 60.0, y + 1.0, 60.0, 1.0), 0x00604020, 0xA0705030, false); self.grad((c, y + 1.0, 60.0, 1.0), 0xA0705030, 0x00604020, false);
    }
    fn diamond(&mut self, x: f32, y: f32, r: f32, c: Rgba, dot: bool) {
        self.path(&[(x, y - r), (x + r, y), (x, y + r), (x - r, y), (x, y - r)], 1.1, c);
        if dot { self.poly(&[(x, y - 3.0), (x + 3.0, y), (x, y + 3.0), (x - 3.0, y)], 0xFFF4E3C4); }
    }
    fn chevron(&mut self, x: f32, y: f32, up: bool, c: Rgba) { let d = if up { 2.2 } else { -2.2 }; self.path(&[(x - 3.8, y + d), (x, y - d), (x + 3.8, y + d)], 1.3, c); }
    fn eye(&mut self, x: f32, y: f32, c: Rgba, off: bool) {
        let up: Vec<(f32, f32)> = (0..=10).map(|i| { let q = i as f32 / 10.0; (x - 7.0 + 14.0 * q, y - 4.6 * (q * std::f32::consts::PI).sin()) }).collect();
        let dn: Vec<(f32, f32)> = up.iter().map(|p| (p.0, 2.0 * y - p.1)).collect();
        self.path(&up, 1.3, c); self.path(&dn, 1.3, c);
        if let Some(v) = &mut self.cv { v.circle(x, y, 2.3, c); }
        if off { self.line((x - 6.0, y - 5.5), (x + 6.0, y + 5.5), 1.4, c); }
    }
    /// Кнопка-список с угловатой рамкой.
    fn drop(&mut self, r: Rect, label: &str, a: Act, hot: bool) {
        self.rect(r.0, r.1, r.2, r.3, INPUT); self.frame(r.0, r.1, r.2, r.3, if hot { 0xFF7D7A68 } else { IEDGE });
        let s = self.fit(Font::Ui, 13.0, r.2 - 34.0, label);
        self.text(Font::Ui, 13.0, r.0 + 10.0, r.1 + r.3 / 2.0 + 4.6, TXT, &s);
        self.chevron(r.0 + r.2 - 15.0, r.1 + r.3 / 2.0, false, DIM);
        self.hit(r, a);
    }
    /// Сумма с подходящей валютой: дивайны, экзалты или хаосы.
    fn money(&mut self, v: &View, div: f32, f: Font, s: f32, x: f32, y: f32, c: Rgba) -> f32 { self.money_in(v, div, v.unit(div), f, s, x, y, c) }
    /// То же, но валюта задана: у цен, которые сравнивают между собой, она должна быть одна.
    #[allow(clippy::too_many_arguments)]
    fn money_in(&mut self, v: &View, div: f32, k: u8, f: Font, s: f32, x: f32, y: f32, c: Rgba) -> f32 {
        let n = v.show_in(div, k);
        let w = self.text(f, s, x, y, c, &n);
        let i = s * 1.35;
        if let Some(cv) = &mut self.cv { cv.image(match k { 0 => &self.ic.div, 1 => &self.ic.ex, _ => &self.ic.chaos }, x + w + 4.0, y - s * 0.36 - i / 2.0, i, i); }
        w + 4.0 + i
    }
}

/// Цена коротко: 25.2, 112, 0.35
pub fn price(v: f32) -> String {
    if v >= 100.0 { format!("{}", v.round() as i64) } else if v >= 10.0 { fmt((v * 10.0).round() / 10.0) } else if v >= 1.0 { fmt((v * 100.0).round() / 100.0) } else if v >= 0.01 { fmt((v * 100.0).round() / 100.0) } else { "<0.01".into() }
}

fn rarity_color(r: Rarity) -> Rgba { match r { Rarity::Magic => 0xFF8888FF, Rarity::Rare => 0xFFFFF35C, Rarity::Unique => 0xFFF87A2A, Rarity::Currency => 0xFFC2B493, Rarity::Gem => 0xFF1BA29B, _ => 0xFFC8C8C8 } }
/// «1 игрок», «3 игрока», «5 игроков».
fn players(l: Lang, n: u32) -> String {
    if l == Lang::En { return format!("{n} player{}", if n == 1 { "" } else { "s" }); }
    format!("{n} {}", if n % 100 / 10 == 1 { "игроков" } else { match n % 10 { 1 => "игрок", 2..=4 => "игрока", _ => "игроков" } })
}
/// Свойства, которые игра пишет синим: они выросли от модов и качества.
fn blue(label: &str) -> bool { label.starts_with("Quality") || matches!(label, "DPS" | "Physical DPS" | "Elemental DPS" | "Physical Damage" | "Elemental Damage" | "Armour" | "Evasion Rating" | "Energy Shield" | "Attacks per Second") }
fn tier_color(g: Gen, unique: bool) -> Rgba { if unique { 0xFFB08CC1 } else { match g { Gen::Prefix => 0xFFD0605A, Gen::Suffix => 0xFF6FA3D0, _ => DIM } } }

impl View {
    /// Число и значок: дешевле дивайна показываем в экзалтах.
    pub fn show(&self, div: f32) -> (String, u8) { let k = self.unit(div); (self.show_in(div, k), k) }
    pub fn unit(&self, div: f32) -> u8 { (div < 0.95 && self.ex > 0.0) as u8 }
    pub fn show_in(&self, div: f32, unit: u8) -> String { price(if unit == 1 { div * self.ex } else { div }) }
    pub fn ago(&self, m: i64) -> String { let l = self.lang; if m < 60 { format!("{} {}", m.max(1), t(l, W::min_ago)) } else if m < 48 * 60 { format!("{} {}", m / 60, t(l, W::h_ago)) } else { format!("{} {}", m / 1440, t(l, W::d_ago)) } }
    pub fn modes(&self) -> &'static [W] { if self.item.rarity == Rarity::Unique { &[W::exact_u, W::broad, W::p80, W::p70] } else { &[W::exact, W::broad] } }
    /// Три цены в ряд: подпись, под ней число; главная посередине и крупнее.
    fn three(&self, p: &mut Pen, y: f32, c: [(W, f32); 3], least: bool) -> f32 {
        let l = self.lang;
        // все три - в валюте главной цены: «от 300 экзальтов, примерно 1.9 дивайна» сравнить невозможно
        let k = self.unit(c[1].1);
        for (i, (w, v)) in c.into_iter().enumerate() {
            let (mid, cx) = (i == 1, 12.0 + 400.0 * (i as f32 + 0.5) / 3.0);
            let size = if mid { 21.0 } else { 15.0 };
            p.center(Font::Ui, 11.5, cx, y + 9.0, if mid { 0xFFD5D2C6 } else { DIM }, t(l, w));
            let pre = if !mid { String::new() } else if least { format!("{} ", t(l, W::at_least)) } else { "≈ ".into() };
            let n = self.show_in(v, k);
            let x = cx - (p.width(Font::Bold, size, &pre) + p.width(Font::Bold, size, &n) + 4.0 + size * 1.35) / 2.0;
            let a = p.text(Font::Bold, size, x, y + 32.0, WHITE, &pre);
            p.money_in(self, v, k, Font::Bold, size, x + a, y + 32.0, if mid { WHITE } else { 0xFFC9C6BC });
        }
        for x in [12.0 + 400.0 / 3.0, 12.0 + 800.0 / 3.0] { p.rect(x, y + 2.0, 1.0, 36.0, 0xFF2E2C26); }
        y + 47.0
    }
    /// Одна цена посередине.
    fn one(&self, p: &mut Pen, y: f32, div: f32) -> f32 {
        let (n, _) = self.show(div);
        let w = p.width(Font::Bold, 21.0, "≈ ") + p.width(Font::Bold, 21.0, &n) + 4.0 + 21.0 * 1.35;
        let x = W_MAIN / 2.0 - w / 2.0;
        let a = p.text(Font::Bold, 21.0, x, y + 19.0, WHITE, "≈ ");
        p.money(self, div, Font::Bold, 21.0, x + a, y + 19.0, WHITE);
        y + 30.0
    }
    /// Надёжность: три точки и слово, рядом - откуда цена.
    fn trust(&self, p: &mut Pen, y: f32, conf: u8, from: &str) -> f32 {
        let (w, c) = match conf { 2 => (W::high, GREEN), 1 => (W::mid, 0xFFE0C04A), _ => (W::low, ORANGE) };
        let s = format!("{} {}{}{}", t(self.lang, W::rel), t(self.lang, w), if from.is_empty() { "" } else { " · " }, from);
        let x = W_MAIN / 2.0 - (p.width(Font::Ui, 12.0, &s) + 32.0) / 2.0;
        for i in 0..3u8 { if let Some(cv) = &mut p.cv { cv.circle(x + 4.0 + i as f32 * 9.5, y + 5.0, 3.0, if i <= conf { c } else { 0xFF3A3934 }); } }
        p.text(Font::Ui, 12.0, x + 32.0, y + 9.0, 0xFFA5A298, &s);
        y + 19.0
    }
    /// Лоты в списке заведомо слабее нашей вещи: ценные моды не выбраны или одного мода не хватает. Цена по ним - только нижняя граница.
    fn weak(&self) -> bool { self.verdict.is_some() && (self.loose || self.miss > 0) }
    /// Лучшее, что знаем о цене: трейд, затем poe.ninja, затем своя оценка.
    pub fn best(&self) -> Option<f32> { self.verdict.map(|v| v.div).or(self.known.map(|k| k.0.div)).or(self.quote.as_ref().map(|q| q.div)).or(self.guess.as_ref().map(|g| g.div)) }

    fn title(&self, p: &mut Pen) {
        p.rect(0.0, 0.0, W_MAIN, 28.0, TITLE);
        p.hit((0.0, 0.0, W_MAIN, 28.0), Act::Drag);
        // весы: список проверенного
        let c = if self.hover == Act::History || self.page == Page::History { WHITE } else { 0xFF9A998D };
        p.line((14.0, 7.5), (14.0, 20.0), 1.3, c); p.line((8.0, 9.5), (20.0, 9.5), 1.3, c); p.line((10.5, 20.5), (17.5, 20.5), 1.3, c);
        for x in [8.0, 20.0] { p.path(&[(x - 3.0, 15.5), (x, 9.5), (x + 3.0, 15.5)], 1.0, c); p.poly(&[(x - 3.5, 15.5), (x + 3.5, 15.5), (x + 1.8, 17.8), (x - 1.8, 17.8)], c); }
        p.hit((2.0, 2.0, 25.0, 25.0), Act::History);
        let name = t(self.lang, W::title);
        let a = p.width(Font::Ui, 13.0, &format!("{name} ("));
        let lg = p.fit(Font::Ui, 13.0, 200.0, &self.league);
        let b = p.width(Font::Ui, 13.0, &lg);
        let x = (W_MAIN - 20.0 - a - b) / 2.0;
        p.text(Font::Ui, 13.0, x, 18.5, 0xFFB5B2A6, &format!("{name} ("));
        p.text(Font::Ui, 13.0, x + a, 18.5, if self.hover == Act::League { WHITE } else { 0xFFF3E7CF }, &lg);
        p.rect(x + a, 21.0, b, 1.0, 0xFFF3E7CF);
        p.text(Font::Ui, 13.0, x + a + b, 18.5, 0xFFB5B2A6, ")");
        p.hit((x + a - 3.0, 2.0, b + 6.0, 24.0), Act::League);
        // шестерёнка
        let c = if self.hover == Act::Gear || self.page == Page::Settings { WHITE } else { 0xFF9A998D };
        let (gx, gy) = (381.0, 14.0);
        if p.cv.is_some() {
            let ring: Vec<(f32, f32)> = (0..32).map(|i| { let a = i as f32 / 32.0 * std::f32::consts::TAU + 0.1; let r = if i % 4 < 2 { 7.6 } else { 5.6 }; (gx + r * a.cos(), gy + r * a.sin()) }).collect();
            let hole: Vec<(f32, f32)> = (0..20).map(|i| { let a = -(i as f32) / 20.0 * std::f32::consts::TAU; (gx + 2.6 * a.cos(), gy + 2.6 * a.sin()) }).collect();
            if let Some(v) = &mut p.cv { v.shape(&[&ring, &hole], c); }
        }
        p.hit((369.0, 2.0, 25.0, 25.0), Act::Gear);
        p.rect(396.0, 6.0, 1.0, 16.0, 0xFF3A3934);
        let c = if self.hover == Act::Close { WHITE } else { 0xFF9A998D };
        p.line((404.8, 9.3), (414.2, 18.7), 1.3, c); p.line((414.2, 9.3), (404.8, 18.7), 1.3, c);
        p.hit((397.0, 2.0, 26.0, 25.0), Act::Close);
    }

    /// Шапка вещи, как в самой игре: имя и база на пластине в металлической рамке с камнями (`forge`).
    /// Возвращает нижнюю границу.
    fn plate(&self, p: &mut Pen, y: f32) -> f32 {
        let it = &self.item;
        let two = matches!(it.rarity, Rarity::Unique | Rarity::Rare) && !it.name.is_empty() && !it.unidentified;
        let abyss = it.mods.iter().any(|m| m.ty == Ty::Desecrated);
        if two {
            let name = if it.rarity == Rarity::Unique { Some((self.rows.name_on, Act::Name)) } else { None };
            self.crest(p, (12.0, y, 400.0), it.rarity, abyss, &[(&it.name, name), (&it.base, Some((self.rows.base_on || self.rows.name_on, Act::Base)))])
        } else {
            let base = if it.rarity == Rarity::Currency || self.rows.list.is_empty() { None } else { Some((self.rows.base_on, Act::Base)) };
            self.crest(p, (12.0, y, 400.0), it.rarity, abyss, &[(&it.base, base)])
        }
    }
    /// Сама шапка: металлическая рама, имя и база. Одна и та же у окна и у подсказки лота. `lines` - строки и можно ли их выбрать щелчком.
    fn crest(&self, p: &mut Pen, (x, y, w): (f32, f32, f32), rarity: Rarity, abyss: bool, lines: &[(&str, Option<(bool, Act)>)]) -> f32 {
        let two = lines.len() > 1;
        let h = if two { 55.0 } else { 38.0 };
        let c = rarity_color(rarity);
        // шапка приподнята над карточкой: под ней мягкая тень
        p.grad((x, y + h, w, 9.0), 0xC0000000, 0x00000000, true);
        if let Some(v) = &mut p.cv { v.paste(x, y, w, h, |pw, ph| p.fs.plate(rarity, abyss, pw, ph)); }
        // у подсказки шапка уже: буквы чуть меньше, чтобы длинное имя помещалось между завитками
        let k = if w < 390.0 { 0.94 } else { 1.0 };
        for (i, (s, pick)) in lines.iter().enumerate() {
            let (ty, size) = if !two { (y + 25.0, 18.5 * k) } else if i == 0 { (y + 23.5, 18.0 * k) } else { (y + 43.5, 16.5 * k) };
            let s = p.fit(Font::Item, size, w - 116.0, s);
            let tw = p.width(Font::Item, size, &s);
            let x = x + w / 2.0 - tw / 2.0;
            // строка имени; если её можно искать, то выбранная стоит на такой же плашке, как выбранный мод
            if let Some((on, a)) = *pick {
                let b = (x - 7.0, ty - size * 0.83, tw + 14.0, size * 1.12);
                if on { p.rect(b.0, b.1, b.2, b.3, PICKED); } else if self.hover == a { p.rect(b.0, b.1, b.2, b.3, 0x30FFFFFF); }
                p.hit((b.0 - 4.0, b.1 - 1.0, b.2 + 8.0, b.3 + 2.0), a);
            }
            for (dx, dy) in [(0.0, 1.2), (-0.8, 0.0), (0.8, 0.0)] { p.text(Font::Item, size, x + dx, ty + dy, 0xB0000000, &s); }
            let hot = pick.map_or(false, |k| self.hover == k.1);
            p.text(Font::Item, size, x, ty, if hot { WHITE } else { c }, &s);
        }
        y + h
    }

    fn item(&self, p: &mut Pen, top: f32) -> f32 {
        let l = self.lang;
        let mut y = top;
        let bg = p.hits.len();
        let _ = bg;
        let body_top = y;
        let h = self.item_height;
        p.rect(12.0, body_top, 400.0, h - body_top, BODY);
        p.frame(12.0, body_top, 400.0, h - body_top, EDGE);
        y = self.plate(p, y) + 7.0;
        let uniq = self.item.rarity == Rarity::Unique;
        let mut last: Option<u8> = None;
        let mut tiering = false;
        let mut hidden = 0;
        let any_mult = self.rows.list.iter().any(|r| (r.mult - 1.0).abs() > 0.02);
        let draw_hidden_button = |p: &mut Pen, y: &mut f32, n: usize| {
            *y += 7.0;
            let s = if self.show_hidden { t(l, W::hide_hidden).to_string() } else { format!("{} {}", t(l, W::show_hidden), n) };
            let w = p.width(Font::Ui, 12.5, &s);
            let c = if self.hover == Act::Hidden { TXT } else { FAINT };
            let x = W_MAIN / 2.0 - w / 2.0 + 6.0;
            p.chevron(x - 9.0, *y + 6.0, !self.show_hidden, c); p.chevron(x - 9.0, *y + 13.0, self.show_hidden, c);
            p.text(Font::Ui, 12.5, x, *y + 14.0, c, &s);
            p.hit((x - 20.0, *y, w + 26.0, 20.0), Act::Hidden);
            *y += 23.0;
        };
        let total_hidden = self.rows.list.iter().filter(|r| r.hidden).count();
        let mut button_done = total_hidden == 0;
        for (i, r) in self.rows.list.iter().enumerate() {
            if r.sec == 6 && !button_done { draw_hidden_button(p, &mut y, total_hidden); button_done = true; }
            if r.hidden && !self.show_hidden { hidden += 1; continue; }
            if !self.rows.shown(i) { continue; }
            if let Some(s) = last { if s != r.sec { y += 4.5; p.sep(W_MAIN / 2.0, y); y += 6.5; if !tiering && r.sec >= 3 && r.sec < 6 { tiering = true; p.text(Font::Item, 10.0, 17.0, y - 1.0, 0xFF77766C, "Tiering"); if any_mult { p.right(Font::Item, 10.0, 407.0, y - 1.0, 0xFF77766C, "Scoring"); } } } }
            last = Some(r.sec);
            let known = !matches!(r.q, Q::Info);
            let hot = self.hover == Act::Row(i) && known;
            if !r.label.is_empty() {
                let a = format!("{}: ", r.label);
                let (wa, wb) = (p.width(Font::Item, 15.0, &a), p.width(if r.sec == 0 && r.label == "Item Rarity" { Font::Item } else { Font::Bold }, 14.0, &r.text));
                let x = W_MAIN / 2.0 - (wa + wb) / 2.0;
                if r.on { p.rect(x - 5.0, y + 1.5, wa + wb + 10.0, 17.5, SEL); } else if hot { p.rect(x - 5.0, y + 1.5, wa + wb + 10.0, 17.5, 0xFF24241F); }
                p.text(Font::Item, 15.0, x, y + 15.0, LBL, &a);
                let c = if r.sec == 0 && r.label == "Item Rarity" { rarity_color(self.item.rarity) } else if blue(&r.label) { MOD } else { WHITE };
                if r.sec == 0 && r.label == "Item Rarity" { p.text(Font::Item, 15.0, x + wa, y + 15.0, c, &r.text); } else { p.text(Font::Bold, 14.0, x + wa, y + 14.6, c, &r.text); }
                p.hit((x - 8.0, y, wa + wb + 16.0, 20.0), Act::Row(i));
                self.score(p, r.mult, y);
                self.input_place(p, i, y);
                y += 20.0;
                continue;
            }
            let c = match r.kind { Kind::Pseudo => 0xFF9A98A8, Kind::Fractured => FRACTURED, Kind::Crafted => CRAFTED, Kind::Enchant => ENCHANT, Kind::Rune => RUNE, Kind::Skill => 0xFFC9C6BC, _ => MOD };
            let lines = p.wrap(Font::Item, 15.0, 296.0, &r.text);
            let y0 = y;
            for s in &lines {
                let w = p.width(Font::Item, 15.0, s);
                let x = W_MAIN / 2.0 - w / 2.0;
                if r.on { p.rect(x - 5.0, y + 1.5, w + 10.0, 17.5, SEL); } else if hot { p.rect(x - 5.0, y + 1.5, w + 10.0, 17.5, 0xFF24241F); }
                p.text(Font::Item, 15.0, x, y + 15.0, if r.hidden && !r.on { 0xFF6E6CA8 } else { c }, s);
                y += 20.0;
            }
            if !r.tier.is_empty() { p.text(Font::Item, 14.0, 19.0, y0 + 15.0, tier_color(r.tier_gen, uniq), &r.tier); }
            // чем отличается от обычного мода, подписываем словами: по одному цвету этого не понять
            let corr = r.kind == Kind::Enchant && self.item.mods.iter().any(|m| m.corr && r.text.starts_with(&m.text));
            let tag = match r.kind { Kind::Fractured => Some(W::frac), Kind::Enchant => Some(if corr { W::corr } else { W::ench }), _ => None };
            let c = if corr { 0xFFE8756A } else { c };
            if let Some(w) = tag { let x = if r.tier.is_empty() { 19.0 } else { 38.0 }; p.text(Font::Ui, 10.5, x, y0 + 14.0, c, t(l, w)); }
            self.score(p, r.mult, y0);
            p.hit((62.0, y0, 300.0, y - y0), Act::Row(i));
            if known && r.val.is_some() && !crate::rows::coded(r) { self.input_place(p, i, y0); }
        }
        let _ = hidden;
        if !button_done { draw_hidden_button(p, &mut y, total_hidden); }
        for u in &self.item.unknown {
            for s in p.wrap(Font::Item, 14.0, 300.0, u) { p.center(Font::Item, 14.0, W_MAIN / 2.0, y + 14.0, 0xFF8A6A5A, &s); y += 18.0; }
            p.center(Font::Ui, 11.0, W_MAIN / 2.0, y + 9.0, FAINT, t(l, W::unknown_mod)); y += 14.0;
        }
        // выбор точности
        if self.rows.list.iter().any(|r| r.val.is_some()) && !matches!(self.item.rarity, Rarity::Currency) {
            y += 4.5; p.sep(W_MAIN / 2.0, y); y += 8.0;
            let ms = self.modes();
            let ws: Vec<f32> = ms.iter().map(|m| p.width(Font::Ui, 14.0, t(l, *m)) + 38.0).collect();
            let mut x = W_MAIN / 2.0 - ws.iter().sum::<f32>() / 2.0 + 8.0;
            for (i, m) in ms.iter().enumerate() {
                let on = self.mode == i as u8;
                p.diamond(x + 7.0, y + 9.0, 7.0, if on { 0xFFD9CDB5 } else if self.hover == Act::Mode(i as u8) { TXT } else { DIM }, on);
                p.text(Font::Ui, 14.0, x + 20.0, y + 14.0, if on { TXT } else { 0xFFA5A298 }, t(l, *m));
                p.hit((x - 4.0, y - 3.0, ws[i], 25.0), Act::Mode(i as u8));
                x += ws[i];
            }
            y += 25.0;
            // ослаблять ли поиск самому, когда ничего не нашлось
            let s = t(l, W::relax);
            let w = p.width(Font::Ui, 12.5, s) + 21.0;
            let x = W_MAIN / 2.0 - w / 2.0;
            let hot = self.hover == Act::Relax;
            let c = if self.relax { TXT } else { DIM };
            p.rect(x, y + 3.0, 13.0, 13.0, INPUT); p.frame(x, y + 3.0, 13.0, 13.0, if hot { 0xFFC9C6BC } else { 0xFF7D7A68 });
            if self.relax { p.path(&[(x + 3.0, y + 9.5), (x + 5.8, y + 12.5), (x + 10.4, y + 6.2)], 1.6, 0xFFF4E3C4); }
            p.text(Font::Ui, 12.5, x + 21.0, y + 14.0, if hot { WHITE } else { c }, s);
            p.hit((x - 6.0, y, w + 12.0, 20.0), Act::Relax);
            y += 21.0;
        }
        y + 6.0
    }

    fn score(&self, p: &mut Pen, m: f32, y: f32) {
        if (m - 1.0).abs() < 0.03 { return; }
        let (s, c) = if m >= 1.0 { (format!("×{}", if m >= 10.0 { format!("{m:.0}") } else { format!("{m:.1}") }), if m >= 1.5 { 0xFF8FBF6A } else { DIM }) } else { (format!("×{m:.2}"), 0xFF9A7460) };
        p.right(Font::Bold, 11.5, 406.0, y + 14.0, c, &s);
    }

    /// Запоминаем высоту строки: поля «от/до» рисуются справа вровень с ней.
    fn input_place(&self, p: &mut Pen, i: usize, y: f32) { p.hit((-1000.0, y, 0.0, 0.0), Act::Input(i, false)); }

    fn flyout(&self, p: &mut Pen, y1: f32) {
        let places: Vec<(usize, f32)> = p.hits.iter().filter_map(|h| if let (true, Act::Input(i, _)) = (h.0 .0 < -500.0, h.1) { Some((i, h.0 .1)) } else { None }).collect();
        if places.is_empty() { return; }
        let x = W_MAIN;
        p.rect(x, 40.0, W_FLY, y1 - 40.0, 0xF210110E);
        for (i, y) in places {
            let r = &self.rows.list[i];
            if matches!(r.q, Q::Opt(..) | Q::Info | Q::Modifiable) || r.val.is_none() { continue; }
            for (k, (v, ph)) in [(r.min, "min"), (r.max, "max")].into_iter().enumerate() {
                let bx = (x + 5.0 + k as f32 * 59.0, y + 1.0, 57.0, 18.0);
                let ed = self.edit.as_ref().filter(|e| e.row == i && e.max == (k == 1));
                p.rect(bx.0, bx.1, bx.2, bx.3, if r.on { INPUT } else { OFF });
                p.frame(bx.0, bx.1, bx.2, bx.3, if ed.is_some() { 0xFFC8B27A } else if self.hover == Act::Input(i, k == 1) { 0xFF7D7A68 } else { IEDGE });
                let (s, c) = match (ed, v) { (Some(e), _) => (format!("{}|", e.text), WHITE), (None, Some(v)) => (fmt(v), if r.on { TXT } else { FAINT }), _ => (ph.to_string(), 0xFF5F5E57) };
                let s = p.fit(Font::Ui, 12.5, 50.0, &s);
                p.text(Font::Ui, 12.5, bx.0 + 5.0, bx.1 + 13.3, c, &s);
                p.hit(bx, Act::Input(i, k == 1));
            }
        }
    }

    fn estimate(&self, p: &mut Pen, top: f32) -> f32 {
        let l = self.lang;
        let mut y = top;
        p.rect(12.0, top, 400.0, self.est_height, 0xF2171513);
        p.frame(12.0, top, 400.0, self.est_height, EDGE);
        p.center(Font::Bold, 13.0, W_MAIN / 2.0, y + 19.0, 0xFFF3E7CF, t(l, if self.phase == Phase::Busy && self.known.is_none() && self.quote.is_none() { W::on_trade } else if self.verdict.is_some() { if self.phase == Phase::Idle { W::by_before } else { W::by_trade } } else if let Some(k) = &self.known { match k.2 { 0 => W::by_memory, crate::app::TABLE => W::by_table, _ => W::by_common } } else { W::est }));
        // стрелка на той стороне, где выезжает панель «что влияет на цену»
        if !self.parts().is_empty() {
            let (left, hot) = (self.side < 0, self.hover == Act::EstOpen);
            let x = if left { 16.0 } else { 380.0 };
            p.rect(x, y + 4.0, 28.0, 20.0, if hot { 0xFF2A2822 } else { 0xFF1E1C18 }); p.frame(x, y + 4.0, 28.0, 20.0, if hot { 0xFF9A9684 } else { IEDGE });
            let (cx, d) = (x + 14.0, if left == self.est_open { 2.4 } else { -2.4 });
            p.path(&[(cx + d, y + 9.5), (cx - d, y + 14.0), (cx + d, y + 18.5)], 1.5, if hot { WHITE } else { 0xFFF3E7CF });
            p.hit((x, y + 2.0, 28.0, 24.0), Act::EstOpen);
        }
        y += 28.0;
        let mut note: Vec<(Rgba, String)> = Vec::new();
        if let Some(v) = &self.verdict {
            let least = self.weak();
            y = self.three(p, y, [(W::fast, v.quick), (W::market, v.div), (W::slow, v.hi.max(v.div))], least);
            y = self.trust(p, y, if least { 0 } else { v.conf }, "");
            if v.baits > 0 { note.push((DIM, format!("{} {}", t(l, W::baits), v.baits))); }
            if v.stale { note.push((ORANGE, t(l, W::stale).to_string())); }
        } else if self.phase == Phase::Busy && self.known.is_none() && self.quote.is_none() {
            // пока трейд отвечает, прежняя догадка только сбивает: её легко принять за найденную цену
            p.center(Font::Bold, 19.0, W_MAIN / 2.0, y + 18.0, 0xFFF3E7CF, t(l, W::loading)); y += 30.0;
            let s = self.guess.as_ref().map_or(String::new(), |g| { let (n, k) = self.show(g.div); format!("{} ≈ {n} {}", t(l, W::was_guess), if k == 0 { "div" } else { "ex" }) });
            p.center(Font::Ui, 12.0, W_MAIN / 2.0, y + 9.0, DIM, &s); y += 19.0;
        } else if let Some((k, age, people)) = &self.known {
            // такое вы уже искали: настоящая цена вместо догадки, а сколько ей времени - рядом
            y = self.three(p, y, [(W::fast, k.quick), (W::market, k.div), (W::slow, k.hi.max(k.div))], self.least);
            let conf = if *age > 2160 { 0 } else if *age > 720 { k.conf.min(1) } else { k.conf };
            let when = format!("{} {}", self.ago(*age as i64), t(l, W::ago));
            y = self.trust(p, y, conf, &if *people > 0 && *people != crate::app::TABLE { format!("{}, {when}", players(l, *people)) } else { when });
            if k.stale { note.push((ORANGE, t(l, W::stale).to_string())); }
            if self.least { note.push((ORANGE, t(l, W::more_mods).to_string())); }
        } else if let Some(q) = &self.quote {
            y = self.one(p, y, q.div);
            let ch = format!("{}{:.0}%", if q.change >= 0.0 { "+" } else { "" }, q.change);
            let c = if q.change >= 0.0 { GREEN } else { RED };
            let s = format!("{} · {}", t(l, W::by_ninja), t(l, W::days7));
            let w = p.width(Font::Ui, 12.0, &s) + 6.0 + p.width(Font::Bold, 12.0, &ch);
            let x = W_MAIN / 2.0 - w / 2.0;
            let a = p.text(Font::Ui, 12.0, x, y + 9.0, DIM, &s);
            p.text(Font::Bold, 12.0, x + a + 6.0, y + 9.0, c, &ch); y += 18.0;
        } else if let Some(g) = &self.guess {
            // грубой прикидке границы «от и до» только вредят: они в десять раз друг от друга и ни о чём не говорят
            let rough = g.conf == 0 && !g.over;
            y = if rough { self.one(p, y, g.div) } else { self.three(p, y, [(W::at_low, g.lo), (W::about, g.div), (W::at_high, g.hi)], g.over) };
            y = self.trust(p, y, g.conf, t(l, if self.learned { W::learned } else { W::by_model }));
            if g.rare { note.push((ORANGE, t(l, W::rare_mods).to_string())); } else if rough { note.push((ORANGE, t(l, W::rough).to_string())); }
        } else if self.candidates.is_empty() {
            for s in p.wrap(Font::Ui, 12.5, 340.0, t(l, if self.waiting && self.item.rarity == Rarity::Unique { W::no_prices } else if self.craft { W::craft_base } else { W::no_est })) { p.center(Font::Ui, 12.5, W_MAIN / 2.0, y + 9.0, DIM, &s); y += 17.0; }
        }
        // ваша цена против рынка - отдельной плашкой: это то, ради чего смотрят на свою вещь
        if let (Some(m), Some((a, d))) = (self.best(), self.own_price()) {
            let k = d / m.max(1e-6);
            // своей грубой оценке верим меньше: спорим с ценой игрока, только если она вне диапазона
            let (low, high) = match (&self.verdict.or(self.known.map(|k| k.0)), &self.quote, &self.guess) { (None, None, Some(g)) => (g.lo / m, g.hi / m), _ => (0.7, 1.35) };
            let (w, c) = if k > high { (W::too_high, ORANGE) } else if k < low { (W::too_low, GREEN) } else { (W::ok_price, 0xFFE8E4D8) };
            // цена по слишком широкому поиску занижена: судить по ней о вашей нельзя
            let w = if self.weak() { "" } else { t(l, w) };
            let s1 = format!("{} {}", t(l, W::own_price), a);
            let (w1, w2) = (p.width(Font::Ui, 12.5, &s1), p.width(Font::Bold, 12.5, w));
            let full = w1 + if w.is_empty() { 0.0 } else { 8.0 + w2 };
            let x = W_MAIN / 2.0 - full / 2.0;
            p.rect(x - 12.0, y - 2.0, full + 24.0, 21.0, 0xFF211F1A);
            p.text(Font::Ui, 12.5, x, y + 13.0, 0xFFC9C6BC, &s1); p.text(Font::Bold, 12.5, x + w1 + 8.0, y + 13.0, c, w); y += 25.0;
        }
        for (c, s) in note { p.center(Font::Ui, 11.5, W_MAIN / 2.0, y + 9.0, c, &s); y += 17.0; }
        if !self.candidates.is_empty() {
            p.text(Font::Ui, 12.5, 25.0, y + 12.0, DIM, t(l, W::may_be)); y += 20.0;
            for (n, d) in self.candidates.iter().take(8) {
                let s = p.fit(Font::Item, 14.0, 260.0, n);
                p.text(Font::Item, 14.0, 25.0, y + 13.0, rarity_color(Rarity::Unique), &s);
                if *d > 0.0 { let (v, _) = self.show(*d); let w = p.width(Font::Bold, 13.0, &v) + 22.0; p.money(self, *d, Font::Bold, 13.0, 400.0 - w, y + 13.0, TXT); }
                y += 20.0;
            }
        }
        y + 7.0
    }

    /// Есть ли что показать сбоку. Панель видна и до поиска, и после него.
    pub fn has_side(&self) -> bool { self.page == Page::Item && self.est_open && self.guess.as_ref().map_or(false, |g| !g.parts.is_empty()) }
    /// Поля «от/до» при панели справа видны всегда: иначе панель прыгала бы вместе с ними.
    pub fn fly_on(&self) -> bool { self.page == Page::Item && (self.fly || (self.side > 0 && self.has_side())) }
    fn side_x(&self) -> f32 { if self.side < 0 { -W_SIDE - GAP } else { W_MAIN + W_FLY + GAP } }

    /// Боковая панель: сколько добавляет или отнимает каждый мод.
    fn side_panel(&self, p: &mut Pen, bottom: f32) -> f32 {
        let l = self.lang;
        let Some(g) = &self.guess else { return 0.0 };
        let (x, w) = (self.side_x(), W_SIDE);
        p.rect(x, 0.0, w, bottom, 0xF210110E);
        p.rect(x, 0.0, w, 28.0, TITLE);
        p.frame(x, 0.0, w, bottom, EDGE);
        p.center(Font::Bold, 13.0, x + w / 2.0, 18.5, 0xFFF3E7CF, t(l, W::side));
        let (n, k) = self.show(g.div);
        let mut y = 34.0;
        p.center(Font::Ui, 11.5, x + w / 2.0, y + 9.0, DIM, &format!("{} ≈ {} {}", t(l, W::own_est), n, if k == 1 { "ex" } else { "div" }));
        y += 18.0;
        let parts = self.parts();
        for (part, head) in [(0, W::raises), (1, W::lowers), (2, W::neutral)] {
            let v: Vec<&(String, f32)> = parts.iter().filter(|x| part == if x.1 >= 1.08 { 0 } else if x.1 <= 0.93 { 1 } else { 2 }).collect();
            if v.is_empty() { continue; }
            y += 3.0;
            p.text(Font::Ui, 12.0, x + 12.0, y + 11.0, DIM, t(l, head));
            y += 18.0;
            for (s, m) in v {
                let ls = p.wrap(Font::Ui, 12.5, w - 92.0, &s.replace('\n', " "));
                let c = match part { 0 => GREEN, 1 => 0xFFD08060, _ => FAINT };
                if part < 2 {
                    p.right(Font::Bold, 12.5, x + w - 12.0, y + 12.5, c, &format!("×{}", if *m >= 10.0 { format!("{m:.0}") } else { format!("{m:.2}") }));
                    // на сколько дешевле была бы вещь без этого мода
                    let d = g.div - g.div / m;
                    // в той же валюте, что и вся вещь: «+346 ex» рядом с «+1.1 div» читается плохо
                    let n = price(if k == 1 { d.abs() * self.ex } else { d.abs() });
                    if n != "<0.01" { p.right(Font::Ui, 11.0, x + w - 12.0, y + 26.0, DIM, &format!("{}{} {}", if d >= 0.0 { "+" } else { "−" }, n, if k == 1 { "ex" } else { "div" })); }
                }
                let h = (ls.len() as f32 * 16.0).max(if part < 2 { 29.0 } else { 16.0 });
                for (i, s) in ls.iter().enumerate() { p.text(Font::Ui, 12.5, x + 12.0, y + 12.5 + i as f32 * 16.0, if part == 2 { 0xFF8A887E } else { TXT }, s); }
                y += h + 3.0;
                p.rect(x + 12.0, y - 1.0, w - 24.0, 1.0, 0xFF1D1C18);
            }
        }
        let s = t(l, W::apply);
        y += 7.0;
        p.rect(x + 12.0, y, w - 24.0, 27.0, 0xFF1E1C18); p.frame(x + 12.0, y, w - 24.0, 27.0, if self.hover == Act::Apply { 0xFF9A9684 } else { IEDGE });
        p.center(Font::Bold, 12.5, x + w / 2.0, y + 18.0, 0xFFF3E7CF, s);
        p.hit((x + 12.0, y, w - 24.0, 27.0), Act::Apply);
        y + 37.0
    }

    /// Моды и их влияние на цену, самые сильные первыми.
    fn parts(&self) -> Vec<(String, f32)> {
        let Some(g) = &self.guess else { return Vec::new() };
        let mut v: Vec<(String, f32)> = g.parts.iter().map(|(id, m)| (if let Some(n) = id.checked_sub(PART).and_then(|i| NUMBERS.get(i as usize)) { self.rows.list.iter().find(|r| number(r) == Some((*id - PART) as usize)).map_or(n.0.to_string(), |r| format!("{} {}", n.0, r.text)) } else { self.item.mods.iter().filter(|x| x.group == *id).map(|x| x.text.as_str()).collect::<Vec<_>>().join(" / ") }, *m)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        let low = v.iter().position(|x| x.1 < 1.0).unwrap_or(v.len());
        v[low..].reverse();
        v
    }

    /// Цена из пометки «~b/o 10 divine»: текст и сумма в дивайнах.
    pub fn own_price(&self) -> Option<(String, f32)> {
        let mut w = self.item.note.split_whitespace().skip(1);
        let n: f32 = { let s = w.next()?; match s.split_once('/') { Some((a, b)) => a.parse::<f32>().ok()? / b.parse::<f32>().ok()?, None => s.parse().ok()? } };
        let (c, k) = match w.next()? { "divine" => ("div", 1.0), "exalted" => ("ex", self.ex), "chaos" => ("chaos", self.chaos), _ => return None };
        let d = n / k;
        if !d.is_finite() || d <= 0.0 { return None; }
        Some((format!("{} {c}", price(n)), d))
    }

    fn currency(&self, p: &mut Pen, top: f32) -> f32 {
        let q = self.quote.clone().unwrap_or_default();
        let n = self.item.stack.map_or(1, |s| s.0.max(1));
        p.rect(12.0, top, 400.0, 57.0, 0xF2171513); p.frame(12.0, top, 400.0, 57.0, EDGE);
        let unit = |d: f32| if self.item.base == "Divine Orb" { (d * self.ex, 1u8) } else if d >= 0.95 || self.item.base == "Exalted Orb" { if self.item.base == "Exalted Orb" { (d, 0) } else { (d, 0) } } else { (d * self.ex, 1) };
        let (v, k) = unit(q.div * n as f32);
        let (one, _) = if k == 1 { (q.div * self.ex, 1) } else { (q.div, 0) };
        let a = format!("{n}");
        let b = price(v);
        let (wa, wb) = (p.width(Font::Bold, 17.0, &a), p.width(Font::Bold, 17.0, &b));
        let w = wa + 34.0 + wb + 26.0;
        let x = 142.0 - w / 2.0;
        p.text(Font::Bold, 17.0, x, top + 23.0, WHITE, &a);
        let ax = x + wa + 9.0;
        p.path(&[(ax, top + 14.0), (ax + 14.0, top + 14.0), (ax + 10.5, top + 10.8)], 1.3, DIM); p.path(&[(ax + 14.0, top + 19.5), (ax, top + 19.5), (ax + 3.5, top + 22.7)], 1.3, DIM);
        p.text(Font::Bold, 17.0, ax + 24.0, top + 23.0, WHITE, &b);
        if let Some(cv) = &mut p.cv { cv.image(if k == 1 { &p.ic.ex } else { &p.ic.div }, ax + 28.0 + wb, top + 6.0, 22.0, 22.0); }
        p.center(Font::Ui, 12.0, 142.0, top + 45.0, 0xFFA5A298, &format!("{n}  ×  {}", price(one)));
        // график за неделю
        if q.spark.len() > 1 {
            let (lo, hi) = q.spark.iter().fold((f32::MAX, f32::MIN), |a, v| (a.0.min(*v), a.1.max(*v)));
            let r = (hi - lo).max(1e-3);
            let pts: Vec<(f32, f32)> = q.spark.iter().enumerate().map(|(i, v)| (232.0 + 76.0 * i as f32 / (q.spark.len() - 1) as f32, top + 27.0 - 15.0 * (v - lo) / r)).collect();
            p.path(&pts, 1.4, 0xFFA5A298);
        }
        p.text(Font::Bold, 12.5, 316.0, top + 24.0, if q.change >= 0.0 { GREEN } else { RED }, &format!("{}{:.1}%", if q.change >= 0.0 { "+" } else { "" }, q.change));
        p.center(Font::Ui, 12.0, 290.0, top + 45.0, 0xFFA5A298, t(self.lang, W::days7));
        top + 57.0
    }

    fn button(&self, p: &mut Pen, y: f32, s: &str, a: Act) {
        let hot = self.hover == a;
        p.rect(12.0, y, 400.0, 40.0, 0xF2171513);
        p.frame(12.0, y, 400.0, 40.0, if hot { 0xFFB0AC98 } else { 0xFF716E61 }); p.frame(17.0, y + 5.0, 390.0, 30.0, if hot { 0xFF5A574C } else { 0xFF383731 });
        for (x, k) in [(12.0, 1.0), (412.0, 1.0)] { let _ = k; p.poly(&[(x, y + 10.0), (x + 10.0, y + 20.0), (x, y + 30.0), (x - 10.0, y + 20.0)], 0xFF14130F); p.diamond(x, y + 20.0, 9.0, 0xFF716E61, false); p.poly(&[(x, y + 16.0), (x + 4.0, y + 20.0), (x, y + 24.0), (x - 4.0, y + 20.0)], 0xFF8D8A78); }
        p.center(Font::Bold, 14.5, W_MAIN / 2.0, y + 25.0, if hot { WHITE } else { 0xFFF3E7CF }, s);
        p.hit((2.0, y, 420.0, 40.0), a);
    }

    fn results(&self, p: &mut Pen, top: f32, max_h: f32) -> f32 {
        let l = self.lang;
        let mut y = top;
        if self.miss > 0 || self.widened {
            let mut s = match self.miss { 0 => String::new(), 1 => t(l, W::miss1).to_string(), n => format!("{} {n}", t(l, W::miss_n)) };
            if self.widened { if !s.is_empty() { s += ", "; } s += t(l, W::weaker); }
            for s in p.wrap(Font::Ui, 12.0, 392.0, &s) { p.text(Font::Ui, 12.0, 16.0, y + 12.0, 0xFFE0C04A, &s); y += 16.0; }
            y += 4.0;
        }
        if self.phase == Phase::Done { p.text(Font::Ui, 12.5, 14.0, y + 16.0, 0xFFC9C6BC, &format!("{} {}", t(l, W::found), if self.total >= 10000 { "10 000+".into() } else if self.total >= 1000 { format!("{} {:03}", self.total / 1000, self.total % 1000) } else { self.total.to_string() })); }
        let site = t(l, W::on_site);
        let wb = p.width(Font::Bold, 12.5, site);
        let x = if self.verdict_age.is_some() { 196.0 } else { W_MAIN / 2.0 } - wb / 2.0;
        p.text(Font::Bold, 12.5, x, y + 16.0, if self.hover == Act::Site { WHITE } else { 0xFFF3E7CF }, site); p.rect(x, y + 18.5, wb, 1.0, 0xFF8A8474);
        p.hit((x - 4.0, y, wb + 8.0, 24.0), Act::Site);
        // кнопка «обновить» - новый поиск мимо памяти; слева от неё возраст цен, если список из памяти
        let hot = self.hover == Act::Again;
        let c = if hot { WHITE } else { 0xFFF3E7CF };
        let (cx, cy) = (398.0, y + 11.5);
        p.rect(cx - 14.0, cy - 12.0, 28.0, 24.0, if hot { 0xFF2A2822 } else { 0xFF1E1C18 }); p.frame(cx - 14.0, cy - 12.0, 28.0, 24.0, if hot { 0xFF9A9684 } else { IEDGE });
        let arc: Vec<(f32, f32)> = (0..=20).map(|i| { let a = -0.5 + i as f32 / 20.0 * 5.1; (cx + 6.0 * a.cos(), cy + 6.0 * a.sin()) }).collect();
        p.path(&arc, 1.6, c); p.poly(&[(cx + 1.8, cy - 3.9), (cx + 8.1, cy - 2.1), (cx + 7.4, cy - 8.5)], c);
        p.hit((380.0, y - 2.0, 34.0, 28.0), Act::Again);
        if let Some(m) = self.verdict_age { p.right(Font::Ui, 11.5, 378.0, y + 16.0, 0xFFE0C04A, &format!("{} {}", self.ago(m as i64), t(l, W::ago))); }
        y += 30.0;
        if self.loose && self.phase == Phase::Done {
            let s = t(l, W::refine);
            let w = p.width(Font::Bold, 12.0, s) + 22.0;
            let hot = self.hover == Act::Refine;
            p.text(Font::Ui, 12.0, 28.0, y + 12.5, 0xFFE0C04A, t(l, if self.total >= crate::trade::CAP { W::capped } else { W::loose }));
            p.rect(412.0 - w, y - 3.0, w, 23.0, if hot { 0xFF2A2822 } else { 0xFF1E1C18 }); p.frame(412.0 - w, y - 3.0, w, 23.0, if hot { 0xFF9A9684 } else { IEDGE });
            p.center(Font::Bold, 12.0, 412.0 - w / 2.0, y + 12.5, if hot { WHITE } else { 0xFFF3E7CF }, s);
            p.hit((412.0 - w, y - 3.0, w, 23.0), Act::Refine);
            y += 26.0;
        } else if self.total >= crate::trade::CAP && self.phase == Phase::Done { p.center(Font::Ui, 12.0, W_MAIN / 2.0, y + 8.0, 0xFFE0C04A, t(l, W::capped)); y += 18.0; }
        if self.left <= 4 && self.phase == Phase::Done { p.center(Font::Ui, 12.0, W_MAIN / 2.0, y + 6.0, ORANGE, &format!("{} {}", t(l, W::few_left), self.left)); y += 14.0; }
        let cur = [W::any_cur, W::divs, W::exs, W::chs]; let st = [W::s_now, W::s_both, W::s_online, W::s_any]; let ls = [W::l_any, W::l_1h, W::l_3h, W::l_1d, W::l_3d, W::l_1w, W::l_2w];
        for (i, s) in [cur[self.opts.currency as usize], st[self.opts.status as usize], ls[self.opts.listed as usize]].into_iter().enumerate() { p.drop((12.0 + 136.0 * i as f32, y, 128.0, 32.0), t(l, s), Act::Drop(i as u8), self.hover == Act::Drop(i as u8) || self.menu == Some(i as u8)); }
        y += 40.0;
        p.rect(12.0, y, 400.0, 31.0, 0xFF31302A);
        let hd = [(W::c_price, 110.0, true), (W::c_ilvl, 145.0, true), (W::c_q, 187.0, true), (W::c_acc, 200.0, false), (W::c_listed, 341.0, true), (W::c_buy, 404.0, true)];
        for (w, x, r) in hd { if r { p.right(Font::Bold, 12.5, x, y + 20.0, 0xFFD5D2C6, t(l, w)); } else { p.text(Font::Bold, 12.5, x, y + 20.0, 0xFFD5D2C6, t(l, w)); } }
        y += 31.0;
        let vis = ((max_h - y) / 32.0).floor().clamp(3.0, 12.0);
        let n = self.lots.len() as f32;
        let h = vis.min(n.max(2.0)) * 32.0;
        p.rect(12.0, y, 400.0, h, 0xF20E0E0C);
        if self.lots.is_empty() {
            let m = match &self.phase { Phase::Busy => t(l, W::loading).to_string(), Phase::Wait(s) => format!("{} {}:{:02}", t(l, if self.ban { W::wait } else if self.crowd { W::pause_other } else { W::pause }), s / 60, s % 60), Phase::Fail(s) => s.clone(), _ => t(l, W::none).to_string() };
            p.center(Font::Ui, 13.5, W_MAIN / 2.0, y + 28.0, TXT, &m);
            if self.phase == Phase::Done {
                if self.can_drop {
                    let s = t(l, if self.rows.stolen().is_some() { W::any_stolen } else if self.miss == 0 { W::drop_first } else { W::drop_next });
                    let w = p.width(Font::Bold, 12.5, s) + 24.0;
                    let bx = W_MAIN / 2.0 - w / 2.0;
                    p.rect(bx, y + 35.0, w, 24.0, 0xFF1E1C18); p.frame(bx, y + 35.0, w, 24.0, if self.hover == Act::DropNext { 0xFF9A9684 } else { IEDGE });
                    p.center(Font::Bold, 12.5, W_MAIN / 2.0, y + 51.5, 0xFFF3E7CF, s);
                    p.hit((bx, y + 35.0, w, 24.0), Act::DropNext);
                } else { p.center(Font::Ui, 12.0, W_MAIN / 2.0, y + 47.0, DIM, t(l, W::none_hint)); }
            }
        } else {
            let off = self.scroll.clamp(0.0, (n * 32.0 - h).max(0.0));
            if let Some(v) = &mut p.cv { v.clip(Some((12.0, y, 400.0, h))); }
            for (i, o) in self.lots.iter().enumerate() {
                let ry = y + i as f32 * 32.0 - off;
                if ry < y - 32.0 || ry > y + h { continue; }
                let hot = self.hover == Act::Lot(i);
                let buy = self.hover == Act::Buy(i);
                if hot || buy { p.rect(12.0, ry, 392.0, 32.0, 0xFF1D1C17); }
                p.rect(12.0, ry + 31.0, 392.0, 1.0, 0xFF191916);
                p.rect(13.0, ry + 5.0, 22.0, 22.0, 0xFF12120F); p.frame(13.0, ry + 5.0, 22.0, 22.0, if hot { 0xFF9A9684 } else { IEDGE }); p.eye(24.0, ry + 16.0, if hot { WHITE } else { 0xFF84847A }, false);
                let bait = self.verdict.map_or(false, |v| (i as u32) < v.baits);
                let c = if bait { 0xFF8A6A5A } else { WHITE };
                let k = match o.currency.as_str() { "divine" => 0, "exalted" => 1, "chaos" => 2, _ => 9 };
                let am = price(o.amount);
                if k < 9 { p.right(Font::Bold, 13.0, 86.0, ry + 20.5, c, &format!("{am} ×")); if let Some(cv) = &mut p.cv { cv.image(match k { 0 => &p.ic.div, 1 => &p.ic.ex, _ => &p.ic.chaos }, 91.0, ry + 7.0, 18.0, 18.0); } }
                else { let s = p.fit(Font::Bold, 12.0, 72.0, &format!("{am} {}", o.currency)); p.right(Font::Bold, 12.0, 110.0, ry + 20.5, c, &s); }
                p.right(Font::Ui, 13.0, 145.0, ry + 20.5, 0xFFA5A298, &if o.gem_level > 0 { o.gem_level } else { o.ilvl }.to_string());
                p.right(Font::Ui, 13.0, 187.0, ry + 20.5, 0xFFA5A298, &format!("{}%", o.quality));
                let ac = p.fit(Font::Ui, 13.0, 88.0, o.account.split('#').next().unwrap_or(""));
                p.text(Font::Ui, 13.0, 200.0, ry + 20.5, TXT, &ac);
                p.right(Font::Ui, 12.5, 341.0, ry + 20.5, DIM, &self.ago(o.age_min));
                // домик - к покупке на сайте; облачко - сообщение продавцу, если сделка лично
                let (bx, by) = (354.0, ry + 4.5);
                let say = self.opts.status == 2 && !o.whisper.is_empty();
                let bc = if buy { 0xFFFFF0CC } else if o.visited { 0xFF6E6A5C } else { 0xFFD9B977 };
                p.rect(bx, by, 48.0, 23.0, if buy { 0xFF3A3424 } else { 0xFF1E1B14 }); p.frame(bx, by, 48.0, 23.0, if buy { 0xFFC8B27A } else if o.visited { 0xFF3E3B32 } else { 0xFF7A6A44 });
                let (hx, hy) = (bx + 24.0, by + 11.5);
                if say { p.path(&[(hx - 7.0, hy - 5.5), (hx + 7.0, hy - 5.5), (hx + 7.0, hy + 3.0), (hx - 1.5, hy + 3.0), (hx - 4.5, hy + 6.5), (hx - 4.5, hy + 3.0), (hx - 7.0, hy + 3.0), (hx - 7.0, hy - 5.5)], 1.4, bc); }
                else { p.path(&[(hx - 8.5, hy + 0.5), (hx, hy - 7.0), (hx + 8.5, hy + 0.5)], 1.7, bc); p.poly(&[(hx - 5.8, hy - 0.2), (hx, hy - 5.2), (hx + 5.8, hy - 0.2), (hx + 5.8, hy + 7.0), (hx + 1.9, hy + 7.0), (hx + 1.9, hy + 2.4), (hx - 1.9, hy + 2.4), (hx - 1.9, hy + 7.0), (hx - 5.8, hy + 7.0)], bc); }
                let (a, b) = (ry.max(y), (ry + 32.0).min(y + h));
                if b > a { p.hit((12.0, a, 392.0, b - a), Act::Lot(i)); p.hit((350.0, a, 54.0, b - a), Act::Buy(i)); }
            }
            if let Some(v) = &mut p.cv { v.clip(None); }
            if n * 32.0 > h { let k = h / (n * 32.0); p.rect(406.0, y, 4.0, h, 0xFF1A1914); p.rect(406.0, y + off * k, 4.0, h * k, 0xFF716E61); }
        }
        p.hits.insert(0, ((12.0, y, 400.0, h), Act::Lots));
        y + h + 8.0
    }

    /// Карточка чужого лота справа от окна.
    /// Подсказка лота: та же карточка, что и в основном окне, только без выбора модов.
    fn preview(&self, p: &mut Pen, i: usize, y0: f32) -> f32 {
        let (o, l) = (&self.lots[i], self.lang);
        let (x, w) = (W_MAIN + 6.0, W_PREVIEW - 6.0);
        let cx = x + w / 2.0;
        let rarity = match o.rarity { 1 => Rarity::Magic, 2 => Rarity::Rare, 3 => Rarity::Unique, _ => Rarity::Normal };
        // раздел, подпись свойства, строка, цвет, тир, пометка
        let mut rows: Vec<(u8, String, String, Rgba, String, Option<W>)> = Vec::new();
        if o.ilvl > 0 { rows.push((0, "Item Level: ".into(), o.ilvl.to_string(), WHITE, String::new(), None)); }
        // приставки раньше суффиксов, как в самой игре
        let mut lines: Vec<&(u8, String, String)> = o.lines.iter().collect();
        let section = |k: u8| match k { 0 => 1, 2 | 7 => 2, 6 => 3, _ => 4u8 };
        lines.sort_by_key(|(k, _, tier)| (section(*k), if section(*k) == 4 { match tier.as_bytes().first() { Some(b'P') => 0, Some(b'S') => 1, _ => 2 } } else { 0 }));
        for (k, s, tier) in lines {
            if *k == 0 {
                if let Some((a, b)) = s.split_once(": ") { rows.push((1, format!("{a}: "), b.into(), if blue(a) { MOD } else { WHITE }, String::new(), None)); }
                continue;
            }
            let (c, tag) = match k { 2 => (ENCHANT, Some(W::ench)), 7 => (RUNE, None), 3 => (FRACTURED, Some(W::frac)), 5 => (CRAFTED, None), _ => (MOD, None) };
            for (n, q) in p.wrap(Font::Item, 15.0, w - 84.0, s).into_iter().enumerate() { rows.push((section(*k), String::new(), q, c, if n == 0 { tier.clone() } else { String::new() }, tag.filter(|_| n == 0))); }
        }
        if o.corrupted { rows.push((5, String::new(), "Corrupted".into(), 0xFFD0605A, String::new(), None)); }
        let two = !o.name.is_empty();
        let breaks = rows.windows(2).filter(|r| r[0].0 != r[1].0).count() as f32;
        let h = if two { 55.0 } else { 38.0 } + 7.0 + rows.len() as f32 * 20.0 + breaks * 11.0 + 9.0;
        let y0 = y0.min((self.max_h - h).max(28.0));
        p.rect(x, y0, w, h, BG); p.rect(x, y0, w, h, BODY); p.frame(x, y0, w, h, EDGE);
        let abyss = o.lines.iter().any(|r| r.0 == 4);
        let mut y = if two { self.crest(p, (x, y0, w), rarity, abyss, &[(&o.name, None), (&o.base, None)]) } else { self.crest(p, (x, y0, w), rarity, abyss, &[(&o.base, None)]) } + 7.0;
        let mut last = None;
        for (n, (sec, label, s, c, tier, tag)) in rows.iter().enumerate() {
            if last.map_or(false, |k| k != *sec) {
                y += 4.5; p.sep(cx, y); y += 6.5;
                if rows[n..].iter().take_while(|r| r.0 == *sec).any(|r| !r.4.is_empty()) { p.text(Font::Item, 10.0, x + 5.0, y - 1.0, 0xFF77766C, "Tiering"); }
            }
            last = Some(*sec);
            if label.is_empty() { p.center(Font::Item, 15.0, cx, y + 15.0, *c, s); } else {
                let a = p.width(Font::Item, 15.0, label);
                let s = &p.fit(Font::Bold, 14.0, w - 24.0 - a, s);
                let b = p.width(Font::Bold, 14.0, s);
                p.text(Font::Item, 15.0, cx - (a + b) / 2.0, y + 15.0, LBL, label); p.text(Font::Bold, 14.0, cx - (a + b) / 2.0 + a, y + 14.6, *c, s);
            }
            let gen = match tier.as_bytes().first() { Some(b'P') => Gen::Prefix, Some(b'S') => Gen::Suffix, _ => Gen::None };
            if !tier.is_empty() { p.text(Font::Item, 14.0, x + 7.0, y + 15.0, tier_color(gen, rarity == Rarity::Unique), tier); }
            if let Some(k) = tag { p.text(Font::Ui, 10.5, if tier.is_empty() { x + 7.0 } else { x + 26.0 }, y + 14.0, *c, t(l, *k)); }
            y += 20.0;
        }
        y0 + h
    }

    fn menu_items(&self) -> Vec<(String, bool)> {
        let l = self.lang;
        match self.menu {
            Some(0) => [W::any_cur, W::divs, W::exs, W::chs].iter().enumerate().map(|(i, w)| (t(l, *w).to_string(), i == self.opts.currency as usize)).collect(),
            Some(1) => [W::s_now, W::s_both, W::s_online, W::s_any].iter().enumerate().map(|(i, w)| (t(l, *w).to_string(), i == self.opts.status as usize)).collect(),
            Some(2) => [W::l_any, W::l_1h, W::l_3h, W::l_1d, W::l_3d, W::l_1w, W::l_2w].iter().enumerate().map(|(i, w)| (t(l, *w).to_string(), i == self.opts.listed as usize)).collect(),
            Some(3) => self.leagues.iter().map(|n| (n.clone(), *n == self.league)).collect(),
            _ => Vec::new(),
        }
    }

    fn settings_page(&self, p: &mut Pen, top: f32) -> f32 {
        let (l, s) = (self.lang, &self.settings);
        let b = |v: bool| t(l, if v { W::yes } else { W::no }).to_string();
        // первое число - номер настройки для клика: порядок строк можно менять свободно
        let rows = [
            (0u8, W::s_key, if s.waiting_key { t(l, W::s_press).to_string() } else { s.key.clone() }), (1, W::s_mini, s.mini.clone()), (2, W::s_league, self.league.clone()), (3, W::s_auto, b(s.auto)), (4, W::s_scale, format!("{}%", (s.scale * 100.0).round())),
            (5, W::s_lang, if l == Lang::Ru { "Русский".into() } else { "English".into() }), (6, W::s_clip, b(s.restore)), (7, W::s_start, b(s.autostart)), (8, W::s_focus, b(s.focus)), (10, W::s_update, b(s.update)), (13, W::s_share, b(s.share == Some(true))), (9, W::s_reset, String::new()),
        ];
        let on = crate::update::ON;
        let rows: Vec<_> = rows.into_iter().filter(|r| (on || r.0 != 10) && (s.share.is_some() || r.0 != 13)).collect();
        let h = 40.0 + rows.len() as f32 * 34.0 + 66.0;
        p.rect(12.0, top, 400.0, h, BODY); p.frame(12.0, top, 400.0, h, EDGE);
        p.center(Font::Item, 18.0, W_MAIN / 2.0, top + 25.0, 0xFFF3E7CF, t(l, W::settings));
        let mut y = top + 38.0;
        for (i, w, v) in rows.iter() {
            let i = *i;
            let hot = self.hover == Act::Set(i);
            if hot { p.rect(13.0, y, 398.0, 33.0, 0xFF1D1C17); }
            p.text(Font::Ui, 13.5, 28.0, y + 21.5, TXT, t(l, *w));
            let v = p.fit(Font::Bold, 13.0, 200.0, v);
            p.right(Font::Bold, 13.0, 396.0, y + 21.5, if i == 0 && s.waiting_key { ORANGE } else { 0xFFF3E7CF }, &v);
            p.rect(24.0, y + 33.0, 376.0, 1.0, 0xFF1C1B18);
            p.hit((13.0, y, 398.0, 33.0), Act::Set(i));
            y += 34.0;
        }
        self.back(p, y + 8.0);
        // какая версия стоит, проверить новую и страница программы
        let (a, c) = (format!("{} {}", t(l, W::version), crate::update::VERSION), t(l, W::check_now));
        let d = t(l, W::page);
        let w = p.width(Font::Ui, 12.0, &a) + if on { p.width(Font::Ui, 12.0, c) + p.width(Font::Ui, 12.0, d) + 40.0 } else { 0.0 };
        let mut x = W_MAIN / 2.0 - w / 2.0;
        x += p.text(Font::Ui, 12.0, x, y + 53.0, FAINT, &a) + 20.0;
        for (s, a) in if on { vec![(c, Act::Set(11)), (d, Act::Set(12))] } else { vec![] } {
            let k = if self.hover == a { WHITE } else { 0xFFB9A982 };
            let w = p.text(Font::Ui, 12.0, x, y + 53.0, k, s);
            p.rect(x, y + 55.5, w, 1.0, k); p.hit((x - 4.0, y + 40.0, w + 8.0, 20.0), a);
            x += w + 20.0;
        }
        top + h
    }
    fn back(&self, p: &mut Pen, y: f32) {
        let s = t(self.lang, W::back);
        let w = p.width(Font::Bold, 13.0, s) + 40.0;
        let x = W_MAIN / 2.0 - w / 2.0;
        p.rect(x, y, w, 27.0, INPUT); p.frame(x, y, w, 27.0, if self.hover == Act::Back { 0xFF9A9684 } else { IEDGE });
        p.center(Font::Bold, 13.0, W_MAIN / 2.0, y + 18.0, 0xFFF3E7CF, s);
        p.hit((x, y, w, 27.0), Act::Back);
    }

    fn history_page(&self, p: &mut Pen, top: f32) -> f32 {
        let l = self.lang;
        let n = self.history.len();
        let vis = n.min(16);
        let h = 74.0 + (vis.max(2) as f32) * 27.0 + 44.0;
        p.rect(12.0, top, 400.0, h, BODY); p.frame(12.0, top, 400.0, h, EDGE);
        p.center(Font::Item, 18.0, W_MAIN / 2.0, top + 25.0, 0xFFF3E7CF, &format!("{}: {}", t(l, W::history), n));
        let mut y = top + 38.0;
        if n == 0 {
            for s in p.wrap(Font::Ui, 13.0, 330.0, &format!("{} {}", t(l, W::hist_empty), self.settings.key)) { p.center(Font::Ui, 13.0, W_MAIN / 2.0, y + 18.0, DIM, &s); y += 19.0; }
        } else {
            let sum: f32 = self.history.iter().map(|r| r.div).sum();
            let s = format!("{}: ", t(l, W::hist_sum));
            let (v, _) = self.show(sum);
            let w = p.width(Font::Ui, 13.0, &s) + p.width(Font::Bold, 14.0, &v) + 23.0;
            let a = p.text(Font::Ui, 13.0, W_MAIN / 2.0 - w / 2.0, y + 14.0, TXT, &s);
            if sum > 0.0 { p.money(self, sum, Font::Bold, 14.0, W_MAIN / 2.0 - w / 2.0 + a, y + 14.0, WHITE); } else { p.text(Font::Bold, 14.0, W_MAIN / 2.0 - w / 2.0 + a, y + 14.0, DIM, "?"); }
            y += 26.0;
            let off = (self.hist_scroll.max(0.0) as usize).min(n - vis);
            for (i, r) in self.history.iter().enumerate().skip(off).take(vis) {
                if self.hover == Act::Hist(i) { p.rect(13.0, y, 398.0, 26.0, 0xFF1D1C17); }
                let nm = p.fit(Font::Item, 14.0, 235.0, &r.name);
                p.text(Font::Item, 14.0, 26.0, y + 17.5, rarity_color(r.rarity), &nm);
                p.right(Font::Ui, 11.5, 318.0, y + 17.0, FAINT, &self.ago(r.age_min as i64));
                if r.div > 0.0 { let (v, _) = self.show(r.div); let w = p.width(Font::Bold, 13.0, &v) + 22.0; p.money(self, r.div, Font::Bold, 13.0, 398.0 - w, y + 17.5, if r.traded { WHITE } else { 0xFFA5A298 }); }
                p.hit((13.0, y, 398.0, 26.0), Act::Hist(i));
                y += 27.0;
            }
        }
        let y = top + h - 36.0;
        self.back(p, y);
        if n > 0 { let s = t(l, W::clear); let w = p.width(Font::Ui, 12.5, s); p.text(Font::Ui, 12.5, 396.0 - w, y + 18.0, if self.hover == Act::HistClear { WHITE } else { DIM }, s); p.hit((390.0 - w, y, w + 12.0, 27.0), Act::HistClear); }
        top + h
    }

    /// Полоса внизу окна: короткая новость и кнопки к ней.
    fn strip(&self, p: &mut Pen, y: f32) -> f32 {
        let l = self.lang;
        let (s, first, second) = match &self.strip {
            Strip::None => return y,
            Strip::News => (format!("{} {}. {}", t(l, W::updated), crate::update::VERSION, crate::update::NEWS[l as usize & 1]), W::got_it, None),
            Strip::Ask => (t(l, W::ask_share).to_string(), W::ask_yes, Some(W::ask_no)),
            Strip::Manual(v) => (format!("{} {v}. {}", t(l, W::new_version), t(l, W::cant_update)), W::download, Some(W::later)),
        };
        let bw: Vec<(W, bool, f32)> = [(Some(first), true), (second, false)].into_iter().filter_map(|(w, a)| w.map(|w| (w, a, 0.0))).map(|(w, a, _)| (w, a, p.width(Font::Bold, 12.0, t(l, w)) + 22.0)).collect();
        let bws: f32 = bw.iter().map(|b| b.2 + 6.0).sum();
        let ls = p.wrap(Font::Ui, 12.0, 400.0 - 24.0 - bws - 8.0, &s);
        let h = (ls.len() as f32 * 16.0 + 14.0).max(36.0);
        p.rect(12.0, y, 400.0, h, 0xFF1B1710); p.frame(12.0, y, 400.0, h, 0xFF5C4C2C);
        let ty = y + (h - ls.len() as f32 * 16.0) / 2.0;
        for (i, s) in ls.iter().enumerate() { p.text(Font::Ui, 12.0, 24.0, ty + 12.0 + i as f32 * 16.0, 0xFFD9CDB5, s); }
        let mut x = 412.0 - 8.0;
        for (w, a, bw) in bw.iter().rev() {
            x -= bw;
            let hot = self.hover == Act::Strip(*a);
            p.rect(x, y + h / 2.0 - 11.5, *bw, 23.0, if hot { 0xFF3A3020 } else { 0xFF2A2318 }); p.frame(x, y + h / 2.0 - 11.5, *bw, 23.0, if hot { 0xFFC9A65C } else { 0xFF7A6438 });
            p.center(Font::Bold, 12.0, x + bw / 2.0, y + h / 2.0 + 4.2, 0xFFF3E7CF, t(l, *w));
            p.hit((x, y + h / 2.0 - 11.5, *bw, 23.0), Act::Strip(*a));
            x -= 6.0;
        }
        y + h + 8.0
    }

    fn pass(&self, p: &mut Pen, total_h: f32) -> f32 {
        p.rect(0.0, 28.0, W_MAIN, total_h - 28.0, BG);
        self.title(p);
        let y = match &self.page {
            Page::Settings => self.settings_page(p, 40.0) + 12.0,
            Page::History => self.history_page(p, 40.0) + 12.0,
            Page::Message(m) => { let ls = p.wrap(Font::Ui, 14.0, 360.0, m); let mut y = 46.0; for s in ls { p.center(Font::Ui, 14.0, W_MAIN / 2.0, y + 14.0, TXT, &s); y += 21.0; } y + 10.0 }
            Page::Item => {
                let money = self.item.rarity == Rarity::Currency || (self.rows.list.is_empty() && self.quote.is_some());
                let mut y;
                if money {
                    let bh = if self.item.stack.is_some() { 64.0 } else { 44.0 };
                    p.rect(12.0, 40.0, 400.0, bh, BODY); p.frame(12.0, 40.0, 400.0, bh, EDGE);
                    y = self.plate(p, 40.0);
                    if let Some((n, _)) = self.item.stack { let s = format!("{n}"); let a = p.width(Font::Item, 15.0, "Stock: "); let b = p.width(Font::Bold, 14.0, &s); let x = W_MAIN / 2.0 - (a + b) / 2.0; p.text(Font::Item, 15.0, x, y + 20.5, LBL, "Stock: "); p.text(Font::Bold, 14.0, x + a, y + 20.0, WHITE, &s); }
                    y += bh - 25.0;
                    if self.quote.is_some() { y = self.currency(p, y); } else { p.center(Font::Ui, 13.0, W_MAIN / 2.0, y + 12.0, DIM, t(self.lang, if self.waiting { W::no_prices } else { W::no_quote })); y += 22.0; }
                    self.strip(p, y + 10.0)
                } else {
                    y = self.item(p, 40.0) + 8.0;
                    let fly_end = y - 8.0;
                    y = self.estimate(p, y) + 8.0;
                    if self.phase == Phase::Idle {
                        if let Some(e) = self.expect {
                            let w = if e < 0.3 { W::n_none } else if e < 1.2 { W::n_few } else if e < 2.3 { W::n_tens } else if e < 3.3 { W::n_hundreds } else { W::n_many };
                            p.center(Font::Ui, 12.0, W_MAIN / 2.0, y + 8.0, if e < 0.3 { ORANGE } else { DIM }, t(self.lang, w)); y += 18.0;
                        }
                        self.button(p, y, t(self.lang, W::search), Act::Search); y += 50.0;
                    }
                    else { y = self.results(p, y, self.max_h); }
                    if self.fly_on() { self.flyout(p, fly_end); }
                    if self.has_side() { self.side_panel(p, self.side_height); }
                    self.strip(p, y)
                }
            }
        };
        if let Act::Lot(i) = self.hover { if i < self.lots.len() { let hy = p.hits.iter().find(|h| h.1 == Act::Lot(i)).map_or(40.0, |h| h.0 .1); self.preview(p, i, hy - 60.0); } }
        // подсказки к кнопкам без надписи
        let tip = match self.hover {
            Act::Buy(i) => Some(if self.opts.status == 2 && self.lots.get(i).map_or(false, |o| !o.whisper.is_empty()) { W::say_tip } else { W::buy_tip }),
            Act::Again => Some(W::again_tip),
            Act::Refine => Some(W::refine_tip),
            Act::EstOpen => Some(W::side_tip),
            _ => None,
        };
        if let Some(w) = tip {
            if let Some((r, _)) = p.hits.iter().find(|h| h.1 == self.hover).copied() {
                let ls = p.wrap(Font::Ui, 12.0, 236.0, t(self.lang, w));
                let h = ls.len() as f32 * 16.0 + 10.0;
                let (x, y) = (W_MAIN - 262.0, r.1 - h - 3.0);
                p.rect(x, y, 254.0, h, 0xFF1A1814); p.frame(x, y, 254.0, h, 0xFF716E61);
                for (k, s) in ls.iter().enumerate() { p.text(Font::Ui, 12.0, x + 9.0, y + 16.5 + k as f32 * 16.0, TXT, s); }
            }
        }
        // выпадающий список поверх всего
        if let Some(m) = self.menu {
            let it = self.menu_items();
            let a = if m == 3 { Act::League } else { Act::Drop(m) };
            if let Some((r, _)) = p.hits.iter().rev().find(|h| h.1 == a).copied() {
                let w = it.iter().map(|s| p.width(Font::Ui, 13.0, &s.0) + 28.0).fold(r.2, f32::max).min(300.0);
                let h = it.len() as f32 * 26.0 + 6.0;
                let y = if r.1 + r.3 + h > self.max_h && r.1 - h > 0.0 { r.1 - h - 2.0 } else { r.1 + r.3 + 2.0 };
                let x = r.0.min(W_MAIN - w - 4.0);
                p.rect(x, y, w, h, 0xFF1A1814); p.frame(x, y, w, h, 0xFF716E61);
                for (i, (s, on)) in it.iter().enumerate() {
                    let q = (x + 1.0, y + 3.0 + i as f32 * 26.0, w - 2.0, 26.0);
                    if self.hover == Act::Pick(m, i as u8) { p.rect(q.0, q.1, q.2, q.3, 0xFF34322A); }
                    let s = p.fit(Font::Ui, 13.0, w - 24.0, s);
                    p.text(Font::Ui, 13.0, q.0 + 10.0, q.1 + 17.5, if *on { 0xFFF3D9A0 } else { TXT }, &s);
                    p.hit(q, Act::Pick(m, i as u8));
                }
            }
        }
        y
    }

    /// Рисует окно целиком. Возвращает холст, места для клика (координаты без масштаба, ноль - левый край главного окна)
    /// и масштаб: если окно не помещается на экран по высоте, оно чуть уменьшается целиком, а не обрезается снизу.
    pub fn render(&mut self, fs: &mut Fonts, ic: &Icons, scale: f32, max_h: f32) -> (Canvas, Vec<(Rect, Act)>, f32) {
        let (mut scale, mut max_h) = (scale, max_h);
        let mut p = Pen { cv: None, fs, ic, hits: Vec::new() };
        let mut h = 0.0;
        for pass in 0..3 {
            self.max_h = max_h;
            // проход без холста: узнаём высоты рамок
            if self.page == Page::Item {
                self.item_height = self.item(&mut p, 40.0);
                self.est_height = self.estimate(&mut p, 0.0);
                self.side_height = if self.has_side() { self.side_panel(&mut p, 0.0) } else { 0.0 };
            }
            p.hits.clear();
            h = self.pass(&mut p, 0.0);
            let need = h.max(self.side_height);
            if need <= max_h || pass == 2 { break; }
            let k = (max_h / need).max(0.72);
            scale *= k; max_h /= k;
        }
        let mut bottom = h.max(self.side_height);
        for (r, a) in &p.hits { if matches!(a, Act::Pick(..)) { bottom = bottom.max(r.1 + r.3 + 6.0); } }
        let side = self.has_side();
        let left = if side && self.side < 0 { W_SIDE + GAP } else { 0.0 };
        let mut right = W_MAIN;
        self.panels = vec![(0.0, 0.0, W_MAIN, h)];
        if self.page == Page::Item {
            if self.fly_on() { right += W_FLY; self.panels.push((W_MAIN, 40.0, W_FLY, self.item_height - 40.0)); }
            if side { if self.side > 0 { right = W_MAIN + W_FLY + GAP + W_SIDE; } self.panels.push((self.side_x(), 0.0, W_SIDE, self.side_height)); }
            if let Act::Lot(i) = self.hover { if i < self.lots.len() { right = right.max(W_MAIN + W_PREVIEW); p.hits.clear(); let b = self.preview(&mut p, i, 0.0); bottom = bottom.max(b.max(self.preview(&mut p, i, max_h))); } }
        }
        let fs = p.fs;
        let mut cv = Canvas::new(((left + right) * scale).ceil() as i32, (bottom.min(max_h + 30.0) * scale).ceil() as i32, scale);
        cv.ox = left;
        let mut p = Pen { cv: Some(&mut cv), fs, ic, hits: Vec::new() };
        self.pass(&mut p, h);
        let hits = p.hits.into_iter().filter(|h| h.0 .0 > -500.0).collect();
        (cv, hits, scale)
    }

    /// Короткая подсказка у курсора.
    pub fn note(text: &str, fs: &mut Fonts, ic: &Icons, scale: f32) -> Canvas {
        let mut p = Pen { cv: None, fs, ic, hits: Vec::new() };
        let ls = p.wrap(Font::Ui, 13.0, 260.0, text);
        let w = ls.iter().map(|s| p.width(Font::Ui, 13.0, s)).fold(0.0, f32::max) + 24.0;
        let h = ls.len() as f32 * 18.0 + 14.0;
        let fs = p.fs;
        let mut cv = Canvas::new((w * scale).ceil() as i32, (h * scale).ceil() as i32, scale);
        let mut p = Pen { cv: Some(&mut cv), fs, ic, hits: Vec::new() };
        p.rect(0.0, 0.0, w, h, 0xF010110E); p.frame(0.0, 0.0, w, h, 0xFF716E61);
        for (i, s) in ls.iter().enumerate() { p.text(Font::Ui, 13.0, 12.0, 20.0 + i as f32 * 18.0, TXT, s); }
        cv
    }

    /// Маленький ценник у курсора.
    pub fn tag(&self, fs: &mut Fonts, ic: &Icons, scale: f32) -> Canvas {
        let conf = self.verdict.or(self.known.map(|k| k.0)).map(|v| v.conf).or(self.quote.as_ref().map(|_| 2)).or(self.guess.as_ref().map(|g| g.conf)).unwrap_or(0);
        let mut p = Pen { cv: None, fs, ic, hits: Vec::new() };
        let n = self.item.stack.map_or(1, |s| s.0.max(1)) as f32;
        let name = p.fit(Font::Item, 13.0, 190.0, if self.item.name.is_empty() { &self.item.base } else { &self.item.name });
        let v = self.best().map(|v| v * n);
        let (s, _) = v.map_or((String::from("?"), 0), |v| self.show(v));
        let wv = p.width(Font::Bold, 17.0, &s) + if v.is_some() { 27.0 } else { 0.0 } + 34.0;
        let w = wv.max(p.width(Font::Item, 13.0, &name)) + 22.0;
        let fs = p.fs;
        let mut cv = Canvas::new((w * scale).ceil() as i32, (46.0 * scale).ceil() as i32, scale);
        let mut p = Pen { cv: Some(&mut cv), fs, ic, hits: Vec::new() };
        p.rect(0.0, 0.0, w, 46.0, 0xF010110E); p.frame(0.0, 0.0, w, 46.0, 0xFF716E61);
        p.text(Font::Item, 13.0, 11.0, 16.0, rarity_color(self.item.rarity), &name);
        match v { Some(v) => { p.money(self, v, Font::Bold, 17.0, 11.0, 37.0, WHITE); } None => { p.text(Font::Bold, 17.0, 11.0, 37.0, DIM, "?"); } }
        if v.is_some() { for i in 0..3u8 { let c = if i <= conf { match conf { 2 => GREEN, 1 => 0xFFE0C04A, _ => ORANGE } } else { 0xFF3A3934 }; if let Some(cv) = &mut p.cv { cv.circle(w - 32.0 + i as f32 * 9.0, 32.0, 2.8, c); } } }
        cv
    }
}
