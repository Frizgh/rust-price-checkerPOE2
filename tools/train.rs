//! Обучение оценки по снимку лотов: `dev train снимок.txt data/model.bin`
//! Сначала гребневая регрессия по модам, затем деревья с условием «лучше мод - не дешевле вещь».
use pricecheck::data::{Db, Map};
use pricecheck::estimate::{band, facts, group_of, rising, Facts, Group, Model, BASE, DENSE, GROUPS, REFS};
use pricecheck::item::{Item, Rarity};
use pricecheck::rows::Known;

#[derive(Clone)]
struct Row { f: Facts, y: f32, w: f32, fold: u8 }

fn solve(a: &mut Vec<Vec<f64>>, b: &mut Vec<f64>) -> Vec<f64> {
    let n = b.len(); // Холецкий: матрица симметричная и положительная за счёт гребня
    for j in 0..n {
        for k in 0..j { let t = a[j][k]; for i in j..n { let v = a[i][k] * t; a[i][j] -= v; } }
        let d = a[j][j].max(1e-9).sqrt();
        for i in j..n { a[i][j] /= d; }
    }
    for i in 0..n { let mut s = b[i]; for k in 0..i { s -= a[i][k] * b[k]; } b[i] = s / a[i][i]; }
    for i in (0..n).rev() { let mut s = b[i]; for k in i + 1..n { s -= a[k][i] * b[k]; } b[i] = s / a[i][i]; }
    b.clone()
}

/// Исходное мнение о цене лучшего ролла (в удвоениях). Данные его поправляют, а где данных мало - оно и остаётся.
fn prior(text: &str, group: &str) -> f32 {
    let t = text.to_ascii_lowercase();
    let has = |a: &str| t.contains(a);
    if has("light radius") || has("attribute requirements") || has("stun threshold") || has("thorns") || has("per enemy killed") || has("flask") || has("charm") || has("stun buildup") || has("freeze buildup") || has("duration on you") || has("bleeding on you") { return 0.0; }
    if has("to level of all") { return 2.5; }
    if has("movement speed") { return 2.0; }
    if has("to spirit") || has("increased spirit") { return 1.5; }
    if has("rarity of items") { return 1.2; }
    if has("gain #% of damage as extra") || has("additional arrow") || has("additional projectile") || has("additional random modifiers") { return 1.5; }
    if has("critical damage bonus") || has("critical hit chance") || has("cast speed") || has("attack speed") { return 1.0; }
    if has("maximum life") || has("maximum energy shield") || has("increased energy shield") { return 0.8; }
    if has("chaos resistance") || has("all elemental resistances") || has("maximum resistances") { return 0.7; }
    if has("spell damage") || has("damage with attacks") || has("adds # to #") { return 0.7; }
    if has("resistance") { return 0.4; }
    if has("maximum mana") || has("to strength") || has("to dexterity") || has("to intelligence") || has("to all attributes") { return 0.3; }
    if group == "tablet" || group == "jewel" { return 0.4; }
    0.15
}

