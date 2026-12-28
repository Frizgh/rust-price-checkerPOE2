//! Помощник разработчика: разбирает предметы из файлов и печатает, что понял.
use pricecheck::{data::Db, item::Item};
#[path = "train.rs"]
mod train;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let t = std::time::Instant::now();
    let db = Db::embedded();
    eprintln!("база: {:?}, номеров {}", t.elapsed(), db.stats.len());
    match a.first().map(String::as_str) {
        Some("parse") => for f in &a[1..] {
            let s = std::fs::read_to_string(f).unwrap();
            println!("=== {f}");
            match Item::parse(&s, &db) {
                Err(e) => println!("ОШИБКА {e:?}"),
                Ok(i) => {
                    println!("{:?} | {} | {} | класс {} -> {} | ilvl {:?} req {:?} q{} | физ {:?} стих {:?} крит {} aps {} | бр {} укл {} щит {} ward {} блок {} дух {} | гн {} стак {:?} гем {:?} исп {:?} кам {:?}",
                        i.rarity, i.name, i.base, i.class_name, i.category(&db), i.ilvl, i.req_level, i.quality, i.phys, i.ele, i.crit, i.aps, i.armour, i.evasion, i.es, i.ward, i.block, i.spirit, i.sockets, i.stack, i.gem_level, i.uses, i.way);
                    println!("  флаги: неоп {} порча {} зерк {} раск {} завуал {:?} цена [{}] П{} С{}", i.unidentified, i.corrupted, i.mirrored, i.fractured, i.veiled, i.note, i.count(pricecheck::data::Gen::Prefix), i.count(pricecheck::data::Gen::Suffix));
                    for m in &i.mods {
                        println!("  {:?} {:?} T{} {:?} «{}» -> {}", m.ty, m.gen, m.tier.unwrap_or(0), m.name, m.text.replace('\n', " / "), m.hits.iter().map(|h| format!("{}={}[{}..{}]", db.stats[h.stat as usize].id, h.v, h.lo, h.hi)).collect::<Vec<_>>().join(" ИЛИ "));
                    }
                    for u in &i.unknown { println!("  ?? {u}"); }
                    let k = pricecheck::rows::Known::new(&db);
                    let r = pricecheck::rows::build(&i, &db, &k);
                    println!("  --- база {} имя {}", r.base_on, r.name_on);
                    let m = pricecheck::estimate::Model::embedded(&db); let mut r = r;
                    if let Some(g) = m.guess(&i, &db, &k) { pricecheck::app::apply_guess(&mut r, &i, &g, &db, &k, &m, m.look(&i, &db)); }
                    println!("  ожидаем лотов {:.0}", 10f32.powf(pricecheck::rows::expect(&r, &i, &db, m.look(&i, &db))));
                    for x in &r.list { print!("  x{:<5.1} сужает {:.2} ", x.mult, pricecheck::rows::narrow(x, &i, &db, m.look(&i, &db), pricecheck::freq::kind(&r), false)); println!("  {}{} {:4} {}{} [{} .. {}]{} {:?}", if x.on { '●' } else { '○' }, if x.hidden { "скр" } else { "   " }, x.tier, if x.label.is_empty() { String::new() } else { format!("{}: ", x.label) }, x.text.replace('\n', " / "), x.min.map_or("-".into(), pricecheck::rows::fmt), x.max.map_or("-".into(), pricecheck::rows::fmt), if x.lower { " меньше=лучше" } else { "" }, x.q); }
                }
            }
        },
        // картинка окна: draw предмет.txt кадр.png [масштаб] [шаг,шаг,…]; шаги: hidden est search menu0 set hist fly tag lot row3 …
        Some("draw") => draw(&a),
        Some("ninja") => { let mut n = pricecheck::ninja::Ninja { league: pricecheck::app::LEAGUE.into(), time: 1, ..Default::default() }; for f in &a[2..] { println!("{f} {}", n.add(&std::fs::read_to_string(f).unwrap())); } println!("строк {} экз {} хаос {}", n.lines.len(), n.ex, n.chaos); std::fs::write(&a[1], n.save()).unwrap(); }
        // настоящий поиск через curl: live предмет.txt [кадр.png]
        Some("live") => live(&a),
        // сколько строк модов не узнано на снимке настоящих лотов
        Some("unknown") => {
            let t = std::fs::read_to_string(&a[1]).unwrap();
            let (mut n, mut lines, mut amb) = (0, 0, 0);
            let mut u = std::collections::BTreeMap::<String, usize>::new();
            let t0 = std::time::Instant::now();
            for p in t.split("####\t").skip(1) {
                let Ok(i) = Item::parse(p.split_once('\n').unwrap().1, &db) else { println!("не разобрано: {}", &p[..80.min(p.len())]); continue };
                n += 1; lines += i.mods.len(); amb += i.mods.iter().filter(|m| m.hits.len() > 1).count();
                for x in i.unknown { *u.entry(format!("{} | {}", i.class_name, x)).or_default() += 1; }
            }
            println!("предметов {n}, строк модов {lines}, неоднозначных {amb}, неузнанных {} ({:?} на предмет)", u.values().sum::<usize>(), t0.elapsed() / n.max(1) as u32);
            for (k, c) in u.iter().take(40) { println!("  {c}x {k}"); }
        }
        // наши dps и защита против чисел самого трейда
        Some("dps") => {
            let t = std::fs::read_to_string(&a[1]).unwrap();
            let (mut n, mut ok, mut worst) = (0, 0, Vec::new());
            for p in t.split("####\t").skip(1) {
                let (h, b) = p.split_once('\n').unwrap();
                let j = pricecheck::json::J::parse(h).unwrap();
                let i = Item::parse(b, &db).unwrap();
                let s = pricecheck::rows::at20(&i);
                for (k, v) in [("dps", s.dps), ("pdps", s.pdps), ("edps", s.edps), ("ar", s.ar), ("ev", s.ev), ("es", s.es)] {
                    let Some(r) = j.get(k).num().map(|x| x as f32).filter(|x| *x > 0.0) else { continue };
                    n += 1;
                    let e = (v / r - 1.0).abs();
                    if e < 0.012 || (v - r).abs() <= 1.0 { ok += 1; } else { worst.push((e, format!("{} {k}: у нас {v:.1}, на трейде {r:.1}, q{} порча {}", i.base, i.quality, i.corrupted))); }
                }
            }
            worst.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("чисел {n}, совпало (до 1,2%) {ok}");
            for w in worst.iter().take(12) { println!("  {}", w.1); }
        }
        // частоты модов по видам вещей: freq снимок.txt data/freq.bin
        Some("freq") => {
            let k = pricecheck::rows::Known::new(&db);
            let mut f = pricecheck::freq::Freq::default();
            for p in std::fs::read_to_string(&a[1]).unwrap().split("####\t").skip(1) { let Ok(i) = Item::parse(p.split_once('\n').unwrap().1, &db) else { continue }; if i.rarity == pricecheck::item::Rarity::Rare { f.add(i.category(&db), &pricecheck::rows::build(&i, &db, &k), &db); } }
            let b = f.write(); println!("видов {}, модов {}, записано {} байт", f.cats.len(), f.cats.values().map(|c| c.keys.len()).sum::<usize>(), b.len());
            std::fs::write(&a[2], b).unwrap();
        }
        // сверка прикидки «сколько найдётся» с живыми ответами: expect снимок.txt живые.tsv (заголовок лота, включённые условия, сколько нашёл трейд)
        Some("expect") => {
            use pricecheck::{app, estimate::Model, rows};
            let (k, m) = (rows::Known::new(&db), Model::embedded(&db));
            let txt = std::fs::read_to_string(&a[1]).unwrap();
            let live = std::fs::read_to_string(&a[2]).unwrap();
            let mut err = Vec::new();
            for l in live.lines() {
                let f: Vec<&str> = l.split('\t').collect();
                let Some(p) = txt.split("####\t").skip(1).find(|p| p.split_once('\n').unwrap().0.replace('\t', " ") == f[0]) else { println!("нет вещи {}", f[0]); continue };
                let i = Item::parse(p.split_once('\n').unwrap().1, &db).unwrap();
                let mut r = rows::build(&i, &db, &k);
                if let Some(g) = m.guess(&i, &db, &k) { app::apply_guess(&mut r, &i, &g, &db, &k, &m, m.look(&i, &db)); }
                let mut on: Vec<&str> = f[1].split("; ").collect();
                for x in r.list.iter_mut() { let t = if x.label.is_empty() { x.text.replace('\n', " / ") } else { format!("{} {}", x.label, x.val.map_or(x.text.clone(), rows::fmt)) }; let at = on.iter().position(|o| *o == t); x.on = at.is_some(); if let Some(j) = at { on.remove(j); } }
                let (e, n) = (rows::expect(&r, &i, &db, m.look(&i, &db)), f[2].parse::<f32>().unwrap());
                let real = n.max(0.5).log10();
                if n < 10000.0 { err.push((e.max(-0.3) - real).abs()); }
                println!("ждали {:6.0}  нашлось {:6}  {:18} {}{}", 10f32.powf(e), n, i.category(&db), f[1].replace("Item Rarity Rare; ", "").replace("; Modifiable", "").chars().take(150).collect::<String>(), if on.is_empty() { String::new() } else { format!("  !! не сопоставлено {on:?}") });
            }
            err.sort_by(f32::total_cmp);
            if !err.is_empty() { println!("обычная ошибка: в {:.1} раза, у 80% - не больше {:.1}", 10f32.powf(err[err.len() / 2]), 10f32.powf(err[err.len() * 8 / 10])); }
        }
        // подбор прикидки «сколько найдётся» по живым ответам: tune снимок.txt живые.tsv
        // частоту каждого условия берём из снимка вещей того же вида, а где примеров мало - подмешиваем частоту по тиру
        Some("tune") => {
            use pricecheck::{app, estimate::Model, rows::{self, Kind}};
            let (k, m) = (rows::Known::new(&db), Model::embedded(&db));
            let txt = std::fs::read_to_string(&a[1]).unwrap();
            let mut cats = std::collections::BTreeMap::<String, Vec<(String, rows::Rows)>>::new();
            let tail = |h: &str| h.split(['\t', ' ']).skip(1).collect::<Vec<_>>().join(" ");
            let mut items = std::collections::BTreeMap::<String, &str>::new();
            for p in txt.split("####\t").skip(1) { let (h, b) = p.split_once('\n').unwrap(); let Ok(i) = Item::parse(b, &db) else { continue }; items.insert(tail(h), b); cats.entry(i.category(&db).into()).or_default().push((tail(h), rows::build(&i, &db, &k))); }
            struct L { g: String, y: f32, own: f32, emp: Vec<(f32, f32, f32)>, name: String }
            let mut data: Vec<L> = Vec::new();
            for l in std::fs::read_to_string(&a[2]).unwrap().lines() {
                let f: Vec<&str> = l.split('\t').collect();
                let n: f32 = f[2].parse().unwrap(); if n >= 10000.0 { continue; }
                let Some(b) = items.get(&tail(f[0])) else { println!("нет {}", f[0]); continue };
                let i = Item::parse(b, &db).unwrap(); let cat = i.category(&db).to_string(); let g = m.look(&i, &db);
                let mut r = rows::build(&i, &db, &k);
                if let Some(q) = m.guess(&i, &db, &k) { app::apply_guess(&mut r, &i, &q, &db, &k, &m, m.look(&i, &db)); }
                let mut on: Vec<&str> = f[1].split("; ").collect(); let base = r.base_on; r.base_on = false;
                for x in r.list.iter_mut() { let t = if x.label.is_empty() { x.text.replace('\n', " / ") } else { format!("{} {}", x.label, x.val.map_or(x.text.clone(), rows::fmt)) }; let at = on.iter().position(|o| *o == t); x.on = at.is_some(); if let Some(j) = at { on.remove(j); } }
                if cat == "map.tablet" { r.base_on = base; }
                let lots: Vec<&rows::Rows> = cats[&cat].iter().filter(|x| x.0 != tail(f[0])).map(|x| &x.1).collect();
                let has = |o: &rows::Rows, x: &rows::Row| o.list.iter().any(|y| !y.alt && y.val.map_or(x.val.is_none(), |w| { let v = x.val.unwrap_or(w); if x.lower { w <= v } else { w >= v - v.abs() * 1e-4 } }) && match x.kind { Kind::Prop => y.label == x.label, Kind::Pseudo => y.kind == Kind::Pseudo && y.stat == x.stat, Kind::Fractured => y.kind == Kind::Fractured && y.stat == x.stat, Kind::Enchant | Kind::Implicit | Kind::Rune | Kind::Skill => y.kind == x.kind && y.stat == x.stat, _ => y.stat == x.stat && matches!(y.kind, Kind::Explicit | Kind::Desecrated | Kind::Crafted | Kind::Fractured) });
                let mut emp = Vec::new(); let mut own = 0.0;
                for x in r.list.iter().filter(|x| x.on && matches!(x.q, rows::Q::Num(..) | rows::Q::Stat(_)) && !x.text.contains("uses remaining")) {
                    let c = rows::narrow(x, &i, &db, g, pricecheck::freq::kind(&r), matches!(cat.as_str(), "jewel" | "map.tablet")); own += c;
                    emp.push((lots.iter().filter(|o| has(o, x)).count() as f32, lots.len() as f32, c));
                }
                let gr = if ["armour.boots", "armour.gloves", "armour.chest", "armour.helmet"].contains(&cat.as_str()) { "броня" } else if cat.starts_with("armour.f") || cat.contains("shield") || cat == "armour.buckler" { "щиты" } else if cat.starts_with("weapon.") { "оружие" } else { cat.as_str() };
                data.push(L { g: gr.into(), y: n.max(0.3).log10(), own, emp, name: format!("{cat:16} {n:6} {}", f[1].replace("Item Rarity Rare; ", "").replace("; Modifiable", "").chars().take(120).collect::<String>()) });
            }
            let groups: Vec<String> = { let mut v: Vec<String> = data.iter().map(|d| d.g.clone()).collect(); v.sort(); v.dedup(); v };
            let score = |c: &dyn Fn(&L) -> f32| -> (f32, f32, Vec<(String, f32)>) {
                let (mut e, mut ms) = (Vec::new(), Vec::new());
                for g in &groups { let mut v: Vec<f32> = data.iter().filter(|d| d.g == *g).map(|d| d.y + c(d)).collect(); v.sort_by(f32::total_cmp); let m = (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.0; e.extend(v.iter().map(|x| (x - m).abs())); ms.push((g.clone(), m)); }
                e.sort_by(f32::total_cmp); (e.iter().map(|x| x.min(2.0)).sum::<f32>() / e.len() as f32, e[e.len() * 8 / 10], ms)
            };
            println!("точек {}", data.len());
            for t in [0.7f32, 0.8, 0.9, 1.0] { let s = score(&|d| d.own * t); println!("формула программы, вместе {t}: ошибка {:.3}, 80% до {:.2}; рынок {:.2?}", s.0, s.1, s.2); }
            let mut best = (9.0, 0.0, 0.0, 0.0);
            for sm in [3.0f32, 8.0, 20.0, 40.0, 80.0] { for t in [0.6f32, 0.7, 0.8, 0.9, 1.0] { for w in [0.7f32, 0.85, 1.0] {
                let s = score(&|d| d.emp.iter().map(|(c, n, p)| -((c + sm * 10f32.powf(-p * w)) / (n + sm)).log10()).sum::<f32>() * t);
                if s.0 < best.0 { best = (s.0, sm, t, w); }
            } } }
            let (e, sm, t, w) = best; let c = |d: &L| d.emp.iter().map(|(c, n, p)| -((c + sm * 10f32.powf(-p * w)) / (n + sm)).log10()).sum::<f32>() * t;
            let s = score(&c); println!("по снимку: ошибка {e:.3}, 80% до {:.2}; сглаживание {sm}, вместе {t}, вес тира {w}; рынок {:.2?}", s.1, s.2);
            if a.len() > 3 { for d in &data { let m = s.2.iter().find(|m| m.0 == d.g).unwrap().1; println!("  есть {:5.2} ждали {:5.2} | {}", d.y, m - c(d), d.name); } }
        }
        // где оценка ошибается: по фрактурным модам и числу свободных мест
        Some("resid") => {
            use pricecheck::{data::{Gen, Ty}, estimate::Model, rows};
            let k = rows::Known::new(&db); let m = Model::read(&std::fs::read(&a[2]).unwrap(), &db).unwrap();
            let mut t = std::collections::BTreeMap::<String, Vec<f32>>::new();
            for p in std::fs::read_to_string(&a[1]).unwrap().split("####\t").skip(1) {
                let (h, b) = p.split_once('\n').unwrap(); let Ok(i) = Item::parse(b, &db) else { continue };
                let cat = i.category(&db); if !(cat.starts_with("weapon.") || cat.starts_with("armour.") || cat.starts_with("accessory.")) { continue; }
                let Some(g) = m.guess(&i, &db, &k) else { continue };
                let ask: f32 = h.split('\t').next().unwrap().parse().unwrap(); if !(0.0005..600.0).contains(&ask) { continue; }
                let frac = i.mods.iter().filter(|m| m.ty == Ty::Fractured && !rows::junk(&m.text)).map(|m| m.tier.unwrap_or(9)).min();
                let all = i.mods.iter().filter(|m| m.gen != Gen::None).map(|m| m.group).collect::<std::collections::BTreeSet<_>>().len();
                let fr = i.mods.iter().filter(|m| m.ty == Ty::Fractured).map(|m| m.group).collect::<std::collections::BTreeSet<_>>().len();
                let key = format!("{} | {} | свободно {}", if cat.starts_with("weapon.") { "оружие" } else if cat.starts_with("armour.") { "броня" } else { "бижа" }, match (frac, fr) { (_, 0) => "без фракт.", (_, n) if n > 1 => "много фракт.", (Some(1), _) => "фракт. T1", (Some(2), _) => "фракт. T2", _ => "фракт. слабый" }, if !i.modifiable() { "- порча".into() } else { (6 - all.min(6)).to_string() });
                t.entry(key).or_default().push((ask / g.div).log2());
            }
            for (k, mut v) in t { v.sort_by(f32::total_cmp); if v.len() >= 5 { println!("{k:44} {:4} шт  просят больше оценки в {:.2}  (четверти {:.2}..{:.2})", v.len(), v[v.len() / 2].exp2(), v[v.len() / 4].exp2(), v[v.len() * 3 / 4].exp2()); } }
        }
        // какие запросы программа отправит по вещам из снимка: номер, цена, вид, как есть, на 10% шире, без одного мода
        // вопросы к трейду, какие задал бы игрок: dev asks снимок.txt вид:сколько ... Дорогие вещи проверяют чаще, их берём охотнее
        Some("asks") => {
            use pricecheck::{app, estimate::Model, json::quote, memory::Sign, rows, trade};
            let (k, m) = (rows::Known::new(&db), Model::embedded(&db));
            let txt = std::fs::read_to_string(&a[1]).unwrap();
            let mut seed = 7u64;
            let mut rnd = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed >> 11) as f32 / (1u64 << 53) as f32 };
            for w in &a[2..] {
                let (cat, n) = w.split_once(':').unwrap();
                let mut v: Vec<(f32, Item, &str)> = txt.split("####\t").skip(1).filter_map(|p| p.split_once('\n')).filter(|p| p.0.split('\t').nth(1) == Some(cat)).filter_map(|p| Item::parse(p.1, &db).ok().map(|i| (m.guess(&i, &db, &k).map_or(1.0, |g| g.div), i, p.1))).collect();
                v.sort_by(|a, b| a.0.total_cmp(&b.0));
                let len = v.len() as f32;
                let mut order: Vec<(f32, usize)> = (0..v.len()).map(|i| (rnd().max(1e-9).powf(1.0 / (0.05 + (i as f32 / len).powi(2))), i)).collect();
                order.sort_by(|a, b| b.0.total_cmp(&a.0));
                let mut asked: Vec<Sign> = Vec::new();
                for (_, i) in order {
                    if asked.len() >= n.parse().unwrap() { break; }
                    let (est, it, text) = &v[i];
                    let mut r = rows::build(it, &db, &k);
                    if let Some(g) = m.guess(it, &db, &k) { app::apply_guess(&mut r, it, &g, &db, &k, &m, m.look(it, &db)); } else { rows::pick(&mut r, it, &db, m.look(it, &db)); }
                    let q = trade::query(it, &r, &db, trade::Opts { status: 0, listed: 0, currency: 0 }, 0);
                    let s = Sign::read("", &q).unwrap();
                    if asked.iter().any(|o| o.near(&s).is_some()) { continue; }
                    asked.push(s);
                    println!("{{\"cat\":{},\"est\":{est},\"body\":{},\"text\":{}}}", quote(cat), quote(&q), quote(text));
                }
            }
        }
        // Вопросы по точным наборам модов: dev sets вещи.txt -> на каждую вещь строка запроса, где отмечены все её моды и только они.
        // Составляет сама программа, поэтому ответы сборщика годятся в таблицу «набор модов - цена» при любом виде запроса.
        Some("sets") => {
            use pricecheck::{rows::{self, Kind, Q}, trade};
            let k = rows::Known::new(&db);
            for p in std::fs::read_to_string(&a[1]).unwrap().split("####\n").skip(1) {
                let Ok(it) = Item::parse(p, &db) else { println!(); continue };
                let mut r = rows::build(&it, &db, &k);
                // у карты ищут по числам и числу модов, сами моды в запрос не идут
                if it.category(&db) == "map.waystone" {
                    for x in r.list.iter_mut() { if x.kind == Kind::Prop && matches!(x.q, Q::Num("map_filters", _)) { x.on = true; x.min = x.val; } }
                    println!("{}", trade::query(&it, &r, &db, trade::Opts { status: 0, listed: 0, currency: 0 }, 0));
                    continue;
                }
                let mut n = 0;
                for x in r.list.iter_mut() { if x.kind == Kind::Explicit && matches!(x.q, Q::Stat(_)) { x.on = true; if x.lower { x.max = x.val; } else { x.min = x.val; } n += 1; } }
                println!("{}", if n == p.matches("Modifier \"").count() { trade::query(&it, &r, &db, trade::Opts { status: 0, listed: 0, currency: 0 }, 0) } else { String::new() });
            }
        }
        Some("first") => {
            use pricecheck::{app, estimate::Model, rows, trade};
            let (k, m) = (rows::Known::new(&db), Model::embedded(&db));
            let o = trade::Opts { status: 0, listed: 0, currency: 0 };
            for (n, p) in std::fs::read_to_string(&a[1]).unwrap().split("####\t").skip(1).enumerate() {
                let (h, b) = p.split_once('\n').unwrap();
                let Ok(i) = Item::parse(b, &db) else { continue };
                let mut r = rows::build(&i, &db, &k);
                let g = m.guess(&i, &db, &k);
                if let Some(g) = &g { app::apply_guess(&mut r, &i, g, &db, &k, &m, m.look(&i, &db)); } else { rows::pick(&mut r, &i, &db, m.look(&i, &db)); }
                let q = trade::query(&i, &r, &db, o, 0);
                let on: Vec<String> = r.list.iter().filter(|x| x.on).map(|x| if x.label.is_empty() { x.text.replace('\n', " / ") } else { format!("{} {}", x.label, x.val.map_or(x.text.clone(), rows::fmt)) }).collect();
                let m1 = format!("{:.2}", rows::expect(&r, &i, &db, m.look(&i, &db)));
                rows::spread(&mut r, 0.1);
                println!("{n}\t{}\t{}\t{}\t{q}\t{}\t{m1}\t{}", h.replace('\t', " "), i.category(&db), g.is_some(), trade::query(&i, &r, &db, o, 0), on.join("; "));
            }
        }
        // ссылки на лоты из сохранённого ответа трейда
        Some("links") => for o in pricecheck::trade::parse_lots(&std::fs::read_to_string(&a[1]).unwrap(), 0, |_| 1.0).unwrap() { println!("{}", pricecheck::trade::lot_link(pricecheck::app::LEAGUE, &o, 0)); },
        // база цен для рассылки: dev base выход.bin номер model.bin freq.bin [picks.txt [поиски.jsonl]]
        // и проверка, что программа её примет, а оценки знакомых вещей не разъехались: dev base? base.bin
        Some("base") => {
            let r = |i: usize| std::fs::read(&a[i]).unwrap();
            let (m, f, t, q) = (r(3), r(4), a.get(5).map(|p| std::fs::read(p).unwrap()).unwrap_or_default(), a.get(6).map(|p| table(&std::fs::read_to_string(p).unwrap())).unwrap_or_default());
            // карты - отдельно: прежние версии программы ждут в оценке ровно девять групп
            let (m, w) = { let m = pricecheck::estimate::Model::read(&m, &db).expect("оценка не читается"); let n = pricecheck::estimate::WAY; (m.write(&db, 0..n), m.write(&db, n..n + 1)) };
            let b = pricecheck::base::write(a[2].parse().unwrap(), &[("model", &m), ("maps", &w), ("freq", &f), ("taste", &t), ("asks", &q)]);
            // программа должна прочитать таблицу целиком: испорченную она молча пропустит
            let n = a.get(6).map_or(0, |p| notes(&std::fs::read_to_string(p).unwrap()).len());
            assert_eq!(pricecheck::base::read(&b, &db).expect("база не читается").2.len(), n, "таблица поисков не читается");
            std::fs::write(&a[1], &b).unwrap();
            println!("{} байт", b.len());
        }
        // Что игрок увидел бы сразу, без поиска, на вещах, цену которых потом нашли: dev seen проверки.jsonl база.bin [память]
        // «память» - программа помнит предыдущие проверки из этого же файла.
        Some("seen") => {
            use pricecheck::{app::{App, Config, TABLE}, json::J, memory::Note, memory::Sign};
            let warm = a.get(3).is_some();
            let mut app = App::new(Config { league: "Conquerors of Wraeclast".into(), ..Config::default() });
            if !app.load_base(&std::fs::read(&a[2]).unwrap()) { println!("база не годится"); std::process::exit(1); }
            let mut all: Vec<(u8, f32)> = Vec::new();
            for l in std::fs::read_to_string(&a[1]).unwrap().lines() {
                let Some(j) = J::parse(l) else { continue };
                let (Some(ask), Some(p)) = (Sign::read(j.get("league").str(), j.get("body").str()), found(&j)) else { continue };
                let time = j.get("time").num().unwrap_or(0.0) as u64;
                app.hide();
                // без памяти смотрим «сегодняшними» глазами: таблица могла появиться позже самих проверок
                let now = if warm { time } else { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() };
                app.on_item(j.get("text").str(), now * 1000);
                let Some(v) = app.view.as_ref() else { continue };
                let on = |f: &dyn Fn(&pricecheck::rows::Row) -> bool| v.rows.list.iter().filter(|x| f(x)).map(|x| if x.label.is_empty() { x.text.split(' ').filter(|w| w.len() > 3).take(5).collect::<Vec<_>>().join(" ") } else { x.label.clone() }).collect::<Vec<_>>().join(" + ");
                let mine = on(&|x| pricecheck::memory::id(x).map_or(false, |i| ask.nums.iter().any(|n| n.id == pricecheck::memory::hash(&i))));
                let (src, div) = match (&v.known, &v.guess) { (Some(k), _) => (if k.2 == TABLE { 2 } else { 1 }, k.0.div), (None, Some(g)) => (0, g.div), _ => (3, 0.0) };
                let e = (div / p.div).log2();
                if div > 0.0 && p.conf > 0 && !ask.partial { all.push((src, e)); }
                println!("{:<6} видно {:>7.2}{} нашли {:>7.2} ({:>5}, {}) ×{:<5.2} | сам: {} | игрок: {}", ["оценка", "своё", "базa", "нет"][src as usize], div, if v.least { "+" } else { " " }, p.div, j.get("total").num().unwrap_or(0.0), p.conf, e.exp2(), on(&|x| x.on && pricecheck::memory::id(x).is_some()), mine);
                if warm && !ask.partial { app.memory.add(Note { time, text: pricecheck::memory::hash(j.get("text").str()), ask, price: p, total: j.get("total").num().unwrap_or(0.0) as u32, good: true, wide: false }); }
            }
            for (n, name) in [(9, "всё"), (0, "своя оценка"), (1, "память"), (2, "таблица")] {
                let mut e: Vec<f32> = all.iter().filter(|x| n == 9 || x.0 == n).map(|x| x.1).collect();
                if e.is_empty() { continue; }
                e.sort_by(f32::total_cmp);
                let mid = e[e.len() / 2];
                let inside = |k: f32| e.iter().filter(|x| x.abs() <= k.log2()).count() * 100 / e.len();
                let mut d: Vec<f32> = e.iter().map(|x| x.abs()).collect(); d.sort_by(f32::total_cmp);
                println!("ИТОГ {name}: {} вещей, обычная ошибка ×{:.2}, сдвиг ×{:.2}, в пределах ×1.3: {}%, ×2: {}%", e.len(), d[d.len() / 2].exp2(), mid.exp2(), inside(1.3), inside(2.0));
            }
        }
        // оценка против найденных цен: dev real проверки.txt model.bin ...
        Some("real") => {
            use pricecheck::{estimate::Model, rows::Known};
            let k = Known::new(&db);
            let ms: Vec<Model> = a[2..].iter().map(|p| Model::read(&std::fs::read(p).unwrap(), &db).unwrap()).collect();
            let mut e: Vec<Vec<f32>> = vec![Vec::new(); ms.len()];
            for p in std::fs::read_to_string(&a[1]).unwrap().split("####\t").skip(1) {
                let (h, b) = p.split_once('\n').unwrap();
                let f: Vec<&str> = h.split('\t').collect();
                let Ok(i) = Item::parse(b, &db) else { continue };
                let real: f32 = f[0].parse().unwrap();
                let g: Vec<f32> = ms.iter().map(|m| m.guess(&i, &db, &k).map_or(0.0, |g| g.div)).collect();
                if g[0] > 0.0 && !pricecheck::rows::blank_base(&i, &db) { for (e, g) in e.iter_mut().zip(&g) { e.push((g / real).log2()); } }
                println!("{:<11} нашли {real:>7.2} ({:>5} лотов, модов {}, надёжность {}) оценка {} | {}", i.category(&db), f[2], f[4], f[5], g.iter().map(|g| format!("{g:>7.2}")).collect::<Vec<_>>().join(" "), i.mods.iter().filter(|m| m.gen != pricecheck::data::Gen::None).map(|m| m.text.chars().take(46).collect::<String>()).collect::<Vec<_>>().join("; "));
            }
            for (n, e) in e.iter().enumerate() { let mut v = e.clone(); v.sort_by(f32::total_cmp); let mut d: Vec<f32> = e.iter().map(|x| x.abs()).collect(); d.sort_by(f32::total_cmp); if d.is_empty() { continue; } println!("ИТОГ {}: вещей {}, ошибка ×{:.2}, сдвиг ×{:.2}, в пределах ×2 {:.0}%", a[2 + n].rsplit('/').next().unwrap(), d.len(), d[d.len() / 2].exp2(), v[v.len() / 2].exp2(), d.iter().filter(|x| **x <= 1.0).count() as f32 / d.len() as f32 * 100.0); }
        }
        // вид вещи для каждой проверки из общей базы: dev kinds проверки.jsonl выход.json -> [[кто, вид, строки], ...]
        Some("kinds") => {
            use pricecheck::json::{quote, J};
            let mut o = String::from("[");
            for l in std::fs::read_to_string(&a[1]).unwrap().lines() {
                let Some(j) = J::parse(l) else { continue };
                let Ok(i) = Item::parse(j.get("text").str(), &db) else { continue };
                // строка выбора: ключ, что предложила программа, что выбрал игрок
                let rows: Vec<String> = j.get("rows").arr().iter().filter_map(|r| { let r = r.arr(); let (k, a, b) = (r.first()?.str(), r.get(1)?.num()?, r.get(2)?.num()?); (!k.is_empty() && k.len() < 200 && !k.contains(['\t', '\n'])).then(|| format!("[{},{},{}]", quote(k), a as u8, b as u8)) }).collect();
                if o.len() > 1 { o.push(','); }
                o += &format!("[{},{},[{}]]", quote(j.get("who").str()), quote(&pricecheck::memory::kind(&i, &db)), rows.join(","));
            }
            std::fs::write(&a[2], o + "]").unwrap();
        }
        Some("base?") => {
            use pricecheck::{estimate::Model, rows::Known};
            let b = std::fs::read(&a[1]).unwrap();
            let Some((new, taste, asks)) = pricecheck::base::read(&b, &db) else { println!("НЕ ГОДИТСЯ: программа такую базу не примет"); std::process::exit(1) };
            let (old, k) = (Model::embedded(&db), Known::new(&db));
            let mut d: Vec<f32> = Vec::new();
            for f in std::fs::read_dir(&a[2]).unwrap() {
                let Ok(i) = Item::parse(&std::fs::read_to_string(f.unwrap().path()).unwrap(), &db) else { continue };
                if let (Some(x), Some(y)) = (old.guess(&i, &db, &k), new.guess(&i, &db, &k)) { if !(y.div.is_finite() && y.div > 0.0 && y.lo <= y.div && y.hi >= y.div) { println!("НЕ ГОДИТСЯ: {} -> {}", i.base, y.div); std::process::exit(1); } d.push((y.div / x.div).log2()); }
            }
            d.sort_by(f32::total_cmp);
            // одна-две вещи могут подорожать в десятки раз: про них как раз и узнали новое. А если разъехалась каждая пятая - база испорчена
            let mut a: Vec<f32> = d.iter().map(|v| v.abs()).collect();
            a.sort_by(f32::total_cmp);
            let (mid, far, most) = (d[d.len() / 2], a[a.len() * 4 / 5], a[a.len() - 1]);
            println!("номер {:?}, видов вещей с оценкой {}, привычек {}, цен наборов {}, проверено вещей {}: сдвиг ×{:.2}, у четырёх из пяти до ×{:.1}, самый большой ×{:.1}", pricecheck::base::id(&b), new.groups.iter().filter(|g| !g.roots.is_empty()).count(), taste.map.len(), asks.len(), d.len(), mid.exp2(), far.exp2(), most.exp2());
            if mid.abs() > 2.0 || far > 3.0 { println!("НЕ ГОДИТСЯ: оценки разъехались"); std::process::exit(1); }
        }
        // шапки всех редкостей друг под другом: dev plate кадр.png ширина высота
        Some("plate") => {
            use pricecheck::item::Rarity as R;
            let (w, h): (usize, usize) = (a[2].parse().unwrap(), a[3].parse().unwrap());
            let mut px = Vec::new();
            for (r, a) in [(R::Rare, false), (R::Rare, true), (R::Unique, false), (R::Magic, false), (R::Normal, false), (R::Currency, false), (R::Gem, false)] {
                let t = std::time::Instant::now();
                px.extend(pricecheck::forge::plate(r, a, w, h));
                eprintln!("{r:?} {:?}", t.elapsed());
                px.extend(std::iter::repeat(0xFF00_0000).take(w * 6));
            }
            png(&a[1], w as i32, (px.len() / w) as i32, &px);
        }
        Some("icon") => icon(&a[1]),
        Some("train") => train::run(&a[1], &a[2]),
        // сверка с настоящими лотами: номер мода из ответа трейда против того, что нашла программа
        Some("vec") => {
            use pricecheck::data::{read_line, Gen, Ty};
            let txt = std::fs::read_to_string(&a[1]).unwrap();
            let show = a.get(2).map_or(40, |x| x.parse().unwrap());
            let (mut n, mut exact, mut multi, mut miss, mut wrong) = (0, 0, 0, 0, 0);
            let mut bad = std::collections::BTreeMap::<String, usize>::new();
            let t = std::time::Instant::now();
            let mut h = Vec::new();
            for l in txt.lines() {
                let f: Vec<&str> = l.split('\t').collect();
                let ty = match f[1] { "explicit" => Ty::Explicit, "implicit" => Ty::Implicit, "fractured" => Ty::Fractured, "crafted" => Ty::Crafted, "enchant" => Ty::Enchant, "rune" => Ty::Rune, "desecrated" => Ty::Desecrated, "sanctum" => Ty::Sanctum, "skill" => Ty::Skill, _ => continue };
                let gen = match f[2] { "P" => Gen::Prefix, "S" => Gen::Suffix, _ => Gen::None };
                db.find(&read_line(&f[4].replace("\\n", "\n")), ty, gen, f[3], db.class(f[0]), &mut h);
                n += 1;
                let ids: Vec<&str> = h.iter().map(|x| db.stats[x.stat as usize].id).collect();
                if ids == [f[5]] { exact += 1; continue; }
                if ids.contains(&f[5]) { multi += 1; } else if ids.is_empty() { miss += 1; } else { wrong += 1; }
                *bad.entry(format!("{} | {} | {} {} «{}» | {} | надо {} нашли {:?}", if ids.contains(&f[5]) { "НЕСКОЛЬКО" } else if ids.is_empty() { "НЕТ" } else { "НЕВЕРНО" }, f[0], f[1], f[2], f[3], f[4], f[5], ids)).or_default() += 1;
            }
            println!("строк {n}: точно {exact}, несколько вариантов {multi}, не найдено {miss}, неверно {wrong}; {:?} на всё", t.elapsed());
            for (k, _) in bad.iter().take(show) { println!("{k}"); }
        }
        _ => eprintln!("dev parse файлы…"),
    }
}

