#!/usr/bin/env python3
"""Снимок рынка для обучения оценки.

  snapshot.py collect ПАПКА [лига]   собирает свежие лоты официального трейда, пока не остановить (Ctrl+C);
                                     заодно смотрит, какие из старых лотов уже купили (файл again.txt)
  snapshot.py explore ПАПКА          ищет так, как игрок: главные моды вещи и самые дешёвые лоты с такими же (папка floor). Таблички перебирает
                                     сам: каждый мод, все пары, у дорогих пар - ещё и третий мод; остальные вопросы берёт из asks.jsonl
  snapshot.py text ПАПКА выход.txt   превращает лоты в текст предметов, как из игры, для `dev train`

Сбор медленный нарочно: один запрос в 52 секунды. Трейд, кроме объявленных лимитов, банит на 10 минут
примерно после 15 просмотров лотов за 10 минут. Имена продавцов не сохраняются, только короткий хеш,
чтобы не считать одного продавца много раз.
"""
import base64, calendar, collections, fcntl, glob, gzip, hashlib, itertools, json, math, os, random, re, subprocess, sys, tempfile, time, urllib.error, urllib.parse, urllib.request, zlib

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
         'accessory.belt': 'Belts', 'jewel': 'Jewels', 'map.tablet': 'Tablet', 'map.waystone': 'Waystones'}
KEEP = ('name', 'typeLine', 'baseType', 'rarity', 'ilvl', 'identified', 'corrupted', 'sanctified', 'fractured', 'desecrated', 'mirrored', 'duplicated', 'properties', 'requirements', 'sockets', 'grantedSkills')
MODS = ('explicitMods', 'implicitMods', 'fracturedMods', 'desecratedMods', 'craftedMods', 'runeMods', 'enchantMods')
GAP = 52.0
CAP = 10000    # больше лотов трейд не считает и показывает дешёвые не из всех: такая цена завышена
CHEAP = 0.02   # в дивайнах; дешевле - копейки, уточнять их незачем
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
            print(time.strftime('%H:%M:%S'), 'код', e.code, 'ждём', t + 20, {k: v for k, v in e.headers.items() if 'limit' in k.lower()}, flush=True)
            # неверный вопрос повторять незачем; отказ в доступе или сбой - дело временное, но не бесконечное
            if e.code == 400: return False
            time.sleep(t + 20)
            if e.code not in (429, 502, 503, 504): return None
        except OSError as e:
            print('сеть', e, flush=True)
            time.sleep(30)


def rates(league):
    r = urllib.request.Request(NINJA + urllib.parse.quote(league), headers=UA)
    return json.loads(urllib.request.urlopen(r, timeout=25).read())['core']['rates']


def alone(d):
    """Сборщик на машине один: лимит трейда общий на адрес. Возвращает открытый замок или None."""
    lock = open(os.path.join(d, 'explore.lock'), 'w')
    try: fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError: print('сборщик уже работает', flush=True); return None
    return lock


def collect(d, league):
    os.makedirs(os.path.join(d, 'craft'), exist_ok=True)
    lock = alone(d)
    if not lock: return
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


DEV = os.path.expanduser('~/.local/share/pricecheck/dev')
# во всех вопросах сборщика таблички редкие, без порчи и с полным числом использований, как их обычно и ищут
TABLET = 'Item Class: Tablet\nRarity: Rare\nPair Question\n{}\n--------\nItem Level: 80\n--------\n{{ Implicit Modifier }}\nAdds something to a Map\n10 uses remaining\n--------\n{}\n'
BASES = ('Overseer Tablet', 'Expedition Tablet', 'Delirium Tablet', 'Ritual Tablet', 'Irradiated Tablet', 'Abyss Tablet', 'Breach Tablet', 'Temple Tablet')
HOUR = 3600