/// Веса плотных признаков, веса модов, свободный член.
fn ridge(g: &Group, rows: &[&Row], pr: &[f32], lam: f64) -> ([f32; DENSE], Vec<f32>, f32) {
    let stats = &g.stats;
    let idx: Map<u16, usize> = stats.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    let n = stats.len() + DENSE;
    let p0: Vec<f64> = [3.0, 1.0, 1.0, 0.5, 0.3, 0.5, 0.3, -0.3, 0.0].iter().map(|v| *v as f64).chain(pr.iter().map(|v| *v as f64)).collect();
    let xs: Vec<Vec<(usize, f64)>> = rows.iter().map(|r| {
        let mut v: Vec<(usize, f64)> = g.dense_of(&r.f).iter().enumerate().filter(|x| *x.1 != 0.0).map(|(i, v)| (i, *v as f64)).collect();
        v.extend(r.f.stats.iter().filter_map(|(s, v)| idx.get(s).map(|&i| (i + DENSE, v.min(1.5) as f64))));
        v
    }).collect();
    let mut w = vec![0.0; n + 1];
    // несколько проходов с понижением веса выбросов: цены в лотах бывают с потолка
    let mut rw: Vec<f64> = rows.iter().map(|r| r.w as f64).collect();
    for _ in 0..4 {
        let mut a = vec![vec![0.0; n + 1]; n + 1];
        let mut b = vec![0.0; n + 1];
        for ((x, r), &q) in xs.iter().zip(rows).zip(&rw) {
            let y = r.y as f64 - x.iter().map(|&(i, v)| p0[i] * v).sum::<f64>();
            a[n][n] += q; b[n] += q * y;
            for &(i, v) in x { b[i] += q * v * y; a[n][i] += q * v; for &(j, u) in x { if j <= i { a[i][j] += q * v * u; } } }
        }
        for i in 0..n { a[i][i] += lam; }
        a[n][n] += 1e-3;
        w = solve(&mut a, &mut b);
        for ((x, r), q) in xs.iter().zip(rows).zip(rw.iter_mut()) {
            let p = w[n] + x.iter().map(|&(i, v)| (w[i] + p0[i]) * v).sum::<f64>();
            let e = (r.y as f64 - p).abs();
            *q = r.w as f64 / (1.0 + (e / 1.5).powi(2)).sqrt();
        }
    }
    let mut d = [0.0; DENSE];
    for i in 0..DENSE { d[i] = (w[i] + p0[i]) as f32; }
    (d, (DENSE..n).map(|i| (w[i] + p0[i]) as f32).collect(), w[n] as f32)
}

/// Общие веса модов по всем вещам сразу: жизнь, резисты и крит ценят везде похоже. Для группы это исходное мнение.
fn common(all: &[Vec<Row>], keep: &dyn Fn(&Row) -> bool, pri: &dyn Fn(u16) -> f32) -> Map<u16, f32> {
    let mut rows: Vec<Row> = Vec::new();
    for g in all {
        let mut ys: Vec<f32> = g.iter().filter(|r| keep(r)).map(|r| r.y).collect();
        if ys.is_empty() { continue; }
        ys.sort_by(f32::total_cmp);
        let m = ys[ys.len() / 2];
        rows.extend(g.iter().filter(|r| keep(r)).cloned().map(|mut r| { r.y -= m; r }));
    }
    let v: Vec<&Row> = rows.iter().collect();
    let mut g = Group::default();
    refs(&mut g, &v);
    let mut cnt: Map<u16, usize> = Map::default();
    for r in &v { for (s, _) in &r.f.stats { *cnt.entry(*s).or_default() += 1; } }
    let mut st: Vec<u16> = cnt.iter().filter(|x| *x.1 >= 3).map(|x| *x.0).collect();
    st.sort_unstable();
    g.stats = st;
    let pr: Vec<f32> = g.stats.iter().map(|s| pri(*s)).collect();
    let (_, w, _) = ridge(&g, &v, &pr, 6.0);
    g.stats.iter().copied().zip(w).collect()
}

struct Cfg { trees: usize, depth: u32, rate: f32, leaf: f32, lam: f32 }

