#!/usr/bin/env python3
"""Снимок рынка для обучения оценки.

  snapshot.py collect ПАПКА [лига]   собирает свежие лоты официального трейда, пока не остановить (Ctrl+C);
                                     заодно смотрит, какие из старых лотов уже купили (файл again.txt)
  snapshot.py asks ПАПКА вопросы.jsonl   ищет так, как игрок: главные моды вещи и самые дешёвые лоты с такими же (папка floor);
                                     вопросы готовит `dev asks`
  snapshot.py text ПАПКА выход.txt   превращает лоты в текст предметов, как из игры, для `dev train`

Сбор медленный нарочно: один запрос в 52 секунды. Трейд, кроме объявленных лимитов, банит на 10 минут
примерно после 15 просмотров лотов за 10 минут. Имена продавцов не сохраняются, только короткий хеш,
чтобы не считать одного продавца много раз.
"""
import base64, calendar, collections, glob, gzip, hashlib, json, os, random, re, sys, time, urllib.error, urllib.parse, urllib.request, zlib

API = 'https://www.pathofexile.com/api/trade2'
NINJA = 'https://poe.ninja/poe2/api/economy/exchange/current/overview?type=Currency&league='
UA = {'User-Agent': 'PoE2PriceCheck-snapshot/1.0', 'Content-Type': 'application/json', 'Accept': 'application/json'}
# чем раньше в списке, тем больше лотов собираем
CATS = ['accessory.amulet', 'accessory.ring', 'accessory.belt', 'jewel', 'map.tablet', 'armour.quiver',
        'armour.gloves', 'armour.boots', 'armour.chest', 'armour.helmet', 'weapon.bow', 'weapon.wand', 'weapon.staff', 'weapon.crossbow', 'weapon.spear', 'weapon.warstaff',
        'armour.focus', 'armour.shield', 'weapon.sceptre', 'weapon.twomace', 'weapon.onemace', 'weapon.talisman', 'armour.buckler', 'weapon.dagger', 'weapon.twosword', 'weapon.onesword']
CLASS = {'weapon.bow': 'Bows', 'weapon.crossbow': 'Crossbows', 'weapon.spear': 'Spears', 'weapon.onemace': 'One Hand Maces', 'weapon.twomace': 'Two Hand Maces',
         'weapon.warstaff': 'Quarterstaves', 'weapon.talisman': 'Talismans', 'weapon.wand': 'Wands', 'weapon.staff': 'Staves', 'weapon.sceptre': 'Sceptres',
         'weapon.twosword': 'Two Hand Swords', 'weapon.onesword': 'One Hand Swords', 'weapon.dagger': 'Daggers', 'weapon.oneaxe': 'One Hand Axes', 'weapon.twoaxe': 'Two Hand Axes',
         'weapon.claw': 'Claws', 'weapon.flail': 'Flails', 'weapon.trap': 'Traps', 'armour.chest': 'Body Armours', 'armour.helmet': 'Helmets', 'armour.gloves': 'Gloves', 'armour.boots': 'Boots',
         'armour.focus': 'Foci', 'armour.buckler': 'Bucklers', 'armour.quiver': 'Quivers', 'armour.shield': 'Tower Shields', 'accessory.amulet': 'Amulets', 'accessory.ring': 'Rings',
         'accessory.belt': 'Belts', 'jewel': 'Jewels', 'map.tablet': 'Tablet'}
KEEP = ('name', 'typeLine', 'baseType', 'rarity', 'ilvl', 'identified', 'corrupted', 'sanctified', 'fractured', 'desecrated', 'mirrored', 'duplicated', 'properties', 'requirements', 'sockets', 'grantedSkills')
MODS = ('explicitMods', 'implicitMods', 'fracturedMods', 'desecratedMods', 'craftedMods', 'runeMods', 'enchantMods')
GAP = 52.0
last = [0.0, 0.0]


