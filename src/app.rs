//! Логика программы без привязки к Windows: предмет, клики, ответы сети, очередь запросов.
use crate::canvas::{Canvas, Fonts};
use crate::data::Db;
use crate::estimate::{asked, facts, group_of, Learned, Look, Model, Rec, number, PART, WAY};
use crate::item::{Fail, Item, Rarity};
use crate::lang::{t, Lang, W};
use crate::memory::{self, hash, Memory, Note, Sign, Taste};
use crate::ninja::{self, Ninja};
use crate::rows::{self, Known, Rows, Q};
use crate::share::{self, Choice, Common};
use crate::trade::{self, Limiter, Lot, Opts};
use crate::ui::{Act, Edit, HistRow, Icons, Page, Phase, Rect, Settings, Strip, View};

/// Что программа просит сделать оболочку.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Http { id: u32, url: String, body: Option<String> },
    Redraw, Hide, Open(String), /// Положить текст в буфер обмена
    Copy(String), /// Что сохранить: 1 - настройки, 2 - проверки, 4 - цены poe.ninja, 8 - новые моды, 16 - привычки выбора
    Save(u8), /// Дописать в свою базу: сжатый ответ трейда с лотами и проверенная вещь с найденной ценой (может быть пустой)
    Keep(Vec<u8>, String), /// Игрок сбросил накопленное: забыть и проверки
    Forget, /// Строка в журнал ответов трейда
    Log(String), Keys(bool), CaptureKey, Autostart(bool), Tag, /// Узнать, нет ли новой версии; true - попросил игрок, ответ нужно показать
    Update(bool), /// Игрок согласился делиться: собрать накопленное раньше и отдать в `backfill`
    Backfill,
}

/// Вопрос к трейду. Лига входит в него: ответ прежней лиги к новой не относится.
#[derive(Debug, Clone, PartialEq)]
struct Ask { league: String, body: String }
#[derive(Debug, Clone, PartialEq)]
enum Job { /// `again` - это повтор после отказа трейда: второго повтора не будет
    Search { gen: u32, ask: Ask, again: bool }, /// Страница лотов ответа номер `ver`
    Fetch { gen: u32, ver: u32, qid: String, ids: Vec<String>, again: bool }, Ninja(usize, u32), Leagues, Stats, /// Общая база: за сколько такое нашли другие; свои проверки; «забудьте меня»
    Price(Sign), Share(String, u8), Forget(String) }
impl Job { fn trade(&self) -> bool { matches!(self, Job::Search { .. } | Job::Fetch { .. }) } }

pub struct Config { pub league: String, pub auto: bool, pub lang: Lang, pub scale: f32, pub restore: bool, pub autostart: bool, pub focus: bool, /// Боковая панель «что влияет на цену»
    pub side: bool, /// Самому искать без одного мода, если ничего не нашлось. Выключено: каждая попытка - лишний запрос к трейду
    pub relax: bool,
    /// Дни, когда последний раз спрашивали у трейда список лиг и список модов
    pub day: (u32, u32),
    /// До какого времени трейд просил не беспокоить: помним и после перезапуска
    pub wait_until: u64, /// Ставить новые версии самой; версия, которая не запустилась (её больше не ставим); с какой версией запускались в прошлый раз
    pub update: bool, pub bad: String, pub last: String, /// Делиться ли проверками: 0 - ещё не спрашивали, 1 - да, 2 - нет; случайный номер установки; адрес общей базы
    pub share: u8, pub id: String, pub hub: String, /// Прежние номера, которые общая база ещё не подтвердила забытыми
    pub gone: Vec<String>, /// Номер базы цен, на которой программа упала: её больше не качаем
    pub nobase: u32, pub key: String, pub mini: String, pub opts: Opts }
impl Default for Config {
    fn default() -> Self { Config { league: LEAGUE.into(), auto: false, lang: Lang::Ru, scale: 1.0, restore: false, autostart: false, focus: false, side: true, relax: false, day: (0, 0), wait_until: 0, update: true, bad: String::new(), last: String::new(), share: 0, id: String::new(), hub: String::new(), gone: Vec::new(), nobase: 0, key: "`".into(), mini: "Ctrl+`".into(), opts: Opts { status: 0, listed: 0, currency: 0 } } }
}
pub const LEAGUE: &str = "Conquerors of Wraeclast";
const NINJA_TTL: u64 = 3600;

/// Ответ трейда в памяти: сколько нашлось, номера лотов, сколько номеров уже запрошено и сами загруженные лоты.
struct Cached { ask: Ask, /// Свой номер у каждого ответа: запоздавшая страница старого ответа не должна попасть в новый
    ver: u32, time: u64, total: u32, qid: String, ids: Vec<String>, taken: usize, lots: Vec<Lot> }
#[derive(Clone)]
pub struct Checked { pub text: String, pub row: HistRow, pub time: u64 }

pub struct App {
    pub db: Db, known: Known, pub(crate) model: Model, pub ninja: Ninja, fresh: Option<Ninja>, ninja_left: usize, ninja_try: u64, ninja_gen: u32,
    pub cfg: Config, /// Сторона боковой панели: -1 слева, 1 справа
    pub side: i8, pub learned: Learned, pub leagues: Vec<String>, pub history: Vec<Checked>,
    pub view: Option<View>, pub hits: Vec<(Rect, Act)>, pub fonts: Fonts, pub icons: Icons, text: String,
    search: Limiter, fetch: Limiter, queue: Vec<Job>, running: Vec<(u32, Job)>, next_id: u32, gen: u32, cache: Vec<Cached>, relax: u8, asked_leagues: bool, /// Моды, появившиеся после выпуска программы: номер и текст
    pub extra: Vec<(String, String)>, stats_try: u64, /// Вопрос, ответ на который сейчас в списке лотов
    asked: Option<Ask>, /// Что игрок уже искал и какие моды выбирает
    pub memory: Memory, pub taste: Taste, /// Выбор остальных из общей базы; номер скачанной базы цен, 0 - работает вшитая
    others: Taste, pub base: u32, /// Цены наборов модов из базы: их нашли сборщик и хозяин программы
    pub table: Memory, clock: u64, /// Когда снова спросить GitHub о новой версии; что показать внизу окна
    update_at: u64, pub strip: Strip, /// Цены от других; случайное число от Windows для номера установки
    common: Common, pub seed: u64, /// Проверки, которые не дошли до общей базы: пойдут следом за первой удачной
    held: Vec<Job>, /// До какого времени приёмник просил подождать
    hub_until: u64,
}

/// Вместо числа людей: цена из таблицы, что приходит с базой цен.
pub const TABLE: u32 = u32::MAX;
/// Известная цена набора модов: сколько ей минут, сколько людей её нашли, сколько было лотов, были ли числа в том поиске слабее.
struct Recall { price: trade::Verdict, age: u32, people: u32, total: u32, weaker: bool }

/// Строка файла проверок: одна проверенная игроком вещь.
struct Past<'a> { time: u64, league: &'a str, div: f32, lo: f32, hi: f32, conf: u8, total: u32, miss: u32, wide: bool, loose: bool, body: &'a str, text: String, stale: bool }
impl Past<'_> {
    fn read(l: &str) -> Option<Past<'_>> {
        let f: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| f.get(i)?.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0);
        // в первых сборках не было пометки «слишком широкий поиск», в поздних после текста вещи есть ещё «лоты залежались»
        let (body, text, loose) = match f.len() { 11 => (f[9], f[10], f[6].parse::<u32>().map_or(true, |n| n > 500)), 12.. => (f[10], f[11], f[9] == "1"), _ => return None };
        let mut t = String::with_capacity(text.len());
        let mut it = text.chars();
        while let Some(c) = it.next() { if c != '\\' { t.push(c); } else { match it.next() { Some('n') => t.push('\n'), Some('t') => t.push('\t'), Some(c) => t.push(c), None => {} } } }
        let div = n(2).filter(|v| *v > 0.0)?;
        Some(Past { time: f[0].parse().ok()?, league: f[1], div, lo: n(3)?.min(div), hi: n(4)?.max(div), conf: f[5].parse::<u8>().ok()?.min(2), total: f[6].parse().ok()?, miss: f[7].parse().ok()?, wide: f[8] == "1", loose, body, text: t, stale: f.get(12) == Some(&"1") })
    }
    fn price(&self) -> trade::Verdict { trade::Verdict { div: self.div, lo: self.lo, hi: self.hi, conf: self.conf, stale: self.stale, quick: self.lo * if self.stale { 0.85 } else { 0.97 }, ..trade::Verdict::default() } }
}

impl App {
    pub fn new(cfg: Config) -> App {
        let db = Db::embedded();
        let known = Known::new(&db);
        let model = Model::embedded(&db);
        // курсы на случай, если poe.ninja ещё не ответил: без них лоты в экзалтах не сравнить с дивайнами
        App { known, model, ninja: Ninja { ex: 366.0, chaos: 25.0, ..Ninja::default() }, fresh: None, ninja_left: 0, ninja_try: 0, ninja_gen: 0, cfg, side: -1, learned: Learned::default(), leagues: vec![LEAGUE.into()], history: Vec::new(), view: None, hits: Vec::new(), fonts: Fonts::new(), icons: Icons::embedded(), text: String::new(),
            search: Limiter::new("5:10:60,15:60:300,30:300:1800"), fetch: Limiter::new("12:4:10,16:12:300,50:300:300"), queue: Vec::new(), running: Vec::new(), next_id: 1, gen: 0, cache: Vec::new(), relax: 0, asked_leagues: false, extra: Vec::new(), stats_try: 0, asked: None, memory: Memory::default(), taste: Taste::default(), others: Taste::default(), base: 0, table: Memory::default(), clock: 0, update_at: 0, strip: Strip::None, common: Common::default(), seed: 0, held: Vec::new(), hub_until: 0, db }
    }

    /// Пора ли спросить, делиться ли проверками: база работает, а ответа ещё не было.
    fn asking(&self) -> bool { self.cfg.share == 0 && !self.cfg.hub.is_empty() && !matches!(self.strip, Strip::Manual(_)) }

    fn blank(&self, page: Page) -> View {
        // вопрос о согласии важнее новости: пока на него не ответили, общая база не работает
        let strip = if self.asking() { Strip::Ask } else { self.strip.clone() };
        View { page, strip, item: Item::default(), rows: Rows { list: Vec::new(), base_on: false, name_on: false }, mode: 0, show_hidden: false, est_open: self.cfg.side, guess: None, learned: false, quote: None, waiting: false, candidates: Vec::new(), verdict: None, verdict_age: None, phase: Phase::Idle, total: 0, lots: Vec::new(), miss: 0, widened: false, ban: false, crowd: false, left: 9, relax: self.cfg.relax, can_drop: false, loose: false, craft: false, expect: None, auto: Vec::new(), offer: Vec::new(), least: false, auto_base: false, noted: false, empty: false, known: None,
            opts: self.cfg.opts, menu: None, edit: None, hover: Act::None, fly: false, scroll: 0.0, league: self.cfg.league.clone(), leagues: self.leagues.clone(), lang: self.cfg.lang, ex: self.ninja.ex, chaos: self.ninja.chaos, settings: self.settings(false), history: Vec::new(), copied: false, hist_scroll: 0.0, side: self.side, panels: Vec::new(), item_height: 0.0, est_height: 0.0, side_height: 0.0, max_h: 900.0 }
    }
    fn settings(&self, waiting: bool) -> Settings { Settings { key: self.cfg.key.clone(), waiting_key: waiting, mini: self.cfg.mini.clone(), auto: self.cfg.auto, scale: self.cfg.scale, autostart: self.cfg.autostart, restore: self.cfg.restore, focus: self.cfg.focus, update: self.cfg.update, share: (!self.cfg.hub.is_empty()).then_some(self.cfg.share == 1), lang: self.cfg.lang } }

    /// Одинаковый ли это предмет с тем, что уже открыт: второе нажатие клавиши запускает поиск.
    pub fn same_item(&self, text: &str) -> bool { self.view.as_ref().map_or(false, |v| v.page == Page::Item) && self.text == text }

    pub fn on_item(&mut self, text: &str, now: u64) -> Vec<Cmd> {
        self.clock = now;
        let it = Item::parse(text, &self.db);
        // под курсором не вещь: открытое окно и его поиск не трогаем
        if matches!(it, Err(Fail::NotItem)) { return self.refresh(now); }
        // сначала снимаем с очереди поиск по прошлой вещи, иначе он ушёл бы на трейд впустую
        self.gen += 1;
        self.queue.retain(|j| !j.trade());
        let mut out = self.refresh(now);
        self.relax = 0;
        self.asked = None;
        let Ok(it) = it else { let m = t(self.cfg.lang, W::lang_warn).to_string(); self.view = Some(self.blank(Page::Message(m))); out.push(Cmd::Redraw); return out; };
        self.text = text.to_string();
        self.hits.clear();
        let mut r = rows::build(&it, &self.db, &self.known);
        let mut v = self.blank(Page::Item);
        self.price(&it, &mut v, now);
        // своей оценки нет (джевелы, заготовки) - моды всё равно выбираем по настоящим частотам
        let look = look(&self.model, &self.taste, &self.others, &it, &self.db);
        if let Some(g) = &v.guess { apply_guess(&mut r, &it, g, &self.db, &self.known, &self.model, look); } else { rows::pick(&mut r, &it, &self.db, look); }
        rows::habit(&mut r, &it, &self.db, look);
        // вещь с такими же модами уже искали: берём те же моды, что бы ни предложил автовыбор
        if let (None, Some(q)) = (self.memory.same_item(text), self.remembered(&r, &it, v.opts, v.guess.as_ref().map(|g| g.div), now / 1000)) { r = q; }
        // эту самую вещь уже искали: галочки и числа ставим как в прошлый раз
        if let Some(n) = self.memory.same_item(text) {
            let mut q = r.clone();
            memory::put_back(&mut q, &n.ask, !n.wide);
            // До версии 1.1.11 ровно такую строку Headhunter программа искать не умела: прошлый поиск был без неё или с любым модом не по выбору игрока
            if n.time < 1_798_416_000 { for (x, a) in q.list.iter_mut().zip(&r.list) { if x.kind == rows::Kind::Enchant && x.text.starts_with("When stealing ") { x.on = a.on; } } }
            if q.name_on || q.base_on || q.list.iter().any(|x| x.on && matches!(x.q, Q::Num(..) | Q::Stat(_) | Q::Sum(..))) {
                // все числа на десятую слабее, чем на вещи, - значит, тогда искали «шире»
                let k: Vec<f32> = q.list.iter().filter(|x| x.on && !x.lower && x.part == 0 && !rows::coded(x) && x.val.map_or(false, |v| v >= 20.0)).filter_map(|x| Some(x.min? / x.val?)).collect();
                if !k.is_empty() && k.iter().all(|k| (0.85..0.93).contains(k)) { v.mode = 1; }
                r = q;
            }
        }
        v.auto = r.list.iter().map(|x| x.on).collect(); v.auto_base = r.base_on; v.offer = v.auto.clone();
        v.rows = r;
        v.item = it;
        // эту же вещь недавно искали - сразу показываем прошлый ответ трейда
        let ask = Ask { league: self.cfg.league.clone(), body: trade::query(&v.item, &v.rows, &self.db, v.opts, 0) };
        if let Some(c) = self.cache.iter().find(|c| c.ask == ask && !c.lots.is_empty() && now.saturating_sub(c.time) < 1_800_000) {
            show(&mut v, c, now); self.asked = Some(ask);
            // следующая страница этого списка ещё в пути: пусть придёт в новое окно
            for (_, j) in self.running.iter_mut() { if let Job::Fetch { gen, ver, .. } = j { if *ver == c.ver { *gen = self.gen; } } }
        }
        let money = matches!(v.item.rarity, Rarity::Currency);
        // мода нет в базе - возможно, игра обновилась: раз в сутки спрашиваем у трейда новый список модов
        if !v.item.unknown.is_empty() && now >= self.stats_try && self.cfg.day.1 != day(now) { self.stats_try = now + 86_400_000; self.cfg.day.1 = day(now); out.push(Cmd::Save(1)); self.queue.push(Job::Stats); out.extend(self.pump(now)); }
        self.view = Some(v);
        self.hint();
        self.judge();
        self.remember(now);
        if self.queue.iter().any(|j| matches!(j, Job::Price(_))) { out.extend(self.pump(now)); }
        if self.cfg.auto && !money && self.view.as_ref().unwrap().phase == Phase::Idle { out.extend(self.start_search(now)); }
        out.push(Cmd::Redraw);
        out
    }