def learn(mods, it, count=False):
    """Запоминает моды одной таблички: (номер, число) -> [приставка или суффикс, строка мода, сколько раз встретился, верх диапазона].
    «1 дух» и «2 духа» - разные моды, а у процентов берём худший ролл: цена с ним - нижняя для всех таких вещей.
    Возвращает, встретился ли новый мод."""
    new = False
    if it.get('rarity') != 'Rare' or it.get('baseType') not in BASES: return new
    for m in it.get('explicitMods') or []:
        md, s = (m.get('mods') or [{}])[0], detag(m['description']).strip()
        id_, g = (m.get('hash') or '').removeprefix('stat.'), (md.get('tier') or ' ')[0]
        if not re.fullmatch(r'explicit\.stat_\d+', id_) or g not in 'PS' or '\n' in s: continue
        n, mag = NUM.search(s), (md.get('magnitudes') or [{}])[0]
        lo, hi = sorted(abs(float(mag.get(k) or 0)) for k in ('min', 'max'))
        if not n: v = None
        elif hi <= 5: v = float(n[0])
        else: v, s = lo, NUM.sub('%g' % lo, s, count=1)
        ms = mods[it['baseType']]
        if (id_, v) not in ms: ms[id_, v] = [g, s, 1, hi if hi > 5 else v]; new = True
        elif count: ms[id_, v][2] += 1
    return new


def tablet_mods(d):
    """Моды табличек по видам. Каталог лежит отдельно от лотов: старые лоты удаляются, а редкий мод, однажды замеченный, нужен и дальше."""
    out, save = collections.defaultdict(dict), os.path.join(d, 'floor', 'mods.json')
    first = not os.path.exists(save)
    if not first:
        with open(save, encoding='utf-8') as f:
            for b, i, v, *m in json.load(f): out[b][i, v] = m
    src = [os.path.join(d, 'map.tablet.jsonl')] + glob.glob(os.path.join(d, 'floor', 'map.tablet*'))
    # редкие дорогие моды чаще всего видны в проверках хозяина
    for x in itertools.chain((x for f in src if os.path.exists(f) for x in lines(f)), (x for x in shared(os.path.join(d, 'shared.jsonl')) if x['own'] and x['cat'] == 'map.tablet')):
        for y in x.get('lots') or [x]: learn(out, y.get('item') or {}, first)
    return out


def keep_mods(d, mods):
    save = os.path.join(d, 'floor', 'mods.json')
    with open(save + '.tmp', 'w', encoding='utf-8') as f: json.dump([[b, i, v, *m] for b, ms in mods.items() for (i, v), m in ms.items()], f, ensure_ascii=False)
    os.replace(save + '.tmp', save)


def bodies(texts):
    """Строки запросов к трейду для вещей: отмечено всё, что в вещи есть. Составляет их сама программа, поэтому ответы подходят к её вопросам."""
    with tempfile.NamedTemporaryFile('w', suffix='.txt', encoding='utf-8') as f:
        f.write(''.join('####\n' + t for t in texts)); f.flush()
        r = subprocess.run([DEV, 'sets', f.name], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, timeout=120).stdout.splitlines()
    r = [l for l in r if not l or l.startswith('{')]
    return r if len(r) == len(texts) else [''] * len(texts)


class Seen:
    """Что уже спрашивали: (база, набор) -> (время, цена или None, сколько лотов). Набор - ((что, число), ...) по порядку."""

    def __init__(self, d, league, name):
        self.seen, self.file = {}, os.path.join(d, 'floor', f"{name}.{re.sub(r'[^A-Za-z0-9]+', '_', league)}.tsv")
        if os.path.exists(self.file):
            for l in open(self.file, encoding='utf-8'):
                f = l.rstrip('\n').split('\t')
                try: self.seen[f[1], tuple((k.split('=')[0], None if k.endswith('=') else float(k.split('=')[1])) for k in f[2].split(',') if k)] = (int(f[0]), float(f[3]) if f[3] else None, int(f[4]))
                except (ValueError, IndexError): pass    # строка, оборванная на полуслове

    def due(self, base, ks, now, keep):
        """Пора ли спрашивать: ещё не спрашивали, ответ устарел или был неточным - лотов больше, чем трейд показывает."""
        old = self.seen.get((base, ks))
        return not old or old[2] >= CAP or now - old[0] > keep * HOUR

    def note(self, base, ks, price, total):
        """Записывает ответ. Цена None - продавцов меньше трёх."""
        self.seen[base, ks] = (int(time.time()), price, total)
        with open(self.file, 'a', encoding='utf-8') as o: o.write('\t'.join((str(int(time.time())), base, ','.join(f"{i}={'' if v is None else '%g' % v}" for i, v in ks), '' if price is None else f'{price:.4g}', str(total))) + '\n')