def call(url, body=None):
    # банят за просмотры лотов, поэтому долгая пауза только между ними; поиску хватает десяти секунд
    while True:
        time.sleep(max(0.0, last[1] + 10 - time.time(), last[0] + GAP - time.time() if body is None else 0))
        last[1] = time.time()
        if body is None: last[0] = time.time()
        r = urllib.request.Request(url, data=json.dumps(body).encode() if body is not None else None, headers=UA)
        try:
            with urllib.request.urlopen(r, timeout=25) as x: return json.loads(x.read())
        except urllib.error.HTTPError as e:
            t = int(e.headers.get('Retry-After') or 60)
            print('код', e.code, 'ждём', t + 20, flush=True)
            time.sleep(t + 20)
            if e.code not in (429, 502, 503, 504): return None
        except OSError as e:
            print('сеть', e, flush=True)
            time.sleep(30)


def rates(league):
    r = urllib.request.Request(NINJA + urllib.parse.quote(league), headers=UA)
    return json.loads(urllib.request.urlopen(r, timeout=25).read())['core']['rates']


def collect(d, league):
    os.makedirs(os.path.join(d, 'craft'), exist_ok=True)
    path = lambda c: os.path.join(d, c + '.jsonl')
    seen, size, bases = set(), collections.Counter(), collections.defaultdict(collections.Counter)
    for c in CATS:
        if os.path.exists(path(c)):
            for l in open(path(c), encoding='utf-8'):
                x = json.loads(l)
                seen.add(x['id']); size[c] += 1; bases[c][x['item'].get('baseType') or ''] += 1
        p = os.path.join(d, 'craft', c + '.jsonl')
        if os.path.exists(p):
            for l in open(p, encoding='utf-8'): seen.add(json.loads(l)['id'])
    top = rates(league)['exalted'] * 400
    json.dump({'league': league, 'time': int(time.time())}, open(os.path.join(d, 'about.json'), 'w'))
    lg = urllib.parse.quote(league)
    done = os.path.join(d, 'again.txt')
    asked = set(l.split('\t')[0] for l in open(done, encoding='utf-8')) if os.path.exists(done) else set()
    while True:
        again(d, done, asked)
        need = lambda c: size[c] / (4 if CATS.index(c) < 6 else 2 if CATS.index(c) < 16 else 0.8) + CATS.index(c) * 0.01
        c = min(CATS, key=need)
        # каждый четвёртый заход - заготовки под крафт: фрактурный мод и свободные места; цена у них своя, поэтому и папка отдельная
        craft = random.random() < 0.25
        if craft: c = random.choice([x for x in CATS if x not in ('jewel', 'map.tablet')])
        out = os.path.join(d, 'craft', c + '.jsonl') if craft else path(c)
        # Свежая выдача трейда обновляется рывками раз в несколько часов, на одинаковый вопрос приходят одни и те же лоты. Поэтому каждый раз
        # берём случайную базу и уровень вещи: на цену при тех же модах такой отбор не влияет, а лоты каждый раз новые.
        flt = {'type_filters': {'filters': {'category': {'option': c}, 'rarity': {'option': 'nonunique' if c in ('jewel', 'map.tablet') else 'rare'}}},
               'trade_filters': {'filters': {'price': {'min': 1, 'max': round(top) + random.randint(0, 9999)}, 'indexed': {'option': '1day'}, 'collapse': {'option': 'true'}}},
               'misc_filters': {'filters': {'identified': {'option': 'true'}}}}
        want = []
        if craft:
            flt['misc_filters']['filters'].update({'fractured_item': {'option': 'true'}, 'corrupted': {'option': 'false'}, 'mirrored': {'option': 'false'}})
            del flt['trade_filters']['filters']['indexed']
            want = [{'id': 'pseudo.pseudo_number_of_empty_affix_mods', 'value': {'min': 2}}]
        kind = {}
        if not craft and bases[c]:
            b = [x for x in bases[c] if x]
            kind = {'type': random.choices(b, [bases[c][x] ** 0.5 for x in b])[0]}
            lo, hi = random.choice([(1, 74), (75, 78), (79, 80), (81, 81), (82, 100)]) if c not in ('map.tablet', 'jewel') else random.choice([(1, 70), (71, 78), (79, 100)])
            flt['type_filters']['filters']['ilvl'] = {'min': lo, 'max': hi}
        r = call(f'{API}/search/poe2/{lg}', {'query': {**kind, 'status': {'option': 'securable'}, 'stats': [{'type': 'and', 'filters': want}], 'filters': flt}, 'sort': {'indexed': 'desc'}})
        if not r:
            if not craft: size[c] += 10
            continue
        ids = [x for x in r['result'] if x not in seen]
        random.shuffle(ids)
        got = 0
        for i in range(0, min(len(ids), 50 if craft else 100), 10):
            f = call(f"{API}/fetch/{','.join(ids[i:i + 10])}?query={r['id']}&realm=poe2")
            if not f: break
            with open(out, 'a', encoding='utf-8') as o:
                for x in f['result']:
                    if not x or not (x.get('listing') or {}).get('price') or x['id'] in seen: continue
                    seen.add(x['id']); got += 1
                    o.write(json.dumps(slim(x, c), ensure_ascii=False) + '\n')
        if not craft: size[c] += max(got, 1)
        print(time.strftime('%H:%M:%S'), 'заготовки ' * craft + c, got, 'всего', len(seen), flush=True)