    /// Самый дорогой набор модов этой вещи, цена которого уже известна: из своих поисков и из таблицы, что приходит с базой цен.
    /// Так считает и опытный торговец: таблетку с двумя духами, сундуком и золотом продают по паре духов, остальное - довесок.
    /// Возвращает строки вещи с галочками этого набора. `guess` - своя оценка вещи целиком.
    fn remembered(&self, r: &Rows, it: &Item, o: Opts, guess: Option<f32>, now: u64) -> Option<Rows> {
        if it.unidentified || it.rarity == Rarity::Currency || (self.memory.is_empty() && self.table.is_empty()) { return None; }
        let have: Vec<(u32, Option<f32>, bool)> = r.list.iter().filter_map(|x| Some((hash(&memory::id(x)?), x.val, x.lower))).collect();
        // ограничение только по базе, уровню или числу использований - ещё не «те же моды»
        let real: Vec<u32> = r.list.iter().filter(|x| !matches!(x.label.as_str(), "Item Level" | "Requires Level" | "Rune Sockets" | "Quality") && x.stat != u16::MAX - 10).filter_map(memory::id).map(|i| hash(&i)).collect();
        let kind = memory::kind(it, &self.db);
        let mut all: Vec<(f32, &Note)> = Vec::new();
        for (m, own) in [(&self.memory, true), (&self.table, false)] {
            // свой поиск при почти равной цене важнее; в таблице одному-двум лотам не верим
            for n in m.met(&have, now).filter(|n| (own || n.price.conf > 0) && n.ask.nums.iter().any(|q| real.contains(&q.id))) { all.push((n.price.div * if own { 1.15 } else { 1.0 }, n)); }
        }
        // Что делает цену карты, известно и без оценки: без этих чисел прежний поиск говорит о другой, дешёвой карте.
        let way = it.category(&self.db) == "map.waystone";
        let map = way && guess.is_none();
        let number = |a: &rows::Row| match a.label.as_str() { "Monster Effectiveness" => a.val >= Some(26.0), "Monster Rarity" => a.val >= Some(36.0), _ => false };
        // восемь модов решают, когда больше гордиться нечем: у сильных чисел их и так почти всегда восемь
        let plain = !r.list.iter().any(number);
        let main = |a: &rows::Row| map && (number(a) || plain && a.label == "Modifiers" && a.val >= Some(8.0));
        // от дорогих к дешёвым; первый, что подошёл и по базе, редкости и настройкам списка, и есть ответ
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, n) in all.into_iter().take(120) {
            let mut q = r.clone();
            memory::put_back(&mut q, &n.ask, false);
            // цена известна для зачарования с любым украденным модом, а искать игрок будет ровно своё
            for i in 1..q.list.len() { if q.list[i].alt && q.list[i].on && rows::coded(&q.list[i - 1]) { q.enable(i - 1); } }
            // На вещи есть ещё и дорогой мод, а тот поиск был без него. Если его цена и так не ниже оценки всей вещи - годится,
            // иначе она занижена, и лучше предложить полный набор. Мод, который игрок на таких вещах снимает сам, не в счёт.
            let dear = |a: &rows::Row| matches!(a.q, Q::Stat(_) | Q::Num(..) | Q::Sum(..)) && !a.covered && !a.hidden && (a.on && a.mult > 1.3 || a.mult > 2.5 && memory::key(a, &self.db).map_or(true, |k| self.taste.score(&kind, &k) > -memory::SURE));
            if r.list.iter().zip(&q.list).any(|(a, b)| !b.on && main(a)) { continue; }
            // Набор чисел послабее, чем на карте, даёт цену «не меньше». Оценка видит карту целиком: если выходит заметно дороже, верим ей.
            if way && guess.map_or(false, |g| n.price.div < g * 0.8) { continue; }
            let lost = r.list.iter().zip(&q.list).any(|(a, b)| !b.on && !(a.alt && a.stat == b.stat && q.list.iter().any(|x| x.on && x.stat == a.stat)) && dear(a));
            if lost && guess.map_or(true, |g| n.price.div < g * 0.8) { continue; }
            let Some(s) = Sign::read(&self.cfg.league, &trade::query(it, &q, &self.db, o, 0)) else { continue };
            if s.what == n.ask.what && s.nums.len() == n.ask.nums.len() && s.nums.iter().zip(&n.ask.nums).all(|(a, b)| a.id == b.id) { return Some(q); }
        }
        None
    }

    /// Что уже известно о цене такого набора модов. Главное - свой поиск, пока он не вчерашний; затем то, на чём сошлись хотя бы двое игроков;
    /// затем таблица; одному незнакомому ответу верим, только если больше ничего нет.
    fn recall(&self, s: &Sign, guess: Option<f32>, now: u64) -> Option<Recall> {
        let minutes = |t: u64| (now.saturating_sub(t) / 60) as u32;
        let own = self.memory.find(s, now).map(|n| Recall { price: n.price, age: minutes(n.time), people: 0, total: n.total, weaker: false });
        // одиночному ответу, который в десятки раз расходится со своей оценкой, не верим: так выглядит и ошибка, и обман
        let odd = |p: f32| guess.map_or(false, |g| !(0.04..=25.0).contains(&(p / g.max(1e-6))));
        let all = if self.cfg.share == 1 && !self.cfg.hub.is_empty() { self.common.find(s, now).filter(|c| c.2 >= 3 || !odd(c.0.div)).map(|c| Recall { price: c.0, age: (c.1 / 60) as u32, people: c.2, total: self.common.total(s), weaker: false }) } else { None };
        // старше трёх суток - уже не «надёжность высокая»
        let aged = |n: &Note, people: u32, weaker: bool| { let mut price = n.price; if now.saturating_sub(n.time) > memory::FRESH { price.conf = price.conf.min(1); } Recall { price, age: minutes(n.time), people, total: n.total, weaker } };
        let listed = self.table.find(s, now).filter(|n| n.price.conf > 0).map(|n| aged(n, TABLE, false));
        // свой поиск уже вчерашний, а то же самое недавно нашли другие: рынок с тех пор мог уйти
        let newer = |x: &Recall| own.as_ref().map_or(true, |o| o.age > 720 && x.age + 180 < o.age);
        let all = match all { Some(a) if a.people >= 2 && newer(&a) => return Some(a), a => a };
        if let Some(t) = listed.filter(|t| newer(t)) { return Some(t); }
        if let Some(x) = own.or(all) { return Some(x); }
        // те же моды с числами послабее: своё, затем таблица
        for (m, people) in [(&self.memory, 0), (&self.table, TABLE)] {
            if let Some((n, weaker)) = m.below(s, now) { return Some(aged(n, people, weaker)); }
        }
        None
    }

    /// Мгновенная цена: poe.ninja для готовых товаров, своя оценка для остального.
    fn price(&self, it: &Item, v: &mut View, now: u64) {
        let cat = it.category(&self.db);
        let gear = matches!(it.rarity, Rarity::Magic | Rarity::Rare | Rarity::Normal);
        if it.rarity == Rarity::Unique {
            if it.unidentified { v.candidates = self.ninja.by_base(&it.base); if v.candidates.is_empty() { v.candidates = self.db.uniques.iter().filter(|u| u.1 == it.base).map(|u| (u.0.to_string(), 0.0)).collect(); } }
            else { v.quote = self.ninja.unique(&it.name, &it.base, it.corrupted); }
        } else if !gear || cat.is_empty() || cat.starts_with("currency") || cat.starts_with("map.f") || cat.starts_with("map.b") { v.quote = self.ninja.currency(&it.base); }
        else if cat == "map.tablet" && it.rarity == Rarity::Normal { v.quote = self.ninja.tablet(&it.base, "Normal"); }
        v.waiting = self.ninja.lines.is_empty() && v.quote.is_none();
        v.craft = rows::blank_base(it, &self.db);
        // заготовку оценка по модам занижает в разы: лучше без числа, чем с неверным
        if v.quote.is_none() && gear && !v.craft {
            if let Some(mut g) = self.model.guess(it, &self.db, &self.known) {
                if let Some(i) = group_of(cat) {
                    let x = self.learned.fix(i as u8, g.div.log2(), day(now), &facts(it, &self.db, &self.known, &[]), hash(&it.base), self.model.groups.get(i));
                    if x.shift.abs() > 0.05 { let k = x.shift.exp2(); g.div *= k; g.lo *= k; g.hi *= k; v.learned = true; }
                    // по этим же модам уже искали: цену знаем куда точнее, чем её угадывает модель
                    if x.near > 0.1 {
                        let c = x.near / (x.near + 0.4);
                        let e = |m: f32| (m.log2() * (1.0 - c) + c * x.spread.max(0.35)).exp2();
                        (g.lo, g.hi) = (g.div / e(g.div / g.lo), g.div * e(g.hi / g.div));
                        v.learned = true;
                        if x.near > 0.4 { g.conf = g.conf.max(1); g.rare = false; }
                    }
                }
                v.guess = Some(g);
            }
        }
    }

    fn remember(&mut self, now: u64) {
        let Some(v) = &self.view else { return };
        let n = v.item.stack.map_or(1, |s| s.0.max(1)) as f32;
        let old = self.history.iter().find(|h| h.text == self.text && h.row.traded && now.saturating_sub(h.time) < 259_200_000).cloned();
        let row = HistRow { name: if v.item.name.is_empty() { if n > 1.0 { format!("{} x{}", v.item.base, n) } else { v.item.base.clone() } } else { format!("{}, {}", v.item.name, v.item.base) }, div: v.best().unwrap_or(0.0) * n, traded: v.verdict.is_some() || v.known.is_some(), age_min: 0, rarity: v.item.rarity };
        self.history.retain(|h| h.text != self.text);
        // вещь открыли ещё раз, а поиска не было: цена, найденная на трейде раньше, вернее оценки
        let (row, time) = match old { Some(o) if !row.traded => (o.row, o.time), _ => (row, now) };
        self.history.insert(0, Checked { text: self.text.clone(), row, time });
        self.history.truncate(200);
    }

    /// После перезапуска: сколько ещё ждать и какие лиги знаем.
    pub fn restore(&mut self, now: u64) { if self.cfg.wait_until > now && self.cfg.wait_until < now + 22_000_000 { self.search.until = self.cfg.wait_until; self.fetch.until = self.cfg.wait_until; } }

    pub fn load_extra(&mut self, id: &str, text: &str) { if self.db.add_trade(id, text) { self.extra.push((id.into(), text.into())); } }

    // ---------- сеть

    /// Раз в час обновляем цены poe.ninja: при запуске и при нажатии клавиши. Сама по себе программа в сеть не ходит.
    pub fn refresh(&mut self, now: u64) -> Vec<Cmd> {
        // список лиг меняется раз в несколько месяцев: спрашиваем не чаще раза в день
        if !self.asked_leagues { self.asked_leagues = true; if self.cfg.day.0 != day(now) { self.queue.push(Job::Leagues); } }
        let stale = self.ninja.league != self.cfg.league || now / 1000 > self.ninja.time + NINJA_TTL;
        if stale && self.fresh.is_none() && now >= self.ninja_try {
            self.ninja_try = now + 120_000;
            self.fresh = Some(Ninja { league: self.cfg.league.clone(), time: now / 1000, ex: self.ninja.ex, chaos: self.ninja.chaos, ..Ninja::default() });
            let n = ninja::urls(&self.cfg.league).len();
            self.ninja_left = n;
            self.ninja_gen += 1;
            for i in 0..n { self.queue.push(Job::Ninja(i, self.ninja_gen)); }
        }
        let mut out = self.pump(now);
        // о новой версии и свежих ценах спрашиваем при запуске и дальше раз в полчаса - так часто и выходит новая база, - тоже только по нажатию клавиши
        if now >= self.update_at {
            self.update_at = now + 1_800_000;
            // обещание забыть исполняем и при выключенных обновлениях
            if !self.cfg.gone.is_empty() { self.ask_forget(); out.extend(self.pump(now)); }
            if crate::update::ON && self.cfg.update { out.push(Cmd::Update(false)); }
        }
        out
    }
    /// GitHub не ответил: повторим через полчаса.
    pub fn update_failed(&mut self, now: u64) { self.update_at = now + 1_800_000; }

    /// Запускает всё, что уже можно запустить. Трейд - строго по одному запросу и по его лимитам.
    pub fn pump(&mut self, now: u64) -> Vec<Cmd> {
        self.clock = now;
        let mut out = Vec::new();
        let mut i = 0;
        let mut wait_shown = None;
        while i < self.queue.len() {
            let j = self.queue[i].clone();
            let busy = |f: fn(&Job) -> bool| self.running.iter().filter(|r| f(&r.1)).count();
            // следующий запрос - только после ответа на прошлый: в нём сервер говорит, сколько уже насчитал
            let (ok, url, body) = match &j {
                Job::Search { ask, .. } => {
                    let w = self.search.wait(now).max(self.fetch.wait(now));
                    if w > 0 { wait_shown = Some(w); }
                    (w == 0 && busy(|j| matches!(j, Job::Search { .. })) == 0, format!("https://www.pathofexile.com/api/trade2/search/poe2/{}", trade::url_part(&ask.league)), Some(ask.body.clone()))
                }
                Job::Fetch { qid, ids, .. } => { let w = self.fetch.wait(now); if w > 0 { wait_shown = Some(w); } (w == 0 && busy(|j| matches!(j, Job::Fetch { .. })) == 0, format!("https://www.pathofexile.com/api/trade2/fetch/{}?query={}&realm=poe2", ids.join(","), trade::url_part(qid)), None) }
                Job::Ninja(n, _) => (busy(|j| matches!(j, Job::Ninja(..))) < 2, ninja::urls(&self.fresh.as_ref().map_or(self.cfg.league.clone(), |f| f.league.clone()))[*n].clone(), None),
                Job::Leagues => (true, "https://www.pathofexile.com/api/trade2/data/leagues".into(), None),
                Job::Stats => (true, "https://www.pathofexile.com/api/trade2/data/stats".into(), None),
                Job::Price(s) => (busy(|j| matches!(j, Job::Price(_))) == 0, format!("{}/price?w={}&k={}", self.cfg.hub, s.what, share::kind(s)), None),
                Job::Share(b, _) => (now >= self.hub_until && busy(|j| matches!(j, Job::Share(..) | Job::Forget(_))) == 0, format!("{}/add", self.cfg.hub), Some(b.clone())),
                Job::Forget(id) => (busy(|j| matches!(j, Job::Share(..) | Job::Forget(_))) == 0, format!("{}/forget", self.cfg.hub), Some(format!("{{\"id\":\"{id}\"}}"))),
            };
            if !ok { i += 1; continue; }
            self.queue.remove(i);
            match &j { Job::Search { .. } => self.search.sent(now), Job::Fetch { .. } => self.fetch.sent(now), _ => {} }
            let id = self.next_id;
            self.next_id += 1;
            self.running.push((id, j));
            out.push(Cmd::Http { id, url, body });
        }
        let ban = self.search.until.max(self.fetch.until) > now;
        if let (Some(w), Some(v)) = (wait_shown, self.view.as_mut()) {
            let s = (w / 1000 + 1) as u32;
            v.ban = ban;
            let (a, b) = (self.search.who(now), self.fetch.who(now));
            v.crowd = !ban && a.1 + b.1 >= 10 && a.1 + b.1 > a.0 + b.0;
            if s > 1 && v.phase != Phase::Wait(s) && matches!(v.phase, Phase::Busy | Phase::Wait(_)) { v.phase = Phase::Wait(s); out.push(Cmd::Redraw); }
        } else if let Some(v) = self.view.as_mut() { if matches!(v.phase, Phase::Wait(_)) { v.phase = Phase::Busy; out.push(Cmd::Redraw); } }
        out
    }
    /// Есть ли смысл будить программу по таймеру.
    /// Цены poe.ninja двигаются сами по мере ответов, таймер нужен только ожиданию лимита трейда.
    pub fn waiting(&self) -> bool { self.queue.iter().any(Job::trade) }

    fn start_search(&mut self, now: u64) -> Vec<Cmd> { self.ask_trade(now, false) }
    /// `fresh` - игрок нажал «обновить»: ни память, ни ответы в пути не годятся, нужен один новый поиск.
    fn ask_trade(&mut self, now: u64, fresh: bool) -> Vec<Cmd> {
        let Some(v) = self.view.as_mut() else { return vec![] };
        self.gen += 1;
        self.queue.retain(|j| !j.trade());
        let ask = Ask { league: self.cfg.league.clone(), body: trade::query(&v.item, &v.rows, &self.db, v.opts, v.miss) };
        v.phase = Phase::Busy; v.empty = false; v.lots.clear(); v.total = 0; v.verdict = None; v.verdict_age = None; v.loose = false; v.scroll = 0.0; v.menu = None; v.edit = None;
        self.asked = Some(ask.clone());
        // точно такой же запрос ещё в пути (окно закрыли и открыли снова): дождёмся его ответа, а не пошлём второй
        let mut on_way = false;
        if fresh { self.cache.retain(|c| c.ask != ask); }
        // тот же вопрос недавно уже задавали: ответ берём из памяти
        let known = self.cache.iter().find(|c| c.ask == ask && now.saturating_sub(c.time) < 600_000);
        for (_, j) in self.running.iter_mut() {
            match j {
                Job::Search { gen, ask: a, .. } if *a == ask && !fresh => { *gen = self.gen; on_way = true; }
                Job::Fetch { gen, ver, .. } if known.map_or(false, |c| c.ver == *ver) => { *gen = self.gen; on_way = true; }
                _ => {}
            }
        }
        if let Some(c) = known { v.total = c.total; }
        let mut o = match known {
            Some(c) if !c.lots.is_empty() => { show(v, c, now); self.judge(); vec![] }
            _ if on_way => vec![],
            Some(c) if c.taken < c.ids.len() => { self.queue.push(next_page(c, self.gen)); self.pump(now) }
            Some(c) => { v.verdict_age = Some((now.saturating_sub(c.time) / 60_000) as u32); self.nothing(now) }
            None => { self.queue.push(Job::Search { gen: self.gen, ask, again: false }); self.pump(now) }
        };
        o.push(Cmd::Redraw);
        o
    }

    /// Трейд ответил «ноль лотов»: либо сами ищем шире, либо показываем пустой список.
    fn nothing(&mut self, now: u64) -> Vec<Cmd> {
        if self.cfg.relax && self.relax < 2 && self.search.roomy(now) { if let Some(c) = self.loosen(now, false) { return c; } }
        let left = self.search.left(now);
        if let Some(v) = self.view.as_mut() { v.phase = Phase::Done; v.can_drop = v.rows.can_miss(v.miss) || v.rows.stolen().is_some(); v.left = left; v.empty = true; }
        vec![]
    }

    /// Ответ сервера. `head` отдаёт заголовок по имени; status 0 - нет связи.
    pub fn reply(&mut self, id: u32, status: u32, head: &dyn Fn(&str) -> String, body: &str, now: u64) -> Vec<Cmd> {
        let Some(p) = self.running.iter().position(|r| r.0 == id) else { return vec![] };
        let (_, job) = self.running.remove(p);
        let mut out = Vec::new();
        let retry = head("Retry-After").trim().parse::<u64>().ok();
        match job {
            Job::Search { gen, ask, again } => {
                let mine = gen == self.gen;
                self.search.answer(now, &head("X-Rate-Limit-Ip"), &head("X-Rate-Limit-Ip-State"), if status == 429 { Some(retry.unwrap_or(60)) } else { None });
                let w = self.search.who(now);
                out.push(Cmd::Log(format!("{}\tпоиск\t{status}\t{}\t{}\t{}\tсвоих {}, чужих {} за 5 мин\n", now / 1000, head("X-Rate-Limit-Ip"), head("X-Rate-Limit-Ip-State"), head("Retry-After"), w.0, w.1)));
                if status == 429 { self.refused(); out.push(Cmd::Save(1)); }
                // отказали - ждём, сколько велено, и повторяем один раз; откажут снова - решает игрок
                if status == 429 && mine && !again { self.queue.insert(0, Job::Search { gen, ask, again: true }); }
                else if let (200, Some(f)) = (status, trade::parse_search(body)) {
                    // запрос уже потрачен: ответ запоминаем, даже если игрок успел уйти к другой вещи
                    let c = Cached { ask, ver: id, time: now, total: if f.ids.is_empty() { 0 } else { f.total }, qid: f.id, ids: f.ids, taken: 0, lots: Vec::new() };
                    if mine {
                        if let Some(v) = self.view.as_mut() { v.total = c.total; }
                        if !c.ids.is_empty() { self.queue.push(next_page(&c, gen)); }
                    }
                    let empty = c.ids.is_empty();
                    self.store(c);
                    if mine { if empty { out.extend(self.nothing(now)); } out.push(Cmd::Redraw); }
                } else if mine { self.fail(status); out.push(Cmd::Redraw); }
            }
            Job::Fetch { gen, ver, qid, ids, again } => {
                let mine = gen == self.gen;
                self.fetch.answer(now, &head("X-Rate-Limit-Ip"), &head("X-Rate-Limit-Ip-State"), if status == 429 { Some(retry.unwrap_or(60)) } else { None });
                let w = self.fetch.who(now);
                out.push(Cmd::Log(format!("{}\tлоты\t{status}\t{}\t{}\t{}\tсвоих {}, чужих {} за 5 мин\n", now / 1000, head("X-Rate-Limit-Ip"), head("X-Rate-Limit-Ip-State"), head("Retry-After"), w.0, w.1)));
                if status == 429 { self.refused(); out.push(Cmd::Save(1)); }
                if status == 429 && mine && !again { self.queue.insert(0, Job::Fetch { gen, ver, qid, ids, again: true }); }
                else if let (200, Some(l)) = (status, trade::parse_lots(body, (now / 60_000) as i64, |c| self.ninja.rate(c))) {
                    let left = self.search.left(now);
                    let c = self.cache.iter_mut().find(|c| c.ver == ver);
                    if let Some(c) = c {
                        c.taken += ids.len(); c.lots.extend(l);
                        // всё, что принёс поиск, остаётся у игрока на диске: из этого растёт своя база цен
                        let mut check = String::new();
                        let ask = c.ask.clone();
                        if let (true, Some(v)) = (mine, self.view.as_mut()) {
                            let first = v.lots.is_empty();
                            // догрузили страницу к списку из памяти: первые цены в нём по-прежнему старые
                            let age = if first { None } else { v.verdict_age };
                            show(v, c, now); v.verdict_age = age; v.left = left;
                            self.judge();
                            if let (true, Some((v, r))) = (first, self.view.as_ref().and_then(|v| Some((v, v.verdict.as_ref()?)))) {
                                let esc = |s: &str| s.replace('\\', "\\\\").replace('\t', "\\t").replace('\r', "").replace('\n', "\\n");
                                check = format!("{}\t{}\t{:.4}\t{:.4}\t{:.4}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", now / 1000, ask.league, r.div, r.lo, r.hi, r.conf, v.total, v.miss, v.widened as u8, v.loose as u8, ask.body, esc(&self.text), r.stale as u8);
                                // и в память: в следующий раз на те же моды ответим без запроса
                                if let Some(s) = Sign::read(&ask.league, &ask.body) { self.memory.add(Note { time: now / 1000, text: hash(&self.text), ask: s, price: *r, total: v.total, good: v.miss == 0, wide: v.widened }); }
                                if self.cfg.share == 1 && !self.cfg.hub.is_empty() {
                                    if let Some(s) = Sign::read(&ask.league, &ask.body) {
                                        let choice: Vec<Choice> = v.rows.list.iter().enumerate().filter(|(i, _)| v.rows.shown(*i)).filter_map(|(i, x)| Some(Choice { key: memory::key(x, &self.db)?, auto: v.offer.get(i).copied().unwrap_or(false), on: x.on })).collect();
                                        // цена верна для этого набора модов, даже если на самой вещи есть и другие ценные: это проверит тот, кто её увидит
                                        let good = v.miss == 0 && !v.widened && !s.partial;
                                        let one = share::check(now / 1000, &ask.league, &s, r, v.total, good, &self.text, &ask.body, &choice, &share::slim(body));
                                        self.send(share::parcel(&self.cfg.id, &[one]));
                                    }
                                }
                            }
                            if first { self.learn(now); }
                            self.remember(now);
                            out.push(Cmd::Save(2)); out.push(Cmd::Redraw);
                        }
                        out.push(Cmd::Keep(trade::pack((now / 60_000) as u32, body), check));
                    }
                } else if mine { self.fail(status); out.push(Cmd::Redraw); }
            }
            Job::Price(s) => {
                if status == 200 {
                    self.common.answer(&s, body);
                    let had = self.view.as_ref().and_then(|v| v.known);
                    self.hint();
                    if self.view.as_ref().and_then(|v| v.known) != had { self.remember(now); out.push(Cmd::Redraw); }
                }
            }
            // не дошло - попробуем ещё дважды вместе со следующими проверками, своя копия всё равно лежит на диске
            Job::Share(b, n) => {
                if status == 429 || status >= 500 { self.hub_until = now + retry.unwrap_or(600).clamp(60, 7200) * 1000; }
                if (status == 0 || status == 429 || status >= 500) && n < 2 && self.cfg.share == 1 && self.held.len() < 40 && b.contains(&self.cfg.id) { self.held.push(Job::Share(b, n + 1)); }
                else if status == 200 { let h = std::mem::take(&mut self.held); self.queue.extend(h); }
            }
            // забыли - вычёркиваем номер; не дошло - повторим при следующем запуске или через полчаса
            Job::Forget(id) => if status == 200 && crate::json::J::parse(body).map_or(false, |j| j.get("ok").num() == Some(1.0)) { self.cfg.gone.retain(|g| *g != id); out.push(Cmd::Save(1)); },
            Job::Ninja(_, g) if g != self.ninja_gen => {} // ответ для прежней лиги
            Job::Ninja(..) => {
                self.ninja_left = self.ninja_left.saturating_sub(1);
                if let Some(f) = self.fresh.as_mut() { if status == 200 { f.add(body); } }
                if self.ninja_left == 0 {
                    if let Some(f) = self.fresh.take() {
                        if f.ex > 0.0 && f.lines.len() > 50 && f.league == self.cfg.league {
                            self.ninja = f; out.push(Cmd::Save(4));
                            // открытое окно дополняем появившейся ценой
                            if let Some(mut v) = self.view.take() { v.ex = self.ninja.ex; v.chaos = self.ninja.chaos; if v.page == Page::Item && v.quote.is_none() && v.guess.is_none() { let it = v.item.clone(); self.price(&it, &mut v, now); } self.view = Some(v); out.push(Cmd::Redraw); }
                        }
                    }
                }
            }
            Job::Stats => {
                let mut n = 0;
                if let (200, Some(j)) = (status, crate::json::J::parse(body)) {
                    for e in j.get("result").arr().iter().flat_map(|g| g.get("entries").arr()) {
                        let (id, tx) = (e.get("id").str(), e.get("text").str());
                        if self.db.add_trade(id, tx) { n += 1; self.extra.push((id.into(), tx.into())); }
                    }
                }
                // узнали новое - перечитываем открытую вещь
                if n > 0 {
                    out.push(Cmd::Save(8));
                    if self.view.as_ref().map_or(false, |v| v.page == Page::Item && v.phase == Phase::Idle && !v.item.unknown.is_empty()) { let t = self.text.clone(); out.extend(self.on_item(&t, now)); }
                }
            }
            Job::Leagues => {
                if let (200, Some(j)) = (status, crate::json::J::parse(body)) {
                    let l: Vec<String> = j.get("result").arr().iter().filter(|x| x.get("realm").is_null() || x.get("realm").str() == "poe2").map(|x| x.get("id").str().to_string()).filter(|s| !s.is_empty()).collect();
                    if !l.is_empty() {
                        // лига закончилась - берём первую из списка трейда, это всегда текущая
                        if !l.contains(&self.cfg.league) { self.league(l[0].clone()); self.edited(); out.push(Cmd::Redraw); out.push(Cmd::Save(1)); }
                        self.leagues = l;
                        self.cfg.day.0 = day(now); out.push(Cmd::Save(1));
                        if let Some(v) = self.view.as_mut() { v.leagues = self.leagues.clone(); v.league = self.cfg.league.clone(); }
                    }
                }
            }
        }
        out.extend(self.pump(now));
        out
    }

    fn fail(&mut self, status: u32) { let l = self.cfg.lang; if let Some(v) = self.view.as_mut() { v.phase = Phase::Fail(if status == 0 || status >= 500 { t(l, W::offline).to_string() } else if status == 429 { t(l, W::too_many).to_string() } else { format!("{} ({status})", t(l, W::err_query)) }); } }

    /// Ноль лотов: разрешаем не хватать одному любому моду (и числам - на 10% слабее), затем двум. Каждый шаг - один запрос,
    /// сам делаю не больше двух: трейд наказывает паузой в 5 и 30 минут. `manual` - игрок сам нажал «искать без ещё одного мода».
    fn loosen(&mut self, now: u64, manual: bool) -> Option<Vec<Cmd>> {
        let v = self.view.as_mut()?;
        // ровно такой строки Headhunter на трейде нет: сначала ищем такую же с любым украденным модом
        if v.rows.any_stolen() { self.relax = self.relax.saturating_add(1); return Some(self.start_search(now)); }
        let widen = !manual && !v.widened && v.mode == 0 && v.item.rarity != Rarity::Unique;
        let more = v.rows.can_miss(v.miss);
        let before = trade::query(&v.item, &v.rows, &self.db, v.opts, v.miss);
        if widen {
            let old: Vec<_> = v.rows.list.iter().map(|r| (r.min, r.max)).collect();
            rows::spread(&mut v.rows, 0.1);
            // число, которое игрок сам поставил свободнее, назад не ужесточаем
            for (r, (lo, hi)) in v.rows.list.iter_mut().zip(old) { r.min = r.min.zip(lo).map(|(a, b)| a.min(b)); r.max = r.max.zip(hi).map(|(a, b)| a.max(b)); }
            v.widened = true; v.mode = 1;
        }
        if more { v.miss += 1; }
        if before == trade::query(&v.item, &v.rows, &self.db, v.opts, v.miss) { return None; }
        self.relax = self.relax.saturating_add(1);
        Some(self.start_search(now))
    }

    fn store(&mut self, c: Cached) {
        // список, который сейчас на экране, из памяти не выкидываем: по нему ещё догружать страницы
        let open = self.asked.clone();
        self.cache.retain(|x| x.ask != c.ask && (c.time.saturating_sub(x.time) < 1_800_000 || Some(&x.ask) == open.as_ref()));
        self.cache.push(c);
        if self.cache.len() > 80 { if let Some(i) = self.cache.iter().position(|x| Some(&x.ask) != open.as_ref()) { self.cache.remove(i); } }
    }

    /// Трейд отказал: лимит на адрес общий, поэтому ждут и поиск, и лоты - до самого позднего срока. Помним его и после перезапуска.
    fn refused(&mut self) {
        let t = self.search.until.max(self.fetch.until);
        self.search.until = t; self.fetch.until = t; self.cfg.wait_until = t;
    }

    /// Номер вшитой оценки в тех же часах, что и у скачанной: старее неё скачанную не берём.
    pub fn embedded_id(&self) -> u32 { Model::embedded(&self.db).day * 24 }
    /// Новая база цен вместо вшитой. false - файл не годится, всё остаётся как было. После неё поправки надо пересчитать (`relearn`).
    pub fn load_base(&mut self, b: &[u8]) -> bool {
        let (Some(id), Some((mut m, t, asks))) = (crate::base::id(b), crate::base::read(b, &self.db)) else { return false };
        // в базе, собранной до 1.1.12, карт нет: их оценку оставляем прежнюю
        if m.groups[WAY].count == 0 { if let Some(g) = self.model.groups.get(WAY) { m.groups[WAY] = g.clone(); } }
        self.model = m; self.others = t; self.table = asks; self.base = id;
        true
    }
    /// Память о прошлых проверках: цены, поправки к оценке и привычки выбора. Всё считается заново по файлу проверок, поэтому
    /// не зависит от версии программы. `picks` - сохранённые привычки; если их ещё нет, собираем и их.
    pub fn relearn(&mut self, checks: &str, picks: Option<&str>) {
        self.learned = Learned::default();
        self.memory.clear();
        self.taste = picks.map_or_else(Taste::default, Taste::load);
        let last: Vec<Past> = checks.lines().rev().filter_map(Past::read).take(600).collect();
        // у вещи, которую искали несколько раз, важен последний выбор: к нему игрок и пришёл
        let mut seen: Vec<u32> = Vec::new();
        let last_pick: Vec<bool> = last.iter().map(|p| { let h = hash(&p.text); let new = !seen.contains(&h); if new { seen.push(h); } new }).collect();
        for (p, pick) in last.iter().zip(last_pick).rev() {
            let Some(ask) = Sign::read(p.league, p.body) else { continue };
            let it = Item::parse(&p.text, &self.db);
            if let Ok(it) = &it {
                if p.league == self.cfg.league && !p.loose && p.conf > 0 && p.miss == 0 {
                    let mut q = rows::build(it, &self.db, &self.known);
                    memory::put_back(&mut q, &ask, true);
                    self.lesson(it, &q, p.div, (p.time / 86_400) as u32);
                }
                // сборки до утра 27.12.2026 сами выбирали моды иначе: по ним привычек игрока не узнать
                if picks.is_none() && pick && p.time >= 1_798_358_400 && !it.unidentified { self.guess_choice(it, &ask); }
            }
            self.memory.add(Note { time: p.time, text: hash(&p.text), ask, price: p.price(), total: p.total, good: p.miss == 0, wide: p.wide });
        }
    }
    /// Чем прошлый поиск игрока отличался от того, что предложила бы программа: это и есть его привычки.
    fn guess_choice(&mut self, it: &Item, ask: &Sign) {
        let mut r = rows::build(it, &self.db, &self.known);
        // привычки, набранные к этому дню, уже действуют: иначе нынешнее согласие не перевесило бы прежний отказ
        let look = look(&self.model, &self.taste, &self.others, it, &self.db);
        match self.model.guess(it, &self.db, &self.known) { Some(g) if !rows::blank_base(it, &self.db) => apply_guess(&mut r, it, &g, &self.db, &self.known, &self.model, look), _ => rows::pick(&mut r, it, &self.db, look) }
        rows::habit(&mut r, it, &self.db, look);
        let mut q = r.clone();
        memory::put_back(&mut q, ask, false);
        let kind = memory::kind(it, &self.db);
        for (a, b) in r.list.iter().zip(&q.list) {
            // выбор могла сделать и сама прежняя версия, поэтому одного раза мало
            if a.on != b.on { if let Some(k) = memory::key(b, &self.db) { self.taste.add(&kind, &k, b.on, memory::force(b, it, &self.db), 0.6); } }
        }
        if q.base_on != r.base_on { self.taste.add(&kind, "base", q.base_on, 1.0, 0.6); }
    }
    /// Одна проверка с настоящей ценой: насколько разошлась с ней оценка. `r` - какие моды были включены в том поиске.
    fn lesson(&mut self, it: &Item, r: &Rows, div: f32, day: u32) {
        // заготовки под крафт оцениваются иначе, их цены обычным вещам не указ
        if rows::blank_base(it, &self.db) { return; }
        let (Some(i), Some(g)) = (group_of(it.category(&self.db)), self.model.guess(it, &self.db, &self.known)) else { return };
        let Some(ask) = asked(r, &facts(it, &self.db, &self.known, &[]), &self.known) else { return };
        self.learned.add(Rec { g: i as u8, class: it.class.unwrap_or(0), y: g.div.log2(), real: div.max(1e-4).log2(), day, ask, base: if r.base_on { hash(&it.base) } else { 0 } });
    }

    /// Запоминаем, насколько настоящая цена разошлась с оценкой: следующие похожие вещи оценим точнее.
    fn learn(&mut self, now: u64) {
        let Some(v) = &self.view else { return };
        let Some(r) = v.verdict else { return };
        if r.conf == 0 || v.miss > 0 || v.loose { return; }
        let (it, q) = (v.item.clone(), v.rows.clone());
        self.lesson(&it, &q, r.div, day(now));
    }

    // ---------- мышь и клавиши

    pub fn hover(&mut self, x: f32, y: f32) -> bool {
        let a = self.at(x, y);
        let Some(v) = self.view.as_mut() else { return false };
        let fly = v.page == Page::Item && v.edit.is_some() || (v.page == Page::Item && x >= 0.0 && y > 40.0 && y < v.item_height && v.item.rarity != Rarity::Currency && x < if v.fly_on() { crate::ui::W_MAIN + crate::ui::W_FLY } else { crate::ui::W_MAIN });
        let ch = v.hover != a || v.fly != fly;
        v.hover = a; v.fly = fly;
        ch
    }
    fn at(&self, x: f32, y: f32) -> Act { self.hits.iter().rev().find(|(r, _)| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3).map_or(Act::None, |h| h.1) }
    pub fn act_at(&self, x: f32, y: f32) -> Act { self.at(x, y) }

    pub fn click(&mut self, x: f32, y: f32, now: u64) -> Vec<Cmd> {
        let a = self.at(x, y);
        self.act(a, now)
    }

    pub fn act(&mut self, a: Act, now: u64) -> Vec<Cmd> {
        self.clock = now;
        let mut out = Vec::new();
        let Some(v) = self.view.as_mut() else { return out };
        // клик мимо поля ввода завершает правку
        if v.edit.is_some() && !matches!(a, Act::Input(..)) { commit(v); out.push(Cmd::Keys(false)); }
        if v.menu.is_some() && !matches!(a, Act::Pick(..) | Act::Drop(_) | Act::League) { v.menu = None; out.push(Cmd::Redraw); return out; }
        let mut changed = false;
        match a {
            Act::None | Act::Drag | Act::Lots | Act::Lot(_) => {}
            Act::Close => { out.push(Cmd::Hide); return out; }
            Act::Gear => { if v.page == Page::Settings { return self.back(); } let s = self.settings(false); let v = self.view.as_mut().unwrap(); v.settings = s; v.page = Page::Settings; }
            Act::History => { if v.page == Page::History { return self.back(); } self.open_history(now); }
            Act::Back => return self.back(),
            Act::League => v.menu = if v.menu == Some(3) { None } else { Some(3) },
            Act::Drop(m) => v.menu = if v.menu == Some(m) { None } else { Some(m) },
            Act::Pick(m, i) => {
                v.menu = None;
                match m {
                    0 => v.opts.currency = i, 1 => v.opts.status = i, 2 => v.opts.listed = i,
                    _ => {
                        if let Some(l) = v.leagues.get(i as usize).cloned() {
                            v.league = l.clone(); self.league(l);
                            out.extend(self.refresh(now));
                        }
                    }
                }
                let v = self.view.as_mut().unwrap();
                self.cfg.opts = v.opts;
                out.push(Cmd::Save(1));
                if v.phase != Phase::Idle { out.extend(self.start_search(now)); }
            }
            Act::Row(i) => { if !matches!(v.rows.list[i].q, Q::Info) { v.rows.toggle(i); changed = true; } }
            Act::Relax => { v.relax = !v.relax; self.cfg.relax = v.relax; out.push(Cmd::Save(1)); }
            // включаем ещё несколько самых ценных модов: сколько можно, теперь знаем точно - по настоящему числу лотов
            Act::Refine => { if rows::refine(&mut v.rows, &v.item, &self.db, look(&self.model, &self.taste, &self.others, &v.item, &self.db), v.total) { v.auto = v.rows.list.iter().map(|x| x.on).collect(); v.offer = v.auto.clone(); self.edited(); out.extend(self.start_search(now)); return out; } v.loose = false; }
            Act::DropNext => { if let Some(c) = self.loosen(now, true) { out.extend(c); return out; } self.view.as_mut().unwrap().can_drop = false; }
            Act::Base => { if v.item.rarity != Rarity::Unique { v.rows.base_on = !v.rows.base_on; changed = true; } }
            Act::Name => { v.rows.name_on = !v.rows.name_on; v.rows.base_on = true; changed = true; }
            Act::Hidden => v.show_hidden = !v.show_hidden,
            Act::Mode(m) => { v.mode = m; rows::spread(&mut v.rows, [0.0, 0.1, 0.2, 0.3][m as usize & 3]); changed = true; }
            Act::EstOpen => { v.est_open = !v.est_open; self.cfg.side = v.est_open; out.push(Cmd::Save(1)); }
            Act::Apply => { if let Some(g) = v.guess.clone() { let it = v.item.clone(); let k = look(&self.model, &self.taste, &self.others, &it, &self.db); apply_guess(&mut v.rows, &it, &g, &self.db, &self.known, &self.model, k); v.auto = v.rows.list.iter().map(|x| x.on).collect(); v.offer = v.auto.clone(); } out.extend(self.start_search(now)); return out; }
            Act::Search => { self.relax = 0; v.miss = 0; v.widened = false; self.notice(&mut out); out.extend(self.start_search(now)); return out; }
            // «обновить» повторяет тот же вопрос вместе с уже разрешёнными послаблениями, иначе пришлось бы тратить запросы на них снова
            Act::Again if matches!(v.phase, Phase::Busy | Phase::Wait(_)) => {} // уже ищем: второй такой же запрос не нужен
            Act::Again => { out.extend(self.ask_trade(now, true)); return out; }
            Act::Buy(i) => {
                let st = v.opts.status;
                if let Some(o) = v.lots.get_mut(i) {
                    o.visited = true;
                    out.push(if st == 2 && !o.whisper.is_empty() { Cmd::Copy(o.whisper.clone()) } else { Cmd::Open(trade::lot_link(&self.cfg.league, o, st)) });
                }
            }
            Act::Site => out.push(Cmd::Open(trade::site_link(&self.cfg.league, &trade::query(&v.item, &v.rows, &self.db, v.opts, v.miss)))),
            Act::Input(i, m) => { if v.edit.is_some() { commit(v); } v.rows.enable(i); v.edit = Some(Edit { row: i, max: m, text: String::new() }); changed = true; out.push(Cmd::Keys(true)); }
            Act::Hist(i) => { if let Some(h) = self.history.get(i).cloned() { return self.on_item(&h.text, now); } }
            Act::HistClear => { self.history.clear(); self.open_history(now); out.push(Cmd::Save(2)); }
            Act::Set(i) => { out.extend(self.set(i)); }
            Act::Strip(yes) => {
                match (&v.strip, yes) {
                    (Strip::Manual(_), true) => out.push(Cmd::Open(format!("{}/releases/latest", crate::update::HOME))),
                    (Strip::Ask, _) => out.extend(self.agree(yes)),
                    _ => {}
                }
                self.strip = Strip::None;
                if let Some(v) = self.view.as_mut() { v.strip = Strip::None; }
            }
        }
        // правка фильтров после поиска возвращает кнопку «Найти»: сами запросы не тратим
        if changed { self.edited(); }
        self.hint();
        if self.queue.iter().any(|j| matches!(j, Job::Price(_) | Job::Share(..) | Job::Forget(_))) { out.extend(self.pump(now)); }
        out.push(Cmd::Redraw);
        out
    }

    /// Другая лига: всю работу для прежней снимаем до того, как очередь двинется дальше.
    fn league(&mut self, l: String) {
        self.cfg.league = l;
        self.queue.retain(|j| !matches!(j, Job::Ninja(..)) && !j.trade());
        self.fresh = None; self.ninja_gen += 1; self.ninja_try = 0;
        // поправки набраны на ценах прежней лиги
        self.learned.rec.clear(); self.common.clear();
    }

    /// Фильтры изменили: прошлый поиск, даже если он ещё идёт, к ним не относится.
    fn edited(&mut self) {
        self.gen += 1;
        self.queue.retain(|j| !j.trade());
        if let Some(v) = self.view.as_mut() {
            v.phase = Phase::Idle; v.miss = 0; v.widened = false;
            // верхней границы у суммы нескольких модов нет: трейд такое не умеет, поэтому и поле остаётся пустым
            for x in v.rows.list.iter_mut() { if matches!(x.q, Q::Sum(..)) { x.max = None; } }
        }
        self.hint();
    }

    /// Не слишком ли широк поиск: лотов сотни, а ценные моды не выбраны. Тогда самые дешёвые лоты хуже нашей вещи, и цена по ним занижена.
    fn judge(&mut self) {
        let Some(v) = self.view.as_mut() else { return };
        v.loose = v.phase == Phase::Done && v.miss == 0 && !v.lots.is_empty() && rows::refine(&mut v.rows.clone(), &v.item, &self.db, look(&self.model, &self.taste, &self.others, &v.item, &self.db), v.total);
    }

    /// Прикидка «сколько найдётся» для выбранных сейчас модов.
    fn hint(&mut self) {
        let Some(v) = self.view.as_mut() else { return };
        let known = v.item.rarity == Rarity::Rare && !v.item.unidentified && v.item.way.tier == 0 && group_of(v.item.category(&self.db)).is_some();
        v.expect = if known { Some(rows::expect(&v.rows, &v.item, &self.db, self.model.look(&v.item, &self.db))) } else { None };
        // такое уже искали: прежний ответ показываем вместо догадки
        let now = self.clock / 1000;
        let ask = if v.page == Page::Item && v.item.rarity != Rarity::Currency { Sign::read(&self.cfg.league, &trade::query(&v.item, &v.rows, &self.db, v.opts, 0)) } else { None };
        let (idle, guess) = (v.phase == Phase::Idle, v.guess.as_ref().map(|g| g.div));
        let known = ask.as_ref().and_then(|s| self.recall(s, guess, now));
        // общую базу спрашиваем, если своего свежего поиска нет: ему верим больше, пока ему меньше двенадцати часов
        if let Some(s) = &ask { if self.cfg.share == 1 && !self.cfg.hub.is_empty() && idle && known.as_ref().map_or(true, |k| k.people != 0 || k.weaker || k.age > 720) && self.common.need(s, now) { self.queue.push(Job::Price(s.clone())); } }
        let Some(v) = self.view.as_mut() else { return };
        // набор модов тот же, но на вещи есть и другие ценные, которых в нём нет: тогда это цена «от»
        // у карты с восемью модами - тоже, если искали без их числа
        let short = v.item.category(&self.db) == "map.waystone" && v.rows.list.iter().any(|x| x.label == "Modifiers" && !x.on && x.val >= Some(8.0));
        v.least = known.as_ref().map_or(false, |k| k.weaker || short || rows::refine(&mut v.rows.clone(), &v.item, &self.db, look(&self.model, &self.taste, &self.others, &v.item, &self.db), k.total));
        v.known = known.map(|k| (k.price, k.age, k.people));
        // галочки поменяли: цена на экране относится к прежним. Для новых уже есть своя - показываем её
        if v.phase == Phase::Idle && v.known.is_some() { v.verdict = None; v.verdict_age = None; }
    }

    /// Игрок сам нажал «искать»: запоминаем, какие моды он включил и выключил против предложенного.
    fn notice(&mut self, out: &mut Vec<Cmd>) {
        let Some(v) = self.view.as_mut().filter(|v| v.page == Page::Item && !v.item.unidentified && v.item.rarity != Rarity::Currency) else { return };
        let kind = memory::kind(&v.item, &self.db);
        let (first, mut new) = (!std::mem::replace(&mut v.noted, true), false);
        for (i, x) in v.rows.list.iter().enumerate() {
            let was = v.auto.get(i).copied().unwrap_or(x.on);
            let Some(k) = memory::key(x, &self.db) else { continue };
            // согласился с предложенным - слабый знак, снял мод после пустого поиска - тоже: просто искал шире
            let w = if was == x.on { if first && x.on { 0.05 } else { continue } } else if was && v.empty { 0.5 } else { 1.0 };
            self.taste.add(&kind, &k, x.on, memory::force(x, &v.item, &self.db), w); new = true;
        }
        if v.auto_base != v.rows.base_on { self.taste.add(&kind, "base", v.rows.base_on, 1.0, 1.0); new = true; }
        v.auto = v.rows.list.iter().map(|x| x.on).collect(); v.auto_base = v.rows.base_on;
        if new { out.push(Cmd::Save(16)); }
    }

    /// Игрок решил, делиться ли проверками. Отказ стирает и то, что уже отправлено.
    fn agree(&mut self, yes: bool) -> Vec<Cmd> {
        self.held.clear(); self.queue.retain(|j| !matches!(j, Job::Share(..) | Job::Price(_)));
        if !yes {
            let id = std::mem::take(&mut self.cfg.id);
            // номер держим, пока приёмник не подтвердит, что всё стёр: обещание должно пережить и обрыв связи, и перезапуск
            if self.cfg.share == 1 && !id.is_empty() { self.cfg.gone.push(id); if self.cfg.gone.len() > 1000 { self.cfg.gone.remove(0); } self.ask_forget(); }
            self.cfg.share = 2;
            self.common.clear();
            return vec![Cmd::Save(1)];
        }
        // каждый раз новый номер: с прежним отправленным его не связать
        self.seed = (self.seed ^ self.clock).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(23) ^ self.seed;
        self.cfg.id = format!("{:016x}", self.seed.max(1));
        self.cfg.share = 1;
        vec![Cmd::Save(1), Cmd::Backfill]
    }
    /// Посылка в очередь. Приёмник молчит неделями - старые выбрасываем, память не бесконечна.
    fn send(&mut self, b: String) {
        while self.queue.iter().filter(|j| matches!(j, Job::Share(..))).count() >= 150 { if let Some(i) = self.queue.iter().position(|j| matches!(j, Job::Share(..))) { self.queue.remove(i); } }
        self.queue.push(Job::Share(b, 0));
    }
    fn ask_forget(&mut self) {
        if self.cfg.hub.is_empty() { return; }
        for g in self.cfg.gone.clone() { if !self.queue.iter().chain(self.running.iter().map(|r| &r.1)).any(|j| matches!(j, Job::Forget(x) if *x == g)) { self.queue.push(Job::Forget(g)); } }
    }
    /// Адрес общей базы из подписанной сводки; пустой - базы пока нет.
    pub fn set_hub(&mut self, url: &str) -> Vec<Cmd> {
        if self.cfg.hub == url { return vec![]; }
        self.cfg.hub = url.into();
        // собранное для прежнего адреса новому не отдаём
        self.held.clear(); self.common.clear(); self.hub_until = 0;
        self.queue.retain(|j| !matches!(j, Job::Share(..) | Job::Price(_) | Job::Forget(_)));
        // окно уже открыто - вопрос появится прямо в нём, а не при следующей вещи
        let ask = self.asking();
        if let Some(v) = self.view.as_mut() { if ask { v.strip = Strip::Ask; return vec![Cmd::Save(1), Cmd::Redraw]; } if v.strip == Strip::Ask { v.strip = Strip::None; } }
        vec![Cmd::Save(1)]
    }
    /// Проверки, накопленные до согласия: `checks` - файл проверок, `pages` - минута и ответ трейда с лотами из своей базы.
    pub fn backfill(&mut self, checks: &str, mut pages: Vec<(u32, String)>) -> Vec<Cmd> {
        // пока файлы читались, игрок мог передумать
        if self.cfg.share != 1 || self.cfg.id.is_empty() || self.cfg.hub.is_empty() { return vec![]; }
        let now = self.clock / 1000;
        let mut pack: Vec<String> = Vec::new();
        let mut size = 0;
        let last: Vec<Past> = checks.lines().rev().filter_map(Past::read).filter(|p| p.time <= now && now - p.time < 13 * 86_400).take(400).collect();
        let minutes: Vec<u64> = last.iter().map(|p| p.time / 60).collect();
        for p in last.into_iter().rev() {
            let Some(s) = Sign::read(p.league, p.body) else { continue };
            // лоты записаны той же минутой; если в неё попало две проверки, чьи они - уже не узнать
            let lots = if minutes.iter().filter(|m| **m == p.time / 60).count() == 1 && pages.iter().filter(|x| x.0 as u64 == p.time / 60).count() == 1 { pages.iter().position(|x| x.0 as u64 == p.time / 60).map_or(String::new(), |i| share::slim(&pages.swap_remove(i).1)) } else { String::new() };
            let good = p.miss == 0 && !p.wide && !s.partial;
            let one = share::check(p.time, p.league, &s, &p.price(), p.total, good, &p.text, p.body, &[], &lots);
            // посылки держим маленькими: часть провайдеров рвёт длинные передачи
            if size + one.len() > 12_000 && !pack.is_empty() { self.send(share::parcel(&self.cfg.id, &pack)); pack.clear(); size = 0; }
            size += one.len(); pack.push(one);
            if pack.len() == 25 { self.send(share::parcel(&self.cfg.id, &pack)); pack.clear(); size = 0; }
        }
        if !pack.is_empty() { self.send(share::parcel(&self.cfg.id, &pack)); }
        self.pump(self.clock)
    }

    fn back(&mut self) -> Vec<Cmd> {
        let v = self.view.as_mut().unwrap();
        if v.item.base.is_empty() { return vec![Cmd::Hide]; }
        v.page = Page::Item;
        vec![Cmd::Redraw]
    }
    pub fn open_history(&mut self, now: u64) {
        if self.view.is_none() { self.view = Some(self.blank(Page::History)); }
        let rows = self.history.iter().map(|h| HistRow { age_min: (now.saturating_sub(h.time) / 60_000) as u32, ..h.row.clone() }).collect();
        let v = self.view.as_mut().unwrap();
        v.page = Page::History; v.history = rows;
    }
    pub fn open_settings(&mut self) { let s = self.settings(false); let mut v = self.view.take().unwrap_or_else(|| self.blank(Page::Settings)); v.page = Page::Settings; v.settings = s; self.view = Some(v); }

    fn set(&mut self, i: u8) -> Vec<Cmd> {
        let mut o = vec![Cmd::Save(if i == 9 { 2 } else { 1 })];
        match i {
            0 => { let s = self.settings(true); self.view.as_mut().unwrap().settings = s; return vec![Cmd::CaptureKey]; }
            1 => self.cfg.mini = match self.cfg.mini.as_str() { "Ctrl+`" => "Shift+`".into(), "Shift+`" => "Alt+`".into(), "Alt+`" => "-".into(), _ => "Ctrl+`".to_string() },
            2 => { let v = self.view.as_mut().unwrap(); v.menu = Some(3); return vec![]; }
            3 => self.cfg.auto = !self.cfg.auto,
            4 => self.cfg.scale = if self.cfg.scale >= 1.45 { 0.8 } else { ((self.cfg.scale + 0.1) * 10.0).round() / 10.0 },
            5 => self.cfg.lang = if self.cfg.lang == Lang::Ru { Lang::En } else { Lang::Ru },
            6 => self.cfg.restore = !self.cfg.restore,
            7 => { self.cfg.autostart = !self.cfg.autostart; o.push(Cmd::Autostart(self.cfg.autostart)); }
            8 => self.cfg.focus = !self.cfg.focus,
            10 => { self.cfg.update = !self.cfg.update; self.update_at = 0; }
            11 => { return vec![Cmd::Update(true)]; }
            12 => { return vec![Cmd::Open(crate::update::HOME.into())]; }
            13 => { let yes = self.cfg.share != 1; o.extend(self.agree(yes)); if let Some(v) = self.view.as_mut() { if v.strip == Strip::Ask { v.strip = Strip::None; } } }
            _ => { self.learned = Learned::default(); self.memory.clear(); self.taste = Taste::default(); self.history.clear(); o.push(Cmd::Forget); }
        }
        let s = self.settings(false);
        let l = self.cfg.lang;
        if let Some(v) = self.view.as_mut() { v.settings = s; v.lang = l; }
        o
    }
    pub fn key_chosen(&mut self, name: &str) -> Vec<Cmd> { self.cfg.key = name.into(); let s = self.settings(false); if let Some(v) = self.view.as_mut() { v.settings = s; } vec![Cmd::Save(1), Cmd::Redraw] }

    /// Символ в поле «от/до»: цифры, точка, минус, стирание, ввод.
    pub fn typed(&mut self, c: char, now: u64) -> Vec<Cmd> {
        self.clock = now;
        let Some(v) = self.view.as_mut() else { return vec![] };
        let Some(e) = v.edit.as_mut() else { return vec![] };
        match c {
            '0'..='9' if e.text.len() < 8 => e.text.push(c),
            '.' if !e.text.contains('.') && e.text.len() < 8 => e.text.push('.'),
            '-' if e.text.is_empty() => e.text.push('-'),
            '\u{8}' => { if e.text.pop().is_none() { let (r, m) = (e.row, e.max); let x = &mut v.rows.list[r]; if m { x.max = None } else { x.min = None } } }
            '\r' => { commit(v); let mut o = vec![Cmd::Keys(false)]; self.relax = 0; self.notice(&mut o); o.extend(self.start_search(now)); return o; }
            '\u{1b}' => { v.edit = None; return vec![Cmd::Keys(false), Cmd::Redraw]; }
            '\t' => { let (r, m) = (e.row, e.max); commit(v); v.edit = Some(Edit { row: r, max: !m, text: String::new() }); }
            _ => return vec![],
        }
        self.hint();
        vec![Cmd::Redraw]
    }

    pub fn wheel(&mut self, x: f32, y: f32, up: bool, now: u64) -> Vec<Cmd> {
        self.clock = now;
        let a = self.at(x, y);
        let over_list = self.hits.iter().any(|(r, k)| *k == Act::Lots && x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3);
        let Some(v) = self.view.as_mut() else { return vec![] };
        if v.page == Page::History { v.hist_scroll = (v.hist_scroll + if up { -3.0 } else { 3.0 }).clamp(0.0, (v.history.len() as f32 - 16.0).max(0.0)); return vec![Cmd::Redraw]; }
        if v.page != Page::Item { return vec![]; }
        if over_list {
            let h = self.hits.iter().find(|h| h.1 == Act::Lots).map_or(0.0, |h| h.0 .3);
            let lim = (v.lots.len() as f32 * 32.0 - h).max(0.0);
            v.scroll = (v.scroll + if up { -64.0 } else { 64.0 }).clamp(0.0, lim);
            let mut o = vec![Cmd::Redraw];
            // долистали до конца - подгружаем следующую десятку
            let c = self.cache.iter().find(|c| Some(&c.ask) == self.asked.as_ref());
            if let (false, true, Some(c)) = (up, v.scroll >= lim && v.phase == Phase::Done && v.lots.len() < 60, c) {
                if c.taken < c.ids.len() && !self.queue.iter().chain(self.running.iter().map(|r| &r.1)).any(|j| matches!(j, Job::Fetch { .. })) {
                    self.queue.push(next_page(c, self.gen));
                    o.extend(self.pump(now));
                }
            }
            return o;
        }
        let i = match a { Act::Row(i) | Act::Input(i, _) => i, _ => return vec![] };
        let r = &mut v.rows.list[i];
        // номер украденного мода - не ролл, крутить его нельзя
        let Some(val) = r.val.filter(|_| !rows::coded(r)) else { return vec![] };
        let step = if val.abs() < 3.0 { 0.1 } else if val.abs() < 20.0 { 1.0 } else { (val.abs() * 0.05).max(1.0) };
        let d = if up { step } else { -step };
        let to_max = matches!(a, Act::Input(_, true)) || (r.lower && !matches!(a, Act::Input(_, false)));
        let f = if to_max { &mut r.max } else { &mut r.min };
        let n = f.unwrap_or(val) + d;
        *f = Some(if val.abs() < 3.0 { (n * 10.0).round() / 10.0 } else { n.round() });
        v.rows.enable(i);
        self.edited();
        vec![Cmd::Redraw]
    }

    pub fn hotkey_again(&mut self, now: u64) -> Vec<Cmd> { match self.view.as_ref() { Some(v) if v.phase == Phase::Idle && v.item.rarity != Rarity::Currency => self.act(Act::Search, now), _ => vec![Cmd::Hide] } }

    pub fn hide(&mut self) { if self.strip == Strip::News && self.view.is_some() { self.strip = Strip::None; } self.view = None; self.hits = Vec::new(); self.gen += 1; self.queue.retain(|j| !j.trade()); self.fonts.trim(); }

    /// Холст и настоящий масштаб: он меньше запрошенного, если окно иначе не поместилось бы на экран.
    pub fn draw(&mut self, scale: f32, max_h: f32) -> Option<(Canvas, f32)> {
        let v = self.view.as_mut()?;
        v.side = self.side;
        let (c, h, s) = v.render(&mut self.fonts, &self.icons, scale, max_h);
        self.hits = h;
        Some((c, s))
    }
    /// Попадает ли точка в нарисованное (координаты главного окна без масштаба).
    pub fn inside(&self, x: f32, y: f32) -> bool {
        let Some(v) = &self.view else { return false };
        v.panels.iter().any(|r| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3) || self.at(x, y) != Act::None
    }
    pub fn note(&mut self, bad: bool, scale: f32) -> Canvas { View::note(t(self.cfg.lang, if bad { W::no_copy } else { W::no_item }), &mut self.fonts, &self.icons, scale) }
    pub fn tag(&mut self, scale: f32) -> Option<Canvas> { let v = self.view.as_ref()?; Some(v.tag(&mut self.fonts, &self.icons, scale)) }
}

