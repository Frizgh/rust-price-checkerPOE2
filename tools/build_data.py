#!/usr/bin/env python3
"""Собирает вшитую в exe базу: тексты модов -> номера модов на трейде.

Источники (кладутся заранее в папку --src):
  api_stats.json, api_items.json   справочники официального трейда PoE2
  ref/*_stat_descriptions.json     точные тексты модов из файлов игры (RePoE-fork)
  ref/mods.min.json, ref/mods_by_base.min.json, ref/base_items.min.json

Почему не хватает одних текстов трейда: у части модов текст одинаковый, а номер разный.
Пример: «Map contains … additional Azmeri Spirit» бывает префиксом «Azmeri's» и суффиксом «of Wisps».
Номер мода трейда - это хеш внутреннего имени стата, поэтому его можно посчитать из файлов игры
и точно узнать, какое имя аффикса какому номеру соответствует.
"""
import argparse, collections, json, re, zlib, os

A, B = 0xC58F1A7B, 0x02312233
TYPES = ['explicit', 'implicit', 'fractured', 'crafted', 'enchant', 'rune', 'desecrated', 'sanctum', 'skill', 'pseudo']
FILES = ['stat_descriptions', 'tablet_stat_descriptions', 'endgame_map_stat_descriptions', 'map_stat_descriptions',
         'sanctum_relic_stat_descriptions', 'passive_skill_stat_descriptions']
NUM = re.compile(r'[+-]?(?:\d+(?:\.\d+)?|#)')

# класс предмета в игре -> категория трейда
CLASSES = [
    ('Bows', 'weapon.bow'), ('Crossbows', 'weapon.crossbow'), ('Spears', 'weapon.spear'), ('One Hand Maces', 'weapon.onemace'),
    ('Two Hand Maces', 'weapon.twomace'), ('Quarterstaves', 'weapon.warstaff'), ('Talismans', 'weapon.talisman'), ('Wands', 'weapon.wand'),
    ('Staves', 'weapon.staff'), ('Sceptres', 'weapon.sceptre'), ('Two Hand Swords', 'weapon.twosword'), ('One Hand Swords', 'weapon.onesword'),
    ('Daggers', 'weapon.dagger'), ('One Hand Axes', 'weapon.oneaxe'), ('Two Hand Axes', 'weapon.twoaxe'), ('Claws', 'weapon.claw'),
    ('Flails', 'weapon.flail'), ('Traps', 'weapon.trap'), ('Fishing Rods', 'weapon.rod'),
    ('Body Armours', 'armour.chest'), ('Helmets', 'armour.helmet'), ('Gloves', 'armour.gloves'), ('Boots', 'armour.boots'),
    ('Tower Shields', 'armour.towershield'), ('Shields', 'armour.shield'), ('Targes', 'armour.targe'), ('Crest Shields', 'armour.crestshield'),
    ('Bucklers', 'armour.buckler'), ('Foci', 'armour.focus'), ('Quivers', 'armour.quiver'),
    ('Amulets', 'accessory.amulet'), ('Rings', 'accessory.ring'), ('Belts', 'accessory.belt'), ('Jewels', 'jewel'),
    ('Life Flasks', 'flask.life'), ('Mana Flasks', 'flask.mana'), ('Charms', 'flask.charm'), ('Waystones', 'map.waystone'), ('Tablet', 'map.tablet'),
    ('Relics', 'sanctum.relic'), ('Sanctified Relics', 'sanctum.relic'), ('Skill Gems', 'gem.activegem'), ('Support Gems', 'gem.supportgem'), ('Meta Gems', 'gem.metagem'),
    ('Map Fragments', 'map.fragment'), ('Expedition Logbooks', 'map.logbook'), ('Expedition Logbook', 'map.logbook'), ('Breachstones', 'map.breachstone'),
    ('Trial Coins', 'map.barya'), ('Inscribed Ultimatum', 'map.ultimatum'), ('Pinnacle Keys', 'map.bosskey'), ('Vault Keys', 'map.bosskey'),
    ('Omen', 'currency.omen'), ('Augment', 'currency.socketable'), ('Stackable Currency', 'currency'), ('Uncut Skill Gems', 'currency'),
    ('Uncut Support Gems', 'currency'), ('Uncut Spirit Gems', 'currency'), ('Incubators', 'currency'), ('Wombgifts', 'currency'),
]
# где «меньше - лучше»: ставим верхнюю границу, а не нижнюю
LOWER_BETTER = {
    '#% increased Attribute Requirements', '#% increased Charges per use', '#% increased Damage taken', '#% increased Duration of Bleeding on You',
    '#% increased Duration of Curses on you', '#% increased Merchant Prices', '#% increased Movement Speed Penalty from using Skills while moving',
    '#% chance to be inflicted with Bleeding when Hit', 
    '#% increased Slowing Potency of Debuffs on You',
    'You take #% of damage from Blocked Hits', 'You take #% of damage from Blocked Hits while Blocking', 'Require # additional enemies to be Surrounded',
    'Rerolling Favours at Ritual Altars in Map costs #% increased Tribute', 'Deferring Favours at Ritual Altars in Map costs #% increased Tribute',
    'Skills have # seconds to Cooldown', '#% increased Ignite Duration on you', '#% increased Freeze Duration on you', '#% increased Chill Duration on you',
    '#% increased Shock Duration on you', '#% increased Poison Duration on you', '#% increased Curse Duration on you', '#% increased Magnitude of Ignite on you',
    '#% increased effect of Shock on you', '#% increased Effect of Chill on you', '#% increased Duration of Ailments on You',
    'Hits against you have #% increased Critical Damage Bonus', 'Hits have #% increased Critical Hit Chance against you',
    '#% increased Light Radius penalty', '#% to Damage taken from Deflected Hits', '#% increased Mana Cost of Skills', '#% increased Reservation of Skills',
}