fn png(path: &str, w: i32, h: i32, px: &[u32]) {
    // подкладываем «игру» - серо-зелёный фон, чтобы видеть прозрачность
    let mut raw = Vec::with_capacity((w * h * 3 + h) as usize);
    for y in 0..h { raw.push(0); for x in 0..w { let c = px[(y * w + x) as usize]; let q = 255 - (c >> 24); let b = if (x / 24 + y / 24) % 2 == 0 { (70, 74, 60) } else { (58, 62, 50) }; raw.push(((c >> 16 & 255) + b.0 * q / 255) as u8); raw.push(((c >> 8 & 255) + b.1 * q / 255) as u8); raw.push(((c & 255) + b.2 * q / 255) as u8); } }
    let crc = |b: &[u8]| { let mut c = !0u32; for &x in b { c ^= x as u32; for _ in 0..8 { c = if c & 1 != 0 { c >> 1 ^ 0xEDB88320 } else { c >> 1 }; } } !c };
    let mut o = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut chunk = |t: &[u8], d: &[u8]| { o.extend((d.len() as u32).to_be_bytes()); let mut b = t.to_vec(); b.extend(d); o.extend(&b); o.extend(crc(&b).to_be_bytes()); };
    let mut hd = Vec::new(); hd.extend((w as u32).to_be_bytes()); hd.extend((h as u32).to_be_bytes()); hd.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &hd); chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6)); chunk(b"IEND", &[]);
    std::fs::write(path, o).unwrap();
}