/// Деревья на признаках x (по столбцам), цель y; mono[i] - цена не может падать с ростом признака.
fn boost(x: &[Vec<f32>], y: &[f32], w: &[f32], mono: &[bool], c: &Cfg, seed: u64) -> (Vec<(u16, f32, u16)>, Vec<u32>, f32) {
    let n = y.len();
    let mut s: Vec<(f32, f32)> = y.iter().copied().zip(w.iter().copied()).collect();
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half: f32 = w.iter().sum::<f32>() / 2.0;
    let mut acc = 0.0;
    let bias = s.iter().find(|v| { acc += v.1; acc >= half }).map_or(0.0, |v| v.0);
    // гистограммы: до 48 порогов на признак
    let cuts: Vec<Vec<f32>> = x.iter().map(|col| {
        let mut v = col.clone(); v.sort_by(f32::total_cmp); v.dedup();
        if v.len() <= 48 { v.windows(2).map(|a| (a[0] + a[1]) / 2.0).collect() } else { let mut o: Vec<f32> = (1..48).map(|i| v[i * v.len() / 48]).collect(); o.dedup(); o }
    }).collect();
    let bins: Vec<Vec<u8>> = x.iter().zip(&cuts).map(|(col, c)| col.iter().map(|v| c.partition_point(|t| *v > *t) as u8).collect()).collect();
    let mut p = vec![bias; n];
    let (mut nodes, mut roots) = (Vec::new(), Vec::new());
    let mut rng = seed;
    let mut rnd = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; (rng >> 11) as f32 / (1u64 << 53) as f32 };
    for _ in 0..c.trees {
        let gh: Vec<(f32, f32)> = (0..n).map(|i| { let r = y[i] - p[i]; let q = (1.0 + r * r).sqrt(); (w[i] * r / q, w[i] / (q * q * q) + 0.05 * w[i]) }).collect();
        let feats: Vec<usize> = (0..x.len()).filter(|&f| !cuts[f].is_empty() && rnd() < 0.6).collect();
        let rows: Vec<u32> = (0..n as u32).filter(|_| rnd() < 0.8).collect();
        let root = nodes.len();
        roots.push(root as u32);
        grow(rows, c.depth, f32::NEG_INFINITY, f32::INFINITY, &gh, &feats, &bins, &cuts, mono, c, root, &mut nodes);
        for i in 0..n {
            let mut k = root;
            loop { let (f, t, r) = nodes[k]; if f == 0xFFFF { p[i] += t; break; } k = if x[f as usize][i] <= t { k + 1 } else { root + r as usize }; }
        }
    }
    (nodes, roots, bias)
}

#[allow(clippy::too_many_arguments)]
fn grow(rows: Vec<u32>, depth: u32, lo: f32, hi: f32, gh: &[(f32, f32)], feats: &[usize], bins: &[Vec<u8>], cuts: &[Vec<f32>], mono: &[bool], c: &Cfg, root: usize, nodes: &mut Vec<(u16, f32, u16)>) {
    let (g, h) = rows.iter().fold((0.0, 0.0), |a, &i| (a.0 + gh[i as usize].0, a.1 + gh[i as usize].1));
    let val = |g: f32, h: f32| (g / (h + c.lam)).clamp(lo, hi);
    let gain = |g: f32, h: f32| { let v = val(g, h); 2.0 * g * v - (h + c.lam) * v * v };
    let me = nodes.len();
    let leaf = |nodes: &mut Vec<(u16, f32, u16)>| nodes.push((0xFFFF, val(g, h) * c.rate, 0));
    if depth == 0 || h < 2.0 * c.leaf { leaf(nodes); return; }
    let mut best = (0.02f32, 0usize, 0usize, 0.0f32);
    for &f in feats {
        let k = cuts[f].len() + 1;
        let mut hist = vec![(0.0f32, 0.0f32); k];
        for &i in &rows { let b = bins[f][i as usize] as usize; hist[b].0 += gh[i as usize].0; hist[b].1 += gh[i as usize].1; }
        let (mut a, mut b) = (0.0, 0.0);
        for (j, q) in hist[..k - 1].iter().enumerate() {
            a += q.0; b += q.1;
            if b < c.leaf || h - b < c.leaf { continue; }
            let (vl, vr) = (val(a, b), val(g - a, h - b));
            if mono[f] && vl > vr { continue; }
            let s = gain(a, b) + gain(g - a, h - b) - gain(g, h);
            if s > best.0 { best = (s, f, j, (vl + vr) / 2.0); }
        }
    }
    if best.0 <= 0.02 { leaf(nodes); return; }
    let (_, f, j, mid) = best;
    let (l, r): (Vec<u32>, Vec<u32>) = rows.iter().partition(|&&i| bins[f][i as usize] as usize <= j);
    nodes.push((f as u16, cuts[f][j], 0));
    let (a, b) = if mono[f] { ((lo, mid), (mid, hi)) } else { ((lo, hi), (lo, hi)) };
    grow(l, depth - 1, a.0, a.1, gh, feats, bins, cuts, mono, c, root, nodes);
    nodes[me].2 = (nodes.len() - root) as u16;
    grow(r, depth - 1, b.0, b.1, gh, feats, bins, cuts, mono, c, root, nodes);
}