class Maps(Seen):
    """Карты. Цену делают число модов и числа карты, прежде всего Monster Effectiveness: спрашиваем нижнюю цену карт, где числа не хуже
    заданных. Программа найдёт для карты самый дорогой набор, которому она отвечает."""
    cat = 'map.waystone'
    PROPS = {'eff': ('Monster Effectiveness', (13, 26, 31, 41, 45, 57)), 'rare': ('Monster Rarity', (18, 23, 36, 41, 59)), 'iir': ('Item Rarity', (10, 23, 28, 36, 50)),
             'pack': ('Pack Size', (7, 14, 21, 29)), 'drop': ('Waystone Drop Chance', (100, 120, 135))}
    # Проверено 27.12.2026 на картах с восемью модами: Effectiveness 45 - 0.64 див, Monster Rarity 41 - 0.13, а вместе 2.4
    PAIR = {('eff', 'rare'): 7.5, ('eff', 'drop'): 6.2, ('eff', 'iir'): 5, ('eff', 'pack'): 5, ('rare', 'drop'): 5}
    # тир, число модов (0 - обычная, до шести), испорчена ли; вес
    KINDS = ((15, 8, 1, 1.0), (15, 0, 1, 0.7), (16, 0, 1, 0.6), (15, 0, 0, 0.5), (15, 7, 1, 0.4))    # карт 16 тира с 8 модами не бывает
    MODS = ('Monsters have 18% chance to inflict Bleeding on Hit', 'Monsters have 30% chance to Poison on Hit', 'Monsters have 232% increased Critical Hit Chance', '20% more Monster Life',
            'Area has patches of Shocked Ground', 'Players have 27% less Cooldown Recovery Rate', 'Monsters are Evasive', 'Monsters are Armoured')

    def __init__(self, d, league):
        super().__init__(d, league, 'maps')
        # карты, которые проверяли люди: их числа, сведённые к ступеням, - самые нужные вопросы
        self.want = collections.Counter()
        for x in shared(os.path.join(d, 'shared.jsonl'), league):
            if x['cat'] != self.cat or time.time() - x['time'] > 5 * 86400 or '\nRarity: Rare\n' not in x['text']: continue
            t = re.search(r'\(Tier (\d+)\)', x['text'])
            n = len(re.findall(r'^\{ (?:Prefix|Suffix) Modifier', x['text'], re.M))
            ks = []
            for k, (name, steps) in self.PROPS.items():
                v = re.search(r'^' + name + r': \+(\d+)%', x['text'], re.M)
                low = [s for s in steps if v and s <= int(v[1])]
                if low: ks.append((k, float(low[-1])))
            if t: self.want[f"{t[1]}/{n if n > 6 else 0}/{int('Corrupted' in x['text'])}", tuple(ks)] += 1

    def debt(self):
        """Сколько ходов из пяти сверх своего нужно картам: пока есть неточные ответы, особенно о дорогих картах."""
        old = [dict(ks).get('eff', 0) for _, b, ks in self.plan(time.time()) if (b, ks) in self.seen and self.seen[b, ks][2] >= CAP]
        return 2 if any(e >= 26 for e in old) else 1 if old else 0

    def plan(self, now):
        out, kinds = [], {f'{t}/{m}/{c}': w for t, m, c, w in self.KINDS}
        price = lambda b, ks: (self.seen.get((b, ks)) or (0, None, 0))[1] or 0.0
        def ask(b, ks, w, keep=60):
            if not self.due(b, ks, now, keep): return
            # Неточные ответы о дорогих картах - вперёд: 28.12.2026 оказалось, что цена прыгает между Effectiveness 41 и 45 в десять раз, а оценка этого не видела
            e = dict(ks).get('eff', 0)
            if (b, ks) in self.seen and self.seen[b, ks][2] >= CAP and e >= 26: w += 20 + e / 10
            out.append((w, b, ks))
        for (b, ks), n in self.want.items():
            if b in kinds: ask(b, ks, 9 + min(n, 5) / 5, 36)
        for b, w in kinds.items():
            ask(b, (), 9 * w)
            one = [((p, float(v)),) for p, (_, steps) in self.PROPS.items() for v in steps]
            for ks in one: ask(b, ks, (8 if ks[0][0] == 'eff' else 6) * w)
            for (x,), (y,) in itertools.combinations(one, 2):
                if x[0] == y[0]: continue
                half = max(price(b, (x,)), price(b, (y,)))
                # Более строгая пара не дороже своих половин - значит, и эта тоже: такую не спрашиваем
                if any(p is not None and p <= 1.25 * half for (b2, k2), (_, p, _) in self.seen.items() if b2 == b and len(k2) == 2 and k2[0][0] == x[0] and k2[1][0] == y[0] and k2[0][1] >= x[1] and k2[1][1] >= y[1] and k2 != (x, y)): continue
                ask(b, (x, y), (self.PAIR.get((x[0], y[0]), 4) + (x[1] + y[1]) / 1000) * w)
        return sorted(out, key=lambda q: -q[0])

    def text(self, base, ks):
        tier, mods, bad = map(int, base.split('/'))
        n = mods or 6
        return (f'Item Class: Waystones\nRarity: Rare\nPair Question\nWaystone (Tier {tier})\n--------\nMonster Level: 79\n' + ''.join(f'{self.PROPS[p][0]}: +{v:g}% (augmented)\n' for p, v in ks)
                + '--------\nItem Level: 81\n--------\n' + ''.join('{ %s Modifier "X%d" (Tier: 1) }\n%s\n' % ('Prefix' if i % 2 == 0 else 'Suffix', i, m) for i, m in enumerate(self.MODS[:n])) + ('--------\nCorrupted\n' if bad else ''))

    def name(self, base, ks): return f'карта {base} ' + ' '.join(f'{p}{v:g}' for p, v in ks)


