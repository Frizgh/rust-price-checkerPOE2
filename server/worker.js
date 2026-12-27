// Общая база PriceCheck: принимает проверки тех, кто согласился делиться, и отвечает, за сколько такое уже нашли другие.
// Cloudflare Worker + D1, бесплатного плана хватает на десятки тысяч проверок в день. Имён, аккаунтов и адресов здесь нет:
// «кто» - отпечаток случайного номера установки, сам номер знает только программа. Интернет-адрес превращается в отпечаток с солью, которая живёт
// четверо суток, чуть дольше самих цен: по нему считаем лимиты и отличаем разных людей, а восстановить из него адрес после удаления соли уже нельзя.

export const SCHEMA = `
CREATE TABLE IF NOT EXISTS asks (w INTEGER NOT NULL, k INTEGER NOT NULL, who TEXT NOT NULL, src TEXT NOT NULL, t INTEGER NOT NULL, nums TEXT NOT NULL, price TEXT NOT NULL, total INTEGER NOT NULL, PRIMARY KEY (w, k, who)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS asks_who ON asks (who);
CREATE TABLE IF NOT EXISTS raw (id INTEGER PRIMARY KEY AUTOINCREMENT, t INTEGER NOT NULL, who TEXT NOT NULL, src TEXT NOT NULL, ver TEXT NOT NULL, body TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS raw_who ON raw (who);
CREATE TABLE IF NOT EXISTS seen (day INTEGER NOT NULL, ip TEXT NOT NULL, n INTEGER NOT NULL, PRIMARY KEY (day, ip)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS gone (who TEXT PRIMARY KEY, t INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS salt (day INTEGER PRIMARY KEY, v TEXT NOT NULL);
`;

const DAY = 86400;
const SALT = 4;             // суток живёт соль: меньше срока цены нельзя, иначе один адрес сошёл бы за нескольких людей
const MOST = 60_000;      // тело запроса, байт
const LIST = 25;          // проверок в одном запросе
const PER_DAY = 2_500_000;   // байт с одного адреса в сутки: это сотни проверок
const ALL_DAY = 50_000_000;  // байт в сутки от всех: за неделю хранения база не выйдет за свои 500 МБ
const PER_MIN = 90;          // запросов с одного адреса в минуту
const FRESH = 3 * DAY;       // дольше цена ни о чём не говорит
const KEEP_RAW = 7 * DAY;    // выгрузка для обучения идёт раз в сутки

const answer = (o, status = 200, more = {}) => new Response(typeof o === 'string' ? o : JSON.stringify(o), { status, headers: { 'content-type': typeof o === 'string' ? 'text/plain; charset=utf-8' : 'application/json', 'cache-control': 'no-store', ...more } });
const u32 = v => Number.isInteger(v) && v >= 0 && v <= 0xFFFFFFFF;
const num = v => typeof v === 'number' && Number.isFinite(v) && Math.abs(v) <= 1e7;
const edge = v => v === null || num(v);
const hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, '0')).join('');

/// Одна проверка: вопрос к трейду в числах, найденная цена и сжатые подробности для обучения. null - не наша или испорченная.
export function read(c, now) {
  if (!c || typeof c !== 'object' || !u32(c.w) || !u32(c.k) || !Array.isArray(c.n) || c.n.length > 40) return null;
  if (!c.n.every(n => Array.isArray(n) && n.length === 3 && edge(n[0]) && edge(n[1]) && (n[2] === 0 || n[2] === 1))) return null;
  const p = c.p;
  if (!Array.isArray(p) || p.length !== 5 || !p.every(num)) return null;
  const [div, lo, hi, conf, stale] = p;
  if (!(div > 0 && div <= 1e5 && lo > 0 && lo <= div && hi >= div && hi <= 1e6 && [0, 1, 2].includes(conf) && [0, 1].includes(stale))) return null;
  if (!u32(c.total) || !u32(c.t) || typeof c.x !== 'string' || c.x.length > 40_000 || !/^[A-Za-z0-9_-]*$/.test(c.x)) return null;
  if (c.t > now + 600 || c.t < now - 14 * DAY) return null;
  return { t: Math.min(c.t, now), w: c.w, k: c.k, nums: JSON.stringify(c.n), price: JSON.stringify(p), total: c.total, good: c.good === 1, x: c.x };
}

const mark = async s => hex(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(s))).slice(0, 16);
const is_id = v => typeof v === 'string' && /^[0-9a-f]{16}$/.test(v);