def slim(x, c):
    acc = hashlib.sha256((x['listing'].get('account') or {}).get('name', '').encode()).hexdigest()[:10]
    return {'id': x['id'], 'cat': c, 'price': x['listing']['price'], 'indexed': x['listing'].get('indexed'), 'acc': acc, 'item': {k: x['item'][k] for k in KEEP + MODS if k in x['item']}}


def lines(path):
    """Строки файла, сжатого или нет. Оборванный на середине хвост пропускаем."""
    try:
        with (gzip.open(path, 'rt', encoding='utf-8') if path.endswith('.gz') else open(path, encoding='utf-8')) as f:
            for l in f:
                try: yield json.loads(l)
                except ValueError: pass
    except (EOFError, OSError, zlib.error) as e: print('файл оборван', os.path.basename(path), e)


def asks(d, src, league):
    """Ищем как игрок. Свежие лоты стоят кто во что горазд, а самые дешёвые с нужными модами и есть рыночная цена."""
    os.makedirs(os.path.join(d, 'floor'), exist_ok=True)
    path = lambda c: os.path.join(d, 'floor', c + '.jsonl.gz')
    done = {x['body'] for f in glob.glob(os.path.join(d, 'floor', '*.jsonl*')) for x in lines(f)}
    todo = [q for q in map(json.loads, open(src, encoding='utf-8')) if q['body'] not in done]
    lg = urllib.parse.quote(league)
    print('вопросов', len(todo), flush=True)
    for q in todo:
        r = call(f'{API}/search/poe2/{lg}', json.loads(q['body']))
        if not r: continue
        f = call(f"{API}/fetch/{','.join(r['result'][:10])}?query={r['id']}&realm=poe2") if r['result'] else {'result': []}
        if not f: continue
        lots = [slim(x, q['cat']) for x in f['result'] if x and (x.get('listing') or {}).get('price')]
        with gzip.open(path(q['cat']), 'at', encoding='utf-8') as o:
            o.write(json.dumps({'time': int(time.time()), **q, 'total': r.get('total'), 'lots': lots}, ensure_ascii=False) + '\n')
        print(time.strftime('%H:%M:%S'), q['cat'], 'нашлось', r.get('total'), 'оценка', round(q['est'], 2), 'дешевле всего', [f"{x['price']['amount']} {x['price']['currency'][:3]}" for x in lots[:3]], flush=True)


