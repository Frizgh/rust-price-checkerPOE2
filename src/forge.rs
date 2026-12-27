//! Кузница: шапка вещи с металлической рамкой, коваными концами и вытисненным фоном. Готовых картинок нет: рельеф задан
//! кривыми, а блики, тени и отсветы считаются от него. Поэтому шапка чёткая на любом мониторе и ничего не весит.
use crate::item::Rarity;

type V = (f32, f32);
type C = [f32; 3];

fn mix(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
fn step(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }
fn rgb(h: u32) -> C { [(h >> 16 & 255) as f32, (h >> 8 & 255) as f32, (h & 255) as f32] }

/// Чем шапка одной редкости отличается от другой: цвет металла от тени к блику и земля под рисунком.
struct Look { metal: [C; 5], ground: C }
fn look(r: Rarity) -> Look {
    let l = |m: [u32; 5], ground: u32| Look { metal: m.map(rgb), ground: rgb(ground) };
    match r {
        Rarity::Rare => l([0x140C03, 0x5A3E10, 0xB98A2C, 0xF2D272, 0xFFFBE6], 0x3A322A),
        Rarity::Unique => l([0x160703, 0x6A2A12, 0xC0602C, 0xF6A468, 0xFFF0DC], 0x38272A),
        Rarity::Magic => l([0x080A16, 0x2C3570, 0x6473C8, 0xB0BEF8, 0xF6F8FF], 0x24283C),
        Rarity::Gem => l([0x03110F, 0x10504B, 0x24988F, 0x84E0D5, 0xF0FFFD], 0x1A302E),
        Rarity::Currency => l([0x0F0D09, 0x453E30, 0x8C8068, 0xCFC4A8, 0xFBF6EA], 0x2B2824),
        Rarity::Normal => l([0x0C0C0C, 0x3E3C39, 0x868279, 0xD0CCC2, 0xFFFFFC], 0x2A2826),
    }
}

/// Плавная кривая через опорные точки (Катмулл - Ром).
fn curve(p: &[V], n: usize) -> Vec<V> {
    let g = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
    let mut o = Vec::new();
    for i in 0..p.len() as isize - 1 {
        let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
        for k in 0..n {
            let t = k as f32 / n as f32;
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
            o.push((f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
        }
    }
    o.push(p[p.len() - 1]);
    o
}
fn along(w: &[f32], t: f32) -> f32 { let x = t.clamp(0.0, 1.0) * (w.len() - 1) as f32; let i = (x as usize).min(w.len() - 2); mix(w[i], w[i + 1], x - i as f32) }

/// Поле высот левой половины шапки; единица длины - половина высоты шапки, ноль по вертикали - её середина.
struct Relief { w: usize, h: usize, k: f32, z: Vec<f32> }
impl Relief {
    fn at(&self, x: f32, y: f32) -> (f32, f32) { (x * self.k, (y + 1.0) * self.k) }
    fn put(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, f: &dyn Fn(f32, f32) -> f32) {
        let (ax, ay) = ((x0.max(0.0) as usize).min(self.w), (y0.max(0.0) as usize).min(self.h));
        let (bx, by) = (((x1 + 2.0).max(0.0) as usize).min(self.w), ((y1 + 2.0).max(0.0) as usize).min(self.h));
        for y in ay..by { for x in ax..bx { let v = f(x as f32 + 0.5, y as f32 + 0.5); let c = &mut self.z[y * self.w + x]; if v > *c { *c = v; } } }
    }
    /// Завиток: толщина меняется вдоль кривой; `ridge` - лист с гребнем посередине, иначе круглый прут. Рисуется сверху и зеркально снизу.
    fn stroke(&mut self, p: &[V], w: &[f32], ridge: bool, lift: f32) {
        let c = curve(p, 12);
        for side in [1.0f32, -1.0] {
            for i in 0..c.len() - 1 {
                let (t0, t1) = (i as f32 / (c.len() - 1) as f32, (i + 1) as f32 / (c.len() - 1) as f32);
                let (a, b) = (self.at(c[i].0, c[i].1 * side), self.at(c[i + 1].0, c[i + 1].1 * side));
                let k = self.k;
                let m = (along(w, t0).max(along(w, t1)) * k).max(0.4);
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let l = (dx * dx + dy * dy).max(1e-6);
                self.put(a.0.min(b.0) - m, a.1.min(b.1) - m, a.0.max(b.0) + m, a.1.max(b.1) + m, &|x, y| {
                    let t = (((x - a.0) * dx + (y - a.1) * dy) / l).clamp(0.0, 1.0);
                    let d = ((x - a.0 - dx * t).powi(2) + (y - a.1 - dy * t).powi(2)).sqrt();
                    let w = along(w, mix(t0, t1, t)) * k;
                    if d >= w { return -1.0; }
                    let q = d / w;
                    lift * k + if ridge { w * 0.95 * (1.0 - q) + w * 0.25 * (1.0 - q * q).sqrt() } else { w * (1.0 - q * q).sqrt() }
                });
            }
        }
    }
    fn ball(&mut self, c: V, r: f32, lift: f32) {
        for side in [1.0f32, -1.0] {
            let (p, r, z) = (self.at(c.0, c.1 * side), r * self.k, lift * self.k);
            self.put(p.0 - r, p.1 - r, p.0 + r, p.1 + r, &|x, y| { let d = ((x - p.0).powi(2) + (y - p.1).powi(2)).sqrt(); if d < r { z + (r * r - d * d).sqrt() } else { -1.0 } });
        }
    }
    /// Прямой прут вдоль верхнего и нижнего края, от `from` до середины шапки.
    fn rail(&mut self, y: f32, w: f32, from: f32) {
        for side in [1.0f32, -1.0] {
            let (a, w) = (self.at(from, y * side), w * self.k);
            self.put(a.0, a.1 - w, self.w as f32, a.1 + w, &|_, y| { let d = (y - a.1).abs(); if d < w { (w * w - d * d).sqrt() } else { -1.0 } });
        }
    }
    /// Полудуга, которой прут огибает левый конец: четверть эллипса сверху и такая же снизу.
    fn bend(&mut self, right: f32, left: f32, top: f32, w: f32, lift: f32) {
        let p: Vec<V> = (0..=9).map(|i| { let a = std::f32::consts::FRAC_PI_2 * i as f32 / 9.0; (right - (right - left) * a.sin(), -top * a.cos()) }).collect();
        self.stroke(&p, &[w, w], false, lift);
    }
}

fn noise(x: i32, y: i32) -> f32 { let mut h = (x.wrapping_mul(374_761_393)).wrapping_add(y.wrapping_mul(668_265_263)) as u32; h = (h ^ h >> 13).wrapping_mul(1_274_126_177); ((h ^ h >> 16) & 1023) as f32 / 1023.0 }

/// Вытисненный узор пластины: стрельчатые арки и подвески между ними; высота в долях половины шапки.
fn emboss(x: f32, y: f32, cell: f32) -> f32 {
    let line = |d: f32, w: f32| (1.0 - (d / w).powi(2)).max(0.0);
    let (u, v) = ((x / cell - (x / cell).floor() - 0.5) * cell, -y.abs());
    let half = cell / 2.0;
    // арка - общая часть двух больших кругов, потому и острая сверху
    let r = (half * half + 0.94f32).sqrt();
    let disc = |cx: f32| ((u - cx).powi(2) + (v - 0.35).powi(2)).sqrt() - r;
    let lens = disc(-half).max(disc(half));
    let mut h = line(lens, 0.055).max(0.75 * line(lens + 0.13, 0.040)).max(0.45 * line(lens - 0.15, 0.045));
    // подвеска между арками: капля на цепочке
    let e = half - u.abs();
    let drop = e / 0.115 + ((v + 0.42) / if v < -0.42 { 0.15 } else { 0.24 }).abs();
    h = h.max(line(drop - 1.0, 0.30)).max(0.55 * (1.0 - drop).max(0.0)).max(if v < -0.56 { 0.6 * line(e, 0.03) } else { 0.0 });
    h.min(1.0) * 0.050
}

/// Готовая шапка `w` на `h` точек, цвет 0xFFRRGGBB. `abyss` - на вещи раскрыт мод бездны: тогда у концов горит зелёное кольцо.
pub fn plate(r: Rarity, abyss: bool, w: usize, h: usize) -> Vec<u32> {
    let lk = look(r);
    // мелкие детали считаем в несколько раз крупнее и усредняем; чем больше сама шапка, тем меньше запас
    let ss = if h < 90 { 3 } else { 2 };
    let half = (w + 1) / 2;
    // дальше кованых концов узор и рамка повторяются: считаем один повтор, целое число точек
    let cell = ((h as f32 * 0.80).round() as usize).max(4);
    let wide = (h + h / 8 + cell).min(half);
    let (gw, gh) = (wide * ss, h * ss);
    let k = gh as f32 / 2.0;
    let period = cell as f32 * ss as f32 / k;
    let mut m = Relief { w: gw, h: gh, k, z: vec![-1.0; gw * gh] };
    // край: тонкий прямоугольник
    m.rail(0.965, 0.030, 0.0);
    m.stroke(&[(0.03, 0.0), (0.03, -0.5), (0.03, -1.0)], &[0.028, 0.028], false, 0.0);
    // концы двойной рамки уходят дугой к середине края
    let arch = r != Rarity::Currency;
    if arch {
        m.rail(0.865, 0.034, 1.24); m.rail(0.775, 0.024, 1.26);
        m.bend(1.24, 0.235, 0.865, 0.040, 0.01); m.bend(1.26, 0.325, 0.775, 0.026, 0.01);
        m.bend(0.82, 0.075, 0.965, 0.034, 0.02);
    }
    match r {
        // медный лотос: переплетённые лепестки с остриём
        Rarity::Unique => {
            m.stroke(&[(1.02, 0.0), (0.86, -0.12), (1.02, -0.20), (1.22, -0.13), (1.36, 0.0)], &[0.035, 0.050, 0.060, 0.050, 0.030], false, 0.05);
            m.stroke(&[(0.52, -0.02), (0.70, -0.20), (0.82, -0.42), (1.02, -0.50), (1.16, -0.36), (1.30, -0.26), (1.66, 0.0)], &[0.035, 0.060, 0.070, 0.070, 0.065, 0.060, 0.030], false, 0.03);
            m.stroke(&[(0.66, 0.0), (0.84, -0.16), (1.06, -0.36), (1.00, -0.58), (0.84, -0.66), (0.78, -0.80)], &[0.030, 0.050, 0.055, 0.050, 0.040, 0.010], false, 0.0);
            m.stroke(&[(0.10, -0.10), (0.30, -0.22), (0.52, -0.46), (0.60, -0.84)], &[0.030, 0.060, 0.060, 0.020], true, 0.02);
            m.stroke(&[(0.10, -0.04), (0.34, -0.06), (0.60, 0.0)], &[0.030, 0.050, 0.020], true, 0.01);
        }
        // у валюты рамка простая, а в углах спирали
        Rarity::Currency => {
            m.rail(0.800, 0.026, 0.42);
            m.stroke(&[(0.42, -0.80), (0.20, -0.78), (0.12, -0.58), (0.24, -0.40), (0.42, -0.46), (0.42, -0.62), (0.30, -0.62)], &[0.026, 0.050, 0.060, 0.060, 0.050, 0.040, 0.030], false, 0.01);
            m.ball((0.30, -0.58), 0.050, 0.02);
            m.stroke(&[(0.13, -0.56), (0.13, -0.25), (0.13, 0.0)], &[0.045, 0.026, 0.026], false, 0.0);
        }
        // кованый лист и остриё
        _ => {
            m.stroke(&[(1.14, -0.04), (0.92, -0.16), (0.76, -0.36), (0.80, -0.58)], &[0.050, 0.070, 0.065, 0.040], false, 0.03);
            m.stroke(&[(0.72, -0.44), (0.78, -0.66), (0.98, -0.70), (1.10, -0.54), (1.02, -0.38), (0.92, -0.42)], &[0.060, 0.085, 0.095, 0.080, 0.050, 0.020], true, 0.04);
            m.stroke(&[(1.04, -0.62), (1.16, -0.50), (1.12, -0.30)], &[0.030, 0.055, 0.0], true, 0.03);
            m.stroke(&[(1.02, -0.06), (0.76, -0.10), (0.56, -0.24), (0.46, -0.42)], &[0.030, 0.045, 0.045, 0.010], true, 0.02);
            m.stroke(&[(0.84, -0.04), (0.60, -0.06), (0.38, -0.12)], &[0.035, 0.040, 0.0], true, 0.01);
            m.stroke(&[(0.80, -0.30), (0.62, -0.40), (0.58, -0.58)], &[0.030, 0.045, 0.0], true, 0.02);
            m.stroke(&[(1.22, -0.05), (1.34, -0.20), (1.30, -0.32)], &[0.020, 0.030, 0.0], true, 0.0);
        }
    }
    if arch {
        // остриё с воротником
        let tip = if r == Rarity::Unique { 1.52 } else { 1.36 };
        if r != Rarity::Unique {
            m.stroke(&[(0.98, 0.0), (1.16, 0.0), (1.30, 0.0)], &[0.050, 0.070, 0.045], false, 0.05);
            m.stroke(&[(tip, -0.02), (tip + 0.03, -0.10), (tip - 0.02, -0.17)], &[0.050, 0.045, 0.010], true, 0.05);
            m.ball((tip, 0.0), 0.070, 0.05);
            m.stroke(&[(tip + 0.04, 0.0), (tip + 0.18, 0.0), (tip + 0.46, 0.0)], &[0.055, 0.070, 0.0], true, 0.05);
        }
    }
    let metal = m.z.clone();

    // тень от металла на пластине: размытая и сдвинутая вниз
    let blur = |src: &[f32], r: usize| -> Vec<f32> {
        let mut a = src.to_vec();
        for _ in 0..2 {
            let mut b = vec![0.0; gw * gh];
            for y in 0..gh { let row = &a[y * gw..(y + 1) * gw]; let mut s: f32 = row[..r.min(gw)].iter().sum::<f32>() + row[0] * r as f32; for x in 0..gw { s += row[(x + r).min(gw - 1)] - if x > r { row[x - r - 1] } else { row[0] }; b[y * gw + x] = s / (2 * r + 1) as f32; } }
            let mut c = vec![0.0; gw * gh];
            for x in 0..gw { let g = |y: usize| b[y * gw + x]; let mut s: f32 = (0..r).map(|y| g(y.min(gh - 1))).sum::<f32>() + g(0) * r as f32; for y in 0..gh { s += g((y + r).min(gh - 1)) - if y > r { g(y - r - 1) } else { g(0) }; c[y * gw + x] = s / (2 * r + 1) as f32; } }
            a = c;
        }
        a
    };
    let mask: Vec<f32> = metal.iter().map(|z| (*z >= 0.0) as u8 as f32).collect();
    let shade = blur(&mask, (k * 0.050) as usize + 1);
    let wide_shade = blur(&mask, (k * 0.130) as usize + 1);
    let deep = blur(&metal.iter().map(|z| z.max(0.0)).collect::<Vec<_>>(), (k * 0.05) as usize + 1);

    let light = { let l = (-0.42f32, -0.72f32, 0.56f32); let n = (l.0 * l.0 + l.1 * l.1 + l.2 * l.2).sqrt(); (l.0 / n, l.1 / n, l.2 / n) };
    let ramp = |c: &[C], t: f32| -> C { let x = t.clamp(0.0, 1.0) * (c.len() - 1) as f32; let i = (x as usize).min(c.len() - 2); let f = x - i as f32; [mix(c[i][0], c[i + 1][0], f), mix(c[i][1], c[i + 1][1], f), mix(c[i][2], c[i + 1][2], f)] };
    let mut out = vec![0u32; w * h];
    let mut sum = vec![[0.0f32; 3]; wide * h];
    let z = |x: usize, y: usize| metal[y.min(gh - 1) * gw + x.min(gw - 1)].max(0.0);
    let eye = (0.56f32, 0.0f32);
    for y in 0..gh {
        for x in 0..gw {
            let i = y * gw + x;
            let (px, py) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k - 1.0);
            // верхняя половина будто под лампой, нижняя в тени: граница почти резкая, как в игре
            let low = step(-0.02, 0.03, py);
            let mut c: C;
            if metal[i] >= 0.0 {
                // наклон поверхности: по нему металл отражает небо, землю и лампу
                let (gx, gy) = ((z(x + 1, y) - z(x.saturating_sub(1), y)) * 0.5, (z(x, y + 1) - z(x, y.saturating_sub(1))) * 0.5);
                let grain = (noise(x as i32 / 2, y as i32 / 2) - 0.5) * 0.08;
                let (nx, ny) = (-gx.clamp(-3.0, 3.0) + grain, -gy.clamp(-3.0, 3.0) + grain);
                let l = (nx * nx + ny * ny + 1.0).sqrt();
                let (nx, ny, nz) = (nx / l, ny / l, 1.0 / l);
                let (rx, ry, rz) = (2.0 * nz * nx, 2.0 * nz * ny, 2.0 * nz * nz - 1.0);
                let spot = (rx * light.0 + ry * light.1 + rz * light.2).max(0.0);
                let sky = step(-0.25, 0.90, -ry);
                let floor = step(0.35, 0.95, ry);
                // тёмная полоса горизонта между небом и землёй и делает металл металлом
                let mut t = 0.17 + 0.46 * sky + 0.13 * floor + 0.66 * spot.powi(6) + 0.95 * spot.powi(30);
                t *= mix(0.32, 1.06, step(-0.5, 0.45, (metal[i] - deep[i]) / (k * 0.05)));
                t *= mix(1.08, 0.62, low);
                c = ramp(&lk.metal, t);
            } else if py.abs() > 0.80 || (arch && px < 1.25 && ((px - 1.25) / 1.0).powi(2) + (py / 0.80).powi(2) > 1.0) {
                // угол за дугой и желобки между прутьями залиты тёмным металлом, в глубине почти чёрным
                let v = mix(0.250, 0.125, low) * (1.0 - 0.80 * shade[i.saturating_sub(gw * (k * 0.03) as usize)].min(1.0));
                c = ramp(&lk.metal, v);
            } else {
                // пластина: узор едва выступает
                let e = 0.02;
                let (ex, ey) = ((emboss(px + e, py, period) - emboss(px - e, py, period)) / (2.0 * e), (emboss(px, py + e, period) - emboss(px, py - e, period)) / (2.0 * e));
                let lit = (-ex * light.0 - ey * light.1) * 0.50 + emboss(px, py, period) * 1.8;
                // пластина утоплена: под верхней рамкой лежит её тень, к нижней свет сходит на нет
                let top = mix(mix(0.16, 1.16, step(-0.80, -0.44, py)) * 0.92, mix(0.40, 0.14, step(0.0, 0.80, py)), low);
                let v = (top * (1.0 + lit) + (noise(x as i32 / 2, y as i32 / 2) - 0.5) * 0.06).max(0.0);
                c = [lk.ground[0] * v, lk.ground[1] * v, lk.ground[2] * v];
                let off = (k * 0.055) as usize;
                let s = shade[y.saturating_sub(off) * gw + x.saturating_sub(off)];
                let far = wide_shade[y.saturating_sub(off * 2) * gw + x.saturating_sub(off * 2)];
                let dark = (1.0 - 0.92 * s.min(1.0)) * (1.0 - 0.60 * far.min(1.0));
                for q in c.iter_mut() { *q *= dark; }
            }
            if abyss && arch {
                // кольцо бездны: чёрный провал, горящий край и рваная корона вокруг
                let (dx, dy) = (px - eye.0, py - eye.1);
                let d = (dx * dx + dy * dy).sqrt();
                if d < 0.75 {
                    let a = dy.atan2(dx);
                    let jag = 0.5 + 0.28 * (a * 9.0).sin() + 0.22 * (a * 17.0 + 1.3).sin();
                    let soot = 1.0 - step(0.34 + 0.13 * jag, 0.46 + 0.17 * jag, d);
                    for q in c.iter_mut() { *q *= 1.0 - 0.80 * soot; }
                    let fire = (-((d - 0.270) / 0.052).powi(2)).exp() * 1.15 + 0.60 * (-((d - 0.30) / (0.055 + 0.075 * jag)).powi(2)).exp() + 0.22 * (-(d / 0.42).powi(2)).exp();
                    let f = fire * mix(1.0, 0.85, low);
                    let hot = (f - 0.75).max(0.0) * 1.3;
                    let g = [110.0 * f + 190.0 * hot, 200.0 * f + 90.0 * hot, 18.0 * f + 110.0 * hot];
                    if d < 0.235 { let v = step(0.235, 0.15, d); for j in 0..3 { c[j] = mix(c[j], [16.0, 26.0, 6.0][j], v); } }
                    for j in 0..3 { c[j] += g[j] * if d < 0.24 { step(0.12, 0.25, d) } else { 1.0 }; }
                }
            }
            let o = &mut sum[(y / ss) * wide + x / ss];
            for j in 0..3 { o[j] += c[j]; }
        }
    }
    let n = (ss * ss) as f32;
    for y in 0..h {
        for x in 0..half {
            let c = sum[y * wide + if x < wide { x } else { wide - cell + (x - wide) % cell }];
            let q = |v: f32| (v / n).clamp(0.0, 255.0) as u32;
            let v = 0xFF00_0000 | q(c[0]) << 16 | q(c[1]) << 8 | q(c[2]);
            out[y * w + x] = v; out[y * w + w - 1 - x] = v;
        }
    }
    out
}