/// Всё, что известно о таких вещах: модель, частоты модов и привычки самого игрока.
fn look<'a>(m: &'a Model, t: &'a Taste, o: &'a Taste, it: &Item, db: &Db) -> Look<'a> { Look { own: Some(t), all: Some(o).filter(|o| !o.map.is_empty()), ..m.look(it, db) } }

fn day(now: u64) -> u32 { (now / 86_400_000) as u32 }

/// Следующая десятка лотов по уже найденным номерам.
fn next_page(c: &Cached, gen: u32) -> Job { Job::Fetch { gen, ver: c.ver, again: false, qid: c.qid.clone(), ids: c.ids[c.taken..].iter().take(10).cloned().collect() } }
/// Показывает в окне ответ трейда из памяти.
fn show(v: &mut View, c: &Cached, now: u64) { v.lots = c.lots.clone(); v.total = c.total; v.verdict = trade::verdict(&v.lots, v.total); v.verdict_age = Some((now.saturating_sub(c.time) / 60_000) as u32); v.phase = Phase::Done; }

fn commit(v: &mut View) {
    let Some(e) = v.edit.take() else { return };
    if let Ok(n) = e.text.parse::<f32>() { let r = &mut v.rows.list[e.row]; if e.max { r.max = Some(n) } else { r.min = Some(n) } }
}