class Tablets(Seen):
    """Что уже известно о ценах наборов и что спросить следующим."""
    cat = 'map.tablet'

    def __init__(self, d, league):
        super().__init__(d, league, 'sets')
        self.mods = tablet_mods(d)
        # что нашёл хозяин: по его ценам видно, с каких модов начинать
        self.hint = collections.defaultdict(float)
        # виды табличек, которые люди проверяют, и моды, что встречались там в дорогих наборах, - в начало очереди
        self.asked, self.liked = collections.Counter(), collections.defaultdict(set)
        for x in shared(os.path.join(d, 'shared.jsonl'), league):
            if x['cat'] != 'map.tablet': continue
            q = json.loads(x['body'])['query']
            if time.time() - x['time'] < 5 * 86400: self.asked[q.get('type')] += 1
            if not x['own'] or x['p'][3] < 1 or x['total'] >= CAP: continue
            ks = [(f['id'], (f.get('value') or {}).get('min')) for g in q['stats'] for f in g['filters'] if f['id'].startswith('explicit.')]
            # до версии 1.1.5 у части модов число уходило с минусом
            ks = [(i, v and abs(v)) for i, v in ks]
            # «2 духа» и «1 дух» - разные моды, а проценты сводим к худшему роллу
            ks = tuple(sorted(((i, v if v is None or v <= 5 else min((w for j, w in self.mods.get(q.get('type'), {}) if j == i and w), default=v)) for i, v in ks), key=str))
            if len(ks) <= 2: self.hint[q.get('type'), ks] = x['price']
            # у пары видно и так, кто из двоих чего стоит; а раз дорога тройка, проверить надо каждый её мод
            elif x['price'] >= 3: self.liked[q.get('type')] |= set(ks)

    def price(self, base, ks):
        x = self.seen.get((base, ks))
        return (x[1] if x else self.hint.get((base, ks))) or 0.0

    def plan(self, now):
        """Вопросы по порядку важности: (вес, база, набор). Сначала каждый мод отдельно, потом пары с модами, которые уже показали себя
        дорогими в паре, их же тройки и хорошие роллы, и только потом остальные пары."""
        out = []
        key = lambda *a: tuple(sorted(a, key=str))
        for base in BASES:
            n = self.asked[base]
            ms, k = self.mods.get(base) or {}, 1.0 if n and n == max(self.asked.values()) else 0.95 if n else 0.5
            fits = lambda ks: len({i for i, _ in ks}) == len(ks) and all(sum(1 for q in ks if ms[q][0] == g) <= 2 for g in 'PS')
            def ask(ks, w, keep):
                if self.due(base, ks, now, keep): out.append((w * k, base, ks))
            one = {a: self.price(base, key(a)) for a in ms}
            pairs = [(key(a, b), self.price(base, key(a, b))) for a, b in itertools.combinations(ms, 2) if fits((a, b))]
            # пара дороже своих половин в полтора раза: оба мода что-то значат
            top = {ks: p for ks, p in pairs if p >= 1.5 * max(0.3, one[ks[0]], one[ks[1]])}
            good = {q for ks in top for q in ks} | (self.liked[base] & set(ms))
            for a in ms: ask(key(a), 10, 72)
            for ks, p in pairs:
                a, b = ks
                g = (a in good) + (b in good)
                ask(ks, (0.5, 5, 9)[g] + min(ms[a][2], ms[b][2], 100) ** 0.5 / 10, 48 if p >= 0.5 else 168)
                if ks not in top or p < 1: continue
                # у дорогой пары важен и ролл: спрашиваем ещё раз с хорошими числами
                high = key(*((i, round(v + (ms[i, v][3] - v) * 0.6)) if v is not None and ms[i, v][3] > v else (i, v) for i, v in ks))
                if high != ks: ask(high, 6 + min(p, 20) / 5, 48)
                for c in ms:
                    t = key(a, b, c)
                    if c not in ks and fits(t): ask(t, 2 + min(p, 20) / 5 + 3 * (c in good), 72)
        # один набор могли назвать дважды: тройка с тремя дорогими парами
        best = {}
        for q in sorted(out, key=lambda q: q[0]): best[q[1], q[2]] = q
        return sorted(best.values(), key=lambda q: -q[0])

    def words(self, base, ks):
        for i, v in ks:
            m = self.mods[base].get((i, v)) or next(x for q, x in self.mods[base].items() if q[0] == i)
            yield m[0], m[1] if v is None or (i, v) in self.mods[base] else NUM.sub('%g' % v, m[1], count=1)

    def text(self, base, ks): return TABLET.format(base, '\n'.join('{ %s Modifier "X" (Tier: 1) }\n%s' % ('Prefix' if g == 'P' else 'Suffix', s) for g, s in self.words(base, ks)))
    def name(self, base, ks): return base + ' ' + ' + '.join(s for _, s in self.words(base, ks))