def again(d, done, asked):
    """Тридцать лотов старше 12 часов: пропал - скорее всего, купили; изменилась цена - продавец просил слишком много."""
    now, old = time.time(), []
    for c in CATS:
        p = os.path.join(d, c + '.jsonl')
        for l in (open(p, encoding='utf-8') if os.path.exists(p) else []):
            x = json.loads(l)
            if x['id'] in asked or not x.get('indexed'): continue
            age = (now - calendar.timegm(time.strptime(x['indexed'], '%Y-%m-%dT%H:%M:%SZ'))) / 3600
            if 12 <= age <= 72: old.append((x['id'], c, x['indexed'], x['price']))
    random.shuffle(old)
    for i in range(0, min(30, len(old)), 10):
        part = old[i:i + 10]
        r = call(f"{API}/fetch/{','.join(x[0] for x in part)}?realm=poe2")
        if not r: return
        got = {x['id']: x for x in r['result'] if x}
        with open(done, 'a', encoding='utf-8') as o:
            for id_, c, idx, pr in part:
                x = got.get(id_)
                l = (x or {}).get('listing') or {}
                q = l.get('price') or {}
                asked.add(id_)
                # номер, вид, выставлен, была цена, ушёл ли, когда ушёл или обновлён, цена сейчас, время проверки
                o.write('\t'.join(map(str, (id_, c, idx, f"{pr['amount']} {pr['currency']}", int(not x or bool(x.get('gone'))), l.get('indexed') or '', f"{q.get('amount')} {q.get('currency')}", int(now)))) + '\n')


detag = lambda s: re.sub(r'\[([^\]|]*)(?:\|([^\]]*))?\]', lambda m: m.group(2) if m.group(2) is not None else m.group(1), s)
NUM = re.compile(r'\d+(?:\.\d+)?')


def split(text, mods):
    """Трейд складывает одинаковые моды в одну строку, игра пишет их по отдельности. Делим сумму обратно по диапазонам тиров."""
    nums = [float(x) for x in NUM.findall(text)]
    k = len(mods[0].get('magnitudes') or [])
    if len(mods) < 2 or not k or k > len(nums) or any(len(m.get('magnitudes') or []) != k for m in mods): return [(mods[0], text)]
    vals = [list(nums) for _ in mods]
    for j in range(k):
        lo = [abs(float(m['magnitudes'][j]['min'])) for m in mods]
        hi = [abs(float(m['magnitudes'][j]['max'])) for m in mods]
        lo, hi = [min(a, b) for a, b in zip(lo, hi)], [max(a, b) for a, b in zip(lo, hi)]
        d = sum(hi) - sum(lo)
        t = min(1.0, max(0.0, (nums[j] - sum(lo)) / d)) if d > 0 else 0.0
        rest = nums[j]
        for q in range(len(mods)):
            v = round(lo[q] + t * (hi[q] - lo[q])) if q < len(mods) - 1 else rest
            vals[q][j] = v
            rest = round(rest - v, 2)
    out = []
    for m, v in zip(mods, vals):
        it = iter(v)
        out.append((m, NUM.sub(lambda _: '%g' % next(it), text)))
    return out