/// Итог поиска из строки: готовый `p` [цена, низ, верх, надёжность, залежались] или по лотам `l` [[цена, сколько минут висит, кто], ...] - так же, как в программе.
fn found(j: &pricecheck::json::J) -> Option<pricecheck::trade::Verdict> {
    use pricecheck::trade::{verdict, Lot, Verdict};
    let n = |v: &pricecheck::json::J| v.num().unwrap_or(0.0);
    let p: Vec<f32> = j.get("p").arr().iter().map(|v| n(v) as f32).collect();
    if let [div, lo, hi, conf, stale] = p[..] { return Some(Verdict { div, lo, hi, conf: conf as u8, stale: stale > 0.0, ..Verdict::default() }); }
    let l: Vec<Lot> = j.get("l").arr().iter().filter_map(|x| if let [d, a, w] = x.arr() { Some(Lot { div: n(d) as f32, age_min: n(a) as i64, account: w.str().into(), ..Lot::default() }) } else { None }).collect();
    verdict(&l, n(j.get("total")) as u32)
}
/// Поиски построчно {league, body, p или l, total, time}, от старых к новым -> таблица «набор модов - цена».
fn table(s: &str) -> Vec<u8> {
    let mut m = pricecheck::memory::Memory::default();
    m.fill(notes(s));
    pricecheck::base::pack_asks(&m)
}
fn notes(s: &str) -> Vec<pricecheck::memory::Note> {
    use pricecheck::{json::J, memory::{Note, Sign}};
    let mut all: Vec<Note> = Vec::new();
    for l in s.lines() {
        let Some(j) = J::parse(l) else { continue };
        let Some(ask) = Sign::read(j.get("league").str(), j.get("body").str()) else { continue };
        let Some(p) = found(&j) else { continue };
        // один-два случайных лота - ещё не цена
        if p.conf < 1 || ask.partial || ask.nums.is_empty() || !(p.div > 0.0 && p.lo > 0.0 && p.lo <= p.div && p.hi >= p.div && p.hi < 1e6) { continue; }
        // тот же вопрос спросили снова: новый ответ вместо прежнего
        all.retain(|n| n.ask.near(&ask).map_or(true, |d| d >= 0.05));
        all.push(Note { time: j.get("time").num().unwrap_or(0.0) as u64, text: 0, ask, total: j.get("total").num().unwrap_or(0.0) as u32, good: true, wide: false, price: p });
    }
    all
}
fn draw(a: &[String]) {
    use pricecheck::{app::{App, Config}, ui::Act, ninja::Ninja};
    let mut app = App::new(Config::default());
    // HUB=1 - общая база есть, но согласия ещё не спрашивали; HUB=2 - согласился
    if let Ok(h) = std::env::var("HUB") { app.cfg.hub = "https://hub.example/v1".into(); app.cfg.share = (h == "2") as u8; app.cfg.id = "00000000000000aa".into(); }
    let dir = std::env::var("PC").unwrap_or_default();
    if let Ok(s) = std::fs::read_to_string(format!("{dir}/ninja.txt")) { app.ninja = Ninja::load(&s).unwrap(); app.ninja.time = 1_798_320_600; }
    // BASE=файл - работать на скачанной базе цен, тогда и время нынешнее: таблица поисков живёт неделю
    let base = std::env::var("BASE").map_or(false, |p| app.load_base(&std::fs::read(p).unwrap()));
    let now = if base { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64 } else { 1_798_320_600_000 };
    if base { app.ninja.time = now / 1000; }
    let scale: f32 = a.get(3).map_or(1.0, |s| s.parse().unwrap());
    let text = std::fs::read_to_string(&a[1]).unwrap();
    let t0 = std::time::Instant::now();
    app.on_item(&text, now);
    let t1 = t0.elapsed();
    let mut tag = false;
    for s in a.get(4).map_or("", String::as_str).split(',').filter(|s| !s.is_empty()) {
        let v = app.view.as_mut();
        match s {
            "hidden" => { v.unwrap().show_hidden = true; }
            "est" => { v.unwrap().est_open = true; }
            "noest" => { v.unwrap().est_open = false; }
            "set" => app.open_settings(),
            "hist" => app.open_history(now + 3_700_000),
            "busy" => { app.act(Act::Search, now); }
            "news" => app.view.as_mut().unwrap().strip = pricecheck::ui::Strip::News,
            "manual" => app.view.as_mut().unwrap().strip = pricecheck::ui::Strip::Manual("1.2.0".into()),
            // закрыли окно и открыли ту же вещь через два часа; «next» - другая вещь из файла NEXT
            "later" => { app.hide(); app.on_item(&text, now + 7_200_000); }
            "next" => { app.hide(); app.on_item(&std::fs::read_to_string(std::env::var("NEXT").unwrap()).unwrap(), now + 7_200_000); }
            "fly" => v.unwrap().fly = true,
            "right" => app.side = 1,
            "base" => { app.act(Act::Base, now); }
            "name" => { app.act(Act::Name, now); }
            "tag" => tag = true,
            "search" => {
                let c = app.act(Act::Search, now);
                let find = |c: &[pricecheck::app::Cmd], w: &str| c.iter().find_map(|x| if let pricecheck::app::Cmd::Http { id, url, .. } = x { if url.contains(w) { Some(*id) } else { None } } else { None });
                let id = find(&c, "/search/").expect("нет запроса поиска");
                let c = app.reply(id, 200, &|_| String::new(), &std::fs::read_to_string(format!("{dir}/r_search.json")).unwrap(), now + 100);
                if let Some(id) = find(&c, "/fetch/") { app.reply(id, 200, &|_| String::new(), &std::fs::read_to_string(format!("{dir}/r_fetch.json")).unwrap(), now + 200); }
            }
            // ничего ровно такого нет, но без одного мода нашлось
            "near" => {
                app.cfg.relax = true; app.view.as_mut().unwrap().relax = true;
                let sid = |c: &[pricecheck::app::Cmd], w: &str| c.iter().find_map(|x| if let pricecheck::app::Cmd::Http { id, url, .. } = x { if url.contains(w) { Some(*id) } else { None } } else { None }).unwrap();
                let c = app.act(Act::Search, now);
                let c = app.reply(sid(&c, "/search/"), 200, &|_| String::new(), r#"{"id":"q","total":0,"result":[]}"#, now + 100);
                let c = app.reply(sid(&c, "/search/"), 200, &|_| String::new(), &std::fs::read_to_string(format!("{dir}/r_search.json")).unwrap(), now + 200);
                app.reply(sid(&c, "/fetch/"), 200, &|_| String::new(), &std::fs::read_to_string(format!("{dir}/r_fetch.json")).unwrap(), now + 300);
                app.view.as_mut().unwrap().left = 3;
            }
            // не нашлось ничего; «drop» - нажали кнопку под этим
            "none" | "drop" => {
                let c = app.act(if s == "none" { Act::Search } else { Act::DropNext }, now + 5000);
                let id = c.iter().find_map(|x| if let pricecheck::app::Cmd::Http { id, url, .. } = x { url.contains("/search/").then_some(*id) } else { None }).expect("нет запроса поиска");
                app.reply(id, 200, &|_| String::new(), r#"{"id":"q","total":0,"result":[]}"#, now + 5100);
            }
            // нашлось слишком много: цена занижена
            "loose" => { let v = app.view.as_mut().unwrap(); v.total = 8335; v.loose = true; }
            "refine" => app.view.as_mut().unwrap().hover = Act::Refine,
            // та же вещь через семь минут: список из памяти, мышь на кнопке «обновить»
            "mem" => { let t = std::fs::read_to_string(&a[1]).unwrap(); app.on_item(&t, now + 420_000); }
            "again" => app.view.as_mut().unwrap().hover = Act::Again,
            "en" => { app.cfg.lang = pricecheck::lang::Lang::En; app.view.as_mut().unwrap().lang = pricecheck::lang::Lang::En; }
            // своя пауза перед лимитом и пауза, которую попросил трейд
            "wait" | "ban" => { let v = app.view.as_mut().unwrap(); v.phase = pricecheck::ui::Phase::Wait(if s == "ban" { 1799 } else { 84 }); v.ban = s == "ban"; }
            _ if s.starts_with("menu") => v.unwrap().menu = s[4..].parse().ok(),
            // поиск, на который трейд ответил «ничего нет»
            "empty" => {
                let c = app.act(Act::Search, now);
                let id = c.iter().find_map(|x| if let pricecheck::app::Cmd::Http { id, url, .. } = x { if url.contains("/search/") { Some(*id) } else { None } } else { None }).unwrap();
                app.reply(id, 200, &|_| String::new(), r#"{"id":"q","total":0,"result":[]}"#, now + 100);
            }
            _ if s.starts_with("buy") => { app.draw(scale, 1000.0); app.view.as_mut().unwrap().hover = Act::Buy(s[3..].parse().unwrap()); }
            _ if s.starts_with("lot") => { app.draw(scale, 1000.0); app.view.as_mut().unwrap().hover = Act::Lot(s[3..].parse().unwrap()); }
            _ if s.starts_with("row") => { app.act(Act::Row(s[3..].parse().unwrap()), now); }
            _ if s.starts_with("mode") => { app.act(Act::Mode(s[4..].parse().unwrap()), now); }
            _ => panic!("не знаю шаг {s}"),
        }
    }
    let t2 = std::time::Instant::now();
    let c = if tag { app.tag(scale) } else { app.draw(scale, 1000.0).map(|c| c.0) }.expect("нечего рисовать");
    let t3 = t2.elapsed();
    let t4 = std::time::Instant::now();
    if !tag { app.draw(scale, 1000.0); }
    println!("разбор {:?}, первый кадр {:?}, следующий {:?}, {}x{}", t1, t3, t4.elapsed(), c.w, c.h);
    for (r, x) in &app.hits { if matches!(x, Act::Buy(0) | Act::Search | Act::Relax | Act::Site | Act::DropNext) { println!("{x:?} {r:?}"); } }
    png(&a[2], c.w, c.h, &c.px);
}

/// Полный путь как в программе, только сеть - через curl.
fn live(a: &[String]) {
    use pricecheck::{app::{App, Cmd, Config}, ninja::Ninja, ui::Act};
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let mut app = App::new(Config::default());
    if let Ok(s) = std::fs::read_to_string(format!("{}/ninja.txt", std::env::var("PC").unwrap_or_default())) { app.ninja = Ninja::load(&s).unwrap(); app.ninja.time = now() / 1000; }
    app.on_item(&std::fs::read_to_string(&a[1]).unwrap(), now());
    let mut q: Vec<Cmd> = app.act(Act::Search, now());
    for _ in 0..12 {
        let Some(i) = q.iter().position(|c| matches!(c, Cmd::Http { .. })) else { break };
        let Cmd::Http { id, url, body } = q.remove(i) else { unreachable!() };
        let mut c = std::process::Command::new("curl");
        c.args(["-s", "-m", "20", "-D", "/dev/stderr", "-A", "PoE2PriceCheck/1.0", "-H", "Content-Type: application/json", &url]);
        if let Some(b) = &body { c.args(["--data-raw", b]); println!("ЗАПРОС {b}"); }
        let o = c.output().unwrap();
        let hd = String::from_utf8_lossy(&o.stderr).to_string();
        let st: u32 = hd.lines().filter(|l| l.starts_with("HTTP/")).last().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
        let b = String::from_utf8_lossy(&o.stdout).to_string();
        println!("{} {st} {} байт: {}", &url[..url.len().min(110)], b.len(), b.chars().take(140).collect::<String>().replace('\n', " "));
        q.extend(app.reply(id, st, &|k| hd.lines().find_map(|l| l.split_once(": ").filter(|x| x.0.eq_ignore_ascii_case(k)).map(|x| x.1.trim().to_string())).unwrap_or_default(), &b, now()));
    }
    let v = app.view.as_ref().unwrap();
    println!("{:?} всего {} лотов {} итог {:?} не хватает {} шире {}", v.phase, v.total, v.lots.len(), v.verdict, v.miss, v.widened);
    for l in v.lots.iter().take(10) { println!("  {} {} = {:.3} div, ilvl {} q{} {} мин", l.amount, l.currency, l.div, l.ilvl, l.quality, l.age_min); }
    if let Some(p) = a.get(2) { let c = app.draw(1.0, 1000.0).unwrap().0; png(p, c.w, c.h, &c.px); }
}

/// Значок программы: золотой ромб с галочкой. Мелкие размеры - обычные растры, крупный - PNG.
fn icon(path: &str) {
    use pricecheck::canvas::Canvas;
    let one = |n: i32| {
        let mut c = Canvas::new(n, n, n as f32 / 64.0);
        let d = |r: f32| [(32.0, 32.0 - r), (32.0 + r, 32.0), (32.0, 32.0 + r), (32.0 - r, 32.0)];
        c.poly(&d(31.5), 0xFF1A1712); c.poly(&d(29.5), 0xFFD9B36A); c.poly(&d(25.0), 0xFF7A5A2C); c.poly(&d(23.0), 0xFF1E1A14);
        c.path(&[(20.5, 32.5), (29.0, 41.0), (44.0, 23.5)], if n < 24 { 8.0 } else { 6.0 }, 0xFFF6E2B0);
        c
    };
    let mut parts: Vec<(i32, Vec<u8>)> = Vec::new();
    for n in [16, 20, 24, 32, 48] {
        let c = one(n);
        let mut b = Vec::new();
        for v in [40u32, n as u32, n as u32 * 2] { b.extend(v.to_le_bytes()); }
        b.extend(1u16.to_le_bytes()); b.extend(32u16.to_le_bytes()); b.extend([0u8; 24]);
        // в значке цвет хранится без премножения
        for y in (0..n).rev() { for x in 0..n { let p = c.px[(y * n + x) as usize]; let a = p >> 24; let f = |s: u32| if a == 0 { 0 } else { ((p >> s & 255) * 255 / a).min(255) as u8 }; b.extend([f(0), f(8), f(16), a as u8]); } }
        b.extend(vec![0u8; ((n + 31) / 32 * 4 * n) as usize]);
        parts.push((n, b));
    }
    let mut o = vec![0u8, 0, 1, 0, parts.len() as u8, 0];
    let mut off = 6 + 16 * parts.len();
    for (n, b) in &parts { o.extend([*n as u8, *n as u8, 0, 0, 1, 0, 32, 0]); o.extend((b.len() as u32).to_le_bytes()); o.extend((off as u32).to_le_bytes()); off += b.len(); }
    for (_, b) in &parts { o.extend(b); }
    std::fs::write(path, o).unwrap();
    let c = one(128);
    png(&format!("{path}.png"), 128, 128, &c.px);
}
