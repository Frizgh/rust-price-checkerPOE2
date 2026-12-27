//! Рисование без видеокарты: прямоугольники, контуры и текст в обычный массив пикселей.
use crate::data::Map;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Font { Item, Ui, Bold }

/// Цвет 0xAARRGGBB
pub type Rgba = u32;

/// Картинка буквы: место относительно базовой линии, непрозрачность и ширина шага.
pub struct Glyph { pub x: i32, pub y: i32, pub w: i32, pub h: i32, pub cov: Vec<u8>, pub adv: f32 }
/// Номер «шрифта» для букв, взятых у системы.
const EXT: u8 = 9;

pub struct Fonts { /// Откуда брать буквы, которых нет во вшитых шрифтах
    pub ext: Option<fn(char, f32) -> Option<Glyph>>, faces: [Face<'static>; 3], cache: Map<(u8, u16, u16, u8), Glyph>, kern: Map<(u8, u16, u16), i16>, /// Готовые шапки: редкость, раскрыта ли бездна, ширина, высота
    plates: Vec<((crate::item::Rarity, bool, usize, usize), Vec<u32>)> }

impl Default for Fonts { fn default() -> Self { Self::new() } }

impl Fonts {
    pub fn new() -> Fonts {
        let f = |d: &'static [u8]| Face::parse(d, 0).expect("шрифт");
        Fonts { ext: None, faces: [f(include_bytes!("../data/caps.ttf")), f(include_bytes!("../data/lato.ttf")), f(include_bytes!("../data/lato-bold.ttf"))], cache: Map::default(), kern: Map::default(), plates: Vec::new() }
    }
    /// Шапка нужного размера. Куётся один раз за пару сотых секунды, поэтому храним несколько последних и при закрытом окне.
    pub fn plate(&mut self, r: crate::item::Rarity, abyss: bool, w: usize, h: usize) -> &[u32] {
        let k = (r, abyss, w, h);
        if let Some(i) = self.plates.iter().position(|p| p.0 == k) { let p = self.plates.remove(i); self.plates.push(p); }
        else { if self.plates.len() >= 4 { self.plates.remove(0); } self.plates.push((k, crate::forge::plate(r, abyss, w, h))); }
        &self.plates[self.plates.len() - 1].1
    }
    /// Освободить кеш картинок букв, когда окно закрыто.
    pub fn trim(&mut self) { self.cache = Map::default(); self.kern = Map::default(); }
    fn pick(&self, f: Font, c: char) -> (u8, GlyphId) {
        if let Some(g) = self.faces[f as usize].glyph_index(c) { return (f as u8, g); }
        // в шрифте предметов нет кириллицы и части знаков
        let alt = if f == Font::Bold { Font::Bold } else { Font::Ui };
        if let Some(g) = self.faces[alt as usize].glyph_index(c) { return (alt as u8, g); }
        if self.ext.is_some() && c as u32 <= 0xFFFF { return (EXT, GlyphId(c as u16)); }
        (alt as u8, GlyphId(0))
    }
    /// Буква из системного шрифта: спрашиваем один раз и запоминаем. Чего нет и там - точка.
    fn system(&mut self, g: GlyphId, px: f32) -> f32 {
        let key = (EXT, g.0, (px * 8.0).round() as u16, 0);
        if !self.cache.contains_key(&key) {
            let c = char::from_u32(g.0 as u32).unwrap_or(' ');
            let gl = self.ext.and_then(|f| f(c, px)).unwrap_or(Glyph { x: 1, y: -(px / 3.0) as i32, w: 2, h: 2, cov: vec![160; 4], adv: px * 0.4 });
            self.cache.insert(key, gl);
        }
        self.cache[&key].adv
    }
    fn kerning(&mut self, f: u8, a: GlyphId, b: GlyphId) -> i16 {
        if let Some(v) = self.kern.get(&(f, a.0, b.0)) { return *v; }
        let face = &self.faces[f as usize];
        let mut v = 0;
        if let Some(t) = face.tables().kern { for s in t.subtables { if s.horizontal && !s.variable { if let Some(k) = s.glyphs_kerning(a, b) { v = k; break; } } } }
        if v == 0 {
            if let Some(g) = face.tables().gpos {
                use ttf_parser::gpos::{PairAdjustment as P, PositioningSubtable as S};
                'o: for l in g.lookups { for i in 0..l.subtables.len() { if let Some(S::Pair(p)) = l.subtables.get::<S>(i) {
                    let k = match &p {
                        P::Format1 { coverage, sets } => coverage.get(a).and_then(|i| sets.get(i)).and_then(|s| s.get(b)).map(|r| r.0.x_advance),
                        P::Format2 { coverage, classes, matrix } => coverage.get(a).and_then(|_| matrix.get((classes.0.get(a), classes.1.get(b)))).map(|r| r.0.x_advance),
                    };
                    if let Some(k) = k { v = k; break 'o; }
                } } }
            }
        }
        self.kern.insert((f, a.0, b.0), v);
        v
    }
    /// Ширина строки в пикселях при размере px.
    pub fn width(&mut self, f: Font, px: f32, s: &str) -> f32 {
        let (mut x, mut prev) = (0.0, None);
        for c in s.chars() {
            let (i, g) = self.pick(f, c);
            if i == EXT { x += self.system(g, px); prev = None; continue; }
            let k = px / self.faces[i as usize].units_per_em() as f32;
            if let Some((pi, pg)) = prev { if pi == i { x += self.kerning(i, pg, g) as f32 * k; } }
            x += self.faces[i as usize].glyph_hor_advance(g).unwrap_or(0) as f32 * k;
            prev = Some((i, g));
        }
        x
    }
}