def append(path, x):
    """Дописывает строку в сжатый файл целиком или никак: на заполненном диске оборванный кусок закрыл бы всё, что записано после него."""
    b, size = gzip.compress((json.dumps(x, ensure_ascii=False) + '\n').encode()), os.path.getsize(path) if os.path.exists(path) else 0
    try:
        with open(path, 'ab') as o: o.write(b)
    except OSError:
        os.truncate(path, size)
        raise


def cheaper(body, v, rate):
    """Тот же вопрос, но «не дороже найденной цены». Лотов под ним немного, и трейд показывает самые дешёвые из всех."""
    j = json.loads(body)
    j['query'].setdefault('filters', {}).setdefault('trade_filters', {}).setdefault('filters', {})['price'] = {'max': math.ceil(v / rate['exalted'])}
    return j


def look(lg, cat, body, rate, seen=lambda it: None):
    """Один вопрос трейду: (сколько лотов, лоты). False - вопрос не понравился, None - трейд не отвечает."""
    q, lots, total = json.loads(body), [], 0
    for n in range(3):
        r = call(f'{API}/search/poe2/{lg}', q)
        f = (call(f"{API}/fetch/{','.join(r['result'][:10])}?query={r['id']}&realm=poe2") if r['result'] else {'result': []}) if r else None
        # уточнение трейду не понравилось - остаёмся с тем, что нашли; не ответил вовсе - спросим потом всё сразу
        if not f: return None if r is not False else (total, lots) if lots else False
        new = []
        for x in f['result']:
            if x and (x.get('listing') or {}).get('price'):
                y = slim(x, cat); it = y.pop('item'); y['text'] = text(it, cat); new.append(y); seen(it)
        if n and not new: return total, lots
        lots, total = new, r.get('total') or 0
        v = floor_price(lots, rate)
        # уточнённый ответ верен, а сколько лотов всего, трейд не говорит: «не меньше стольких»
        if total < CAP: return (CAP - 1 if n else total), lots
        if not v or v <= CHEAP: break
        next_ = cheaper(body, v, rate)
        if next_ == q: break
        q = next_
    return total, lots


