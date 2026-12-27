// Проверка приёмника без Cloudflare: node server/test.mjs. Базу D1 заменяет встроенный в Node SQLite с теми же методами.
// node server/test.mjs serve 8098 - тот же приёмник на своём компьютере, чтобы проверить программу целиком.
import { DatabaseSync } from 'node:sqlite';
import { createServer } from 'node:http';
import assert from 'node:assert/strict';
import worker, { SCHEMA, read, sweep, too_fast } from './worker.js';

export function d1() {
  const db = new DatabaseSync(':memory:');
  db.exec(SCHEMA);
  // у D1 ?1 и ?2 нумерованные, у SQLite в Node - тоже, но передавать их надо по имени
  const make = (sql, args = []) => {
    const run = kind => { const s = db.prepare(sql); return s[kind](...args); };
    return { bind: (...a) => make(sql, a), first: async () => run('get') ?? null, all: async () => ({ results: run('all') }), run: async () => run('run') };
  };
  return { prepare: sql => make(sql), batch: async l => { db.exec('BEGIN'); try { for (const s of l) await s.run(); db.exec('COMMIT'); } catch (e) { db.exec('ROLLBACK'); throw e; } }, raw: db };
}

const KEY = 'проверочный-ключ-для-тестов-123';
if (process.argv[2] === 'serve') {
  const env = { DB: d1(), KEY: 'k'.repeat(32) };
  createServer(async (q, a) => {
    const b = []; for await (const x of q) b.push(x);
    const r = await worker.fetch(new Request('http://x' + q.url, { method: q.method, headers: { ...q.headers, 'cf-connecting-ip': process.argv[4] || '127.0.0.1' }, body: b.length ? Buffer.concat(b) : undefined }), env);
    console.log(q.method, q.url, b.reduce((n, x) => n + x.length, 0), '->', r.status);
    a.writeHead(r.status, Object.fromEntries(r.headers)); a.end(Buffer.from(await r.arrayBuffer()));
  }).listen(+process.argv[3] || 8098, '127.0.0.1');
} else {
  const env = { DB: d1(), KEY };
  const now = Math.floor(Date.now() / 1000);
  let at = 0;
  // каждый запрос - с нового адреса, если не сказано иное; длину тела, как и Windows, шлём всегда
  const call = async (method, path, body, head = {}) => { const b = body === undefined ? undefined : typeof body === 'string' ? body : JSON.stringify(body); const r = await worker.fetch(new Request('https://x' + path, { method, headers: { 'cf-connecting-ip': '10.0.' + (at >> 8) + '.' + (at++ & 255), ...(b === undefined ? {} : { 'content-length': String(Buffer.byteLength(b)) }), ...head }, body: b }), env); const t = await r.text(); let j; try { j = JSON.parse(t); } catch { j = t; } return [r.status, j]; };
  const check = (o = {}) => ({ t: now - 60, w: 11, k: 22, n: [[33, null, 0], [2, null, 0]], p: [10, 9, 11, 2, 0], total: 81, good: 1, x: 'abc', ...o });
  const A = 'a'.repeat(16), B = 'b'.repeat(16);
  const send = (id, ...list) => call('POST', '/v1/add', { id, v: '1.2.0', list });
  const from = (ip, id, ...list) => call('POST', '/v1/add', { id, v: '1.2.0', list }, { 'cf-connecting-ip': ip });

  // проверка доходит, и другой человек видит по ней цену, но не видит, кто её прислал
  assert.deepEqual(await send(A, check()), [200, { ok: 1 }]);
  assert.deepEqual(await send(B, check({ p: [12, 11, 14, 1, 0], t: now - 30 })), [200, { ok: 1 }]);
  let [s, j] = await call('GET', '/v1/price?w=11&k=22');
  assert.equal(s, 200); assert.deepEqual(j.r.map(x => [x[1], x[3][0]]), [[0, 12], [1, 10]]); assert.ok(!JSON.stringify(j).includes(A));
  assert.deepEqual((await call('GET', '/v1/price?w=11&k=23'))[1].r, []);
  // слишком широкий поиск цену никому не показывает, но в обучение идёт
  await send(A, check({ k: 77, good: 0 }));
  assert.deepEqual((await call('GET', '/v1/price?w=11&k=77'))[1].r, []);
  // мусор: по одному испорченному полю
  for (const o of [{ w: -1 }, { w: 1.5 }, { k: 2 ** 32 }, { n: 'x' }, { n: [[1, 2]] }, { n: Array(41).fill([1, null, 0]) }, { p: [0, 0, 0, 0, 0] }, { p: [10, 11, 12, 2, 0] }, { p: [10, 9, 8, 2, 0] }, { p: [10, 9, 11, 3, 0] }, { p: [1e6, 1, 1e6, 2, 0] },
    { t: now + 9999 }, { t: now - 20 * 86400 }, { x: 'a b' }, { x: '<script>' }, { x: 'a'.repeat(40001) }, { total: -5 }, { p: null }, { n: [[null, 'x', 0]] }]) assert.equal(read(check(o), now), null, JSON.stringify(o).slice(0, 60));
  // сто повторов от одного человека и десять выдуманных номеров с одного адреса - всё равно один голос
  for (let i = 0; i < 40; i++) await from('9.9.9.9', i % 2 ? A : 'e'.repeat(15) + (i % 10), check({ k: 500, p: [900, 800, 1000, 2, 0] }));
  await from('8.8.8.8', B, check({ k: 500 }));
  [s, j] = await call('GET', '/v1/price?w=11&k=500'); assert.equal(j.r.length, 2); assert.deepEqual(j.r.map(x => x[3][0]).sort((a, b) => a - b), [10, 900]);
  // и назавтра, и послезавтра один адрес - тот же один голос
  { const real = Date.now; for (const d of [1, 2]) { Date.now = () => real() + d * 86400_000; await from('9.9.9.9', ['c', 'f'][d - 1].repeat(16), check({ k: 501, t: now + d * 86400 })); } const r = (await call('GET', '/v1/price?w=11&k=501'))[1].r; Date.now = real; assert.ok(r.length <= 2, 'голосов ' + r.length); env.DB.raw.exec('DELETE FROM asks WHERE k = 501'); }
  // старый ответ не затирает свежий
  await from('8.8.8.8', B, check({ k: 500, t: now - 5000, p: [1, 1, 1, 0, 0] })); assert.ok((await call('GET', '/v1/price?w=11&k=500'))[1].r.some(x => x[3][0] === 10));
  await call('POST', '/v1/forget', { id: B }); await call('POST', '/v1/forget', { id: A }); env.DB.raw.exec('DELETE FROM asks; DELETE FROM raw; DELETE FROM gone');
  await send(A, check()); await send(B, check({ p: [12, 11, 14, 1, 0], t: now - 30 })); await send(A, check({ k: 77, good: 0 }));
  assert.equal((await send('A'.repeat(16), check()))[0], 400);
  for (const o of [{ id: 1234567890123456 }, { v: 1.2 }, { v: '1.2.' + '3'.repeat(5000) }]) assert.equal((await call('POST', '/v1/add', { id: A, v: '1.2.0', list: [check()], ...o }))[0], 400);
  assert.equal((await send(A))[0], 400); assert.equal((await send(A, ...Array(26).fill(check())))[0], 400);
  for (const b of ['', 'не json', '[]', 'null', '{"id":1}', 'x'.repeat(60001)]) assert.equal((await call('POST', '/v1/add', b))[0], 400, b.slice(0, 20));
  // из смеси годного и испорченного берём годное
  assert.deepEqual(await send(A, check({ k: 5 }), check({ p: [] })), [200, { ok: 1 }]);
  // выгрузка - только с ключом, и продолжается с места остановки
  assert.equal((await call('GET', '/v1/pull'))[0], 403); assert.equal((await call('GET', '/v1/pull', undefined, { authorization: 'Bearer x' }))[0], 403);
  const pull = async a => { const r = await worker.fetch(new Request('https://x/v1/pull?after=' + a, { headers: { authorization: 'Bearer ' + 'k'.repeat(32) } }), { ...env, KEY: 'k'.repeat(32) }); return (await r.text()).split('\n').filter(Boolean).map(l => JSON.parse(l)); };
  let l = await pull(0); assert.equal(l.length, 4);
  // в выгрузке нет самого номера, по которому можно было бы стереть или подделать чужое
  assert.ok(!JSON.stringify(l).includes(A) && !JSON.stringify(l).includes(B)); assert.equal((await pull(l[1].id)).length, 2); assert.equal(JSON.parse(l[0].body).x, 'abc');
  // «забыть меня» убирает своё и не трогает чужое
  assert.equal((await call('POST', '/v1/forget', { id: A }))[0], 200);
  assert.deepEqual((await call('GET', '/v1/price?w=11&k=22'))[1].r.map(x => x[3][0]), [12]); assert.equal((await pull(0)).length, 1);
  { const r = await worker.fetch(new Request('https://x/v1/pull?gone=1', { headers: { authorization: 'Bearer ' + 'k'.repeat(32) } }), { ...env, KEY: 'k'.repeat(32) }); assert.match(await r.text(), /^[0-9a-f]{16}$/); }
  // стёртый номер не оживает: запоздалая посылка от него не принимается, новый номер - пожалуйста
  assert.equal((await send(A, check({ k: 40 })))[0], 403); assert.equal((await send('c'.repeat(16), check({ k: 40 })))[0], 200);
  // просьбами забыть выдуманные номера базу не заполнить
  { let n = 0; while ((await call('POST', '/v1/forget', { id: (n + 0x1000).toString(16).padStart(16, '0') }, { 'cf-connecting-ip': '3.3.3.' + (n % 7) }))[0] === 200 && n < 5000) n++; assert.ok(n > 400 && n < 5000, 'забыли ' + n); env.DB.raw.exec("DELETE FROM seen; DELETE FROM gone WHERE t > 0"); }
  // номер после удаления не повторяется: выгрузка ничего не пропустит
  { const m = env.DB.raw.prepare('SELECT max(id) m FROM raw').get().m; env.DB.raw.exec('DELETE FROM raw'); await send(B, check({ k: 41 })); assert.ok(env.DB.raw.prepare('SELECT max(id) m FROM raw').get().m > m); }
  // адрес нигде не лежит открыто
  assert.ok(!JSON.stringify(env.DB.raw.prepare('SELECT * FROM seen').all()).includes('1.2.3.4'));
  // лимит на адрес: после него ни одной записи; на всех вместе - тоже
  const big = check({ k: 9, x: 'a'.repeat(40000) });
  let n = 0; while ((await from('7.7.7.7', B, big))[0] === 200) n++;
  assert.ok(n > 50 && n < 65, 'с одного адреса принято ' + n);
  const before = env.DB.raw.prepare('SELECT sum(n) s FROM seen').get().s; await from('7.7.7.7', B, big); assert.equal(env.DB.raw.prepare('SELECT sum(n) s FROM seen').get().s, before);
  env.DB.raw.exec("UPDATE seen SET n = 49999000 WHERE ip = '*'"); assert.equal((await from('6.6.6.6', A, big))[0], 429); env.DB.raw.exec("UPDATE seen SET n = 0 WHERE ip = '*'");
  // частые запросы с одного адреса до базы не доходят
  let fast = 0; for (let i = 0; i < 200; i++) fast += (await call('GET', '/v1/price?w=1&k=1', undefined, { 'cf-connecting-ip': '5.5.5.5' }))[0] === 429; assert.ok(fast >= 100 && fast < 112, 'отбито ' + fast);
  assert.ok(!too_fast('4.4.4.4', now));
  // уборка: старое уходит, свежее остаётся
  env.DB.raw.exec(`UPDATE asks SET t = ${now - 4 * 86400} WHERE k = 9`); await sweep(env, now);
  assert.equal(env.DB.raw.prepare('SELECT count(*) c FROM asks WHERE k = 9').get().c, 0); assert.equal((await call('GET', '/v1/price?w=11&k=22'))[1].r.length, 1);
  assert.equal((await call('GET', '/nope'))[0], 404); assert.equal((await call('GET', '/v1/price'))[0], 400); assert.equal((await call('GET', '/'))[0], 200);
  // база недоступна - вежливое «позже», а не падение
  const broken = await worker.fetch(new Request('https://x/v1/price?w=1&k=1'), { DB: { prepare() { throw new Error('нет базы'); } } }); assert.equal(broken.status, 503);
  console.log('приёмник: все проверки прошли');
}