/// Быстрый заслон в памяти: слишком частые запросы с одного адреса до базы не доходят.
const lately = new Map();
export function too_fast(ip, now) {
  const m = Math.floor(now / 60);
  if (lately.size > 5000) lately.clear();
  const x = lately.get(ip);
  if (!x || x[0] !== m) { lately.set(ip, [m, 1]); return false; }
  return ++x[1] > PER_MIN;
}

async function who_is(req, env, now) {
  const day = Math.floor(now / DAY), age = Math.floor(day / SALT);
  let s = await env.DB.prepare('SELECT v FROM salt WHERE day = ?').bind(age).first();
  if (!s) {
    await env.DB.prepare('INSERT OR IGNORE INTO salt (day, v) VALUES (?, ?)').bind(age, hex(crypto.getRandomValues(new Uint8Array(16)))).run();
    s = await env.DB.prepare('SELECT v FROM salt WHERE day = ?').bind(age).first();
  }
  const ip = req.headers.get('cf-connecting-ip') || '';
  return { day, ip: await mark(s.v + ip) };
}

async function body(req) {
  // без длины или с большой длиной тело даже не читаем
  const n = +(req.headers.get('content-length') || 0);
  if (!(n > 0 && n <= MOST)) return null;
  const t = await req.text();
  try { return JSON.parse(t); } catch { return null; }
}

/// Дневной бюджет адреса и всей базы. Сначала только смотрим: перебравший лимит ничего больше не пишет.
async function fits(env, day, ip, size) {
  const used = (await env.DB.prepare('SELECT ip, n FROM seen WHERE day = ? AND ip IN (?, ?)').bind(day, ip, '*').all()).results;
  const of = k => used.find(u => u.ip === k)?.n || 0;
  return of(ip) + size <= PER_DAY && of('*') + size <= ALL_DAY;
}
const spend = (env, day, ip, size) => [ip, '*'].map(k => env.DB.prepare('INSERT INTO seen (day, ip, n) VALUES (?1, ?2, ?3) ON CONFLICT (day, ip) DO UPDATE SET n = n + ?3').bind(day, k, size));

async function add(req, env, now) {
  const b = await body(req);
  if (!b || !is_id(b.id) || typeof b.v !== 'string' || !/^\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(b.v) || !Array.isArray(b.list) || !b.list.length || b.list.length > LIST) return answer({ error: 'bad' }, 400);
  const good = b.list.map(c => read(c, now)).filter(Boolean);
  if (!good.length) return answer({ error: 'bad' }, 400);
  const { day, ip } = await who_is(req, env, now);
  const size = good.reduce((n, c) => n + 700 + 2 * c.nums.length + c.x.length, 0);
  if (!await fits(env, day, ip, size)) return answer({ error: 'enough' }, 429, { 'retry-after': '3600' });
  const who = await mark('who' + b.id);
  // стёртый номер не оживает: запоздалая посылка после «забудьте меня» сюда не попадёт. То же условие стоит и в самой записи:
  // просьба забыть могла прийти между проверкой и ею
  if (await env.DB.prepare('SELECT 1 x FROM gone WHERE who = ?').bind(who).first()) return answer({ error: 'gone' }, 403);
  const q = spend(env, day, ip, size);
  for (const c of good) {
    // цена по слишком широкому или неполному поиску другим не годится, но для обучения пригодится
    // один человек - один ответ на вопрос, последний: сотней повторов чужие ответы не вытеснить
    if (c.good) q.push(env.DB.prepare('INSERT INTO asks (w, k, who, src, t, nums, price, total) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8 WHERE NOT EXISTS (SELECT 1 FROM gone WHERE who = ?3) ON CONFLICT (w, k, who) DO UPDATE SET src = ?4, t = ?5, nums = ?6, price = ?7, total = ?8 WHERE ?5 >= t').bind(c.w, c.k, who, ip, c.t, c.nums, c.price, c.total));
    if (c.x) q.push(env.DB.prepare('INSERT INTO raw (t, who, src, ver, body) SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS (SELECT 1 FROM gone WHERE who = ?2)').bind(c.t, who, ip, b.v, JSON.stringify({ n: c.nums, p: c.price, total: c.total, good: c.good ? 1 : 0, x: c.x })));
  }
  await env.DB.batch(q);
  return answer({ ok: good.length });
}