/// Выбирает для поиска то, что по оценке сильнее всего держит цену, и проставляет множители у строк.
pub fn apply_guess(r: &mut Rows, it: &Item, g: &crate::estimate::Guess, db: &Db, k: &Known, model: &Model, look: Look) {
    let mult = |id: u16| g.parts.iter().find(|p| p.0 == id).map_or(1.0, |p| p.1);
    // Карту ищем по тем числам, которые делают её цену: остальные только сузят поиск. Дешёвой карте цену не делает ничего - галочки прежние.
    if it.way.tier > 0 {
        for x in r.list.iter_mut() { if let Some(i) = number(x) { x.mult = mult(PART + i as u16); } }
        let main = |x: &rows::Row| x.mult >= 1.25;
        if r.list.iter().any(main) { for x in r.list.iter_mut().filter(|x| number(x).is_some()) { x.on = main(x); } }
        return;
    }
    // моды, уже учтённые в свойствах и суммах
    let strong: Vec<u16> = r.list.iter().filter(|x| x.covered).map(|x| x.stat).collect();
    for x in r.list.iter_mut() {
        // строка отвечает за все аффиксы, которые в неё сложены
        // множитель считается для аффиксов: имплиситу и порче чужой не приписываем
        let mine = matches!(x.kind, rows::Kind::Explicit | rows::Kind::Fractured | rows::Kind::Desecrated | rows::Kind::Crafted);
        let own: Vec<u16> = it.mods.iter().filter(|m| mine && m.gen != crate::data::Gen::None && !m.hits.is_empty() && m.hits[0].stat == x.stat && (x.kind != rows::Kind::Fractured || m.ty == crate::data::Ty::Fractured) && (x.part == 0 || (x.part == 1) == (m.ty == crate::data::Ty::Fractured))).map(|m| m.group).collect();
        let sum = |j: usize| -> Vec<u16> { it.mods.iter().filter(|m| m.gen != crate::data::Gen::None && m.hits.first().map_or(false, |h| k.sums(h.stat)[j] > 0.0)).map(|m| m.group).collect() };
        let dmg = |f: &dyn Fn(&str) -> bool| -> Vec<u16> { it.mods.iter().filter(|m| m.gen != crate::data::Gen::None && !m.hits.is_empty() && db.stats[m.hits[0].stat as usize].local | (m.hits[0].stat == k.phys_pct) && f(&m.text.to_ascii_lowercase()) || (m.hits.first().map_or(false, |h| [k.add_phys, k.add_fire, k.add_cold, k.add_light].contains(&h.stat)) && f(&m.text.to_ascii_lowercase()))).map(|m| m.group).collect() };
        let mut ids = match x.label.as_str() {
            "DPS" => dmg(&|s| s.contains("damage") || s.contains("attack speed")),
            "Armour" => dmg(&|s| s.contains("armour")), "Evasion Rating" => dmg(&|s| s.contains("evasion")), "Energy Shield" => dmg(&|s| s.contains("energy shield")),
            "Critical Hit Chance" => dmg(&|s| s.contains("critical hit chance")),
            _ if x.stat >= u16::MAX - 5 && x.stat < u16::MAX => sum((u16::MAX - 1 - x.stat) as usize),
            _ if x.stat == rows::ELE => it.mods.iter().filter(|m| m.gen != crate::data::Gen::None && m.hits.first().map_or(false, |h| [k.att_fire, k.att_cold, k.att_light].contains(&h.stat))).map(|m| m.group).collect(),
            _ => own,
        };
        ids.sort_unstable(); ids.dedup();
        // У гибридного мода («урон и меткость») цену держит урон: его учли в DPS, а меткости чужую заслугу не приписываем
        if x.label.is_empty() && x.stat < rows::ELE {
            let me = x.text.clone();
            ids.retain(|i| !it.mods.iter().any(|m| m.group == *i && m.text != me && !m.hits.is_empty() && m.hits[0].stat != x.stat && (strong.contains(&m.hits[0].stat) || (rows::junk(&me) && !rows::junk(&m.text)))));
        }
        x.mult = match ids[..] { [] => 1.0, [i] => mult(i), _ => model.without(it, db, k, &ids) }.clamp(0.01, 999.0);
    }
    rows::pick(r, it, db, look);
}