def text(i, cat):
    say = lambda m: detag(m['description'] if isinstance(m, dict) else m)
    out = ['Item Class: ' + CLASS[cat], 'Rarity: ' + i['rarity']]
    out += [i['name'], i['baseType']] if i.get('name') else [i.get('typeLine') or i['baseType']]
    props = []
    for p in i.get('properties', []):
        n, v = detag(p['name']), p.get('values') or []
        if not v: continue
        if n == 'Elemental Damage': props.append('Elemental Damage: ' + ', '.join(f"{x[0]} ({ {4: 'fire', 5: 'cold', 6: 'lightning'}.get(x[1], 'fire') })" for x in v))
        elif 'Critical' in n: props.append('Critical Hit Chance: ' + v[0][0])
        else: props.append(f'{n}: ' + ', '.join(x[0] for x in v))
    if props: out += ['--------'] + props
    lvl = [r['values'][0][0] for r in i.get('requirements', []) if detag(r['name']) == 'Level']
    if lvl: out += ['--------', f'Requires: Level {lvl[0]}']
    if i.get('sockets'): out += ['--------', 'Sockets: ' + ' '.join('S' for _ in i['sockets'])]
    out += ['--------', f"Item Level: {i.get('ilvl', 0)}"]
    for k, t in (('enchantMods', 'enchant'), ('runeMods', 'rune')):
        if i.get(k): out += ['--------'] + [f'{l} ({t})' for m in i[k] for l in say(m).split('\n')]
    if i.get('implicitMods'):
        out += ['--------']
        for m in i['implicitMods']: out += ['{ Implicit Modifier }'] + say(m).split('\n')
    by = collections.OrderedDict()
    for k in ('fracturedMods', 'explicitMods', 'desecratedMods', 'craftedMods'):
        for m in i.get(k) or []:
            fl = m.get('flags') or {}
            t = 'Fractured ' if fl.get('fractured') else 'Desecrated ' if fl.get('desecrated') else 'Crafted ' if fl.get('crafted') else ''
            for md, line in split(say(m), m.get('mods') or [{}]): by.setdefault((t, md.get('tier') or '', md.get('name') or '', md.get('level')), []).append(line)
    if by: out += ['--------']
    for (t, tier, name, _), lines in by.items():
        kind = {'P': 'Prefix', 'S': 'Suffix'}.get(tier[:1], 'Unique')
        out.append('{ ' + t + kind + ' Modifier "' + name + '"' + (f' (Tier: {tier[1:]})' if tier[1:].isdigit() else '') + ' }')
        for l in lines: out += l.split('\n')
    for f, t in (('corrupted', 'Corrupted'), ('mirrored', 'Mirrored'), ('duplicated', 'Mirrored'), ('sanctified', 'Sanctified'), ('fractured', 'Fractured Item')):
        if i.get(f): out += ['--------', t]
    return '\n'.join(out)


def floor_price(lots, rate):
    """Рыночная цена по самым дешёвым лотам: так же, как считает сама программа (`trade::verdict`)."""
    seen, p = set(), []
    for x in lots:
        c = x.get('price') or {}
        v = (c.get('amount') or 0) * rate.get(c.get('currency'), 0)
        if v > 0 and x.get('acc') not in seen: seen.add(x.get('acc')); p.append(v)
    p.sort()
    bait = next((sum(1 for y in p[:i] if y < p[i] * 0.55) for i in range(max(0, min(len(p) - 2, 4))) if p[i + 2] <= p[i] * 1.6), 0)
    p = p[bait:]
    return (p[1] if len(p) >= 3 else p[0]) if p else None


def fine(v, lo=1e-4, hi=2000.0): return isinstance(v, (int, float)) and not isinstance(v, bool) and lo <= v <= hi


def shared(path, league=None, rate=None):
    """Проверки из общей базы (server/deploy.py pull). Их присылает кто угодно, поэтому каждую проверяем отдельно: испорченная или
    неправдоподобная пропускается, а один источник, сколько бы он ни прислал, остальных не перевесит."""
    if not os.path.exists(path): return
    kinds = {v: k for k, v in CLASS.items()}
    seen, much = set(), collections.Counter()
    for l in lines(path):
        try:
            b = json.loads(l['body'])
            x = json.loads(zlib.decompressobj(-15).decompress(base64.urlsafe_b64decode(b['x'] + '=' * (-len(b['x']) % 4)), 1 << 20))
            text_, p, who, src, t = x['item'], json.loads(b['p']), str(l['who']), str(l['src']), int(l['t'])
            if b['good'] != 1 or (league and x['l'] != league) or not isinstance(text_, str) or len(text_) > 6000 or '####' in text_ or '\t' in text_: continue
            cat = kinds.get(text_.split('\n', 1)[0].removeprefix('Item Class: '))
            if not cat or not fine(p[0]) or (who, t, text_) in seen: continue
            lots = []
            for y in x['lots'][:10]:
                q = y['price']
                if not (isinstance(q['currency'], str) and fine(q['amount'], 0.01, 1e6) and isinstance(y['item'], dict)): continue
                y = {'price': {'amount': q['amount'], 'currency': q['currency']}, 'indexed': '', 'acc': str(y['id'])[:16], 'item': y['item']}
                if '####' in text(y['item'], cat): continue
                lots.append(y)
            # цена должна следовать из присланных лотов: иначе её просто выдумали
            v = floor_price(lots, rate) if rate and len(lots) >= 3 else None
            if v and not 0.6 <= v / p[0] <= 1.7: continue
            much[src] += 1
            if much[src] > 60: continue
            seen.add((who, t, text_))
            rows = [r for r in x.get('rows') or [] if isinstance(r, list) and len(r) == 3 and isinstance(r[0], str) and r[1] in (0, 1) and r[2] in (0, 1)][:80]
            yield {'cat': cat, 'time': t, 'text': text_, 'lots': lots, 'price': float(p[0]), 'who': who, 'src': src, 'rows': rows}
        except (ValueError, KeyError, TypeError, IndexError, AttributeError, OverflowError, zlib.error): continue