/// Накопитель площадей: точное сглаживание контуров любой формы.
struct Acc { w: usize, h: usize, a: Vec<f32> }
impl Acc {
    fn new(w: usize, h: usize) -> Acc { Acc { w, h, a: vec![0.0; w * h + 4] } }
    fn line(&mut self, p0: (f32, f32), p1: (f32, f32)) {
        if p0.1 == p1.1 { return; }
        let (dir, p0, p1) = if p0.1 < p1.1 { (1.0, p0, p1) } else { (-1.0, p1, p0) };
        let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
        let mut x = p0.0;
        if p0.1 < 0.0 { x -= p0.1 * dxdy; }
        for y in p0.1.max(0.0) as usize..(self.h.min(p1.1.ceil().max(0.0) as usize)) {
            let line = y * self.w;
            let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(p0.1);
            let xn = x + dxdy * dy;
            let d = dy * dir;
            let (x0, x1) = if x < xn { (x, xn) } else { (xn, x) };
            let (x0, x1) = (x0.clamp(0.0, self.w as f32 - 0.001), x1.clamp(0.0, self.w as f32 - 0.001));
            let x0f = x0.floor();
            let x0i = x0f as usize;
            let x1c = x1.ceil();
            if x1c as i32 <= x0i as i32 + 1 {
                let m = 0.5 * (x0 + x1) - x0f;
                self.a[line + x0i] += d - d * m;
                self.a[line + x0i + 1] += d * m;
            } else {
                let s = 1.0 / (x1 - x0);
                let x0r = x0 - x0f;
                let a0 = 0.5 * s * (1.0 - x0r) * (1.0 - x0r);
                let x1f = x1 - x1c + 1.0;
                let am = 0.5 * s * x1f * x1f;
                let x1i = x1c as usize;
                self.a[line + x0i] += d * a0;
                if x1i == x0i + 2 { self.a[line + x0i + 1] += d * (1.0 - a0 - am); }
                else {
                    let a1 = s * (1.5 - x0r);
                    self.a[line + x0i + 1] += d * (a1 - a0);
                    for xi in x0i + 2..x1i - 1 { self.a[line + xi] += d * s; }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    self.a[line + x1i - 1] += d * (1.0 - a2 - am);
                }
                self.a[line + x1i] += d * am;
            }
            x = xn;
        }
    }
    fn cover(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(self.w * self.h);
        for y in 0..self.h { let mut s = 0.0; for x in 0..self.w { s += self.a[y * self.w + x]; o.push((s.abs().min(1.0) * 255.0 + 0.5) as u8); } }
        o
    }
}

struct Outline { k: f32, dx: f32, dy: f32, p: (f32, f32), s: (f32, f32), l: Vec<((f32, f32), (f32, f32))> }
impl Outline {
    fn t(&self, x: f32, y: f32) -> (f32, f32) { (x * self.k + self.dx, self.dy - y * self.k) }
}
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) { self.p = self.t(x, y); self.s = self.p; }
    fn line_to(&mut self, x: f32, y: f32) { let q = self.t(x, y); self.l.push((self.p, q)); self.p = q; }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.p, self.t(x1, y1), self.t(x, y));
        for i in 1..=5 { let t = i as f32 / 5.0; let u = 1.0 - t; let q = (u * u * a.0 + 2.0 * u * t * b.0 + t * t * c.0, u * u * a.1 + 2.0 * u * t * b.1 + t * t * c.1); self.l.push((self.p, q)); self.p = q; }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.p, self.t(x1, y1), self.t(x2, y2), self.t(x, y));
        for i in 1..=7 { let t = i as f32 / 7.0; let u = 1.0 - t; let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d; let q = (f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)); self.l.push((self.p, q)); self.p = q; }
    }
    fn close(&mut self) { if self.p != self.s { self.l.push((self.p, self.s)); self.p = self.s; } }
}