#[cfg(test)]
mod tests {
    use super::*;
    const T0: u64 = 1_798_320_600_000;
    fn item(n: &str) -> String { std::fs::read_to_string(format!("{}/tests/items/{n}.txt", env!("CARGO_MANIFEST_DIR"))).unwrap() }
    /// Логику проверяем на неизменной оценке: рабочая переучивается каждый день, и её выбор модов меняется.
    fn app() -> App { let mut a = App::new(Config::default()); a.model = Model::read(include_bytes!("../tests/model/model.bin"), &a.db).unwrap(); a.model.freq = crate::freq::Freq::read(include_bytes!("../tests/model/freq.bin")).unwrap(); a.ninja = Ninja { league: LEAGUE.into(), time: T0 / 1000, ex: 360.0, chaos: 25.0, ..Ninja::default() }; a.asked_leagues = true; a }
    fn http<'a>(c: &'a [Cmd], w: &str) -> Option<(u32, &'a str, Option<&'a str>)> { c.iter().find_map(|x| match x { Cmd::Http { id, url, body } if url.contains(w) => Some((*id, url.as_str(), body.as_deref())), _ => None }) }
    fn none(_: &str) -> String { String::new() }
    const EMPTY: &str = r#"{"id":"q1","total":0,"result":[]}"#;

    #[test]
    fn no_request_until_asked() {
        // цена без запроса: само нажатие клавиши трейд не трогает
        let mut a = app();
        let c = a.on_item(&item("HighDamageRareItem"), T0);
        assert!(http(&c, "/search/").is_none() && http(&c, "/fetch/").is_none());
        assert!(c.contains(&Cmd::Redraw));
        // второе нажатие на той же вещи - поиск
        assert!(a.same_item(&item("HighDamageRareItem")));
        assert!(http(&a.hotkey_again(T0 + 10), "/search/poe2/Conquerors%20of%20Wraeclast").is_some());
    }

    #[test]
    fn two_azmeri_mods_on_one_tablet() {
        // жалоба игрока: другие чекеры ищут не тот из двух модов с одинаковым текстом. Предмет - настоящий лот
        let mut a = app();
        a.on_item(&item("AzmeriTablet"), T0);
        let v = a.view.as_mut().unwrap();
        assert_eq!((v.item.base.as_str(), v.item.uses), ("Overseer Tablet", Some(2)));
        for r in v.rows.list.iter_mut().filter(|r| r.text.contains("Azmeri")) { r.on = true; }
        let c = a.act(Act::Search, T0);
        let b = http(&c, "/search/").unwrap().2.unwrap();
        assert!(b.contains(r#"{"id":"explicit.stat_358129101","value":{"min":1}}"#), "префикс Azmeri's: {b}");
        assert!(b.contains(r#"{"id":"explicit.stat_775597083","value":{"min":2}}"#), "суффикс of Wisps: {b}");
        assert!(b.contains(r#""type":"Overseer Tablet""#) && b.contains(r#"{"id":"pseudo.pseudo_number_of_uses_remaining","value":{"min":2}}"#), "{b}");
    }

    #[test]
    fn empty_result_allows_one_missing_mod_then_two() {
        let mut a = app();
        a.cfg.relax = true;
        a.on_item(&item("HighDamageRareItem"), T0);
        // выбираем побольше модов, как это сделал бы игрок
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if r.kind == rows::Kind::Explicit && !r.alt && !r.hidden { r.on = true; } }
        let n = a.view.as_ref().unwrap().rows.mods_on();
        assert!(n >= 3);
        let c = a.act(Act::Search, T0);
        let (id, _, b1) = http(&c, "/search/").unwrap();
        assert!(b1.unwrap().contains("\"min\":1507") && !b1.unwrap().contains("\"count\""), "{b1:?}");
        // пусто: одним запросом ищем «не хватает любого одного», числа на 10% слабее
        let c = a.reply(id, 200, &none, EMPTY, T0 + 300);
        let (id, _, b2) = http(&c, "/search/").expect("второй поиск");
        let b2 = b2.unwrap().to_string();
        assert!(b2.contains(&format!("\"type\":\"count\",\"value\":{{\"min\":{}}}", n - 1)) && b2.contains("\"min\":1357"), "{b2}");
        assert!(!b2.contains("6.3"), "уровни умений не бывают дробными: {b2}");
        assert!(crate::json::J::parse(&b2).is_some());
        let c = a.reply(id, 200, &none, EMPTY, T0 + 600);
        let (id, _, b3) = http(&c, "/search/").expect("третий поиск");
        assert!(b3.unwrap().contains(&format!("\"count\",\"value\":{{\"min\":{}}}", n - 2)), "{b3:?}");
        // больше двух лишних запросов на вещь программа сама не тратит
        let c = a.reply(id, 200, &none, EMPTY, T0 + 900);
        assert!(http(&c, "/search/").is_none());
        let v = a.view.as_ref().unwrap();
        assert!(v.phase == Phase::Done && v.miss == 2 && v.widened && v.can_drop == (n > 2));
    }

    #[test]
    fn auto_loosening_can_be_switched_off() {
        let mut a = app();
        a.on_item(&item("HighDamageRareItem"), T0);
        assert!(!a.cfg.relax, "по умолчанию лишних запросов нет");
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if r.kind == rows::Kind::Explicit && !r.alt && !r.hidden { r.on = true; } }
        let id = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        let c = a.reply(id, 200, &none, EMPTY, T0 + 300);
        assert!(http(&c, "/search/").is_none(), "сам ничего не ослабляет");
        let v = a.view.as_ref().unwrap();
        assert!(v.phase == Phase::Done && v.miss == 0 && v.can_drop);
        // повтор того же поиска берётся из памяти, запроса нет
        assert!(http(&a.act(Act::Search, T0 + 350), "/search/").is_none());
        assert_eq!(a.view.as_ref().unwrap().phase, Phase::Done);
        // кнопка в пустом списке - ровно один запрос, без одного мода
        assert!(http(&a.act(Act::DropNext, T0 + 400), "/search/").unwrap().2.unwrap().contains("\"count\""));
        assert_eq!(a.view.as_ref().unwrap().miss, 1);
    }

    #[test]
    fn refresh_repeats_the_same_question_once() {
        let mut a = app();
        a.on_item(&item("HighDamageRareItem"), T0);
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if r.kind == rows::Kind::Explicit && !r.alt && !r.hidden { r.on = true; } }
        let id = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        assert!(http(&a.act(Act::Again, T0 + 50), "/search/").is_none(), "пока ищем, второй запрос не шлём");
        assert!(!a.waiting());
        a.reply(id, 200, &none, EMPTY, T0 + 300);
        let (id, _, b) = http(&a.act(Act::DropNext, T0 + 5_000), "/search/").map(|x| (x.0, 0, x.2.unwrap().to_string())).unwrap();
        a.reply(id, 200, &none, EMPTY, T0 + 5_300);
        // «обновить» не сбрасывает разрешённую нехватку мода: ровно один запрос с тем же вопросом
        let c = a.act(Act::Again, T0 + 20_000);
        assert_eq!(http(&c, "/search/").unwrap().2.unwrap(), b);
        assert_eq!(c.iter().filter(|x| matches!(x, Cmd::Http { .. })).count(), 1);
        assert_eq!(a.view.as_ref().unwrap().miss, 1);
    }

    #[test]
    fn pause_is_remembered_and_explained() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let id = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        let id = http(&a.reply(id, 200, &none, r#"{"id":"q","total":3,"result":["aa","bb"]}"#, T0 + 200), "/fetch/").unwrap().0;
        // сайт отказал уже на лотах: запоминаем срок, говорим, что это просьба сайта
        let c = a.reply(id, 429, &|h| if h == "Retry-After" { "300".into() } else { String::new() }, "", T0 + 400);
        assert!(c.contains(&Cmd::Save(1)) && a.cfg.wait_until > T0 + 299_000);
        assert!(a.view.as_ref().unwrap().ban && matches!(a.view.as_ref().unwrap().phase, Phase::Wait(_)));
        // после перезапуска поиск не уходит раньше срока
        let mut b = app();
        b.cfg.wait_until = a.cfg.wait_until;
        b.restore(T0 + 10_000);
        b.on_item(&item("RareItem"), T0 + 10_000);
        assert!(http(&b.act(Act::Search, T0 + 10_000), "/search/").is_none());
        assert!(http(&b.pump(T0 + 302_000), "/search/").is_some());
        // а своя пауза, чтобы не заблокировали, подписана иначе
        let mut o = app();
        for i in 0..5 { o.on_item(&item("RareItem").replace("36-61", &format!("{}-{}", 30 + i * 9, 61 + i * 9)), T0 + i * 100); if let Some(x) = http(&o.act(Act::Search, T0 + i * 100), "/search/") { let id = x.0; o.reply(id, 200, &none, EMPTY, T0 + i * 100 + 50); } }
        let v = o.view.as_ref().unwrap();
        assert!(!v.ban && matches!(v.phase, Phase::Wait(s) if s <= 11), "{:?}", v.phase);
    }

    const FOUND: &str = r#"{"id":"q","total":30,"result":["i01","i02","i03","i04","i05","i06","i07","i08","i09","i10","i11","i12"]}"#;
    fn lots(name: &str, n: usize) -> String { let one: Vec<String> = (0..n).map(|i| format!(r#"{{"id":"{name}{i}","listing":{{"price":{{"amount":{},"currency":"divine"}},"account":{{"name":"{name}{i}#1"}},"indexed":"2026-12-26T18:00:00Z"}},"item":{{"typeLine":"Rider Bow","ilvl":80}}}}"#, i + 1)).collect(); format!(r#"{{"result":[{}]}}"#, one.join(",")) }
    fn asks(c: &[Cmd]) -> (usize, usize) { let n = |w: &str| c.iter().filter(|x| matches!(x, Cmd::Http { url, .. } if url.contains(w))).count(); (n("/search/"), n("/fetch/")) }

    #[test]
    fn reopening_the_window_reuses_the_answer_on_its_way() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let s1 = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        // закрыли и открыли, пока ответа нет: второго поиска не будет, а ответ первого покажем
        a.hide();
        a.on_item(&item("RareItem"), T0 + 100);
        assert_eq!(asks(&a.act(Act::Search, T0 + 120)), (0, 0));
        assert_eq!(a.view.as_ref().unwrap().phase, Phase::Busy);
        let c = a.reply(s1, 200, &none, FOUND, T0 + 300);
        assert_eq!(asks(&c), (0, 1));
        let f1 = http(&c, "/fetch/").unwrap().0;
        // то же самое, пока грузятся лоты
        a.hide();
        a.on_item(&item("RareItem"), T0 + 350);
        assert_eq!(asks(&a.act(Act::Search, T0 + 360)), (0, 0));
        a.reply(f1, 200, &none, &lots("a", 10), T0 + 500);
        let v = a.view.as_ref().unwrap();
        assert!(v.phase == Phase::Done && v.lots.len() == 10 && v.total == 30);
    }

    #[test]
    fn late_answers_are_kept_for_the_way_back() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let s1 = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        // ушли к другой вещи: запоздавший ответ не показываем и лоты по нему не грузим
        a.on_item(&item("WandRareItem"), T0 + 100);
        assert_eq!(asks(&a.reply(s1, 200, &none, FOUND, T0 + 300)), (0, 0));
        assert_eq!(a.view.as_ref().unwrap().phase, Phase::Idle);
        // вернулись: поиск уже был, нужна только страница лотов
        a.on_item(&item("RareItem"), T0 + 5_000);
        let c = a.act(Act::Search, T0 + 5_000);
        assert_eq!(asks(&c), (0, 1));
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("a", 10), T0 + 5_200);
        // и ещё раз: всё уже в памяти, а прокрутка до конца догружает остаток
        a.on_item(&item("WandRareItem"), T0 + 6_000);
        assert_eq!(asks(&a.on_item(&item("RareItem"), T0 + 7_000)), (0, 0));
        assert_eq!((a.view.as_ref().unwrap().phase.clone(), a.view.as_ref().unwrap().lots.len()), (Phase::Done, 10));
        a.draw(1.0, 900.0);
        let r = a.hits.iter().find(|h| h.1 == Act::Lots).unwrap().0;
        let mut c = Vec::new();
        for i in 0..12 { c.extend(a.wheel(r.0 + 5.0, r.1 + 5.0, false, T0 + 7_100 + i)); }
        assert_eq!(asks(&c), (0, 1));
        assert!(http(&c, "/fetch/").unwrap().1.contains("i11,i12"));
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("b", 2), T0 + 7_400);
        assert_eq!(a.view.as_ref().unwrap().lots.len(), 12);
        for i in 0..12 { assert_eq!(asks(&a.wheel(r.0 + 5.0, r.1 + 5.0, false, T0 + 7_500 + i)), (0, 0), "грузить больше нечего"); }
    }

    #[test]
    fn refresh_while_a_page_is_loading() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let c = a.act(Act::Search, T0);
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, T0 + 200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("a", 10), T0 + 400);
        a.draw(1.0, 900.0);
        let r = a.hits.iter().find(|h| h.1 == Act::Lots).unwrap().0;
        let mut c = Vec::new();
        for i in 0..12 { c.extend(a.wheel(r.0 + 5.0, r.1 + 5.0, false, T0 + 500 + i)); }
        let page = http(&c, "/fetch/").unwrap().0;
        // вторая десятка в пути, а игрок жмёт «обновить»: один новый поиск, старая страница в новый список не попадает
        let c = a.act(Act::Again, T0 + 600);
        assert_eq!(asks(&c), (1, 0));
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, T0 + 800);
        // лоты новой выдачи ждут, пока вернётся старая страница: одновременно в пути только одна загрузка
        assert_eq!(asks(&c), (0, 0));
        let c = a.reply(page, 200, &none, &lots("old", 2), T0 + 900);
        assert!(a.view.as_ref().unwrap().lots.is_empty() && asks(&c) == (0, 1));
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("new", 10), T0 + 1_100);
        let v = a.view.as_ref().unwrap();
        assert!(v.phase == Phase::Done && v.lots.len() == 10 && v.lots.iter().all(|l| l.account.starts_with("new")));
    }

    #[test]
    fn page_on_its_way_reaches_the_reopened_window() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let c = a.act(Act::Search, T0);
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, T0 + 200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("a", 10), T0 + 400);
        a.draw(1.0, 900.0);
        let r = a.hits.iter().find(|h| h.1 == Act::Lots).unwrap().0;
        let mut c = Vec::new();
        for i in 0..12 { c.extend(a.wheel(r.0 + 5.0, r.1 + 5.0, false, T0 + 500 + i)); }
        a.hide();
        a.on_item(&item("RareItem"), T0 + 600);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("b", 2), T0 + 800);
        assert_eq!(a.view.as_ref().unwrap().lots.len(), 12);
    }

    #[test]
    fn switching_league_back_and_forth_costs_one_search_each() {
        let mut a = app();
        a.leagues = vec![LEAGUE.into(), "Standard".into()];
        a.on_item(&item("RareItem"), T0);
        let c = a.act(Act::Search, T0);
        a.reply(http(&c, "/search/").unwrap().0, 200, &none, EMPTY, T0 + 200);
        let c = a.act(Act::Pick(3, 1), T0 + 1_000);
        assert!(http(&c, "/search/poe2/Standard").is_some() && asks(&c) == (1, 0));
        a.reply(http(&c, "/search/").unwrap().0, 200, &none, EMPTY, T0 + 1_200);
        assert_eq!(asks(&a.act(Act::Pick(3, 0), T0 + 2_000)), (0, 0), "про прежнюю лигу ответ уже есть");
        // повтор поиска ждёт паузы, а игрок меняет лигу: старая работа на трейд не уходит
        let c = a.act(Act::Again, T0 + 3_000);
        a.reply(http(&c, "/search/").unwrap().0, 429, &|h| if h == "Retry-After" { "10".into() } else { String::new() }, "", T0 + 3_100);
        let c = a.act(Act::Pick(3, 1), T0 + 20_000);
        assert!(c.iter().all(|x| !matches!(x, Cmd::Http { url, .. } if url.contains("/search/poe2/Conq"))), "{c:?}");
    }

    #[test]
    fn longest_pause_wins() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let s = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        let long = |h: &str| match h { "Retry-After" => "2".into(), "X-Rate-Limit-Ip" => "30:300:1800".into(), "X-Rate-Limit-Ip-State" => "31:300:1800".into(), _ => String::new() };
        a.reply(s, 429, &long, "", T0 + 100);
        assert!(a.cfg.wait_until >= T0 + 1_800_000 && a.fetch.until == a.search.until);
        // и две часа паузы переживают перезапуск
        let mut b = app();
        b.cfg.wait_until = T0 + 7_200_500;
        b.restore(T0);
        assert_eq!(b.search.until, T0 + 7_200_500);
    }

    #[test]
    fn refresh_button_gets_prices_as_of_now() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let c = a.act(Act::Search, T0);
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, T0 + 200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("old", 10), T0 + 400);
        assert_eq!(a.view.as_ref().unwrap().verdict_age, None, "только что получено - возраст не пишем");
        // через четыре минуты та же вещь: цены из памяти, и это видно
        let t = T0 + 240_500;
        assert_eq!(asks(&a.on_item(&item("RareItem"), t)), (0, 0));
        assert_eq!((a.view.as_ref().unwrap().verdict_age, a.view.as_ref().unwrap().lots.len()), (Some(4), 10));
        // догрузка второй страницы не выдаёт старые цены за свежие
        a.draw(1.0, 900.0);
        let r = a.hits.iter().find(|h| h.1 == Act::Lots).unwrap().0;
        let mut c = Vec::new();
        for i in 0..12 { c.extend(a.wheel(r.0 + 5.0, r.1 + 5.0, false, t + 100 + i)); }
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("p2", 2), t + 500);
        assert_eq!((a.view.as_ref().unwrap().verdict_age, a.view.as_ref().unwrap().lots.len()), (Some(4), 12));
        // «обновить» находится там, где нарисована, и шлёт ровно один новый поиск
        a.draw(1.0, 900.0);
        let r = a.hits.iter().find(|h| h.1 == Act::Again).unwrap().0;
        let c = a.click(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, t + 1_000);
        assert_eq!(asks(&c), (1, 0));
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, t + 1_200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("new", 10), t + 1_400);
        let v = a.view.as_ref().unwrap();
        assert!(v.verdict_age.is_none() && v.lots.len() == 10 && v.lots.iter().all(|l| l.account.starts_with("new")));
        // пустой ответ из памяти тоже подписан, и обновить его можно так же
        a.on_item(&item("WandRareItem"), t + 60_000);
        let c = a.act(Act::Search, t + 60_000);
        a.reply(http(&c, "/search/").unwrap().0, 200, &none, EMPTY, t + 60_200);
        a.on_item(&item("WandRareItem"), t + 180_300);
        assert_eq!(asks(&a.act(Act::Search, t + 180_300)), (0, 0));
        assert_eq!(a.view.as_ref().unwrap().verdict_age, Some(2));
        assert_eq!(asks(&a.act(Act::Again, t + 181_000)), (1, 0));
    }

    #[test]
    fn too_wide_search_says_so_and_can_be_refined() {
        let mut a = app();
        a.on_item(&item("HighDamageRareItem"), T0);
        // искали только по урону, а у вещи есть +7 к умениям: восемь тысяч лотов, самые дешёвые хуже нашей
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if matches!(r.q, Q::Stat(_)) { r.on = false; } }
        let many = r#"{"id":"q","total":8335,"result":["i01","i02","i03"]}"#;
        let c = a.act(Act::Search, T0);
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, many, T0 + 200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("a", 10), T0 + 400);
        let v = a.view.as_ref().unwrap();
        assert!(v.loose && v.verdict.is_some());
        assert!(a.learned.rec.is_empty(), "по заниженной цене оценку не учим");
        let before = v.rows.mods_on();
        a.draw(1.0, 900.0);
        // кнопка «Уточнить»: один новый поиск, модов больше
        let r = a.hits.iter().find(|h| h.1 == Act::Refine).unwrap().0;
        let c = a.click(r.0 + 5.0, r.1 + 5.0, T0 + 5_000);
        assert_eq!(asks(&c), (1, 0));
        let v = a.view.as_ref().unwrap();
        assert!(v.rows.mods_on() > before && v.rows.list.iter().any(|r| r.on && r.text.contains("Projectile Skills")));
        assert!(!v.rows.list.iter().any(|r| r.on && rows::junk(&r.text)));
        // обновили широкий поиск, а там пусто: предупреждение о широком поиске не остаётся
        let mut b = app();
        b.on_item(&item("HighDamageRareItem"), T0);
        for r in b.view.as_mut().unwrap().rows.list.iter_mut() { if matches!(r.q, Q::Stat(_)) { r.on = false; } }
        let d = b.act(Act::Search, T0);
        let d = b.reply(http(&d, "/search/").unwrap().0, 200, &none, many, T0 + 200);
        b.reply(http(&d, "/fetch/").unwrap().0, 200, &none, &lots("a", 10), T0 + 400);
        assert!(b.view.as_ref().unwrap().loose);
        let d = b.act(Act::Again, T0 + 9_000);
        b.reply(http(&d, "/search/").unwrap().0, 200, &none, EMPTY, T0 + 9_200);
        assert!(!b.view.as_ref().unwrap().loose && b.view.as_ref().unwrap().phase == Phase::Done);
        // лотов стало мало - уточнять нечего
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, T0 + 5_200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("b", 10), T0 + 5_400);
        assert!(!a.view.as_ref().unwrap().loose);
        // из памяти широкий список помечен так же
        a.on_item(&item("HighDamageRareItem"), T0 + 6_000);
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if matches!(r.q, Q::Stat(_)) { r.on = false; } }
        assert_eq!(asks(&a.act(Act::Search, T0 + 6_100)), (0, 0));
        assert!(a.view.as_ref().unwrap().loose);
    }

    #[test]
    fn pause_after_leaving_the_item_is_not_lost() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let s1 = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        a.hide();
        let c = a.reply(s1, 429, &|h| if h == "Retry-After" { "300".into() } else { String::new() }, "", T0 + 200);
        assert!(c.contains(&Cmd::Save(1)) && a.cfg.wait_until > T0 + 299_000 && !a.waiting());
    }

    #[test]
    fn second_refusal_stops_retrying() {
        let mut a = app();
        let no = |h: &str| if h == "Retry-After" { "60".to_string() } else { String::new() };
        a.on_item(&item("RareItem"), T0);
        let s = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        a.reply(s, 429, &no, "", T0 + 100);
        let s = http(&a.pump(T0 + 61_000), "/search/").unwrap().0;
        a.reply(s, 429, &no, "", T0 + 61_100);
        assert!(!a.waiting() && matches!(a.view.as_ref().unwrap().phase, Phase::Fail(_)));
        assert_eq!(asks(&a.pump(T0 + 900_000)), (0, 0));
    }

    #[test]
    fn copying_something_else_does_not_break_a_search() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let s = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        a.on_item("просто текст", T0 + 50);
        let c = a.reply(s, 200, &none, FOUND, T0 + 200);
        a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &lots("a", 3), T0 + 400);
        assert!(a.view.as_ref().unwrap().phase == Phase::Done && a.view.as_ref().unwrap().lots.len() == 3);
    }

    #[test]
    fn answer_from_the_old_league_is_not_shown() {
        let mut a = app();
        a.asked_leagues = false;
        let l = http(&a.on_item(&item("RareItem"), T0), "/data/leagues").unwrap().0;
        let s = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        a.reply(l, 200, &none, r#"{"result":[{"id":"New League","realm":"poe2"}]}"#, T0 + 100);
        assert_eq!(a.cfg.league, "New League");
        assert_eq!(asks(&a.reply(s, 200, &none, FOUND, T0 + 200)), (0, 0));
        assert_eq!(a.view.as_ref().unwrap().phase, Phase::Idle);
        assert!(http(&a.act(Act::Search, T0 + 300), "/search/poe2/New%20League").is_some(), "в новой лиге спрашиваем заново");
    }

    #[test]
    fn first_search_is_neither_too_narrow_nor_empty() {
        // не больше пяти условий и ни одной бесполезной мелочи: одного запроса должно хватать
        let mut a = app();
        for f in std::fs::read_dir(format!("{}/tests/items", env!("CARGO_MANIFEST_DIR"))).unwrap() {
            let f = f.unwrap().path();
            a.on_item(&std::fs::read_to_string(&f).unwrap(), T0);
            let v = a.view.as_ref().unwrap();
            if v.item.rarity != Rarity::Rare || v.item.unidentified || v.item.category(&a.db) == "map.waystone" { continue; }
            let on: Vec<&rows::Row> = v.rows.list.iter().filter(|r| r.on && !matches!(r.q, Q::Modifiable | Q::Opt(..)) && !matches!(r.label.as_str(), "Rune Sockets" | "Quality")).collect();
            assert!((1..=5).contains(&on.len()), "{f:?}: {:?}", on.iter().map(|r| format!("{} {}", r.label, r.text)).collect::<Vec<_>>());
            assert!(on.iter().all(|r| !rows::junk(&r.text)), "{f:?}: {:?}", on.iter().map(|r| &r.text).collect::<Vec<_>>());
            for i in 1..v.rows.list.len() { assert!(!(v.rows.list[i].alt && v.rows.list[i].on && v.rows.list[i - 1].on), "{f:?}: фрактурный мод и его двойник сразу"); }
        }
    }

    #[test]
    fn every_search_feeds_the_own_base() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let c = a.act(Act::Search, T0);
        let c = a.reply(http(&c, "/search/").unwrap().0, 200, &none, FOUND, T0 + 200);
        let body = lots("a", 10);
        let c = a.reply(http(&c, "/fetch/").unwrap().0, 200, &none, &body, T0 + 400);
        let (pack, check) = c.iter().find_map(|x| if let Cmd::Keep(p, s) = x { Some((p.clone(), s.clone())) } else { None }).expect("запись в базу");
        // две записи подряд читаются обратно, оборванный хвост не мешает
        let mut file = pack.clone(); file.extend(&pack); file.extend(&pack[..9]);
        let back = trade::unpack(&file);
        assert!(back.len() == 2 && back[1] == ((T0 / 60_000) as u32, body));
        let f: Vec<&str> = check.trim_end().split('\t').collect();
        assert_eq!((f.len(), f[1], f[6]), (13, LEAGUE, "30"));
        // новая версия программы пересчитывает поправки по сохранённым вещам и получает то же самое
        let was = a.learned.rec.clone();
        assert_eq!(was.len(), 1);
        a.relearn(&format!("мусор\n{check}{}", check.replace("\t1\t30\t", "\t0\t30\t").replace("\t2\t30\t", "\t0\t30\t")), None);
        assert!(a.learned.rec.len() == 1 && (a.learned.rec[0].y - was[0].y).abs() < 1e-3 && (a.learned.rec[0].real - was[0].real).abs() < 1e-3, "{:?} {was:?}", a.learned.rec);
        assert!(crate::json::J::parse(f[10]).is_some() && f[11].contains("Rider Bow") && check.matches('\n').count() == 1);
    }

    #[test]
    fn fractured_and_ordinary_twin_mods_are_separate_rows() {
        // лук игрока: 164% урона фрактурный и ещё 78% обычный с меткостью
        let mut a = app();
        a.on_item(&item("FracturedPlusSame"), T0);
        let at = |a: &App, t: &str, k: rows::Kind| a.view.as_ref().unwrap().rows.list.iter().position(|r| r.kind == k && r.text.starts_with(t)).unwrap_or_else(|| panic!("нет строки {t}"));
        let q = |a: &App| { let v = a.view.as_ref().unwrap(); trade::query(&v.item, &v.rows, &a.db, v.opts, 0) };
        let (f, two) = (at(&a, "164%", rows::Kind::Fractured), at(&a, "78%", rows::Kind::Explicit));
        let v = a.view.as_ref().unwrap();
        assert!(v.rows.shown(two) && !v.rows.list[two].hidden && v.rows.list[two].tier == "P1" && v.rows.list[f].tier == "P2");
        // один фрактурный и один обычный
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if matches!(r.q, Q::Stat(_)) { r.on = false; } }
        a.act(Act::Row(f), T0); a.act(Act::Row(two), T0);
        assert!(q(&a).contains(r#"{"id":"fractured.stat_1509134228","value":{"min":164}}"#) && q(&a).contains(r#"{"id":"explicit.stat_1509134228","value":{"min":242}}"#), "{}", q(&a));
        // оба обычными: жёлтый снимаем, на его месте появляется такой же обычный
        a.act(Act::Row(f), T0);
        assert!(a.view.as_ref().unwrap().rows.shown(f + 1));
        a.act(Act::Row(f + 1), T0);
        assert!(!q(&a).contains("fractured.") && q(&a).matches("explicit.stat_1509134228").count() == 1 && q(&a).contains(r#"{"id":"explicit.stat_1509134228","value":{"min":242}}"#), "{}", q(&a));
        // и по одному
        a.act(Act::Row(two), T0);
        assert!(q(&a).contains(r#"{"id":"explicit.stat_1509134228","value":{"min":164}}"#));
        // верхняя граница одной части не должна спорить с суммой: общая граница есть, только если задана у обеих
        a.act(Act::Row(two), T0);
        a.view.as_mut().unwrap().rows.list[two].max = Some(100.0);
        assert!(q(&a).matches("explicit.stat_1509134228").count() == 1 && q(&a).contains(r#"{"id":"explicit.stat_1509134228","value":{"min":242}}"#), "{}", q(&a));
        a.view.as_mut().unwrap().rows.list[f + 1].max = Some(200.0);
        assert!(q(&a).contains(r#"{"id":"explicit.stat_1509134228","value":{"min":242,"max":300}}"#), "{}", q(&a));
    }

    #[test]
    fn crafting_base_is_searched_as_a_base() {
        // фрактурный урон и четыре свободных места: это заготовка, а не готовый лук
        let mut a = app();
        a.on_item(&item("FracturedPlusSame"), T0);
        let v = a.view.as_ref().unwrap();
        assert!(v.craft && v.rows.base_on && v.guess.is_none());
        let b = trade::query(&v.item, &v.rows, &a.db, v.opts, 0);
        assert!(b.contains(r#""type":"Obliterator Bow""#) && b.contains(r#"{"id":"fractured.stat_1509134228","value":{"min":164}}"#) && b.contains(r#"{"id":"pseudo.pseudo_number_of_empty_suffix_mods","value":{"min":3}}"#), "{b}");
        assert!(!b.contains("\"dps\"") && !b.contains("empty_prefix"));
        // обычный лук с полным набором модов заготовкой не считается
        a.on_item(&item("FracturedItem"), T0);
        assert!(!a.view.as_ref().unwrap().craft);
    }

    #[test]
    fn valuable_implicit_is_picked_too() {
        // нагрудник игрока: 20% в имплисите и 45% в суффиксе, раньше не выбиралось ни то ни другое
        let mut a = app();
        a.on_item(&item("ImplicitAndSuffix"), T0);
        let v = a.view.as_ref().unwrap();
        assert_eq!(v.rows.list.iter().filter(|r| r.on && r.text.contains("applies to Elemental")).count(), 2);
        assert_eq!(v.rows.list.iter().find(|r| r.kind == rows::Kind::Implicit).unwrap().mult, 1.0, "чужой множитель имплиситу не приписан");
        let b = trade::query(&v.item, &v.rows, &a.db, v.opts, 0);
        assert!(b.contains(r#"{"id":"implicit.stat_3362812763","value":{"min":20}}"#) && b.contains(r#"{"id":"explicit.stat_3362812763","value":{"min":45}}"#), "{b}");
    }

    #[test]
    fn any_mix_of_filters_is_safe() {
        // случайные клики по модам, режимам и числам на всех вещах: ни паники, ни «не числа», фрактурный мод не раздваивается
        let mut a = app();
        let mut z = 12345u32;
        let mut rnd = |n: usize| { z = z.wrapping_mul(1_103_515_245).wrapping_add(12_345); (z >> 16) as usize % n.max(1) };
        for f in std::fs::read_dir(format!("{}/tests/items", env!("CARGO_MANIFEST_DIR"))).unwrap() {
            a.on_item(&std::fs::read_to_string(f.unwrap().path()).unwrap(), T0);
            for _ in 0..60 {
                let n = a.view.as_ref().unwrap().rows.list.len();
                if n == 0 { break; }
                match rnd(6) {
                    0 | 1 => { a.act(Act::Row(rnd(n)), T0); }
                    2 => { a.act(Act::Mode(rnd(4) as u8), T0); }
                    3 => { a.act(Act::Input(rnd(n), rnd(2) == 1), T0); for c in ["99999999", "-5", ".", "0", "\u{8}\u{8}", "-"][rnd(6)].chars() { a.typed(c, T0); } a.typed(['\t', '\u{1b}'][rnd(2)], T0); }
                    4 => { a.act(Act::Base, T0); }
                    _ => { a.act(Act::Hidden, T0); }
                }
                let v = a.view.as_ref().unwrap();
                assert!(v.expect.map_or(true, f32::is_finite), "{:?}", v.expect);
                for i in 1..v.rows.list.len() { assert!(!(v.rows.list[i].alt && v.rows.list[i].on && v.rows.list[i - 1].on)); }
                assert!(crate::json::J::parse(&trade::query(&v.item, &v.rows, &a.db, v.opts, rnd(4))).is_some());
            }
            assert!(a.draw(1.0, 900.0).is_some());
        }
    }

    #[test]
    fn expected_count_follows_the_filters() {
        let mut a = app();
        a.on_item(&item("HighDamageRareItem"), T0);
        let e = |a: &App| a.view.as_ref().unwrap().expect.unwrap();
        let start = e(&a);
        // каждый добавленный мод сужает поиск, «шире на 10%» - расширяет
        let off: Vec<usize> = a.view.as_ref().unwrap().rows.list.iter().enumerate().filter(|(_, r)| r.kind == rows::Kind::Explicit && !r.alt && !r.hidden && !r.on).map(|x| x.0).collect();
        let mut last = start;
        for i in off { a.act(Act::Row(i), T0); assert!(e(&a) < last - 0.2, "{} после {last}", e(&a)); last = e(&a); }
        a.act(Act::Mode(1), T0);
        assert!(e(&a) > last);
        // число, набранное рукой, учитывается сразу после Tab, а стёртое - сразу
        last = e(&a);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.label == "DPS").unwrap();
        a.act(Act::Input(i, false), T0);
        for c in "50\t".chars() { a.typed(c, T0); }
        assert!(e(&a) > last);
        // «меньше - лучше»: разрешили больше - найдётся не меньше
        a.on_item(&item("ArmourHighValueRareItem"), T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.lower && matches!(r.q, Q::Stat(_)) && !r.hidden).unwrap();
        a.view.as_mut().unwrap().rows.list[i].on = false;
        a.act(Act::Row(i), T0);
        last = e(&a);
        let v = a.view.as_mut().unwrap(); let m = v.rows.list[i].max.unwrap(); v.rows.list[i].max = Some(m + m.abs() * 0.3);
        a.act(Act::Hidden, T0);
        assert!(e(&a) >= last);
        // для уников и валюты прикидки нет
        a.on_item(&item("BloodMagicHelmet"), T0);
        assert!(a.view.as_ref().unwrap().expect.is_none());
    }

    #[test]
    fn widening_never_tightens_a_typed_number() {
        let mut a = app();
        a.cfg.relax = true;
        a.on_item(&item("HighDamageRareItem"), T0);
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if r.kind == rows::Kind::Explicit && !r.alt && !r.hidden { r.on = true; } }
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.label == "DPS").unwrap();
        a.act(Act::Input(i, false), T0);
        for c in "7".chars() { a.typed(c, T0); }
        let s = http(&a.typed('\r', T0), "/search/").unwrap().0;
        let c = a.reply(s, 200, &none, EMPTY, T0 + 300);
        assert!(http(&c, "/search/").unwrap().2.unwrap().contains("\"dps\":{\"min\":7}"), "{c:?}");
    }

    /// Сервер с настоящими правилами трейда: считает запросы, банит и сообщает о себе в заголовках.
    struct Server { rules: Vec<(u32, u64, u64)>, hits: Vec<u64>, until: u64, bans: u32 }
    impl Server {
        fn new(r: &[(u32, u64, u64)]) -> Server { Server { rules: r.to_vec(), hits: Vec::new(), until: 0, bans: 0 } }
        fn hit(&mut self, now: u64) -> (u32, String, String, u64) {
            if now < self.until { return (429, String::new(), String::new(), (self.until - now) / 1000 + 1); }
            self.hits.push(now);
            let used = |s: &Server, sec: u64| s.hits.iter().filter(|h| **h + sec * 1000 > now).count() as u32;
            let mut ban = 0;
            for &(m, sec, b) in &self.rules { if used(self, sec) > m { ban = ban.max(b); } }
            let rules = self.rules.iter().map(|r| format!("{}:{}:{}", r.0, r.1, r.2)).collect::<Vec<_>>().join(",");
            let state = self.rules.iter().map(|r| format!("{}:{}:0", used(self, r.1), r.1)).collect::<Vec<_>>().join(",");
            if ban > 0 { self.until = now + ban * 1000; self.bans += 1; return (429, rules, state, ban); }
            (200, rules, state, 0)
        }
    }

    /// Игрок проверяет вещь за вещью; `site` - ещё и сам ищет на сайте трейда с того же адреса.
    /// Возвращает: сколько раз забанили, сколько проверок удалось, самое долгое ожидание, сколько поисков потрачено.
    fn play(every: u64, minutes: u64, empty: bool, relax: bool, site: u64) -> (u32, u32, u64, usize) { play_with(every, minutes, empty, relax, 0, &|t| (site > 0 && t % site == 0).then_some(5)) }
    /// `start` - когда игрок начинает проверять, `site` - ищет ли в этот миг кто-то ещё с того же адреса и сколько страниц лотов открывает.
    fn play_with(every: u64, minutes: u64, empty: bool, relax: bool, start: u64, site: &dyn Fn(u64) -> Option<usize>) -> (u32, u32, u64, usize) {
        let mut a = app();
        a.cfg.relax = relax;
        let mut se = Server::new(&[(5, 10, 60), (15, 60, 300), (30, 300, 1800), (600, 21600, 3600)]);
        let mut fe = Server::new(&[(12, 4, 10), (16, 12, 300), (50, 300, 300), (1000, 21600, 1800)]);
        let base = item("RareItem");
        let (mut done, mut longest, mut spent) = (0, 0u64, 0usize);
        // ответы в пути: время прихода, номер запроса, поиск ли это, статус, заголовки, пауза
        let mut wire: Vec<(u64, u32, bool, u32, String, String, u64)> = Vec::new();
        let (mut t, mut next, mut n, mut asked) = (T0, T0 + start, 0u32, 0u64);
        while t < T0 + minutes * 60_000 {
            let mut cmds = Vec::new();
            if t >= next {
                // каждый раз другая вещь, чтобы память ответов не помогала
                n += 1; next = t + every; asked = t;
                cmds.extend(a.on_item(&base.replace("36-61", &format!("{}-{}", 30 + n, 61 + n)), t));
                cmds.extend(a.act(Act::Search, t));
            }
            // сайт или другой чекер на том же адресе: поиск и сразу несколько страниц лотов
            if let Some(pages) = site(t - T0) { se.hit(t); for _ in 0..pages { fe.hit(t); } }
            cmds.extend(a.pump(t));
            let ready: Vec<_> = wire.iter().filter(|w| w.0 <= t).cloned().collect();
            wire.retain(|w| w.0 > t);
            for (_, id, s, st, r, h, w) in ready {
                let head = |k: &str| match k { "X-Rate-Limit-Ip" => r.clone(), "X-Rate-Limit-Ip-State" => h.clone(), "Retry-After" if st == 429 => w.to_string(), _ => String::new() };
                let body = if s { if empty { EMPTY.to_string() } else { r#"{"id":"q","total":3,"result":["aa","bb"]}"#.into() } } else { r#"{"result":[{"id":"aa","listing":{"price":{"amount":1,"currency":"divine"},"account":{"name":"A#1"},"indexed":"2026-12-26T18:00:00Z"},"item":{"typeLine":"Rider Bow","ilvl":80}}]}"#.into() };
                cmds.extend(a.reply(id, st, &head, &body, t));
            }
            for c in cmds { if let Cmd::Http { id, url, .. } = c {
                let s = url.contains("/search/");
                if s { spent += 1; }
                if s || url.contains("/fetch/") { let (st, r, h, w) = if s { se.hit(t + 60) } else { fe.hit(t + 60) }; wire.push((t + 250, id, s, st, r, h, w)); }
            } }
            if asked > 0 && a.view.as_ref().map_or(false, |v| v.phase == Phase::Done) { done += 1; longest = longest.max(t - asked); asked = 0; }
            t += 50;
        }
        (se.bans + fe.bans, done, longest / 1000, spent)
    }

    #[test]
    fn trade_never_bans_us() {
        // проверка раз в 15 секунд: один поиск на вещь, ответ сразу, ни одной паузы за двадцать минут
        for empty in [false, true] {
            let (bans, done, wait, spent) = play(15_000, 20, empty, false, 0);
            assert!(bans == 0 && done == 80 && wait == 0 && spent == 80, "пусто {empty}: баны {bans}, проверок {done}, ожидание {wait} с, поисков {spent}");
        }
        // с галочкой «искать без одного мода»: лишние запросы только из запаса, проверки всё равно не ждут
        let (bans, done, wait, spent) = play(15_000, 20, true, true, 0);
        assert!(bans == 0 && done >= 78 && wait <= 1 && spent <= 96, "галочка: баны {bans}, проверок {done}, ожидание {wait} с, поисков {spent}");
        // очень быстрый перебор раз в 4 секунды: упираемся в свой запас, но не в наказание на 5 и 30 минут
        for (empty, relax) in [(false, false), (true, false), (true, true)] { let (bans, ..) = play(4_000, 30, empty, relax, 0); assert_eq!(bans, 0, "быстрый перебор {empty} {relax}"); }
        // автопоиск и перебор сундука раз в секунду: до каждой вещи очередь не доходит, но блокировки нет
        for (every, relax) in [(1_000, false), (1_000, true), (2_500, false)] { let (bans, done, ..) = play(every, 20, false, relax, 0); assert!(bans == 0 && done >= 80, "перебор раз в {every}: баны {bans}, показано {done}"); }
        // игрок параллельно раз в минуту ищет на сайте трейда с того же адреса
        assert_eq!(play(12_000, 30, true, true, 60_000).0, 0, "вместе с сайтом");
        // рядом работает другой чекер, а игрок проверяет вещи каждые 15 секунд: без блокировки и без пауз в минуты
        let (bans, done, wait, _) = play(15_000, 30, false, false, 60_000);
        assert!(bans == 0 && done >= 100 && wait <= 30, "рядом с другой программой: баны {bans}, проверок {done}, ожидание {wait} с");
        // темп игрока: вещь раз в 6 секунд. Первые две минуты с лишним - вообще без ожидания
        let (bans, done, wait, _) = play(6_000, 2, false, false, 0);
        assert!(bans == 0 && done >= 19 && wait <= 1, "раз в 6 секунд: баны {bans}, проверок {done}, ожидание {wait} с");
        // кто-то с того же адреса только что искал так часто, как трейд вообще позволяет, и через десять секунд начал игрок:
        // свой первый запрос программа делает вслепую, зато дальше по ответу видит, что места нет, и ждёт
        for (gap, len, longest) in [(2_050, 28_000, 60), (4_050, 110_000, 200)] {
            let (bans, done, wait, _) = play_with(5_000, 12, false, false, len + 10_000, &|t| (t < len && t % gap < 50).then_some(1));
            assert!(bans == 0 && done >= 20 && wait <= longest, "после чужой пачки: баны {bans}, проверок {done}, ожидание {wait} с");
        }
    }

    #[test]
    fn price_found_on_trade_survives_reopening() {
        let mut a = app();
        let text = item("RareItem");
        a.on_item(&text, T0);
        let c = a.act(Act::Search, T0);
        let (id, ..) = http(&c, "/search/").unwrap();
        let c = a.reply(id, 200, &none, FOUND, T0 + 100);
        let (id, ..) = http(&c, "/fetch/").unwrap();
        a.reply(id, 200, &none, &lots("s", 10), T0 + 200);
        assert!(a.history[0].row.traded);
        let div = a.history[0].row.div;
        a.hide();
        // через два часа список лотов уже забыт, но цену помним и гадать заново не начинаем
        a.on_item(&text, T0 + 7_200_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.verdict.is_none() && v.phase == Phase::Idle && v.known.unwrap().0.div == div && v.known.unwrap().1 == 120 && v.best() == Some(div));
        assert!(a.history.len() == 1 && a.history[0].row.traded && a.history[0].row.div == div);
        // другой набор модов - другой вопрос, вернули галочку - вернулась и цена
        let i = v.rows.list.iter().position(|r| r.on && matches!(r.q, Q::Stat(_) | Q::Num(..))).unwrap();
        a.act(Act::Row(i), T0 + 7_200_000);
        assert!(a.view.as_ref().unwrap().known.is_none());
        a.act(Act::Row(i), T0 + 7_200_000);
        assert!(a.view.as_ref().unwrap().known.is_some());
        // через неделю она уже ничего не значит
        a.hide(); a.on_item(&text, T0 + 7 * 86_400_000);
        assert!(!a.history[0].row.traded && a.view.as_ref().unwrap().known.is_none());
    }

    /// Поиск с ответом: сколько нашлось и почём. Возвращает строку файла проверок.
    fn searched(a: &mut App, now: u64, price: f32, total: u32) -> String {
        let c = a.act(Act::Search, now);
        let (id, ..) = http(&c, "/search/").expect("поиск");
        let c = a.reply(id, 200, &none, &format!(r#"{{"id":"q{now}","total":{total},"result":["i01","i02","i03","i04","i05","i06","i07","i08","i09","i10"]}}"#), now + 100);
        let (id, ..) = http(&c, "/fetch/").expect("лоты");
        let one: Vec<String> = (0..10).map(|i| format!(r#"{{"id":"i{i}","listing":{{"price":{{"amount":{},"currency":"divine"}},"account":{{"name":"p{i}#1"}},"indexed":"2026-12-26T18:00:00Z"}},"item":{{"baseType":"Overseer Tablet","typeLine":"Overseer Tablet","ilvl":80}}}}"#, price + i as f32 * 0.1)).collect();
        let c = a.reply(id, 200, &none, &format!(r#"{{"result":[{}]}}"#, one.join(",")), now + 200);
        c.iter().find_map(|x| if let Cmd::Keep(_, s) = x { Some(s.clone()) } else { None }).expect("запись")
    }
    /// Таблетка игрока: 33% редких монстров и два духа, остальное мелочи; числа и мелочи можно поменять.
    fn tablet(rare: u32, gold: &str) -> String {
        format!("Item Class: Tablet\nRarity: Rare\nTranscendental League\nOverseer Tablet\n--------\nItem Level: 78\n--------\n{{ Implicit Modifier }}\nEmpowers the Map Boss of a Map \n10 uses remaining\n--------\n{{ Prefix Modifier \"Rich\" (Tier: 1) }}\n{gold}\n{{ Prefix Modifier \"Teeming\" (Tier: 1) }}\nMap has {rare}% increased number of Rare Monsters\n{{ Suffix Modifier \"of Wisps\" (Tier: 1) }}\nMap contains 2 additional Azmeri Spirits\n{{ Suffix Modifier \"of Essence\" (Tier: 1) }}\nMap has 73% increased chance to contain Essences\n")
    }
    const GOLD: &str = "27% increased Gold found in Map";

    #[test]
    fn price_of_the_same_mods_is_not_guessed_again() {
        // жалоба игрока: таблетку с такими модами он уже нашёл по 10, а следующей программа снова пишет «от 1 до 18»
        let mut a = app();
        a.on_item(&tablet(33, GOLD), T0);
        let v = a.view.as_ref().unwrap();
        assert!(v.item.unknown.is_empty() && v.known.is_none() && v.guess.is_some(), "{:?}", v.item.unknown);
        searched(&mut a, T0, 9.0, 81);
        a.hide();
        // другая такая же таблетка: мелочи и числа чуть другие
        a.on_item(&tablet(31, "12% increased Experience gain in Map"), T0 + 7_200_000);
        let v = a.view.as_ref().unwrap();
        let (k, age, people) = v.known.expect("цену уже нашли");
        assert!(age == 120 && people == 0 && k.conf == 2 && (9.0..=9.2).contains(&k.div) && v.phase == Phase::Idle);
        // запросов на это не ушло, а новый поиск по-прежнему под рукой
        assert_eq!(asks(&a.pump(T0 + 7_200_100)), (0, 0));
        // совсем другие числа - уже не «та же», но и оценка больше не гадает с нуля
        a.hide();
        a.on_item(&tablet(24, GOLD), T0 + 7_300_000);
        let v = a.view.as_ref().unwrap();
        let g = v.guess.as_ref().unwrap();
        assert!(v.known.is_none() && v.learned && g.conf >= 1 && (3.0..12.0).contains(&g.div) && g.hi / g.lo < 8.0, "{} {} {}", g.lo, g.div, g.hi);
    }

    /// Приложение, которое согласилось делиться.
    fn sharing() -> App { let mut a = app(); a.cfg.hub = "https://hub.example/v1".into(); a.cfg.share = 1; a.cfg.id = "00000000000000aa".into(); a }

    #[test]
    fn nothing_is_shared_without_consent() {
        // общей базы нет - не спрашиваем; база есть, но ответа ещё не было - спрашиваем и ничего не шлём
        let mut a = app();
        a.on_item(&tablet(33, GOLD), T0);
        assert_eq!(a.view.as_ref().unwrap().strip, Strip::None);
        // адрес базы пришёл, пока окно открыто: вопрос появляется сразу в нём, даже поверх новости об обновлении
        a.view.as_mut().unwrap().strip = Strip::News;
        assert_eq!(a.set_hub("https://hub.example/v1"), vec![Cmd::Save(1), Cmd::Redraw]);
        assert_eq!(a.view.as_ref().unwrap().strip, Strip::Ask);
        assert!(a.set_hub("https://hub.example/v1").is_empty());
        a.hide();
        for answer in [None, Some(false)] {
            let c = a.on_item(&tablet(33, GOLD), T0);
            assert!(http(&c, "hub.example").is_none());
            if let Some(yes) = answer { assert_eq!(a.view.as_ref().unwrap().strip, Strip::Ask); let c = a.act(Act::Strip(yes), T0); assert!(http(&c, "hub.example").is_none() && !c.contains(&Cmd::Backfill) && a.cfg.share == 2); }
            searched(&mut a, T0, 9.0, 81);
            assert!(a.running.iter().chain(a.running.iter()).all(|r| !matches!(r.1, Job::Share(..) | Job::Price(_))) && a.queue.is_empty());
            a.hide(); a.cache.clear();
        }
        // отказался - больше не спрашиваем
        a.on_item(&tablet(33, GOLD), T0);
        assert_eq!(a.view.as_ref().unwrap().strip, Strip::None);
    }

    #[test]
    fn agreed_player_shares_checks_and_sees_others() {
        let mut a = app();
        a.seed = 12345;
        a.set_hub("https://hub.example/v1");
        a.on_item(&tablet(33, GOLD), T0);
        let c = a.act(Act::Strip(true), T0);
        assert!(c.contains(&Cmd::Backfill) && a.cfg.share == 1 && a.cfg.id.len() == 16 && a.view.as_ref().unwrap().strip == Strip::None);
        // вещь уже открыта: спрашиваем общую базу сразу, трейд не трогаем
        let (id, url, _) = http(&c, "/price?w=").expect("вопрос общей базе");
        assert!(asks(&c) == (0, 0) && !url.contains("Azmeri") && url.starts_with("https://hub.example/v1/price?w="));
        let nums = { let v = a.view.as_ref().unwrap(); Sign::read(LEAGUE, &trade::query(&v.item, &v.rows, &a.db, v.opts, 0)).unwrap().nums.iter().map(|n| format!("[{},null,{}]", n.lo, n.tight as u8)).collect::<Vec<_>>().join(",") };
        let c = a.reply(id, 200, &none, &format!(r#"{{"r":[[{0},0,[{nums}],[10,9,11,2,0],80],[{0},1,[{nums}],[11,10,12,2,0],70]]}}"#, T0 / 1000 - 1500), T0 + 300);
        assert!(c.contains(&Cmd::Redraw));
        let (k, age, people) = a.view.as_ref().unwrap().known.expect("цена от других");
        assert_eq!((k.div, age, people, k.conf), (10.0, 25, 2, 2));
        // в таблице то же самое нашёл сборщик: двоим игрокам верим больше неё, а одному незнакомому - меньше
        let q = { let v = a.view.as_ref().unwrap(); Sign::read(LEAGUE, &trade::query(&v.item, &v.rows, &a.db, v.opts, 0)).unwrap() };
        a.table.keep = 8 * 86_400;
        a.table.fill(vec![Note { time: T0 / 1000 - 9000, text: 0, ask: q.clone(), price: trade::Verdict { div: 8.0, lo: 7.0, hi: 9.0, conf: 2, ..trade::Verdict::default() }, total: 90, good: true, wide: false }]);
        assert_eq!(a.recall(&q, None, T0 / 1000).map(|r| (r.price.div, r.people)), Some((10.0, 2)));
        let one = a.common.clone();
        a.common = Common::default();
        a.common.answer(&q, &format!(r#"{{"r":[[{0},0,[{nums}],[30,29,31,2,0],80]]}}"#, T0 / 1000 - 100));
        assert_eq!(a.recall(&q, None, T0 / 1000).map(|r| (r.price.div, r.people)), Some((8.0, TABLE)));
        a.table.clear();
        assert_eq!(a.recall(&q, None, T0 / 1000).map(|r| (r.price.div, r.people)), Some((30.0, 1)));
        a.common = one;
        // второй раз то же самое не спрашиваем
        a.hide();
        assert!(http(&a.on_item(&tablet(33, GOLD), T0 + 60_000), "/price?w=").is_none() && a.view.as_ref().unwrap().known.is_some());
        // свой поиск уходит в базу один раз, имён в нём нет, а своя цена теперь главнее чужой
        searched(&mut a, T0 + 60_000, 9.0, 81);
        let sent: Vec<&Job> = a.queue.iter().chain(a.running.iter().map(|r| &r.1)).filter(|j| matches!(j, Job::Share(..))).collect();
        assert_eq!(sent.len(), 1);
        let Job::Share(b, _) = sent[0] else { panic!() };
        assert!(crate::json::J::parse(b).unwrap().get("list").arr().len() == 1 && b.contains(&a.cfg.id) && !b.contains("p1#1"));
        a.hide();
        a.on_item(&tablet(33, GOLD), T0 + 3_600_000);
        assert_eq!(a.view.as_ref().unwrap().known.unwrap().2, 0);
        // передумал: номер стираем и просим забыть отправленное
        let old = a.cfg.id.clone();
        a.running.clear(); a.queue.clear();
        let c = a.act(Act::Set(13), T0);
        let (id, _, b) = http(&c, "/forget").unwrap();
        assert!(b.unwrap().contains(&old) && a.cfg.id.is_empty() && a.cfg.share == 2 && a.cfg.gone == [old.clone()]);
        // связь оборвалась: номер помним и просим снова, пока не подтвердят
        a.reply(id, 0, &none, "", T0 + 100);
        assert_eq!(a.cfg.gone, [old.clone()]);
        a.update_at = 0;
        let c = a.refresh(T0 + 7_200_000);
        let c: Vec<Cmd> = c.into_iter().chain(a.pump(T0 + 7_200_001)).collect();
        let (id, ..) = http(&c, "/forget").expect("просим ещё раз");
        a.reply(id, 200, &none, "<html>не наш ответ</html>", T0 + 7_200_050);
        assert_eq!(a.cfg.gone, [old.clone()], "страница-заглушка - не подтверждение");
        a.update_at = 0; let c = a.refresh(T0 + 14_500_000); let c: Vec<Cmd> = c.into_iter().chain(a.pump(T0 + 14_500_001)).collect();
        let (id, ..) = http(&c, "/forget").unwrap();
        let c = a.reply(id, 200, &none, r#"{"ok":1}"#, T0 + 14_500_100);
        assert!(a.cfg.gone.is_empty() && c.contains(&Cmd::Save(1)));
        // пока читались старые проверки, игрок передумал - ничего не уходит
        assert!(a.backfill("", vec![]).is_empty() && !a.queue.iter().any(|j| matches!(j, Job::Share(..))));
    }

    #[test]
    fn lost_parcel_is_sent_with_the_next_one() {
        let mut a = sharing();
        a.on_item(&tablet(33, GOLD), T0);
        let take = |a: &App| a.running.iter().find(|r| matches!(r.1, Job::Share(..))).map(|r| r.0);
        searched(&mut a, T0, 9.0, 81);
        a.pump(T0 + 300);
        let id = take(&a).expect("посылка в пути");
        a.reply(id, 0, &none, "", T0 + 400);
        assert!(take(&a).is_none() && a.held.len() == 1);
        a.hide(); a.on_item(&tablet(20, GOLD), T0 + 60_000);
        searched(&mut a, T0 + 60_000, 3.0, 81);
        a.pump(T0 + 60_300);
        let id = take(&a).unwrap();
        a.reply(id, 200, &none, "{}", T0 + 60_400);
        assert!(take(&a).is_some() && a.held.is_empty(), "следом ушла и потерянная");
        // приёмник лежит или просит подождать - программа работает как обычно, ждёт и не копит без конца
        let id = take(&a).unwrap();
        a.reply(id, 429, &|k| if k == "Retry-After" { "3600".into() } else { String::new() }, "", T0 + 70_000);
        a.queue.push(Job::Share("{}".into(), 0));
        assert!(a.pump(T0 + 80_000).is_empty() && !a.pump(T0 + 70_000 + 3_600_000).is_empty() && a.held.len() <= 1 && a.view.is_some());
    }

    #[test]
    fn earlier_checks_are_sent_after_consent() {
        let mut a = sharing();
        a.on_item(&tablet(33, GOLD), T0);
        let line = searched(&mut a, T0, 9.0, 81);
        a.queue.clear(); a.running.clear();
        let old = line.replacen(&(T0 / 1000).to_string(), &(T0 / 1000 - 20 * 86_400).to_string(), 1);
        let page = r#"{"result":[{"id":"z1","listing":{"price":{"amount":9,"currency":"divine"},"account":{"name":"Somebody#1"},"indexed":"2026-12-26T18:00:00Z"},"item":{"baseType":"Overseer Tablet"}}]}"#;
        a.backfill(&format!("мусор\n{old}{line}"), vec![((T0 / 60_000) as u32, page.into())]);
        let l: Vec<&Job> = a.queue.iter().chain(a.running.iter().map(|r| &r.1)).filter(|j| matches!(j, Job::Share(..))).collect();
        assert_eq!(l.len(), 1);
        let Job::Share(b, _) = l[0] else { panic!() };
        let j = crate::json::J::parse(b).unwrap();
        assert!(j.get("list").arr().len() == 1 && j.get("list").arr()[0].get("p").arr()[0].num().unwrap() > 8.9 && !b.contains("Somebody"), "проверка трёхнедельной давности никому не нужна");
    }

    #[test]
    fn choice_of_mods_is_remembered() {
        let mut a = app();
        let at = |a: &App, t: &str| a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.contains(t)).unwrap_or_else(|| panic!("нет строки {t}"));
        let on = |a: &App, t: &str| a.view.as_ref().unwrap().rows.list[at(a, t)].on;
        a.on_item(&tablet(33, GOLD), T0);
        assert!(on(&a, "Azmeri") && !on(&a, "Essences"));
        // игрок включает эссенции, снимает редких монстров и ищет
        let i = at(&a, "Essences"); a.act(Act::Row(i), T0);
        let i = at(&a, "Rare Monsters"); if on(&a, "Rare Monsters") { a.act(Act::Row(i), T0); }
        let c = a.act(Act::Search, T0);
        assert!(c.contains(&Cmd::Save(16)), "привычки сохраняем");
        a.hide();
        // следующая таблетка: выбор уже такой, каким он его сделал
        a.on_item(&tablet(29, "12% increased Experience gain in Map"), T0 + 60_000);
        assert!(on(&a, "Azmeri") && on(&a, "Essences") && !on(&a, "Rare Monsters"));
        // на джевел или меч привычка от таблеток не переходит, а после перезапуска остаётся
        let picks = a.taste.save();
        let mut b = app();
        b.relearn("", Some(&picks));
        b.on_item(&tablet(30, GOLD), T0);
        assert!(on(&b, "Essences") && !on(&b, "Rare Monsters"));
        // передумал: включил монстров обратно
        let i = at(&b, "Rare Monsters"); b.act(Act::Row(i), T0); b.act(Act::Search, T0); b.hide();
        b.on_item(&tablet(32, GOLD), T0 + 60_000);
        assert!(on(&b, "Rare Monsters"));
        // «забыть мои проверки» стирает и это
        b.act(Act::Set(9), T0);
        assert!(b.taste.map.is_empty() && b.memory.is_empty());
    }

    /// Оценка карт на двух деревьях: Effectiveness от 45 стоит в 16 раз дороже, Monster Rarity от 36 - ещё вдвое.
    fn maps() -> crate::estimate::Group { crate::estimate::Group { count: 100, top: 5.0, err: [0.5; 6], nodes: vec![(13, 44.5, 2), (0xFFFF, -3.0, 0), (0xFFFF, 1.0, 0), (19, 35.5, 2), (0xFFFF, 0.0, 0), (0xFFFF, 1.0, 0)], roots: vec![0, 3], ..Default::default() } }

    #[test]
    fn waystones_have_their_own_estimate() {
        let map = include_str!("../tests/items/Map8Mod.txt").replace("Monster Effectiveness: +26%", "Monster Effectiveness: +45%").replace("Monster Rarity: +19%", "Monster Rarity: +41%");
        let mut a = app();
        a.on_item(&map, T0);
        assert!(a.view.as_ref().unwrap().guess.is_none(), "в прежнем файле оценки карт нет");
        a.model.groups[WAY] = maps();
        a.hide(); a.on_item(&map, T0);
        let v = a.view.as_ref().unwrap();
        let g = v.guess.as_ref().unwrap();
        assert!((g.div - 4.0).abs() < 0.01 && g.lo < g.div && g.hi > g.div && !g.rare && g.conf == 2, "{g:?}");
        // галочки - на числах, которые делают цену, а в боковой панели эти числа названы по-человечески
        let on = |l: &str| v.rows.list.iter().find(|r| r.label == l && matches!(r.q, Q::Num("map_filters", _))).unwrap().on;
        assert!(v.rows.list.iter().any(|r| r.label == "Item Rarity" && r.text == "Rare" && r.on && r.mult == 1.0), "редкость самой карты - не её число Item Rarity");
        assert!(on("Monster Effectiveness") && on("Monster Rarity") && on("Waystone Tier") && !on("Item Rarity") && !on("Pack Size") && !on("Waystone Drop Chance"), "{:?}", v.rows.list.iter().map(|r| (r.label.as_str(), r.on, r.mult)).collect::<Vec<_>>());
        assert!(g.parts.iter().any(|p| p.0 == PART && (p.1 - 16.0).abs() < 0.1) && g.parts.iter().any(|p| p.0 == PART + 1 && (p.1 - 2.0).abs() < 0.1), "{:?}", g.parts);
        assert!(v.expect.is_none(), "сколько лотов найдётся, программа по картам не знает");
        // чем лучше число, тем не дешевле; магическую и неопознанную карту не оцениваем
        let price = |t: &str| { let it = Item::parse(t, &a.db).unwrap(); a.model.guess(&it, &a.db, &a.known).map(|g| g.div) };
        assert!(price(&map.replace("+45%", "+44%")).unwrap() < 0.3);
        assert!(price(&map.replace("Rarity: Rare", "Rarity: Magic")).is_none());

        // Известна цена слабого набора: для всей карты она лишь нижняя граница, и оценка вчетверо выше важнее. А цена не ниже оценки годится.
        for (div, taken) in [(0.5, false), (3.9, true)] {
            let mut b = app();
            b.model.groups[WAY] = maps();
            b.on_item(&map.replace("+45%", "+39%"), T0);
            let i = b.view.as_ref().unwrap().rows.list.iter().position(|r| r.label == "Monster Effectiveness").unwrap();
            if !b.view.as_ref().unwrap().rows.list[i].on { b.act(Act::Row(i), T0); }
            searched(&mut b, T0, div, 300);
            b.hide();
            b.on_item(&map.replace("Tranquil", "Other"), T0 + 60_000);
            let v = b.view.as_ref().unwrap();
            assert_eq!(v.known.map_or(false, |k| (k.0.div - div).abs() < 0.2 * div), taken, "{div}: {:?}", v.known);
        }
    }

    #[test]
    fn waystones_are_told_apart_by_tier_and_number_of_mods() {
        let map = include_str!("../tests/items/Map8Mod.txt");
        let at = |a: &App, l: &str| a.view.as_ref().unwrap().rows.list.iter().position(|r| r.label == l).unwrap_or_else(|| panic!("нет строки {l}"));
        let ask = |a: &App| { let v = a.view.as_ref().unwrap(); trade::query(&v.item, &v.rows, &a.db, v.opts, 0) };
        let mut a = app();
        a.on_item(map, T0);
        let i = at(&a, "Modifiers");
        let r = &a.view.as_ref().unwrap().rows.list[i];
        assert!(r.on && r.min == Some(8.0) && !r.hidden && r.text == "8");
        let eight = "{\"id\":\"pseudo.pseudo_number_of_affix_mods\",\"value\":{\"min\":8}}";
        assert!(ask(&a).contains(eight), "{}", ask(&a));
        // «шире» число модов не дробит, а выключить и поправить его можно, как любую строку
        a.act(Act::Mode(1), T0); assert!(ask(&a).contains(eight)); a.act(Act::Mode(0), T0);
        a.act(Act::Row(i), T0); assert!(!ask(&a).contains("affix_mods")); a.act(Act::Row(i), T0);
        searched(&mut a, T0, 1.0, 362);
        // такая же карта другого тира - другая вещь, хотя 15 и 16 отличаются всего на 7%
        for (tier, same) in [("(Tier 15)", true), ("(Tier 16)", false), ("(Tier 14)", false)] {
            a.hide();
            a.on_item(&map.replace("Tranquil", "Other").replace("(Tier 15)", tier), T0 + 60_000);
            assert_eq!(a.view.as_ref().unwrap().known.is_some(), same, "{tier}");
        }
        // те же карты по таблице из базы цен: порча и редкость в ней не записаны, но подходящий набор всё равно находится
        let mut c = app();
        c.table.keep = 8 * 86_400;
        c.table.fill(a.memory.iter().map(|n| Note { ask: Sign { flags: Vec::new(), ..n.ask.clone() }, ..n.clone() }).collect());
        let better = |name: &str, eff: &str, rare: &str| map.replace("Tranquil", name).replace("Monster Effectiveness: +26%", eff).replace("Monster Rarity: +19%", rare);
        c.on_item(&better("Table", "Monster Effectiveness: +31%", "Monster Rarity: +19%"), T0 + 90_000);
        let v = c.view.as_ref().unwrap();
        assert!(v.known.map_or(false, |k| k.2 == TABLE) && v.least && v.rows.list[at(&c, "Modifiers")].on);
        // Поиск прежней версии, ещё без числа модов: сильной карте с теми же числами он годится как нижняя цена, а обычной - нет.
        let old: Vec<Note> = a.memory.iter().map(|n| { let mut n = n.clone(); n.ask.flags.clear(); n.ask.nums.retain(|q| q.id != hash("pseudo.pseudo_number_of_affix_mods")); n }).collect();
        let mut d = app();
        d.table.keep = 8 * 86_400;
        d.table.fill(old.clone());
        d.on_item(&better("Older", "Monster Effectiveness: +26%", "Monster Rarity: +19%"), T0 + 92_000);
        assert!(d.view.as_ref().unwrap().known.is_some() && d.view.as_ref().unwrap().least);
        d.table.fill(old.into_iter().map(|mut n| { n.ask.nums.retain(|q| q.id != hash("map_filters.map_magic_monsters")); n }).collect());
        d.hide();
        d.on_item(&better("Weak", "Monster Effectiveness: +15%", "Monster Rarity: +19%"), T0 + 93_000);
        assert!(d.view.as_ref().unwrap().known.is_none());
        // а карта, у которой решающие числа намного лучше или есть ещё одно, которого в поиске не было, стоит других денег
        for t in [better("Strong", "Monster Effectiveness: +45%", "Monster Rarity: +19%"), better("Both", "Monster Effectiveness: +26%", "Monster Rarity: +41%")] {
            c.hide();
            c.on_item(&t, T0 + 95_000);
            assert!(c.view.as_ref().unwrap().known.is_none());
        }
        // шесть модов - обычная карта: число показываем, но само оно не отмечено, и цена карты с восемью модами ей не достаётся
        let six: String = { let p: Vec<&str> = map.split("{ Suffix").collect(); format!("{}{{ Suffix{}{{ Suffix{}", p[0], p[1], p[4]) };
        let mut b = app();
        b.on_item(&six, T0);
        let r = &b.view.as_ref().unwrap().rows.list[at(&b, "Modifiers")];
        assert!(!r.on && r.min == Some(6.0));
        a.hide(); a.taste = Taste::default();
        a.on_item(&six, T0 + 120_000);
        assert!(a.view.as_ref().unwrap().known.is_none());
    }

    #[test]
    fn headhunter_enchantment_is_known() {
        let belt = include_str!("../tests/items/HeadhunterEnchanted.txt");
        let line = "When stealing Periodically Enrages, instead gain a random Rare Monster Modifier for 20 seconds";
        // скрин игрока: строка на поясе есть, а программа её не знала
        for (now, id) in [(line, "1030618737"), ("When stealing Volatile Plants, instead gain a random Shrine buff for 20 seconds", "1263439668"), ("When stealing Extra Crits, instead gain a random Runic Modifier for 20 seconds", "507999380"),
            ("When stealing All Damage Chills, instead become possessed by a random Azmerian Spirit for 20 seconds", "4029996157"), ("When stealing Soul Eater, instead gain a random Abyss Modifier for 20 seconds", "3139889462")] {
            // и с подробным описанием, и с обычным, где в конце строки стоит «(enchant)»
            for t in [belt.replace(line, now), belt.replace("{ Enhancement }\n", "").replace(line, &format!("{now} (enchant)"))] {
                let mut a = app();
                a.on_item(&t, T0);
                let v = a.view.as_ref().unwrap();
                assert!(v.item.unknown.is_empty(), "{:?}", v.item.unknown);
                let r = v.rows.list.iter().find(|r| r.text.starts_with("When stealing")).expect("строки нет");
                // мод монстра узнали - ищем ровно его, по номеру; не узнали - любую строку этого вида, и написано именно это
                let n = crate::data::stolen(now);
                assert!(r.kind == rows::Kind::Enchant && !r.hidden && r.val == n && r.min == n && r.max == n && r.text == now, "{r:?}");
                let on: Vec<&str> = v.rows.list.iter().filter(|r| r.on && r.text.starts_with("When stealing")).map(|r| r.text.as_str()).collect();
                assert!(on.len() == 1 && (n.is_some() && on[0] == now || n.is_none() && on[0].starts_with("When stealing any modifier, instead ")), "{on:?}");
                let q = trade::query(&v.item, &v.rows, &a.db, v.opts, 0);
                let want = match n { Some(n) => format!("{{\"id\":\"enchant.stat_{id}\",\"value\":{{\"min\":{n},\"max\":{n}}}}}"), None => format!("{{\"id\":\"enchant.stat_{id}\"}}") };
                assert!(q.contains(&want) && q.contains("\"name\":\"Headhunter\""), "{q}");
            }
        }
    }

    #[test]
    fn elemental_damage_to_attacks_is_searched_as_a_whole() {
        // скрин игрока: на кольце огонь 18-27 и молния 2-35, а искать можно было только каждую стихию отдельно
        let ring = |a: &str, b: &str| format!("Item Class: Rings\nRarity: Rare\nGrim Knot\nGold Ring\n--------\nItem Level: 80\n--------\n{{ Prefix Modifier \"A\" (Tier: 4) }}\n{a}\n{{ Prefix Modifier \"B\" (Tier: 3) }}\n{b}\n{{ Prefix Modifier \"C\" (Tier: 1) }}\n35% increased Rarity of Items found\n{{ Suffix Modifier \"D\" (Tier: 1) }}\n+19% to all Elemental Resistances\n");
        let t = ring("Adds 18 to 27 Fire damage to Attacks", "Adds 2 to 35 Lightning damage to Attacks");
        let mut a = app();
        a.on_item(&t, T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.stat == rows::ELE).expect("общей строки нет");
        let r = a.view.as_ref().unwrap().rows.list[i].clone();
        assert!(r.text == "Adds 20 to 62 total Elemental Damage to Attacks" && r.val == Some(41.0) && r.tier == "P3" && !r.hidden, "{r:?}");
        // сами моды спрятаны, как и отдельные сопротивления, но остаются под рукой
        assert_eq!(a.view.as_ref().unwrap().rows.list.iter().filter(|r| r.hidden && !r.on && r.text.contains("damage to Attacks")).count(), 2);
        if !r.on { a.act(Act::Row(i), T0); }
        let ask = |a: &App| { let v = a.view.as_ref().unwrap(); trade::query(&v.item, &v.rows, &a.db, v.opts, 0) };
        let q = ask(&a);
        // четыре ступени по 9.25 на каждую стихию: 22.5 огня и 18.5 молнии дают ровно по две
        for id in ["1573130764", "4067062424", "1754445556"] { for v in ["9.25", "18.5", "27.75", "37"] { assert!(q.contains(&format!("{{\"id\":\"explicit.stat_{id}\",\"value\":{{\"min\":{v}}}}}")), "{q}"); } }
        assert!(q.contains("{\"type\":\"count\",\"value\":{\"min\":4},\"filters\":["));
        // в памяти это одно условие «сумма от 37», а не послабление
        let s = Sign::read(LEAGUE, &q).unwrap();
        assert!(!s.partial && s.nums.iter().any(|n| n.id == hash(&memory::id(&r).unwrap()) && (n.lo - 37.0).abs() < 0.01), "{s:?}");
        searched(&mut a, T0, 3.0, 60);
        a.hide();
        // другое кольцо с тем же общим уроном, но от других стихий: цена та же
        a.on_item(&ring("Adds 14 to 24 Cold damage to Attacks", "Adds 3 to 42 Lightning damage to Attacks"), T0 + 60_000);
        assert!(a.view.as_ref().unwrap().known.is_some());
        // у колечка послабее - уже нет
        a.hide();
        a.on_item(&ring("Adds 4 to 7 Cold damage to Attacks", "Adds 1 to 12 Lightning damage to Attacks"), T0 + 60_000);
        assert!(a.view.as_ref().unwrap().known.is_none());
        // ту же вещь открыли снова: порог и режим прежние, сколько бы раз её ни искали
        for n in 0..3u64 {
            a.hide(); a.cache.clear();
            a.on_item(&t, T0 + 700_000 + n * 60_000);
            let v = a.view.as_ref().unwrap();
            assert!(v.rows.list[i].on && v.rows.list[i].min == Some(41.0) && v.mode == 0, "{:?}", v.rows.list[i]);
            assert_eq!(ask(&a), q);
            searched(&mut a, T0 + 700_000 + n * 60_000, 3.0, 60);
        }
        // «шире» ослабляет сумму, пустое поле - «любой из этих модов»
        a.act(Act::Mode(1), T0 + 900_000);
        assert!(ask(&a).contains("\"min\":4},\"filters\"") && !ask(&a).contains("9.25"));
        a.view.as_mut().unwrap().rows.list[i].min = None;
        assert!(ask(&a).contains("{\"type\":\"count\",\"value\":{\"min\":1},\"filters\":[{\"id\":\"explicit.stat_1573130764\"}"));
        // привычка из прежних версий включать молнию отдельно спрятанный мод не трогает
        a.hide(); a.cache.clear(); a.memory.clear();
        let one = { let r = a.on_item(&t, T0 + 950_000); let _ = r; let v = a.view.as_ref().unwrap(); memory::key(v.rows.list.iter().find(|r| r.text.starts_with("Adds 2 to 35")).unwrap(), &a.db).unwrap() };
        a.taste.add("accessory.ring", &one, true, 1.0, 5.0);
        a.hide();
        a.on_item(&t, T0 + 960_000);
        assert!(a.view.as_ref().unwrap().rows.list.iter().all(|r| !(r.hidden && r.on)));
        // фрактурный мод стихии остаётся на виду сам, а его обычного двойника заменяет общая строка
        a.hide();
        a.on_item(&t.replace("{ Prefix Modifier \"A\"", "{ Fractured Prefix Modifier \"A\"") , T0 + 60_000);
        let r = &a.view.as_ref().unwrap().rows.list;
        let fire: Vec<(rows::Kind, bool)> = r.iter().filter(|r| r.text == "Adds 18 to 27 Fire damage to Attacks").map(|r| (r.kind, r.hidden)).collect();
        assert_eq!(fire, [(rows::Kind::Fractured, false), (rows::Kind::Explicit, true)]);
        assert!(r.iter().any(|r| r.stat == rows::ELE && r.val == Some(41.0)));
        // своя вещь всегда находится по своему же запросу, а гарантированная сумма не слишком далека от настоящей
        for x in 1..40 { for y in 0..40 { for z in [0, 7, 23] {
            let v: Vec<f32> = [x, y, z].iter().filter(|v| **v > 0).map(|v| *v as f32 * 1.5).collect();
            let (n, part) = rows::steps(&v);
            let all: f32 = v.iter().sum();
            let hit: u32 = v.iter().map(|p| (1..=n as u32).filter(|k| *p + 0.01 >= *k as f32 * part * all).count() as u32).sum();
            assert!(hit >= n as u32 && (0.66..=1.001).contains(&(n as f32 * part)), "{v:?} {n} {part}");
        } } }
    }

    #[test]
    fn headhunter_line_is_searched_exactly_then_by_kind() {
        let belt = include_str!("../tests/items/HeadhunterEnchanted.txt");
        let id = "\"id\":\"enchant.stat_1030618737\"";
        let n = crate::data::stolen("When stealing Periodically Enrages, instead gain a random Rare Monster Modifier for 20 seconds").expect("номер известен");
        let exact = format!("{{{id},\"value\":{{\"min\":{n},\"max\":{n}}}}}");
        let ask = |a: &App| { let v = a.view.as_ref().unwrap(); trade::query(&v.item, &v.rows, &a.db, v.opts, 0) };
        let mut a = app();
        a.on_item(belt, T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.starts_with("When stealing")).unwrap();
        // вторая строка, «любой мод», пока точная включена, не видна; «шире» и колесо номер не трогают
        { let r = &a.view.as_ref().unwrap().rows; assert!(r.list[i].on && r.list[i + 1].alt && !r.list[i + 1].on && !r.shown(i + 1) && r.list[i + 1].text == "When stealing any modifier, instead gain a random Rare Monster Modifier for 20 seconds"); }
        a.act(Act::Mode(1), T0); assert!(ask(&a).contains(&exact), "{}", ask(&a)); a.act(Act::Mode(0), T0);
        // ровно такого пояса на трейде нет: кнопка ищет с любым модом
        let c = a.act(Act::Search, T0);
        let (s, _, b) = http(&c, "/search/").unwrap();
        assert!(b.unwrap().contains(&exact));
        a.reply(s, 200, &none, r#"{"id":"q","total":0,"result":[]}"#, T0 + 100);
        let v = a.view.as_ref().unwrap();
        assert!(v.phase == Phase::Done && v.can_drop && v.rows.list[i].on);
        let c = a.act(Act::DropNext, T0 + 2000);
        let b = http(&c, "/search/").unwrap().2.unwrap();
        assert!(b.contains(&format!("{{{id}}}")) && !b.contains(&exact));
        let r = &a.view.as_ref().unwrap().rows;
        assert!(!r.list[i].on && r.list[i + 1].on && r.shown(i + 1));
        // цену таких же поясов с любым модом знаем: она показана как «от», а искать предлагаем всё равно своё
        let mut b = app();
        b.table.keep = 8 * 86_400;
        let any = Sign { flags: Vec::new(), ..Sign::read(LEAGUE, &ask(&a)).unwrap() };
        let note = |ask: Sign, div: f32| Note { time: T0 / 1000 - 4000, text: 0, ask, price: trade::Verdict { div, lo: div, hi: div + 9.0, conf: 2, ..trade::Verdict::default() }, total: 60, good: true, wide: false };
        b.table.fill(vec![note(any.clone(), 280.0)]);
        b.on_item(belt, T0);
        let v = b.view.as_ref().unwrap();
        assert!(v.known.map_or(false, |k| k.0.div == 280.0 && k.2 == TABLE) && v.least && v.rows.list[i].on && ask(&b).contains(&exact));
        // точная цена важнее, а цена соседнего номера к этому поясу не относится
        let mut one = Sign { flags: Vec::new(), ..Sign::read(LEAGUE, &ask(&b)).unwrap() };
        b.table.fill(vec![note(any.clone(), 280.0), note(one.clone(), 330.0)]);
        b.hide(); b.on_item(belt, T0);
        assert!(b.view.as_ref().unwrap().known.map_or(false, |k| k.0.div == 330.0) && !b.view.as_ref().unwrap().least);
        for q in one.nums.iter_mut() { q.lo += 1.0; q.hi += 1.0; }
        b.table.fill(vec![note(one, 900.0)]);
        b.hide(); b.on_item(belt, T0);
        assert!(b.view.as_ref().unwrap().known.is_none());
    }

    #[test]
    fn headhunter_mods_with_the_same_name_are_searched_together() {
        let belt = include_str!("../tests/items/HeadhunterEnchanted.txt").replace("Periodically Enrages", "Trail of Fire");
        let all = crate::data::stolen_all("When stealing Trail of Fire, instead gain a random Rare Monster Modifier for 20 seconds");
        assert_eq!(all, [3.0, 29.0]);
        let mut a = app();
        a.on_item(&belt, T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.starts_with("When stealing")).unwrap();
        let ask = |a: &App| { let v = a.view.as_ref().unwrap(); trade::query(&v.item, &v.rows, &a.db, v.opts, 0) };
        let q = ask(&a);
        assert!(q.contains(r#"{"type":"count","value":{"min":1},"filters":[{"id":"enchant.stat_1030618737","value":{"min":3,"max":3}},{"id":"enchant.stat_1030618737","value":{"min":29,"max":29}}]}"#), "{q}");
        assert!(!Sign::read(LEAGUE, &q).unwrap().partial);
        // прошлый поиск этого же пояса возвращает точную строку и цену
        searched(&mut a, T0, 300.0, 12);
        a.hide(); a.cache.clear();
        a.on_item(&belt, T0 + 600_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.rows.list[i].on && !v.rows.list[i + 1].on && v.known.is_some());
        // в списке модов нет пропусков, а повторы - только известные
        let names = crate::data::STOLEN;
        assert!(names.len() == 73 && names.iter().filter(|n| n.is_empty()).count() < 5);
    }

    #[test]
    fn forgemark_is_known_by_kind_of_item() {
        for (class, base, mark) in [("Boots", "Cavalry Boots", "Greater Forgemark"), ("Boots", "Cavalry Boots", "Perfect Forgemark"), ("Rings", "Ruby Ring", "Greater Forgemark"), ("Bows", "Warmonger Bow", "Forgemark")] {
            let mut a = app();
            a.on_item(&format!("Item Class: {class}\nRarity: Rare\nBehemoth Hoof\n{base}\n--------\nItem Level: 81\n--------\n{{ Prefix Modifier \"\" (Tier: 1) }}\n{mark}\n{{ Suffix Modifier \"of Magma\" (Tier: 2) }}\n+39% to Fire Resistance\n"), T0);
            let v = a.view.as_ref().unwrap();
            assert!(v.item.unknown.is_empty() && v.rows.list.iter().any(|r| r.text == mark && r.val.is_none()), "{class} {mark}: {:?}", v.item.unknown);
        }
    }

    #[test]
    fn old_search_does_not_hide_a_newly_known_line() {
        let belt = include_str!("../tests/items/HeadhunterEnchanted.txt");
        let on = |a: &App| { let r = a.view.as_ref().unwrap().rows.list.iter().find(|r| r.text.starts_with("When stealing")).unwrap(); r.on };
        for (now, back) in [(T0, true), (1_798_416_000_000 + 60_000, false)] {
            // игрок искал этот пояс без зачарования: прежняя версия его не знала, а в новой он снял его сам
            let mut a = app();
            a.on_item(belt, now);
            let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.starts_with("When stealing")).unwrap();
            a.act(Act::Row(i), now);
            searched(&mut a, now, 270.0, 857);
            // прежняя версия строки не видела, значит, и привычки её снимать не запомнила
            a.hide(); a.cache.clear(); a.taste = Taste::default();
            a.on_item(belt, now + 600_000);
            assert_eq!(on(&a), back);
            assert_eq!(a.view.as_ref().unwrap().known.is_some(), !back);
        }
    }

    #[test]
    fn fresh_prices_are_asked_every_half_hour() {
        let mut a = app();
        a.update_at = 0;
        let mut asked = |min: u64| a.on_item(&tablet(29, GOLD), T0 + min * 60_000).iter().filter(|c| matches!(c, Cmd::Update(false))).count();
        assert_eq!([asked(0), asked(1), asked(29), asked(31), asked(32), asked(62)], [1, 0, 0, 1, 0, 1]);
    }

    #[test]
    fn numbers_go_out_as_written() {
        // «12% increased Effectiveness» уходило как «не меньше -12»: под такой фильтр подходит любая табличка с этим модом
        let mut a = app();
        a.on_item(&tablet(29, "Monsters have 12% increased Effectiveness"), T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.contains("Effectiveness")).unwrap();
        if !a.view.as_ref().unwrap().rows.list[i].on { a.act(Act::Row(i), T0); }
        let v = a.view.as_ref().unwrap();
        assert!(v.rows.list[i].min == Some(12.0) && !v.rows.list[i].lower);
        let q = trade::query(&v.item, &v.rows, &a.db, v.opts, 0);
        assert!(q.contains("\"id\":\"explicit.stat_2065500219\",\"value\":{\"min\":12}"), "{q}");
        // прежние поиски игрока с минусом находили любой ролл: теперь это «от 10»
        let s = |n: &str| Sign::read(LEAGUE, &q.replace("{\"min\":12}", &format!("{{\"min\":{n}}}"))).unwrap();
        assert!(s("-12") == s("10") && s("-14.5") == s("10") && s("12").near(&s("-12")).is_none());
    }

    #[test]
    fn dearest_known_set_sets_the_price() {
        // таблица из базы цен: что нашли сборщик и другие игроки по парам модов
        let mut a = app();
        let id = |t: &str| match t { "rare" => "explicit.stat_3793155082", "spirits" => "explicit.stat_775597083", "gold" => "explicit.stat_1276056105", _ => "explicit.stat_1825943485" };
        let note = |mods: &[(&str, f32)], div: f32, total: u32, ago: u64, conf: u8| {
            let f: Vec<String> = std::iter::once("{\"id\":\"pseudo.pseudo_number_of_uses_remaining\",\"value\":{\"min\":10}}".to_string()).chain(mods.iter().map(|m| format!("{{\"id\":\"{}\",\"value\":{{\"min\":{}}}}}", id(m.0), m.1))).collect();
            let body = format!("{{\"query\":{{\"status\":{{\"option\":\"securable\"}},\"type\":\"Overseer Tablet\",\"stats\":[{{\"type\":\"and\",\"filters\":[{}]}}],\"filters\":{{\"type_filters\":{{\"filters\":{{\"rarity\":{{\"option\":\"rare\"}}}}}},\"misc_filters\":{{\"filters\":{{\"corrupted\":{{\"option\":\"false\"}},\"mirrored\":{{\"option\":\"false\"}},\"sanctified\":{{\"option\":\"false\"}}}}}}}}}},\"sort\":{{\"price\":\"asc\"}}}}", f.join(","));
            // как в настоящей базе: условия без чисел туда не пишутся
            let ask = Sign { flags: Vec::new(), ..Sign::read(LEAGUE, &body).unwrap() };
            Note { time: T0 / 1000 - ago, text: 0, ask, price: trade::Verdict { div, lo: div * 0.9, hi: div * 1.2, conf, quick: div * 0.87, ..trade::Verdict::default() }, total, good: true, wide: false }
        };
        a.table.keep = 8 * 86_400;
        a.table.fill(vec![note(&[("spirits", 2.0)], 1.0, 2000, 4000, 2), note(&[("spirits", 2.0), ("gold", 20.0)], 1.4, 300, 4000, 2), note(&[("spirits", 2.0), ("rare", 25.0)], 9.5, 240, 100_000, 2), note(&[("gold", 20.0), ("ess", 70.0)], 500.0, 1, 4000, 0), note(&[("rare", 60.0), ("ess", 70.0)], 80.0, 30, 4000, 2)]);
        let at = |a: &App, t: &str| a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.contains(t)).unwrap_or_else(|| panic!("нет строки {t}"));
        let on = |a: &App, t: &str| a.view.as_ref().unwrap().rows.list[at(a, t)].on;
        // на вещи подходят три набора: берём самый дорогой, не верим единственному лоту по 500 и набору, где монстров вдвое больше
        a.on_item(&tablet(29, GOLD), T0);
        let (k, age, people) = a.view.as_ref().unwrap().known.expect("цена из таблицы");
        assert!(k.div == 9.5 && people == TABLE && age == 1666 && on(&a, "Rare Monsters") && on(&a, "Azmeri") && !on(&a, "Gold") && !on(&a, "Essences"));
        assert_eq!(asks(&a.pump(T0 + 10)), (0, 0));
        // сняли монстров - цена пары духов с ничем, то есть просто духов
        let i = at(&a, "Rare Monsters");
        a.act(Act::Row(i), T0 + 100);
        assert_eq!(a.view.as_ref().unwrap().known.unwrap().0.div, 1.0);
        // монстров почти вдвое больше, чем в том поиске: цена та же, но это «от»
        a.hide();
        a.on_item(&tablet(36, GOLD), T0);
        assert!(a.view.as_ref().unwrap().known.unwrap().0.div == 9.5 && a.view.as_ref().unwrap().least);
        // монстров меньше, чем искали: та пара уже не подходит
        a.hide();
        a.on_item(&tablet(15, GOLD), T0);
        assert!(a.view.as_ref().unwrap().known.map_or(true, |k| k.0.div < 2.0));
        // дешёвый набор без дорогого мода ценой вещи не называем: предлагаем полный и показываем свою оценку
        let mut c = app();
        c.table.keep = 8 * 86_400;
        c.table.fill(vec![note(&[("spirits", 2.0), ("ess", 70.0)], 0.2, 900, 4000, 2)]);
        c.on_item(&tablet(33, GOLD), T0);
        let v = c.view.as_ref().unwrap();
        assert!(v.known.is_none() && v.guess.as_ref().unwrap().div > 0.3 && on(&c, "Rare Monsters") && on(&c, "Azmeri"));
        // свой поиск важнее таблицы
        a.hide();
        a.on_item(&tablet(29, GOLD), T0);
        searched(&mut a, T0, 8.0, 200);
        a.hide();
        a.on_item(&tablet(30, GOLD).replace("Transcendental", "Mine"), T0 + 5_000_000);
        let k = a.view.as_ref().unwrap().known.unwrap();
        assert!((8.0..8.3).contains(&k.0.div) && k.2 == 0);
        // но вчерашний свой уступает свежей таблице
        a.table.fill(vec![Note { time: T0 / 1000 + 90_000, ..note(&[("spirits", 2.0), ("rare", 28.0)], 6.5, 300, 0, 2) }]);
        a.hide();
        a.on_item(&tablet(30, GOLD).replace("Transcendental", "Next"), T0 + 100_000_000);
        let k = a.view.as_ref().unwrap().known.unwrap();
        assert!(k.0.div == 6.5 && k.2 == TABLE, "{k:?}");
        // через неделю с лишним таблица молчит
        a.hide(); a.memory.clear();
        a.on_item(&tablet(29, GOLD).replace("Transcendental", "Late"), T0 + 10 * 86_400_000);
        assert!(a.view.as_ref().unwrap().known.is_none());
    }

    #[test]
    fn wide_search_is_remembered_as_a_lower_bound() {
        // скрин игрока: нашлось 119 лотов по 5-6 дивайнов с пометкой «слишком много», а при новом открытии снова догадка 3.2
        let mut a = app();
        let text = tablet(29, "54% increased Rarity of Items dropped by Map Bosses");
        a.on_item(&text, T0);
        // ищем по одному моду из нескольких ценных
        for r in a.view.as_mut().unwrap().rows.list.iter_mut() { if matches!(r.q, Q::Stat(_)) && r.stat != u16::MAX - 10 { r.on = r.text.contains("Azmeri"); } }
        let line = searched(&mut a, T0, 5.0, 2000);
        assert!(a.view.as_ref().unwrap().loose, "лотов слишком много");
        a.hide();
        a.on_item(&text, T0 + 7_200_000);
        let v = a.view.as_ref().unwrap();
        assert!((5.0..5.3).contains(&v.known.expect("цену помним").0.div) && v.least, "но показываем её как «от»");
        // и после перезапуска
        let mut b = app();
        b.relearn(&line, None);
        b.on_item(&text, T0 + 7_200_000);
        assert!(b.view.as_ref().unwrap().known.is_some() && b.view.as_ref().unwrap().least && b.learned.rec.is_empty(), "оценку по такой цене не учим");
    }

    #[test]
    fn price_of_one_mod_set_does_not_leak_to_another() {
        // Жалоба игрока: весь день искал «духи + количество редких монстров» по 9-10 дивайнов, и таблетка с теми же духами,
        // но с редкостью монстров вместо количества (на рынке 1-2) стала показывать 10.
        let mut a = app();
        let other = tablet(20, GOLD).replace("Map has 20% increased number of Rare Monsters", "Map has 18% increased Monster Rarity");
        a.on_item(&other, T0);
        let was = a.view.as_ref().unwrap().guess.clone().unwrap().div;
        a.hide();
        for i in 0..20u32 {
            let small = [GOLD, "12% increased Experience gain in Map", "31% increased Quantity of Waystones found in Map"][i as usize % 3];
            a.on_item(&tablet(26 + i % 9, small).replace("Transcendental", &format!("T{i}")), T0 + i as u64 * 700_000);
            searched(&mut a, T0 + i as u64 * 700_000, 9.0 + (i % 3) as f32 * 0.5, 81);
            a.hide();
        }
        a.on_item(&other, T0 + 20_000_000);
        let v = a.view.as_ref().unwrap();
        let now = v.guess.as_ref().unwrap().div;
        assert!(v.known.is_none() && now < was * 1.6, "было {was}, стало {now}");
        a.hide();
        // а таблетке с теми же двумя модами и другими числами эти поиски помогают
        a.on_item(&tablet(20, GOLD).replace("Transcendental", "Another"), T0 + 20_000_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.known.map_or(v.guess.as_ref().unwrap().div, |k| k.0.div) > 3.0);
        // много разных наборов, и все дороже оценки, - значит, вырос сам рынок: тогда поднимаем всем, но осторожно
        let mut l = Learned::default();
        let f = crate::estimate::Facts::default();
        for i in 0..12u16 { l.add(Rec { g: 8, class: 0, y: 0.0, real: 1.0, day: 5, ask: vec![(100 + i, 1.0)], base: 0 }); }
        let s = l.fix(8, 0.0, 5, &f, 0, None);
        assert!((0.5..0.9).contains(&s.shift) && s.near == 0.0, "{s:?}");
        // один и тот же набор на разных базах - всё ещё один набор
        let mut l = Learned::default();
        for i in 0..12u32 { l.add(Rec { g: 8, class: 0, y: 0.0, real: 3.0, day: 5, ask: vec![(100, 1.0)], base: i + 1 }); }
        assert_eq!(l.fix(8, 0.0, 5, &f, 0, None).shift, 0.0);
        // сто повторов не делают догадку увереннее одного поиска с теми же модами
        let mut f = f; f.stats = vec![(100, 0.7), (200, 1.0)];
        let one = |n: u32| { let mut l = Learned::default(); for i in 0..n { l.add(Rec { g: 8, class: 0, y: 0.0, real: 3.0, day: 5, ask: vec![(100, 0.8 + i as f32 * 0.001)], base: 0 }); } l.fix(8, 0.0, 5, &f, 0, None) };
        assert!((one(1).shift - one(100).shift).abs() < 0.35, "{:?} {:?}", one(1), one(100));
    }

    #[test]
    fn remembered_mods_win_over_the_automatic_choice() {
        let mut a = app();
        let at = |a: &App, t: &str| a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.contains(t)).unwrap();
        let on = |a: &App| ["Gold", "Rare Monsters", "Azmeri", "Essences"].map(|t| a.view.as_ref().unwrap().rows.list[at(a, t)].on);
        // игрок искал эссенции и духов - не то, что предлагает программа
        a.on_item(&tablet(33, GOLD), T0);
        for (t, want) in [("Gold", false), ("Rare Monsters", false), ("Azmeri", true), ("Essences", true)] { let i = at(&a, t); if a.view.as_ref().unwrap().rows.list[i].on != want { a.act(Act::Row(i), T0); } }
        searched(&mut a, T0, 4.0, 60);
        a.hide();
        // монстров он снял сам - значит, и на следующей они не нужны
        a.on_item(&tablet(12, GOLD), T0 + 60_000);
        assert_eq!(on(&a), [false, false, true, true]);
        assert!((4.0..4.3).contains(&a.view.as_ref().unwrap().known.unwrap().0.div));
        a.hide();
        // И без привычки: набор нашли дороже, чем своя оценка всей вещи, - значит, вещь стоит не меньше.
        let habits = std::mem::take(&mut a.taste);
        a.on_item(&tablet(33, GOLD).replace("Transcendental", "Fourth"), T0 + 60_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.guess.as_ref().unwrap().div < 4.0 && (4.0..4.3).contains(&v.known.unwrap().0.div));
        a.hide();
        a.taste = habits;
        a.on_item(&tablet(12, GOLD), T0 + 60_000);
        // нашёл и более дорогой набор: на вещи есть оба - показываем дорогой
        for t in ["Essences", "Rare Monsters"] { let i = at(&a, t); a.act(Act::Row(i), T0 + 60_000); }
        searched(&mut a, T0 + 120_000, 9.0, 81);
        a.taste = Taste::default();
        a.hide();
        a.on_item(&tablet(12, "12% increased Experience gain in Map").replace("Transcendental", "Other"), T0 + 180_000);
        assert!((9.0..9.3).contains(&a.view.as_ref().unwrap().known.unwrap().0.div));
        // монстров на вещи намного больше - прежняя цена для неё не указ, а вот духи с эссенциями те же
        a.hide();
        a.on_item(&tablet(33, "12% increased Experience gain in Map").replace("Transcendental", "Third"), T0 + 240_000);
        assert!(a.view.as_ref().unwrap().known.map_or(true, |k| k.0.div < 5.0));
    }

    #[test]
    fn price_on_screen_belongs_to_the_ticks_on_screen() {
        let mut a = app();
        a.on_item(&tablet(33, GOLD), T0);
        searched(&mut a, T0, 9.0, 81);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.contains("Gold")).unwrap();
        // добавили мод: прежняя цена остаётся на виду, но уже не как ответ на этот выбор
        a.act(Act::Row(i), T0 + 1000);
        let v = a.view.as_ref().unwrap();
        assert!(v.verdict.is_some() && v.phase == Phase::Idle && v.known.is_none());
        searched(&mut a, T0 + 60_000, 20.0, 12);
        // вернулись к первому набору: цена у него своя, а не 20 от второго
        a.act(Act::Row(i), T0 + 61_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.verdict.is_none() && (9.0..9.3).contains(&v.known.unwrap().0.div) && v.best().unwrap() < 10.0);
        // «шире на 10%» после повторного открытия так и остаётся «шире»
        a.act(Act::Mode(1), T0 + 62_000);
        searched(&mut a, T0 + 120_000, 8.0, 200);
        a.hide(); a.on_item(&tablet(33, GOLD), T0 + 9_000_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.mode == 1 && (8.0..8.3).contains(&v.known.unwrap().0.div));
    }

    #[test]
    fn repeating_one_check_does_not_add_certainty() {
        let mut a = app();
        let text = tablet(33, GOLD);
        for i in 0..5 { a.on_item(&text, T0 + i * 700_000); let c = a.act(Act::Search, T0 + i * 700_000); if http(&c, "/search/").is_some() { a.hide(); a.on_item(&text, T0 + i * 700_000); } searched_or_cached(&mut a, T0 + i * 700_000); a.hide(); }
        assert_eq!(a.learned.rec.len(), 1);
        // память из будущего (сбитые часы) ценой не считается
        assert!(a.memory.len() == 1);
        a.on_item(&tablet(32, GOLD), T0 - 86_400_000);
        assert!(a.view.as_ref().unwrap().known.is_none());
    }
    /// Дожидается ответа на поиск, даже если он ушёл из прежнего окна или взят из памяти.
    fn searched_or_cached(a: &mut App, now: u64) {
        a.act(Act::Search, now);
        let ids: Vec<(u32, bool)> = a.running.iter().filter(|r| r.1.trade()).map(|r| (r.0, matches!(r.1, Job::Search { .. }))).collect();
        for (id, search) in ids { if search {
            let c = a.reply(id, 200, &none, r#"{"id":"q","total":81,"result":["i01","i02","i03"]}"#, now + 100);
            if let Some((id, ..)) = http(&c, "/fetch/") { let l: Vec<String> = (0..3).map(|i| format!(r#"{{"id":"i{i}","listing":{{"price":{{"amount":9,"currency":"divine"}},"account":{{"name":"p{i}#1"}},"indexed":"2026-12-26T18:00:00Z"}},"item":{{"baseType":"Overseer Tablet","typeLine":"Overseer Tablet","ilvl":80}}}}"#)).collect(); a.reply(id, 200, &none, &format!(r#"{{"result":[{}]}}"#, l.join(",")), now + 200); }
        } }
    }

    #[test]
    fn split_mod_gets_the_right_ticks_back() {
        // фрактурные 164% и обычные 78%: на трейд уходит сумма, а вернуться должны ровно те галочки, что были
        let text = item("FracturedPlusSame");
        for (f, alt, two) in [(true, false, true), (true, false, false), (false, true, true), (false, true, false), (false, false, true)] {
            let mut a = app();
            a.on_item(&text, T0);
            let l = &mut a.view.as_mut().unwrap().rows.list;
            let i = l.iter().position(|r| r.kind == rows::Kind::Fractured && r.text.starts_with("164%")).unwrap();
            let j = l.iter().position(|r| r.kind == rows::Kind::Explicit && r.text.starts_with("78%")).unwrap();
            for x in l.iter_mut().filter(|x| matches!(x.q, Q::Stat(_))) { x.on = false; }
            l[i].on = f; l[i + 1].on = alt; l[j].on = two;
            let line = searched(&mut a, T0, 70.0, 9);
            let mut b = app();
            b.relearn(&line, None);
            b.on_item(&text, T0 + 1000);
            let l = &b.view.as_ref().unwrap().rows.list;
            assert_eq!((l[i].on, l[i + 1].on, l[j].on), (f, alt, two));
        }
    }

    #[test]
    fn habits_are_read_from_old_checks() {
        // файл проверок без файла привычек - так будет у всех, кто ставит эту версию поверх прежней
        let line = |time: u64, text: &str, mods: &[(&str, u32)]| format!("{time}\t{LEAGUE}\t10\t9\t11\t2\t81\t0\t0\t0\t{{\"query\":{{\"status\":{{\"option\":\"securable\"}},\"type\":\"Overseer Tablet\",\"stats\":[{{\"type\":\"and\",\"filters\":[{}]}}]}}}}\t{}\n",
            mods.iter().map(|m| format!("{{\"id\":\"{}\",\"value\":{{\"min\":{}}}}}", m.0, m.1)).collect::<Vec<_>>().join(","), text.replace('\n', "\\n"));
        let (rare, spirits, gold) = ("explicit.stat_3793155082", "explicit.stat_775597083", "explicit.stat_1276056105");
        let t0 = 1_798_360_000;
        let two = line(t0, &tablet(20, GOLD), &[(gold, 27), (spirits, 2)]) + &line(t0 + 60, &tablet(21, GOLD), &[(gold, 27), (spirits, 2)]);
        let on = |a: &App, t: &str| a.view.as_ref().unwrap().rows.list.iter().any(|r| r.on && r.text.contains(t));
        let mut a = app();
        a.relearn(&two, None);
        a.on_item(&tablet(33, GOLD), T0);
        assert!(on(&a, "Gold") && on(&a, "Azmeri") && !on(&a, "Rare Monsters"));
        // потом игрок вернулся к монстрам: последний выбор важнее
        let mut a = app();
        a.relearn(&(two.clone() + &line(t0 + 120, &tablet(30, GOLD), &[(rare, 30), (spirits, 2)]) + &line(t0 + 180, &tablet(31, GOLD), &[(rare, 31), (spirits, 2)])), None);
        a.on_item(&tablet(33, GOLD), T0);
        assert!(!on(&a, "Gold") && on(&a, "Azmeri") && on(&a, "Rare Monsters"));
        // проверки, сделанные до утра 27.12, выбирала ещё сама программа: по ним о привычках не судим
        let mut a = app();
        a.relearn(&two.replace(&t0.to_string(), "1798300000").replace(&(t0 + 60).to_string(), "1798300060"), None);
        assert!(a.taste.map.is_empty() && a.memory.len() == 2);
    }

    #[test]
    fn the_same_item_gets_its_ticks_and_numbers_back() {
        let mut a = app();
        let text = tablet(33, GOLD);
        a.on_item(&text, T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.text.contains("Rare Monsters")).unwrap();
        a.act(Act::Row(i), T0); if !a.view.as_ref().unwrap().rows.list[i].on { a.act(Act::Row(i), T0); }
        a.act(Act::Input(i, false), T0); for c in "25".chars() { a.typed(c, T0); } a.act(Act::Base, T0);
        let line = searched(&mut a, T0, 7.0, 90);
        let q = a.asked.clone().unwrap().body;
        a.hide();
        a.on_item(&text, T0 + 3_000_000);
        let v = a.view.as_ref().unwrap();
        assert!(v.rows.list[i].min == Some(25.0) && trade::query(&v.item, &v.rows, &a.db, v.opts, 0) == q);
        // то же самое - из файла проверок, после перезапуска или замены программы
        let mut b = app();
        b.relearn(&line, None);
        b.on_item(&text, T0 + 3_000_000);
        let v = b.view.as_ref().unwrap();
        assert!(v.rows.list[i].min == Some(25.0) && v.known.is_some() && trade::query(&v.item, &v.rows, &b.db, v.opts, 0) == q);
    }

    #[test]
    fn new_item_does_not_spend_a_search_on_the_old_one() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let id = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        a.reply(id, 429, &|h| if h == "Retry-After" { "60".into() } else { String::new() }, "", T0 + 100);
        assert!(a.waiting());
        // пауза кончилась, но игрок уже смотрит другую вещь
        let c = a.on_item(&item("WandRareItem"), T0 + 90_000);
        assert!(http(&c, "/search/").is_none() && !a.waiting());
    }

    #[test]
    fn fractured_mod_can_be_searched_both_ways() {
        let mut a = app();
        a.on_item(&item("FracturedItem"), T0);
        let v = a.view.as_mut().unwrap();
        let i = v.rows.list.iter().position(|r| r.kind == rows::Kind::Fractured).expect("жёлтая строка");
        assert!(v.rows.list[i + 1].alt && v.rows.list[i].text == v.rows.list[i + 1].text);
        // готовый лук ищем по урону: с фрактурным модом нашлись бы единицы. Но включить его можно одним кликом, тогда двойник не виден
        assert!(!v.rows.list[i].on && v.rows.shown(i + 1));
        a.act(Act::Row(i), T0);
        assert!(a.view.as_ref().unwrap().rows.list[i].on && !a.view.as_ref().unwrap().rows.shown(i + 1));
        let q = |a: &App| { let v = a.view.as_ref().unwrap(); trade::query(&v.item, &v.rows, &a.db, v.opts, 0) };
        assert!(q(&a).contains("\"fractured.stat_1940865751\"") && !q(&a).contains("explicit.stat_1940865751"));
        // клик по жёлтому снимает его, ниже появляется обычный мод для выбора
        a.act(Act::Row(i), T0);
        assert!(a.view.as_ref().unwrap().rows.shown(i + 1) && !q(&a).contains("stat_1940865751"));
        a.act(Act::Row(i + 1), T0);
        assert!(q(&a).contains("\"explicit.stat_1940865751\"") && !q(&a).contains("fractured."));
        // правка числа у снятого жёлтого мода тоже не должна включить оба сразу
        a.act(Act::Input(i, false), T0);
        assert!(q(&a).contains("fractured.stat_1940865751") && !q(&a).contains("explicit.stat_1940865751"));
        a.typed('\u{1b}', T0);
        a.act(Act::Row(i), T0);
        // и обратно
        a.act(Act::Row(i), T0);
        assert!(q(&a).contains("fractured.stat_1940865751") && !q(&a).contains("explicit.stat_1940865751"));
    }

    #[test]
    fn corruption_mods_are_searched_as_enchants() {
        let mut a = app();
        a.on_item(&item("TwiceCorrupted"), T0);
        let v = a.view.as_ref().unwrap();
        assert!(v.item.twice && v.item.corrupted);
        let e: Vec<_> = v.rows.list.iter().filter(|r| r.kind == rows::Kind::Enchant).collect();
        assert_eq!(e.len(), 2, "оба мода порчи видны отдельно");
        assert!(e.iter().all(|r| !r.hidden && matches!(&r.q, Q::Stat(s) if s[0].starts_with("enchant."))));
        assert!(v.rows.list.iter().any(|r| r.text == "Twice Corrupted"));
        // незнакомый заголовок без префикса и суффикса - тоже порча, а не обычный мод
        let t = item("TwiceCorrupted").replace("{ Corruption Enhancement — Damage, Elemental, Attack }", "{ Some New Modifier — Damage }");
        a.on_item(&t, T0);
        assert_eq!(a.view.as_ref().unwrap().rows.list.iter().filter(|r| r.kind == rows::Kind::Enchant).count(), 2);
    }

    #[test]
    fn boosted_mod_shows_the_number_seen_in_game() {
        // качество амулета усиливает мод: в буфере +3 и пометка «40% Increased», в игре на вещи +4
        let mut a = app();
        a.on_item("Item Class: Amulets\nRarity: Rare\nBrood Locket\nGold Amulet\n--------\nItem Level: 81\n--------\n{ Suffix Modifier \"of the Sorcerer\" (Tier: 1) — Caster, Gem — 40% Increased }\n+3 to Level of all Spell Skills\n{ Prefix Modifier \"X\" (Tier: 1) — Life }\n+100(90-105) to maximum Life", T0);
        let get = |a: &App| { let v = a.view.as_ref().unwrap(); let r = v.rows.list.iter().find(|r| r.text.contains("Spell Skills")).unwrap(); (r.text.clone(), r.min) };
        assert_eq!(get(&a), ("+4 to Level of all Spell Skills".into(), Some(4.0)));
        a.act(Act::Mode(1), T0);
        assert_eq!(get(&a).1, Some(4.0), "на 10% слабее, чем +4, - это +4, а не 3.6");
    }

    #[test]
    fn rate_limit_waits_and_repeats() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let c = a.act(Act::Search, T0);
        let id = http(&c, "/search/").unwrap().0;
        let c = a.reply(id, 429, &|h| if h == "Retry-After" { "600".into() } else { String::new() }, "", T0 + 200);
        assert!(http(&c, "/search/").is_none());
        assert!(matches!(a.view.as_ref().unwrap().phase, Phase::Wait(s) if s > 590));
        assert!(http(&a.pump(T0 + 300_000), "/search/").is_none());
        assert!(http(&a.pump(T0 + 602_000), "/search/").is_some(), "после паузы повторяет сам");
    }

    #[test]
    fn unique_with_nothing_to_drop_finishes() {
        let mut a = app();
        a.on_item(&item("BloodMagicHelmet"), T0);
        let mut c = a.act(Act::Search, T0);
        for i in 0..4 { let Some((id, ..)) = http(&c, "/search/") else { break }; c = a.reply(id, 200, &none, EMPTY, T0 + 300 * (i + 1)); }
        assert_eq!(a.view.as_ref().unwrap().phase, Phase::Done);
    }

    #[test]
    fn no_automatic_searches_when_budget_is_low() {
        let mut a = app();
        a.cfg.relax = true;
        a.on_item(&item("RareItem"), T0);
        let id = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        // сервер говорит, что за пять минут потрачена половина: сами больше не тратим
        let h = |k: &str| match k { "X-Rate-Limit-Ip" => "5:10:60,15:60:300,30:300:1800".into(), "X-Rate-Limit-Ip-State" => "1:10:0,3:60:0,14:300:0".into(), _ => String::new() };
        let c = a.reply(id, 200, &h, EMPTY, T0 + 100);
        assert!(http(&c, "/search/").is_none() && !a.waiting());
        assert_eq!(a.view.as_ref().unwrap().phase, Phase::Done);
    }

    #[test]
    fn changing_filters_cancels_running_search() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let id = http(&a.act(Act::Search, T0), "/search/").unwrap().0;
        a.act(Act::Row(1), T0 + 50);
        a.reply(id, 200, &none, r#"{"id":"q","total":5,"result":["aa","bb"]}"#, T0 + 300);
        let v = a.view.as_ref().unwrap();
        assert!(v.phase == Phase::Idle && v.total == 0 && !a.waiting());
    }

    #[test]
    fn typing_numbers() {
        let mut a = app();
        a.on_item(&item("RareItem"), T0);
        let i = a.view.as_ref().unwrap().rows.list.iter().position(|r| r.label == "DPS").unwrap();
        assert!(a.act(Act::Input(i, false), T0).contains(&Cmd::Keys(true)));
        for c in "15.5x".chars() { a.typed(c, T0); }
        let c = a.typed('\r', T0);
        assert!(c.contains(&Cmd::Keys(false)));
        assert!(http(&c, "/search/").unwrap().2.unwrap().contains("\"dps\":{\"min\":15.5}"));
    }

    #[test]
    fn hostile_clipboard_does_not_crash() {
        let mut a = app();
        let big = "9".repeat(100);
        let many = "Desecrated Prefix\n".repeat(300);
        for t in [format!("Item Class: Bows\nRarity: Rare\nA\nWarmonger Bow\n--------\nPhysical Damage: {big}-{big}\nAttacks per Second: 1\n--------\nItem Level: {big}"),
                  format!("Item Class: Bows\nRarity: Rare\nA\nWarmonger Bow\n--------\n{{ Prefix Modifier \"Veiled\" }}\n{many}--------\n{many}"),
                  format!("Item Class: Rings\nRarity: Rare\nA\nRuby Ring\n--------\n{{ Prefix Modifier \"X\" (Tier: {big}) — a — {big}% Increased }}\n+{big}({big}-{big}) to maximum Life"),
                  format!("Item Class: Bows\nRarity: Rare\n{0}\n{0}\n--------\nItem Level: 80\n--------\n{{ Prefix Modifier \"X\" }}\n{0}\n{1}", "W".repeat(9000), "+1 to Strength\n".repeat(900)),
                  "Item Class: Rings\nRarity: Rare\nA\nRuby Ring\n--------\nItem Level: 80\n--------\nNote: ~b/o 1/0 divine".into(), "Item Class: Rings\nRarity: Rare\nA\nRuby Ring\n--------\nItem Level: 80\n--------\nNote: ~b/o NaN divine".into(),
                  "Rarity: Rare\n".repeat(9000)] {
            a.on_item(&t, T0);
            if let Some((c, _)) = a.draw(1.0, 900.0) { assert!(c.h < 1100, "окно не выше экрана: {}", c.h); }
            for c in a.act(Act::Search, T0) { if let Cmd::Http { body: Some(b), .. } = c { assert!(crate::json::J::parse(&b).is_some() && !b.contains("inf") && !b.contains("NaN"), "{b}"); } }
        }
    }

    #[test]
    fn every_item_draws_everywhere() {
        // ни один предмет, экран и масштаб не должен уронить программу
        let mut a = app();
        for f in std::fs::read_dir(format!("{}/tests/items", env!("CARGO_MANIFEST_DIR"))).unwrap() {
            let t = std::fs::read_to_string(f.unwrap().path()).unwrap();
            a.on_item(&t, T0);
            assert!(a.view.is_some());
            for s in [0.7, 1.0, 1.7] {
                let (c, k) = a.draw(s, 900.0).unwrap();
                assert!(c.w > 100 && c.h as f32 > 110.0 * s && c.h as f32 <= 931.0 * s && k <= s);
                for (r, _) in a.hits.clone() { a.hover(r.0 + 1.0, r.1 + 1.0); }
                a.draw(s, 900.0);
            }
            assert!(a.tag(1.0).is_some());
        }
        for t in ["", "Rarity: ", "Item Class: Bows\nRarity: Rare", "Rarity: Rare\n--------\n{", "Item Class: \nRarity: Unique\nX\n--------\n{ Prefix Modifier \"\n+1(1-", "Редкость: Редкий\nЛук"] { a.on_item(t, T0); a.draw(1.0, 900.0); }
    }
}