def murmur2(data, seed):
    m, h, n = 0x5BD1E995, (seed ^ len(data)) & 0xFFFFFFFF, len(data)
    i = 0
    while n - i >= 4:
        k = int.from_bytes(data[i:i + 4], 'little') * m & 0xFFFFFFFF
        k = (k ^ k >> 24) * m & 0xFFFFFFFF
        h = (h * m & 0xFFFFFFFF) ^ k
        i += 4
    rest = data[i:]
    if len(rest) == 3: h ^= rest[2] << 16
    if len(rest) >= 2: h ^= rest[1] << 8
    if len(rest) >= 1: h = (h ^ rest[0]) * m & 0xFFFFFFFF
    h = (h ^ h >> 13) * m & 0xFFFFFFFF
    return h ^ h >> 15


def stat_hash(ids):
    return murmur2(b''.join(murmur2(i.encode(), A).to_bytes(4, 'little') for i in ids), B)


def detag(s):  # [Tag|Текст] -> Текст, [Текст] -> Текст
    return re.sub(r'\[([^\]|]*)(?:\|([^\]]*))?\]', lambda m: m.group(2) if m.group(2) is not None else m.group(1), s)


def normal(text):
    """-> (шаблон с '#', список: None для переменной, число для константы)"""
    lits = []
    def f(m):
        t = m.group(0)
        lits.append(None if t.endswith('#') else float(t))
        return '#'
    t = NUM.sub(f, re.sub(r'[ \t]+\n', '\n', text.strip()))
    return re.sub(r'[ \t]+', ' ', t).lower(), lits


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--src', required=True)
    ap.add_argument('--out', required=True)
    ap.add_argument('--maxima', help='куда писать json с максимумами модов (для обучения оценки)')
    a = ap.parse_args()
    J = lambda f: json.load(open(os.path.join(a.src, f), encoding='utf-8'))

    # 1. номера модов трейда
    stats, order = {}, []          # suffix -> {'mask', 'texts', 'local'}
    for g in J('api_stats.json')['result']:
        for e in g['entries']:
            typ, suf = e['id'].split('.', 1)
            if typ not in TYPES: raise SystemExit('новый тип мода: ' + e['id'])
            if suf not in stats: stats[suf] = {'mask': 0, 'texts': [], 'local': False}; order.append(suf)
            s = stats[suf]; s['mask'] |= 1 << TYPES.index(typ)
            t = e['text']
            if t.endswith(' (Local)'): t = t[:-8]; s['local'] = True
            if typ == 'pseudo': t = 'pseudo: ' + t
            if t not in s['texts']: s['texts'].append(t)
    index = {s: i for i, s in enumerate(order)}

    # 2. шаблоны: свои тексты трейда + точные тексты игры
    templ = collections.defaultdict(dict)   # шаблон -> {(номер, знак, константа, литералы): 1}
    def add(text, suf, neg=False, konst=None):
        nf, lits = normal(text)
        templ[nf].setdefault((index[suf], neg, konst, tuple((i, v) for i, v in enumerate(lits) if v is not None)), 1)
    for suf in order:
        for t in stats[suf]['texts']: add(t, suf)
    owner = {}          # имя стата -> (номер, все статы этого описания)
    exact = 0
    for f in FILES:
        rows_, fresh = J(f'ref/{f}.json'), {}
        for e in rows_:
            # тексты дерева пассивок повторяют имена статов с другими словами - берём только новые статы
            if f.startswith('passive') and any(i in owner for i in e['ids']): continue
            sufs = {t['id'].split('.', 1)[1] for t in e.get('trade_stats') or []}
            sufs = {s for s in sufs if s in stats and '|' not in s}
            h = f"stat_{stat_hash(e['ids'])}"
            if h in stats: sufs = {h}
            elif len(sufs) > 1: sufs = set()     # неясно какой - не угадываем
            if not sufs: continue
            suf = next(iter(sufs)); exact += 1
            for i in e['ids']: fresh.setdefault(i, (suf, set(e['ids'])))
            if any(i.startswith('local_') for i in e['ids']): stats[suf]['local'] = True
            # Знак значения: трейд хранит число так, как написано в ЕГО тексте. Если там «#% reduced …», то 14% reduced - это +14,
            # а если «#% increased …», то 20% reduced - это -20. Проверено запросами (stat_1570770415: min 1 - тысячи лотов, max -1 - ноль).
            flag = lambda v: any('negate' in x for hh in v.get('index_handlers', []) for x in hh)
            own = {normal(t)[0] for t in stats[suf]['texts']}
            same = [flag(v) for v in e['English'] if normal(re.sub(r'\{(\d+)(?::[^}]*)?\}', '#', detag(v['string'])))[0] in own]
            base = same[0] if same else False
            for v in e['English']:
                s = detag(v['string'])
                holes = re.findall(r'\{(\d+)(?::[^}]*)?\}', s)
                fmt = v.get('format', [])
                t = re.sub(r'\{(\d+)(?::[^}]*)?\}', '#', s)
                konst = None
                if not holes:
                    c = (v.get('condition') or [{}])[0]
                    if c.get('min') is not None and c.get('min') == c.get('max'): konst = float(c['min'])
                    elif c.get('min') == 1 and 'max' not in c: konst = None
                add(t, suf, neg=flag(v) != base, konst=konst)
        for i, v in fresh.items(): owner.setdefault(i, v)
    # Строка слово в слово как у трейда - число ровно такое, как написано. В описаниях игры у некоторых модов есть и вариант
    # с переворотом знака под тем же текстом («Monsters have #% increased Effectiveness»): он бы отправил «не меньше -12» вместо 12.
    for suf in order:
        for x in stats[suf]['texts']:
            nf, lits = normal(x)
            lits = tuple((i, v) for i, v in enumerate(lits) if v is not None)
            for k in [k for k in templ[nf] if k[0] == index[suf] and k[1] and k[3] == lits]: del templ[nf][k]

    # 3. подсказки: какой аффикс даёт какой номер (только там, где текст неоднозначен)
    amb = set()
    for nf, c in templ.items():
        sufs = {k[0] for k in c}
        if len(sufs) > 1 and any(bin(m1 & m2).count('1') for x, m1 in [(s, stats[order[s]]['mask']) for s in sufs] for y, m2 in [(s, stats[order[s]]['mask']) for s in sufs] if x != y): amb |= sufs
    mods = J('ref/mods.min.json')
    hints = collections.defaultdict(set)
    mod_suf = {}
    for mid, m in mods.items():
        sid = [s['id'] for s in m['stats']]
        got, i = [], 0
        while i < len(sid):                       # одно описание может занимать несколько статов подряд (мин и макс урона)
            o = owner.get(sid[i])
            if not o: i += 1; continue
            n = 1
            while i + n < len(sid) and sid[i + n] in o[1]: n += 1
            got.append((i, n, o[0])); i += n
        mod_suf[mid] = got
        if m['generation_type'] in ('prefix', 'suffix') and m['name']:
            for _, _, s in got:
                if index[s] in amb: hints[index[s]].add(('P' if m['generation_type'] == 'prefix' else 'S') + m['name'])

    # 4. классы, базы, уники
    cls_idx = {c: i for i, (c, _) in enumerate(CLASSES)}
    rep = {'Bow': 'Bows', 'Crossbow': 'Crossbows', 'Spear': 'Spears', 'One Hand Mace': 'One Hand Maces', 'Two Hand Mace': 'Two Hand Maces', 'Warstaff': 'Quarterstaves',
           'Talisman': 'Talismans', 'Wand': 'Wands', 'Staff': 'Staves', 'Sceptre': 'Sceptres', 'Two Hand Sword': 'Two Hand Swords', 'One Hand Sword': 'One Hand Swords', 'Dagger': 'Daggers',
           'One Hand Axe': 'One Hand Axes', 'Two Hand Axe': 'Two Hand Axes', 'Claw': 'Claws', 'Flail': 'Flails', 'TrapTool': 'Traps', 'FishingRod': 'Fishing Rods', 'Body Armour': 'Body Armours',
           'Helmet': 'Helmets', 'Gloves': 'Gloves', 'Boots': 'Boots', 'TowerShield': 'Tower Shields', 'Shield': 'Tower Shields', 'Targe': 'Targes', 'CrestShield': 'Crest Shields', 'Buckler': 'Bucklers', 'Focus': 'Foci',
           'Quiver': 'Quivers', 'Amulet': 'Amulets', 'Ring': 'Rings', 'Belt': 'Belts', 'Jewel': 'Jewels', 'LifeFlask': 'Life Flasks', 'ManaFlask': 'Mana Flasks', 'UtilityFlask': 'Charms', 'Map': 'Waystones',
           'TowerAugmentation': 'Tablet', 'Relic': 'Relics', 'SanctumSpecialRelic': 'Sanctified Relics'}
    base_cls, base_tags = {}, {}
    for v in J('ref/base_items.min.json').values():
        c = rep.get(v['item_class'])
        if c and v.get('name'): base_cls.setdefault(v['name'], c); base_tags.setdefault(v['name'], ','.join(v['tags']))
    bases, uniques, nocls = {}, [], []
    for g in J('api_items.json')['result']:
        for e in g['entries']:
            if (e.get('flags') or {}).get('unique'): uniques.append((e['name'], e['type']))
            else:
                c = base_cls.get(e['type'])
                if c is None and g['id'] in ('weapon', 'armour', 'accessory', 'jewel', 'flask'): nocls.append(e['type'])
                bases[e['type']] = cls_idx[c] if c else -1

    # 5. лучший тир каждого мода для класса: для «насколько хорош ролл» и для оценки
    by_base = J('ref/mods_by_base.min.json')
    maxima = {}
    for cname, sets in by_base.items():
        if cname not in cls_idx: continue
        for tags, d in sets.items():
            for gen in ('prefix', 'suffix'):
                for fam, tiers in (d['mods'].get(gen) or {}).items():
                    ts = sorted(((lvl, mid) for mid, lvl in tiers.items() if mid in mods), key=lambda x: x[0])
                    for rank, (lvl, mid) in enumerate(reversed(ts)):
                        for i, n, suf in mod_suf.get(mid, []):
                            ss = mods[mid]['stats'][i:i + n]
                            hi = sum(abs(s['max']) for s in ss) / n
                            k = (cls_idx[cname], index[suf], gen[0].upper())
                            o = maxima.get(k)
                            if o is None or hi > o[0]: maxima[k] = [hi, lvl, len(ts), mods[mid]['name']]

    n0 = len(templ)
    out = []
    out.append('\n'.join('\t'.join([s, '%x' % stats[s]['mask'], 'L' if stats[s]['local'] else '', '-' if any(t in LOWER_BETTER for t in stats[s]['texts']) else '',
                                    ]) for s in order))
    def cand(k):
        i, neg, konst, lits = k
        num = lambda v: ('%g' % v)
        return f"{i}{'~' if neg else ''}" + (f"={num(konst)}" if konst is not None else '') + ('@' + ','.join(f'{p}:{num(v)}' for p, v in lits) if lits else '')
    rows = []
    for nf in sorted(templ):
        cs = list(templ[nf])
        # один и тот же номер без пометок и с константой: оставляем обе записи, выбор делает программа
        rows.append(nf.replace('\n', '\\n') + '\t' + ';'.join(cand(c) for c in cs))
    out.append('\n'.join(rows))
    out.append('\n'.join(f'{i}\t' + '|'.join(sorted(v)) for i, v in sorted(hints.items())))
    out.append('\n'.join(f'{c}\t{t}' for c, t in CLASSES))
    out.append('\n'.join(f'{b}\t{c}' for b, c in sorted(bases.items())))
    out.append('\n'.join(f'{n}\t{b}' for n, b in sorted(uniques)))
    out.append('\n'.join(f'{k[0]}\t{k[1]}\t{k[2]}\t{v[0]:g}\t{v[1]}\t{v[2]}' for k, v in sorted(maxima.items())))
    raw = '\x1d'.join(out).encode()
    z = zlib.compressobj(9, zlib.DEFLATED, -15); data = z.compress(raw) + z.flush()
    open(a.out, 'wb').write(len(raw).to_bytes(4, 'little') + data)
    if a.maxima: json.dump({'stats': order, 'texts': {s: stats[s]['texts'] for s in order}, 'maxima': [[*k, *v] for k, v in maxima.items()], 'mod_suf': mod_suf, 'classes': CLASSES}, open(a.maxima, 'w'))
    print(f'номеров {len(order)}, шаблонов {n0}, точных описаний {exact}, неоднозначных номеров {len(amb)}, подсказок {sum(map(len, hints.values()))}')
    print(f'баз {len(bases)}, без класса {len(nocls)} {nocls[:8]}, уников {len(uniques)}, максимумов {len(maxima)}')
    print(f'сырой размер {len(raw)}, сжато {len(data)}')


main()