def explore(d):
    """Без остановки, по кругу: вещь, табличка, вещь, карта, вещь. Вещей столько потому, что по ним поисков меньше всего, а видов - два десятка.
    Закончились вопросы одного вида - их место занимают остальные."""
    os.makedirs(os.path.join(d, 'floor'), exist_ok=True)
    # папку floor меняет только сборщик, поэтому и старое удаляет он же
    lock = alone(d)
    if not lock: return
    src, turn, got, rate = os.path.join(d, 'asks.jsonl'), 0, 0.0, {}
    while True:
        # курсы, новые моды и то, что проверяли люди, обновляем каждый час
        if time.time() - got > HOUR:
            league = json.load(open(os.path.join(d, 'about.json')))['league']
            lg = urllib.parse.quote(league)
            try: r = rates(league); rate = {'divine': 1.0, 'exalted': 1 / r['exalted'], 'chaos': 1 / r['chaos']}
            except OSError as e: print('курсы', e, flush=True)
            if not rate: time.sleep(300); continue
            prune(d)
            got, tab, maps, done = time.time(), Tablets(d, league), Maps(d, league), {}
            for x in (x for f in glob.glob(os.path.join(d, 'floor', '*.jsonl*')) for x in lines(f)):
                if x.get('league', league) == league: done[x['body']] = max(x['time'], done.get(x['body'], 0))
        turn += 1
        q = who = None
        # пока у карт есть неточные ответы, часть ходов вещи уступают им
        late = turn % 5 < maps.debt()
        if turn % 5 in (0, 1, 3) and not late and os.path.exists(src):
            # `after` - ответ старше этого времени пора обновить; без него вопрос задаём один раз
            x = next((x for x in lines(src) if done.get(x['body'], 0) < x.get('after', 1)), None)
            if x: q = {'cat': x['cat'], 'text': x['text'], 'body': x['body']}; done[x['body']] = time.time()
        if not q:
            for who in (tab, maps) if turn % 5 == 2 else (maps, tab):
                plan = who.plan(time.time())
                if plan: break
            else: time.sleep(600); continue
            _, base, ks = plan[0]
            t = who.text(base, ks)
            try: b = bodies([t])[0]
            except (OSError, subprocess.SubprocessError) as e: print('вопрос не составился', e, flush=True); time.sleep(300); continue
            if not b: who.note(base, ks, None, 0); continue
            q = {'cat': who.cat, 'text': t, 'body': b}
        def fresh(it):
            if q['cat'] == 'map.tablet' and learn(tab.mods, it): keep_mods(d, tab.mods)
        r = look(lg, q['cat'], q['body'], rate, fresh)
        if not r:
            # Вопрос трейду не понравился - второй раз не задаём. А если он просто не отвечает, ждём: вопрос ещё пригодится.
            if r is False:
                if who: who.note(base, ks, None, 0)
            else: print(time.strftime('%H:%M:%S'), 'трейд не ответил, пауза', flush=True); time.sleep(600)
            continue
        now, (total, lots) = int(time.time()), r
        price = floor_price(lots, rate)
        try:
            append(os.path.join(d, 'floor', q['cat'] + '.jsonl.gz'), {'time': now, 'league': league, **q, 'total': total, 'rate': {k: round(v, 7) for k, v in rate.items()}, 'lots': lots})
            # один-два лота - ещё не цена, перебирать от них тройки незачем; больше десяти тысяч бывает теперь только у копеечных
            if who: who.note(base, ks, price if len({y['acc'] for y in lots}) >= 3 else None, min(total, CAP - 1))
        except OSError as e: print('не записалось', e, flush=True); time.sleep(600); continue
        print(time.strftime('%H:%M:%S'), q['cat'], 'нашлось', total, 'цена', price and round(price, 2), f'| в плане {len(plan)} | {who.name(base, ks)}' if who else '', flush=True)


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


ASK = {'type_filters': {'category', 'rarity', 'ilvl', 'quality'}, 'equipment_filters': None, 'req_filters': None, 'map_filters': None,
       'misc_filters': None}