/// Опорные значения класса: «почти лучший» дпс, броня и так далее - девять десятых вещей ниже.
fn refs(g: &mut Group, rows: &[&Row]) {
    let mut cls: Vec<u8> = rows.iter().map(|r| r.f.class).collect();
    cls.sort(); cls.dedup();
    for &k in &cls {
        let mut r = [0.0; REFS];
        for (d, i) in [(0, 10), (1, 14), (2, 15), (3, 16), (4, 17), (5, 18), (6, 20)] {
            let mut v: Vec<f32> = rows.iter().filter(|x| x.f.class == k && x.f.x[i] > 0.0).map(|x| x.f.x[i]).collect();
            v.sort_by(f32::total_cmp);
            r[d] = if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f32 * 0.9) as usize] };
        }
        g.refs.push((k, r));
    }
}

fn fit(rows: &[&Row], c: &Cfg, min_seen: usize, seed: u64, pri: &dyn Fn(u16) -> f32) -> Group {
    let mut g = Group { count: rows.len() as u32, ..Group::default() };
    refs(&mut g, rows);
    let mut cls: Vec<u8> = rows.iter().map(|r| r.f.class).collect(); cls.sort(); cls.dedup();
    let med = |mut v: Vec<f32>, q: f32| { v.sort_by(f32::total_cmp); if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f32 * q) as usize] } };
    let all = med(rows.iter().map(|r| r.y).collect(), 0.5);
    for &k in &cls {
        let ys: Vec<f32> = rows.iter().filter(|x| x.f.class == k).map(|x| x.y).collect();
        let n = ys.len() as f32;
        g.class_bias.push((k, (med(ys, 0.5) - all) * n / (n + 20.0)));
    }
    let mut cnt: Map<u16, usize> = Map::default();
    for r in rows { for (s, _) in &r.f.stats { *cnt.entry(*s).or_default() += 1; } }
    let mut st: Vec<(u16, usize)> = cnt.into_iter().filter(|x| x.1 >= min_seen).collect();
    st.sort_by_key(|x| (std::cmp::Reverse(x.1), x.0));
    st.truncate(150);
    g.stats = st.iter().map(|x| x.0).collect();
    g.seen = st.iter().map(|x| x.1.min(65535) as u16).collect();
    let pr: Vec<f32> = g.stats.iter().map(|s| pri(*s)).collect();
    let lam = std::env::var("RIDGE").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0);
    // линейную часть для обучения деревьев считаем на чужих частях выборки, иначе деревья ей слишком верят
    let mut lin = vec![0.0f32; rows.len()];
    for q in 0..5u8 {
        let tr: Vec<&Row> = rows.iter().filter(|r| r.fold % 5 != q).copied().collect();
        if tr.is_empty() { continue; }
        let (d, w, b) = ridge(&g, &tr, &pr, lam);
        g.dense = d; g.lin = w; g.lin0 = b;
        for (i, r) in rows.iter().enumerate() { if r.fold % 5 == q { lin[i] = g.linear(&r.f); } }
    }
    let (d, w, b) = ridge(&g, rows, &pr, lam);
    g.dense = d; g.lin = w; g.lin0 = b;
    let mut v = Vec::new();
    let mut x: Vec<Vec<f32>> = vec![Vec::with_capacity(rows.len()); BASE + 2 + g.stats.len()];
    for (i, r) in rows.iter().enumerate() { g.vector(&r.f, Some(lin[i]), &mut v); for (c, q) in x.iter_mut().zip(&v) { c.push(*q); } }
    let mono: Vec<bool> = (0..x.len()).map(|i| i >= BASE || rising(i)).collect();
    let y: Vec<f32> = rows.iter().zip(&lin).map(|(r, l)| r.y - l).collect();
    let wt: Vec<f32> = rows.iter().map(|r| r.w).collect();
    let (n, r, b) = boost(&x, &y, &wt, &mono, c, seed);
    g.nodes = n; g.roots = r; g.bias = b;
    g
}