/// Холст с премноженной прозрачностью - ровно то, что ждёт слоёное окно Windows.
pub struct Canvas { pub w: i32, pub h: i32, pub px: Vec<u32>, pub s: f32, /// Сдвиг начала координат вправо: слева от окна может стоять боковая панель
    pub ox: f32, clip: (i32, i32, i32, i32) }

#[inline]
fn mul(a: u32, b: u32) -> u32 { let t = a * b + 128; (t + (t >> 8)) >> 8 }

impl Canvas {
    pub fn new(w: i32, h: i32, scale: f32) -> Canvas { Canvas { w, h, px: vec![0; (w * h) as usize], s: scale, ox: 0.0, clip: (0, 0, w, h) } }
    pub fn clip(&mut self, r: Option<(f32, f32, f32, f32)>) {
        self.clip = match r { None => (0, 0, self.w, self.h), Some((x, y, w, h)) => { let p = |v: f32| (v * self.s).round() as i32; (p(x + self.ox).max(0), p(y).max(0), p(x + self.ox + w).min(self.w), p(y + h).min(self.h)) } };
    }
    #[inline]
    fn blend(&mut self, i: usize, c: Rgba, cov: u32) {
        let a = mul(c >> 24, cov);
        if a == 0 { return; }
        let d = self.px[i];
        let q = 255 - a;
        let f = |sh: u32| mul(c >> sh & 255, a) + mul(d >> sh & 255, q);
        self.px[i] = (a + mul(d >> 24, q)) << 24 | f(16) << 16 | f(8) << 8 | f(0);
    }
    /// Прямоугольник, прижатый к целым пикселям.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let x = x + self.ox;
        let p = |v: f32| (v * self.s).round() as i32;
        let (x0, y0) = (p(x), p(y));
        let (x1, y1) = (p(x + w).max(x0 + (w > 0.0) as i32), p(y + h).max(y0 + (h > 0.0) as i32));
        for yy in y0.max(self.clip.1)..y1.min(self.clip.3) { for xx in x0.max(self.clip.0)..x1.min(self.clip.2) { self.blend((yy * self.w + xx) as usize, c, 255); } }
    }
    /// Заливка с переходом цвета: слева направо или сверху вниз.
    pub fn grad(&mut self, x: f32, y: f32, w: f32, h: f32, a: Rgba, b: Rgba, vertical: bool) {
        let x = x + self.ox;
        let p = |v: f32| (v * self.s).round() as i32;
        let (x0, y0) = (p(x), p(y));
        let (x1, y1) = (p(x + w), p(y + h).max(y0 + 1));
        let mix = |t: f32| { let f = |sh: u32| { let (p, q) = ((a >> sh & 255) as f32, (b >> sh & 255) as f32); ((p + (q - p) * t) as u32) << sh }; f(24) | f(16) | f(8) | f(0) };
        for yy in y0.max(self.clip.1)..y1.min(self.clip.3) {
            for xx in x0.max(self.clip.0)..x1.min(self.clip.2) {
                let t = if vertical { (yy - y0) as f32 / (y1 - y0).max(1) as f32 } else { (xx - x0) as f32 / (x1 - x0).max(1) as f32 };
                self.blend((yy * self.w + xx) as usize, mix(t), 255);
            }
        }
    }
    /// Готовая непрозрачная картинка: `f` получает размер в настоящих точках экрана и отдаёт их цвета.
    pub fn paste<'a>(&mut self, x: f32, y: f32, w: f32, h: f32, f: impl FnOnce(usize, usize) -> &'a [u32]) {
        let p = |v: f32| (v * self.s).round() as i32;
        let (x0, y0) = (p(x + self.ox), p(y));
        let (pw, ph) = ((p(x + self.ox + w) - x0).max(1), (p(y + h) - y0).max(1));
        let px = f(pw as usize, ph as usize);
        for yy in y0.max(self.clip.1)..(y0 + ph).min(self.clip.3) { for xx in x0.max(self.clip.0)..(x0 + pw).min(self.clip.2) { if let Some(c) = px.get(((yy - y0) * pw + xx - x0) as usize) { self.px[(yy * self.w + xx) as usize] = *c; } } }
    }
    pub fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let t = 1.0f32.max(self.s.round()) / self.s;
        self.rect(x, y, w, t, c); self.rect(x, y + h - t, w, t, c); self.rect(x, y + t, t, h - 2.0 * t, c); self.rect(x + w - t, y + t, t, h - 2.0 * t, c);
    }
    /// Закрашенный многоугольник (логические координаты).
    pub fn poly(&mut self, pts: &[(f32, f32)], c: Rgba) { self.shape(&[pts], c); }
    pub fn shape(&mut self, rings: &[&[(f32, f32)]], c: Rgba) {
        let all = || rings.iter().flat_map(|r| r.iter());
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let d = self.ox;
        for p in all() { x0 = x0.min((p.0 + d) * self.s); y0 = y0.min(p.1 * self.s); x1 = x1.max((p.0 + d) * self.s); y1 = y1.max(p.1 * self.s); }
        if x0 > x1 { return; }
        let (ox, oy) = (x0.floor(), y0.floor());
        let mut a = Acc::new((x1 - ox).ceil() as usize + 2, (y1 - oy).ceil() as usize + 1);
        for r in rings { for i in 0..r.len() { let (p, q) = (r[i], r[(i + 1) % r.len()]); a.line(((p.0 + d) * self.s - ox, p.1 * self.s - oy), ((q.0 + d) * self.s - ox, q.1 * self.s - oy)); } }
        let cov = a.cover();
        self.stamp(ox as i32, oy as i32, a.w as i32, a.h as i32, &cov, c);
    }
    /// Отрезок толщиной t.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), t: f32, c: Rgba) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (nx, ny) = (-dy / l * t / 2.0, dx / l * t / 2.0);
        self.poly(&[(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)], c);
    }
    pub fn path(&mut self, p: &[(f32, f32)], t: f32, c: Rgba) { for w in p.windows(2) { self.line(w[0], w[1], t, c); } }
    pub fn circle(&mut self, x: f32, y: f32, r: f32, c: Rgba) { let v: Vec<_> = (0..28).map(|i| { let a = i as f32 / 28.0 * std::f32::consts::TAU; (x + r * a.cos(), y + r * a.sin()) }).collect(); self.poly(&v, c); }
    pub fn ring(&mut self, x: f32, y: f32, r: f32, t: f32, c: Rgba) {
        let g = |r: f32, d: f32| -> Vec<(f32, f32)> { (0..32).map(|i| { let a = d * i as f32 / 32.0 * std::f32::consts::TAU; (x + r * a.cos(), y + r * a.sin()) }).collect() };
        self.shape(&[&g(r + t / 2.0, 1.0), &g(r - t / 2.0, -1.0)], c);
    }
    fn stamp(&mut self, x: i32, y: i32, w: i32, h: i32, cov: &[u8], c: Rgba) {
        for r in 0..h {
            let yy = y + r;
            if yy < self.clip.1 || yy >= self.clip.3 { continue; }
            for q in (self.clip.0 - x).max(0)..(self.clip.2 - x).min(w) {
                let v = cov[(r * w + q) as usize];
                if v != 0 { self.blend((yy * self.w + x + q) as usize, c, v as u32); }
            }
        }
    }
    /// Текст от точки (x, базовая линия y). Возвращает ширину в логических единицах.
    pub fn text(&mut self, fs: &mut Fonts, f: Font, size: f32, x: f32, y: f32, c: Rgba, s: &str) -> f32 {
        let px = size * self.s;
        let q = (px * 8.0).round() as u16;
        let base = (y * self.s).round() as i32;
        let mut pen = (x + self.ox) * self.s;
        let start = pen;
        let mut prev: Option<(u8, GlyphId)> = None;
        for ch in s.chars() {
            let (i, g) = fs.pick(f, ch);
            if i == EXT {
                let adv = fs.system(g, px);
                let gl = &fs.cache[&(EXT, g.0, q, 0)];
                if gl.w > 0 { self.stamp(pen.round() as i32 + gl.x, base + gl.y, gl.w, gl.h, &gl.cov, c); }
                pen += adv; prev = None;
                continue;
            }
            let k = px / fs.faces[i as usize].units_per_em() as f32;
            if let Some((pi, pg)) = prev { if pi == i { pen += fs.kerning(i, pg, g) as f32 * k; } }
            // четыре положения буквы внутри пикселя, иначе расстояния между буквами «пляшут»
            let sub = ((pen - pen.floor()) * 4.0) as u8;
            let key = (i, g.0, q, sub);
            if !fs.cache.contains_key(&key) {
                let mut o = Outline { k, dx: 0.0, dy: 0.0, p: (0.0, 0.0), s: (0.0, 0.0), l: Vec::new() };
                let gl = match fs.faces[i as usize].outline_glyph(g, &mut o) {
                    Some(_) if !o.l.is_empty() => {
                        let dx = sub as f32 / 4.0 + 0.125;
                        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                        for (a, b) in &o.l { for p in [a, b] { x0 = x0.min(p.0 + dx); x1 = x1.max(p.0 + dx); y0 = y0.min(p.1); y1 = y1.max(p.1); } }
                        let (ox, oy) = (x0.floor(), y0.floor());
                        let mut a = Acc::new((x1 - ox).ceil() as usize + 2, (y1 - oy).ceil() as usize + 1);
                        for (p, r) in &o.l { a.line((p.0 + dx - ox, p.1 - oy), (r.0 + dx - ox, r.1 - oy)); }
                        // светлый текст на тёмном выглядит тоньше, чем есть: слегка уплотняем края
                        let cov = a.cover().iter().map(|v| ((*v as f32 / 255.0).powf(0.82) * 255.0) as u8).collect();
                        Glyph { x: ox as i32, y: oy as i32, w: a.w as i32, h: a.h as i32, cov, adv: 0.0 }
                    }
                    _ => Glyph { x: 0, y: 0, w: 0, h: 0, cov: Vec::new(), adv: 0.0 },
                };
                fs.cache.insert(key, gl);
            }
            let gl = &fs.cache[&key];
            if gl.w > 0 { self.stamp(pen.floor() as i32 + gl.x, base + gl.y, gl.w, gl.h, &gl.cov, c); }
            pen += fs.faces[i as usize].glyph_hor_advance(g).unwrap_or(0) as f32 * k;
            prev = Some((i, g));
        }
        (pen - start) / self.s
    }
    /// Картинка RGBA, вписанная в прямоугольник (усреднением, чтобы мелкие значки не рябили).
    pub fn image(&mut self, im: &Image, x: f32, y: f32, w: f32, h: f32) {
        let (x0, y0) = (((x + self.ox) * self.s).round() as i32, (y * self.s).round() as i32);
        let (dw, dh) = (((w * self.s).round() as i32).max(1), ((h * self.s).round() as i32).max(1));
        for yy in 0..dh {
            if y0 + yy < self.clip.1 || y0 + yy >= self.clip.3 { continue; }
            let (a0, a1) = (yy as f32 * im.h as f32 / dh as f32, (yy + 1) as f32 * im.h as f32 / dh as f32);
            for xx in 0..dw {
                if x0 + xx < self.clip.0 || x0 + xx >= self.clip.2 { continue; }
                let (b0, b1) = (xx as f32 * im.w as f32 / dw as f32, (xx + 1) as f32 * im.w as f32 / dw as f32);
                let mut t = [0.0f32; 4];
                let mut wsum = 0.0;
                for sy in a0 as usize..(a1.ceil() as usize).min(im.h) {
                    let wy = (a1.min(sy as f32 + 1.0) - a0.max(sy as f32)).max(0.0);
                    for sx in b0 as usize..(b1.ceil() as usize).min(im.w) {
                        let k = wy * (b1.min(sx as f32 + 1.0) - b0.max(sx as f32)).max(0.0);
                        let p = &im.px[(sy * im.w + sx) * 4..][..4];
                        let al = p[3] as f32 / 255.0 * k;
                        t[0] += p[0] as f32 * al; t[1] += p[1] as f32 * al; t[2] += p[2] as f32 * al; t[3] += al; wsum += k;
                    }
                }
                if t[3] <= 0.0 { continue; }
                let a = (t[3] / wsum * 255.0 + 0.5) as u32;
                let c = |i: usize| (t[i] / t[3] + 0.5).min(255.0) as u32;
                self.blend(((y0 + yy) * self.w + x0 + xx) as usize, a << 24 | c(0) << 16 | c(1) << 8 | c(2), 255);
            }
        }
    }
}

pub struct Image { pub w: usize, pub h: usize, pub px: Vec<u8> }