def balanced(l):
    """Одному источнику - не больше четверти: иначе оценку для всех определял бы самый усердный."""
    most, much = max(15, len(l) // 4), collections.Counter()
    for x in l:
        much[x['src']] += 1
        if much[x['src']] <= most: yield x


def convert(d, out):
    about = os.path.join(d, 'about.json')
    r = rates(json.load(open(about))['league'] if os.path.exists(about) else 'Conquerors of Wraeclast')
    rate = {'divine': 1.0, 'exalted': 1 / r['exalted'], 'chaos': 1 / r['chaos']}
    n = 0
    with open(out, 'w', encoding='utf-8') as o:
        for f in (os.path.join(d, c + '.jsonl') for c in CATS if os.path.exists(os.path.join(d, c + '.jsonl'))):
            for x in lines(f):
                p = x.get('price') or {}
                if p.get('currency') not in rate or not p.get('amount'): continue
                n += 1
                o.write(f"####\t{p['amount'] * rate[p['currency']]:.6g}\t{x['cat']}\t{x.get('indexed')}\t{x.get('acc')}\n{text(x['item'], x['cat'])}\n")
        # Настоящие поиски весят больше случайных лотов: вещь с найденной рыночной ценой и сами дешёвые лоты с такими же модами.
        # Всё из одного поиска кладём в одну проверочную часть, иначе проверка обучения была бы нечестной.
        q = 0
        for src in (x for f in sorted(glob.glob(os.path.join(d, 'floor', '*.jsonl*'))) for x in lines(f)), balanced(list(shared(os.path.join(d, 'shared.jsonl'), json.load(open(about))['league'] if os.path.exists(about) else None, rate))):
            for x in src:
                # цены старше двух недель - это уже другой рынок
                if time.time() - x['time'] > 14 * 86400: continue
                v = floor_price(x['lots'], rate) or x.get('price')
                if not v: continue
                q += 1
                o.write(f"####\t{v:.6g}\t{x['cat']}\t{x['time']}\tq{q}\t5\n{x['text'].strip()}\n")
                for y in x['lots']:
                    p = y['price']
                    if p.get('currency') in rate and p.get('amount'): o.write(f"####\t{p['amount'] * rate[p['currency']]:.6g}\t{x['cat']}\t{y.get('indexed')}\tq{q}\t1.5\n{text(y['item'], x['cat'])}\n")
    print('предметов', n, 'поисков', q)


if __name__ == '__main__':
    if len(sys.argv) >= 3 and sys.argv[1] == 'collect':
        try: collect(sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else 'Conquerors of Wraeclast')
        except KeyboardInterrupt: pass
    elif len(sys.argv) == 4 and sys.argv[1] == 'asks':
        try: asks(sys.argv[2], sys.argv[3], json.load(open(os.path.join(sys.argv[2], 'about.json')))['league'])
        except KeyboardInterrupt: pass
    elif len(sys.argv) == 4 and sys.argv[1] == 'text': convert(sys.argv[2], sys.argv[3])
    else: print(__doc__)