/// Прямая «найдено = a + b * оценка» по настоящим поискам, устойчивая к выбросам. Пока поисков мало, держится исходного мнения `from`:
/// оно весит как `hold` поисков. Без `bend` прямая только сдвигается: на сотне-другой разных вещей наклон выходит случайным.
fn line(v: &[(f32, f32)], from: (f32, f32), hold: f32, bend: bool) -> (f32, f32) {
    if v.is_empty() { return from; }
    let m = v.iter().map(|p| p.0).sum::<f32>() / v.len() as f32;
    let (c0, b0) = (from.0 + from.1 * m, from.1);
    let (mut c, mut b) = (c0, b0);
    for _ in 0..30 {
        let w: Vec<f32> = v.iter().map(|p| 1.0 / (1.0 + ((p.1 - c - b * (p.0 - m)) / 1.5).powi(2)).sqrt()).collect();
        let s: f32 = w.iter().sum();
        c = (hold * c0 + v.iter().zip(&w).map(|(p, w)| w * (p.1 - b * (p.0 - m))).sum::<f32>()) / (hold + s);
        if bend { b = ((hold * 4.0 * b0 + v.iter().zip(&w).map(|(p, w)| w * (p.0 - m) * (p.1 - c)).sum::<f32>()) / (hold * 4.0 + v.iter().zip(&w).map(|(p, w)| w * (p.0 - m).powi(2)).sum::<f32>())).clamp(0.6, 2.0); }
    }
    // программа не примет поправку, которая меняет цену в тысячи раз
    ((c - b * m).clamp(-8.0, 8.0), b)
}

/// Сколько своих поисков нужно виду вещей, чтобы наполовину уйти от общей для всех вещей поправки.
const HOLD: f32 = 3.0;