def ask_ok(body):
    """Запрос к трейду ровно такой, какие составляет программа: самые дешёвые сверху, без отбора по цене и продавцу. Чужой строке,
    которую потом отправит сборщик, на слово не верим: с другой сортировкой он принёс бы самые дорогие лоты вместо самых дешёвых."""
    j = json.loads(body)
    q = j['query']
    num = lambda v: set(v) <= {'min', 'max'} and all(fine(abs(x), 0, 1e6) for x in v.values())
    word = lambda s: isinstance(s, str) and re.fullmatch(r"[\w .,'’:()/%+-]{1,80}", s) is not None
    if set(j) != {'query', 'sort'} or j['sort'] != {'price': 'asc'} or not set(q) <= {'status', 'name', 'type', 'stats', 'filters'}: return False
    if set(q['status']) != {'option'} or not word(q['status']['option']) or not all(word(q[k]) for k in ('name', 'type') if k in q): return False
    for g in q['stats']:
        if not set(g) <= {'type', 'filters', 'value'} or g['type'] not in ('and', 'count') or not num(g.get('value') or {}) or len(g['filters']) > 30: return False
        for f in g['filters']:
            if not set(f) <= {'id', 'value'} or not re.fullmatch(r'[a-z]+\.[A-Za-z0-9_|]{1,80}', f['id']) or not num(f.get('value') or {}): return False
    for name, g in (q.get('filters') or {}).items():
        if name not in ASK or set(g) != {'filters'}: return False
        for k, v in g['filters'].items():
            if not re.fullmatch(r'[a-z_0-9]{1,40}', k) or (ASK[name] and k not in ASK[name]) or not (num(v) or set(v) == {'option'} and word(v['option'])): return False
    return True


def trusted():
    """Установки, которым верим как себе: файл на этой машине, по отпечатку на строку. В нём только хозяин программы."""
    p = os.path.expanduser('~/.config/pricecheck/trusted')
    return {l.split('#')[0].strip() for l in open(p, encoding='utf-8')} - {''} if os.path.exists(p) else set()


def shared(path, league=None, rate=None):
    """Проверки из общей базы (server/deploy.py pull). Их присылает кто угодно, поэтому каждую проверяем отдельно: испорченная или
    неправдоподобная пропускается, а один источник, сколько бы он ни прислал, остальных не перевесит."""
    if not os.path.exists(path): return
    kinds = {v: k for k, v in CLASS.items()}
    seen, much, own = set(), collections.Counter(), trusted()
    for l in lines(path):
        try:
            b = json.loads(l['body'])
            x = json.loads(zlib.decompressobj(-15).decompress(base64.urlsafe_b64decode(b['x'] + '=' * (-len(b['x']) % 4)), 1 << 20))
            text_, p, who, src, t = x['item'], json.loads(b['p']), str(l['who']), str(l['src']), int(l['t'])
            if (league and x['l'] != league) or not isinstance(text_, str) or len(text_) > 6000 or '####' in text_ or '\t' in text_: continue
            cat = kinds.get(text_.split('\n', 1)[0].removeprefix('Item Class: '))
            if not cat or not fine(p[0]) or (who, t, text_, x['q']) in seen: continue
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
            if much[src] > 60 and who not in own: continue
            total, body = int(b['total']), x['q']
            if not (isinstance(body, str) and len(body) < 8000 and len(p) == 5 and all(fine(v, 0, 1e6) for v in p) and 0 < p[1] <= p[0] <= p[2] and ask_ok(body)): continue
            # ту же вещь за пять минут могли искать по-разному: это разные вопросы
            seen.add((who, t, text_, body))
            # «good» значит, что все моды нашлись; без него цена относится к вопросу, но не обязательно к самой вещи
            rows = [r for r in x.get('rows') or [] if isinstance(r, list) and len(r) == 3 and isinstance(r[0], str) and r[1] in (0, 1) and r[2] in (0, 1)][:80]
            yield {'cat': cat, 'time': t, 'text': text_, 'lots': lots, 'price': float(p[0]), 'who': who, 'src': src, 'rows': rows, 'good': b['good'] == 1, 'own': who in own, 'total': total, 'body': body, 'p': p, 'league': x['l']}
        except (ValueError, KeyError, TypeError, IndexError, AttributeError, OverflowError, zlib.error): continue


def prune(d, days=10):
    """Старые поиски удаляем: такие цены уже ни о чём не говорят, а место на диске занимают."""
    part = os.path.join(d, 'floor', 'prune.part')
    for f in glob.glob(os.path.join(d, 'floor', '*.jsonl*')):
        all_ = list(lines(f))
        keep = [x for x in all_ if time.time() - x['time'] < days * 86400]
        if len(keep) == len(all_): continue
        with (gzip.open if f.endswith('.gz') else open)(part, 'wt', encoding='utf-8') as o: o.writelines(json.dumps(x, ensure_ascii=False) + '\n' for x in keep)
        os.replace(part, f)