/// За сколько такое уже нашли: ответы на тот же набор модов. Близки ли числа, решает программа.
/// Ответы с одного адреса - от одного человека, сколько бы номеров он себе ни завёл: оставляем самый свежий.
async function price(url, env, now) {
  const w = +url.searchParams.get('w'), k = +url.searchParams.get('k');
  if (!url.searchParams.get('w') || !url.searchParams.get('k') || !u32(w) || !u32(k)) return answer({ error: 'bad' }, 400);
  const r = await env.DB.prepare('SELECT max(t) t, src, nums, price, total FROM asks WHERE w = ? AND k = ? AND t > ? GROUP BY src ORDER BY t DESC LIMIT 24').bind(w, k, now - FRESH).all();
  // отпечатки наружу не отдаём, только «первый, второй, третий» внутри одного ответа
  return answer({ now, r: r.results.map((x, i) => [x.t, i, JSON.parse(x.nums), JSON.parse(x.price), x.total]) });
}

async function forget(req, env, now) {
  const b = await body(req);
  if (!b || !is_id(b.id)) return answer({ error: 'bad' }, 400);
  const { day, ip } = await who_is(req, env, now);
  // выдуманными номерами базу не заполнить: просьба забыть тоже идёт в счёт дневного бюджета
  if (!await fits(env, day, ip, 5000)) return answer({ error: 'enough' }, 429, { 'retry-after': '3600' });
  const who = await mark('who' + b.id);
  // отпечаток запоминаем, чтобы убрать эти проверки и из уже сделанной выгрузки
  await env.DB.batch([env.DB.prepare('DELETE FROM asks WHERE who = ?').bind(who), env.DB.prepare('DELETE FROM raw WHERE who = ?').bind(who), env.DB.prepare('INSERT OR REPLACE INTO gone (who, t) VALUES (?, ?)').bind(who, now), ...spend(env, day, ip, 5000)]);
  return answer({ ok: 1 });
}

async function same(a, b) {
  const h = async s => new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(s)));
  const [x, y] = await Promise.all([h(a), h(b)]);
  let d = 0;
  for (let i = 0; i < x.length; i++) d |= x[i] ^ y[i];
  return d === 0;
}
/// Выгрузка для ежедневного обучения: только владельцу ключа.
async function pull(req, url, env) {
  if (!env.KEY || env.KEY.length < 24 || !await same(req.headers.get('authorization') || '', 'Bearer ' + env.KEY)) return answer({ error: 'no' }, 403);
  if (url.searchParams.has('gone')) return answer((await env.DB.prepare('SELECT who FROM gone').all()).results.map(x => x.who).join('\n'));
  const after = +(url.searchParams.get('after') || 0);
  const r = await env.DB.prepare('SELECT id, t, who, src, ver, body FROM raw WHERE id > ? ORDER BY id LIMIT 200').bind(Number.isInteger(after) ? after : 0).all();
  return answer(r.results.map(x => JSON.stringify(x)).join('\n'));
}

export async function sweep(env, now) {
  const day = Math.floor(now / DAY);
  await env.DB.batch([
    env.DB.prepare('DELETE FROM asks WHERE t < ?').bind(now - FRESH), env.DB.prepare('DELETE FROM raw WHERE t < ?').bind(now - KEEP_RAW),
    env.DB.prepare('DELETE FROM seen WHERE day < ?').bind(day), env.DB.prepare('DELETE FROM salt WHERE day < ?').bind(Math.floor(day / SALT)),
    env.DB.prepare('DELETE FROM gone WHERE t < ?').bind(now - 60 * DAY),
  ]);
}

export default {
  async fetch(req, env) {
    const url = new URL(req.url), now = Math.floor(Date.now() / 1000), at = req.method + ' ' + url.pathname;
    try {
      if (url.pathname !== '/v1/pull' && too_fast(req.headers.get('cf-connecting-ip') || '', now)) return answer({ error: 'slower' }, 429, { 'retry-after': '60' });
      if (at === 'POST /v1/add') return await add(req, env, now);
      if (at === 'GET /v1/price') return await price(url, env, now);
      if (at === 'POST /v1/forget') return await forget(req, env, now);
      if (at === 'GET /v1/pull') return await pull(req, url, env);
      if (at === 'GET /') return answer('Общая база PriceCheck. Что здесь хранится: https://github.com/Frizgh/rust-price-checkerPOE2#общая-база');
      return answer({ error: 'no such page' }, 404);
    } catch (e) {
      console.log(e && e.message);
      return answer({ error: 'later' }, 503, { 'retry-after': '600' });
    }
  },
  async scheduled(_, env) { await sweep(env, Math.floor(Date.now() / 1000)); },
};