/// Поправка цены к настоящим поискам. У вещей ошибка общая - продавцы просят больше, чем находится в поиске, поэтому начальное мнение для вида
/// вещей берём по всем вещам сразу. Таблички искали сами по себе, у них своя прямая. Карту без поправки оценка угадывает точнее: в вопросах о картах
/// названы одно-два числа, а у настоящей карты есть все, и учится она в основном на самых дешёвых лотах - их цена и есть цена поиска.
fn calibrate(m: &mut Model, real: &[Vec<(f32, f32)>]) {
    let apart = |g: usize| matches!(GROUPS[g].0, "tablet" | "waystone");
    // без поиска номер `skip` из группы `gi`: так проверяем поправку на том, чего она не видела
    let fit = |gi: usize, skip: Option<usize>| {
        let own: Vec<(f32, f32)> = real[gi].iter().enumerate().filter(|x| Some(x.0) != skip).map(|x| *x.1).collect();
        if GROUPS[gi].0 == "waystone" { return (0.0, 1.0); }
        if apart(gi) { return line(&own, (0.0, 1.0), 6.0, true); }
        let all: Vec<(f32, f32)> = real.iter().enumerate().filter(|x| !apart(x.0)).flat_map(|(i, v)| v.iter().enumerate().filter(move |x| i != gi || Some(x.0) != skip).map(|x| *x.1)).collect();
        line(&own, line(&all, (0.0, 1.0), 2.0, false), HOLD, false)
    };
    let mid = |mut v: Vec<f32>, q: usize| { v.sort_by(f32::total_cmp); if v.is_empty() { 0.0 } else { v[(v.len() * q / 10).min(v.len() - 1)] } };
    let (mut gear, mut few): (Vec<(f32, f32)>, Vec<usize>) = (Vec::new(), Vec::new());
    for gi in 0..GROUPS.len() {
        if m.groups[gi].count == 0 { continue; }
        let g = &mut m.groups[gi];
        g.cal = fit(gi, None);
        let e: Vec<(f32, f32)> = real[gi].iter().enumerate().map(|(i, p)| { let c = fit(gi, Some(i)); let y = c.0 + c.1 * p.0; (y, y - p.1) }).collect();
        let n = e.len();
        if !apart(gi) { gear.extend(e.iter().zip(&real[gi]).map(|(x, p)| (x.1, p.0 - p.1))); }
        // разброс цены «от - до» - тоже по поискам: он относится уже к поправленной цене
        if n >= 8 {
            let whole = mid(e.iter().map(|x| x.1.abs()).collect(), 7);
            for b in 0..6 { let v: Vec<f32> = e.iter().filter(|x| band(x.0) == b).map(|x| x.1.abs()).collect(); let k = v.len() as f32; g.err[b] = (mid(v, 7) * k + whole * 6.0) / (k + 6.0); }
        } else { few.push(gi); }
        // Вопросы о картах проще самих карт. На 31 карте игроков, которых оценка не видела (28.12.2026), семь из десяти уложились в ×2.4 - так и показываем
        if GROUPS[gi].0 == "waystone" { for e in g.err.iter_mut() { *e = e.max(1.25); } few.retain(|x| *x != gi); }
        let was: Vec<f32> = real[gi].iter().map(|p| p.0 - p.1).collect();
        println!("{:8} поправка цены: {:+.2} и ×{:.2} к силе{}", GROUPS[gi].0, g.cal.0, g.cal.1, if n > 0 { format!(", по поискам было ×{:.2} (сдвиг ×{:.2})", mid(was.iter().map(|v| v.abs()).collect(), 5).exp2(), mid(was, 5).exp2()) } else { String::new() });
        if n >= 5 { println!("{:8} по {n} настоящим поискам: ошибка ×{:.2}, сдвиг ×{:.2}, в пределах ×2 {:.0}%", GROUPS[gi].0, mid(e.iter().map(|x| x.1.abs()).collect(), 5).exp2(), mid(e.iter().map(|x| x.1).collect(), 5).exp2(), e.iter().filter(|x| x.1.abs() <= 1.0).count() as f32 / n as f32 * 100.0); }
    }
    // своих поисков у вида мало - разброс берём общий для всех вещей
    let whole = if gear.len() >= 8 { mid(gear.iter().map(|x| x.0.abs()).collect(), 7) } else { 2.0 };
    for gi in few { m.groups[gi].err = [whole; 6]; }
    let mid2 = |f: &dyn Fn(&(f32, f32)) -> f32| mid(gear.iter().map(f).collect(), 5).exp2();
    println!("вещи без табличек и карт, поисков {}: ошибка была ×{:.2} (сдвиг ×{:.2}), с поправкой ×{:.2} (сдвиг ×{:.2})", gear.len(), mid2(&|x| x.1.abs()), mid2(&|x| x.1), mid2(&|x| x.0.abs()), mid2(&|x| x.0));
}