def prices(d, out, league, rate, days=8):
    """Таблица «набор модов - цена» для рассылки: поиски сборщика и проверки хозяина. Чужие проверки сюда не идут: по ним сборщик
    узнаёт, что людям интересно, и сам ищет цену (daily.py, `more`)."""
    now, all_ = time.time(), []
    for f in glob.glob(os.path.join(d, 'floor', '*.jsonl*')):
        for x in lines(f):
            if now - x['time'] > days * 86400 or not x['lots'] or x.get('league', league) != league or (x.get('total') or 0) >= CAP: continue
            r, l = x.get('rate') or rate, []
            for y in x['lots']:
                k = r.get(y['price'].get('currency'), 0) * (y['price'].get('amount') or 0)
                try: age = max(0, int((x['time'] - calendar.timegm(time.strptime(y['indexed'], '%Y-%m-%dT%H:%M:%SZ'))) / 60))
                except (ValueError, TypeError): age = 0
                if k > 0: l.append([round(k, 5), age, y.get('acc') or y['id']])
            all_.append({'league': league, 'time': x['time'], 'total': x.get('total') or 0, 'body': x['body'], 'l': l})
    all_ += [{'league': league, 'time': x['time'], 'total': x['total'], 'body': x['body'], 'p': x['p']} for x in shared(os.path.join(d, 'shared.jsonl'), league, rate) if x['own'] and now - x['time'] <= days * 86400 and x['total'] < CAP]
    all_.sort(key=lambda x: x['time'])
    with open(out, 'w', encoding='utf-8') as o:
        for x in all_: o.write(json.dumps(x, ensure_ascii=False) + '\n')
    return len(all_)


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
        # Чужие проверки сами по себе не учат: их вопросы повторяет сборщик, и учимся на том, что нашёл он.
        league = json.load(open(about))['league'] if os.path.exists(about) else None
        # Одну вещь хозяин ищет и так и этак, пока не найдёт нужный набор: верим последнему.
        mine = {x['text']: x for x in sorted(shared(os.path.join(d, 'shared.jsonl'), league, rate), key=lambda x: x['time']) if x['own'] and x['good']}.values()
        for src in (x for f in sorted(glob.glob(os.path.join(d, 'floor', '*.jsonl*'))) for x in lines(f) if x.get('league', league) == league), mine:
            for x in src:
                # цены старше двух недель - это уже другой рынок
                if time.time() - x['time'] > 14 * 86400: continue
                r = x.get('rate') or rate
                v = floor_price(x['lots'], r) or x.get('price')
                if not v or not x.get('good', True): continue
                # лоты не самые дешёвые, цена завышена; если и такая - копейки, то вещь точно дешёвая, и знать это полезно
                if (x.get('total') or 0) >= CAP and v > CHEAP: continue
                q += 1
                # игрок отметил мало модов, и лотов нашлись сотни: сама вещь может стоить и дороже, такой цене верим меньше
                w = 2 if 'who' in x and (x.get('total') or 0) > 100 else 5
                # один-два лота - случайная цена, а не рынок
                if len({y.get('acc') for y in x['lots']}) < 3: w = min(w, 1.5)
                # вопрос из чужой проверки: лоты нашли сами, а вещи, которую к нему приложили, не верим
                if x['text']: o.write(f"####\t{v:.6g}\t{x['cat']}\t{x['time']}\tq{q}\t{w}\n{x['text'].strip()}\n")
                for y in x['lots']:
                    p = y['price']
                    if p.get('currency') in r and p.get('amount'): o.write(f"####\t{p['amount'] * r[p['currency']]:.6g}\t{x['cat']}\t{y.get('indexed')}\tq{q}\t1.5\n{y.get('text') or text(y['item'], x['cat'])}\n")
    print('предметов', n, 'поисков', q)


if __name__ == '__main__':
    if len(sys.argv) >= 3 and sys.argv[1] == 'collect':
        try: collect(sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else 'Conquerors of Wraeclast')
        except KeyboardInterrupt: pass
    elif len(sys.argv) == 3 and sys.argv[1] == 'explore':
        try: explore(sys.argv[2])
        except KeyboardInterrupt: pass
    elif len(sys.argv) == 4 and sys.argv[1] == 'text': convert(sys.argv[2], sys.argv[3])
    else: print(__doc__)