pub fn run(src: &str, out: &str) {
    let db = Db::embedded();
    let k = Known::new(&db);
    let txt = std::fs::read_to_string(src).unwrap();
    let pr_text: Vec<String> = db.texts();
    let mut groups: Vec<Vec<Row>> = (0..GROUPS.len()).map(|_| Vec::new()).collect();
    let (mut n, mut bad) = (0, 0);
    for part in txt.split("####\t").skip(1) {
        let (h, body) = part.split_once('\n').unwrap();
        let f: Vec<&str> = h.split('\t').collect();
        let div: f32 = f[0].parse().unwrap();
        // «цена» в тысячи дивайнов - это витрина, а не продажа
        if !(0.0005..=600.0).contains(&div) { bad += 1; continue; }
        let Ok(it) = Item::parse(body, &db) else { bad += 1; continue };
        let Some(g) = group_of(it.category(&db)) else { bad += 1; continue };
        // Учимся только на том, что потом оцениваем: уник за 499 див среди поясов поднял бы цену всем поясам. Условие то же, что в `Model::guess`.
        if it.unidentified || !(it.rarity == Rarity::Rare || it.rarity == Rarity::Magic && matches!(GROUPS[g].0, "jewel" | "tablet")) { bad += 1; continue; }
        n += 1;
        // одного продавца целиком кладём либо в обучение, либо в проверку
        let fold = (f.get(3).map_or(0, |a| a.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32))) % 10) as u8;
        // Вес: 5 - вещь с найденной рыночной ценой, 1.5 - дешёвые лоты из того же поиска, без пометки - случайный лот. Больший вес поискам пробовали
        // 28.12.2026 (10, 1 и 0.3): на 223 поисках ошибка та же, а колчаны и амулеты стали не лучше угадывания.
        let w = f.get(4).and_then(|w| w.parse().ok()).unwrap_or(1.0);
        groups[g].push(Row { f: facts(&it, &db, &k, &[]), y: div.log2(), w, fold });
    }
    println!("предметов {n}, пропущено {bad}");
    let mut m = Model { day: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as u32 / 86400, ..Model::default() };
    let (mut tot, mut ok2, mut ok4, mut mae) = (0.0, 0.0, 0.0, 0.0f32);
    let pri0 = |s: u16| prior(pr_text.get((s & 0x7FFF) as usize).map_or("", String::as_str), "");
    // общие веса для каждой проверочной части считаем без неё, иначе проверка будет нечестной
    let shared: Vec<Map<u16, f32>> = (0..6u8).map(|q| common(&groups, &|r| q == 5 || r.fold / 2 != q, &pri0)).collect();
    let mut real: Vec<Vec<(f32, f32)>> = vec![Vec::new(); GROUPS.len()];
    for (gi, rows) in groups.iter_mut().enumerate() {
        let name = GROUPS[gi].0;
        if rows.len() < 35 { println!("{name:8} мало данных: {}", rows.len()); m.groups.push(Group::default()); continue; }
        // настройки можно подменить на время опытов: TREES=300 DEPTH=4 dev train …
        let ev = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        let c = Cfg { trees: ev("TREES", if rows.len() < 150 { 40.0 } else { 160.0 }) as usize, depth: ev("DEPTH", 3.0) as u32, rate: ev("RATE", 0.05), leaf: ev("LEAF", 8.0), lam: ev("LAM", 6.0) };
        let pri = |q: usize, s: u16| shared[q].get(&s).copied().unwrap_or_else(|| prior(pr_text.get((s & 0x7FFF) as usize).map_or("", String::as_str), name));
        let seen = if rows.len() > 800 { 6 } else { 3 };
        // честная проверка: пять раз учимся на 4/5 продавцов и предсказываем остальных
        let folds: Vec<Vec<(f32, f32, f32)>> = std::thread::scope(|s| {
            let rows = &*rows; let c = &c; let pri = &pri;
            let hs: Vec<_> = (0..2).map(|t| s.spawn(move || {
                let mut o = Vec::new();
                for q in (0..5u8).filter(|q| *q as usize % 2 == t) {
                    let tr: Vec<&Row> = rows.iter().filter(|r| r.fold / 2 != q).collect();
                    let g = fit(&tr, c, seen, 11 + q as u64, &|s| pri(q as usize, s));
                    let mut v = Vec::new();
                    for r in rows.iter().filter(|r| r.fold / 2 == q) { g.vector(&r.f, None, &mut v); o.push((r.y, g.predict(&v), r.w)); }
                }
                o
            })).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let pr: Vec<(f32, f32, f32)> = folds.concat();
        // главное - угадать не случайный лот, а цену, которую покажет поиск: по этим парам «оценка - найдено» потом поправим цену
        real[gi] = pr.iter().filter(|p| p.2 >= 5.0).map(|p| (p.1, p.0)).collect();
        let share = |t: f32| pr.iter().filter(|p| (p.0 - p.1).abs() <= t).map(|p| p.2).sum::<f32>() / pr.iter().map(|p| p.2).sum::<f32>();
        let med = |mut v: Vec<f32>| { v.sort_by(f32::total_cmp); if v.is_empty() { 9.0 } else { v[v.len() / 2] } };
        let base = med(pr.iter().map(|p| p.0).collect());
        let blind = pr.iter().filter(|p| (p.0 - base).abs() <= 1.0).map(|p| p.2).sum::<f32>() / pr.iter().map(|p| p.2).sum::<f32>();
        let mut g = fit(&rows.iter().collect::<Vec<_>>(), &c, seen, 5, &|s| pri(5, s));
        let mut ys: Vec<f32> = rows.iter().map(|r| r.y).collect();
        ys.sort_by(f32::total_cmp);
        g.top = ys[ys.len() * 97 / 100];
        let q70 = |mut v: Vec<f32>| { v.sort_by(f32::total_cmp); if v.is_empty() { 3.0 } else { v[(v.len() * 7 / 10).min(v.len() - 1)] } };
        let whole = q70(pr.iter().map(|p| (p.0 - p.1).abs()).collect());
        for b in 0..6 { let e: Vec<f32> = pr.iter().filter(|p| band(p.1) == b).map(|p| (p.0 - p.1).abs()).collect(); let n = e.len() as f32; g.err[b] = (q70(e) * n + whole * 15.0) / (n + 15.0); }
        println!("{name:8} {:5} шт | ошибка в середине ×{:.2} | в пределах ×2: {:.0}% | ×4: {:.0}% | вслепую ×2: {:.0}% | разброс {:?}", rows.len(), med(pr.iter().map(|p| (p.0 - p.1).abs()).collect()).exp2(), share(1.0) * 100.0, share(2.0) * 100.0, blind * 100.0, g.err.map(|e| (e * 10.0).round() / 10.0));
        mae += pr.iter().map(|p| (p.0 - p.1).abs()).sum::<f32>();
        tot += pr.len() as f32; ok2 += share(1.0) * pr.len() as f32; ok4 += share(2.0) * pr.len() as f32;
        let mut top: Vec<(f32, u16)> = g.lin.iter().copied().zip(g.stats.iter().copied()).collect();
        top.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!("         дороже всего: {}", top.iter().take(6).map(|t| format!("{}{} {:+.1}", if t.1 & 0x8000 != 0 { "имп." } else { "" }, db.stats[(t.1 & 0x7FFF) as usize].id, t.0)).collect::<Vec<_>>().join(", "));
        // Показываем оценку, только если она заметно лучше угадывания: порядок цен угадан (корреляция рангов)
        // и типичная ошибка хотя бы на четверть меньше, чем если всем вещам ставить одну среднюю цену.
        let rank = |v: Vec<f32>| -> Vec<f32> { let mut i: Vec<usize> = (0..v.len()).collect(); i.sort_by(|a, b| v[*a].total_cmp(&v[*b])); let mut r = vec![0.0; v.len()]; for (k, j) in i.into_iter().enumerate() { r[j] = k as f32; } r };
        let (ra, rb) = (rank(pr.iter().map(|p| p.0).collect()), rank(pr.iter().map(|p| p.1).collect()));
        let m0 = (pr.len() as f32 - 1.0) / 2.0;
        let cor = ra.iter().zip(&rb).map(|(a, b)| (a - m0) * (b - m0)).sum::<f32>() / ra.iter().map(|a| (a - m0).powi(2)).sum::<f32>();
        let mean = |v: Vec<f32>| v.iter().sum::<f32>() / v.len() as f32;
        let gain = 1.0 - mean(pr.iter().map(|p| (p.0 - p.1).abs()).collect()) / mean(pr.iter().map(|p| (p.0 - base).abs()).collect());
        println!("         порядок цен угадан на {:.2} (1 - идеально), ошибка меньше, чем вслепую, на {:.0}%", cor, gain * 100.0);
        if cor < 0.55 || gain < 0.15 { println!("         не лучше угадывания - в программу не попадает"); g = Group::default(); }
        m.groups.push(g);
    }
    calibrate(&mut m, &real);
    println!("ошибка {:.4}", mae / tot);
    println!("итого: в пределах ×2 {:.0}%, ×4 {:.0}%", ok2 / tot * 100.0, ok4 / tot * 100.0);
    let b = m.write(&db, 0..GROUPS.len());
    assert!(Model::read(&b, &db).is_some(), "записанная модель не читается");
    std::fs::write(out, &b).unwrap();
    println!("записано {} байт", b.len());
}
