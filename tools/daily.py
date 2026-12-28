#!/usr/bin/env python3
"""Каждые полчаса: забирает новое из общей базы, собирает таблицу найденных цен и рассылает её людям без выпуска новой версии программы.
Сама оценка переучивается раз в три часа: чаще примерные цены прыгали бы без пользы.

  daily.py        всё по порядку
  daily.py dry    то же, но ничего не публиковать

Новая оценка уходит людям, только если на настоящих поисках она не хуже прежней; найденные цены уходят в любом случае. Журнал: snapshot/daily.log.
Готовый `dev` (Linux) лежит в ~/.local/share/pricecheck: для ежедневной работы ни Rust, ни zig не нужны.
"""
import collections, fcntl, glob, hashlib, json, os, random, re, shutil, subprocess, sys, tempfile, time, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, 'tools'))
import release, snapshot

SNAP = os.path.join(ROOT, 'snapshot')
DEV = os.path.expanduser('~/.local/share/pricecheck/dev')
CONF = os.path.expanduser('~/.config/pricecheck')
GOOD = os.path.join(SNAP, 'good')          # оценка, которая сейчас у людей: model.bin, freq.bin
LAST = os.path.join(SNAP, 'metrics.json')  # её ошибки на настоящих поисках
SAME = os.path.join(SNAP, 'base.same')     # отпечаток того, что разослали в прошлый раз
TRAIN = 3 * 3600
# За этими ценами сборщик следит всегда: зачарования Headhunter. 27.12.2026 с баффом алтаря пояс стоил от 360 див, с остальными от 280, без них от 269.
WATCH = [('accessory.belt', '{"query":{"status":{"option":"securable"},"name":"Headhunter","type":"Heavy Belt","stats":[{"type":"and","filters":[{"id":"enchant.stat_%s"}]}]},"sort":{"price":"asc"}}' % i)
         for i in (1263439668, 507999380, 4029996157, 1030618737, 3139889462)]
SENT = os.path.join(SNAP, 'base.last')
REPO = release.HOME.split('github.com/')[1]
# команда gh на этой машине зависает на хранилище паролей рабочего стола: токен лежит в её собственном файле
ENV = {**os.environ, 'PATH': os.path.expanduser('~/.local/bin') + ':/usr/local/bin:/usr/bin:/bin', 'DBUS_SESSION_BUS_ADDRESS': 'unix:path=/nonexistent', 'GH_PROMPT_DISABLED': '1'}


def say(*a): print(time.strftime('%d.%m %H:%M:%S'), *a, flush=True)
def run(*a, wait=900, ok=True):
    r = subprocess.run(a, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=wait, env=ENV)
    if ok and r.returncode: raise SystemExit(f'СТОП: {os.path.basename(a[0])} {a[1]}: {r.stdout[-400:]}')
    return r.stdout


def habits(path, people=3):
    """Что люди включают и выключают против предложенного. Мнение одного-двух человек остальным не навязываем; человек - это один адрес,
    и голос у него один на каждый мод: последний."""
    vote = {}
    with open(path, encoding='utf-8') as f: texts = json.load(f)
    for src, kind, rows in texts:
        for key, auto, on in rows:
            if auto != on: vote[f'{kind}\t{key}', src] = on
    up, down = collections.Counter(), collections.Counter()
    for (k, _), on in vote.items(): (up if on else down)[k] += 1
    return ''.join(f'{k}\t{min(up[k], 50)}\t{min(down[k], 50)}\t{min(up[k], 50)}\n' for k in sorted({*up, *down}) if up[k] + down[k] >= people)


def main(dry):
    # второй пересчёт одновременно с первым перемешал бы файлы на GitHub
    lock = open(os.path.join(SNAP, 'daily.lock'), 'w')
    try: fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError: say('пересчёт уже идёт'); return
    log = os.path.join(SNAP, 'daily.log')
    if os.path.exists(log) and os.path.getsize(log) > 2_000_000: os.replace(log, log + '.old')
    try: spread(dry)
    finally:
        # вопросы сборщику нужны и тогда, когда разослать не удалось
        if not dry: more()


def learn(dry):
    """Переучивает оценку. Возвращает папку с model.bin и freq.bin: новой, если она не хуже прежней, иначе прежней."""
    have = all(os.path.exists(os.path.join(GOOD, n)) for n in ('model.bin', 'freq.bin'))
    if have and not dry and time.time() - os.path.getmtime(os.path.join(GOOD, 'model.bin')) < TRAIN: return GOOD
    new = GOOD + '.new'
    shutil.rmtree(new, ignore_errors=True); os.makedirs(new)
    p = lambda n: os.path.join(new, n)
    say(run(sys.executable, os.path.join(ROOT, 'tools/snapshot.py'), 'text', SNAP, p('train.txt')).strip())
    out = run(DEV, 'train', p('train.txt'), p('model.bin'))
    real = {m[1]: (int(m[2]), float(m[3]), float(m[4])) for m in re.finditer(r'^(\w+) +по (\d+) настоящим поискам: ошибка ×([\d.]+), сдвиг ×([\d.]+)', out, re.M)}
    for k, v in real.items(): say(f'{k}: поисков {v[0]}, ошибка ×{v[1]}, сдвиг ×{v[2]}')
    # частоты модов - только по случайным лотам: в поисках моды выбраны нарочно
    with open(p('train.txt'), encoding='utf-8') as f, open(p('plain.txt'), 'w', encoding='utf-8') as o: o.writelines('####\t' + x for x in f.read().split('####\t')[1:] if x.split('\n', 1)[0].count('\t') == 3)
    run(DEV, 'freq', p('plain.txt'), p('freq.bin'))
    for n in ('train.txt', 'plain.txt'): os.remove(p(n))
    old = json.load(open(LAST)) if os.path.exists(LAST) else {}
    # хуже - это заметно выросла ошибка, поехал уровень цен или вид вещей, который раньше оценивали, пропал из отчёта
    worse = [k for k, v in old.items() if v[0] >= 20 and (k not in real or real[k][1] > v[1] * 1.25)] + [k for k, v in real.items() if v[0] >= 20 and not 0.55 <= v[2] <= 1.8]
    if not real: worse = ['нет ни одного настоящего поиска']
    born = os.path.join(GOOD, 'born')
    age = time.time() - os.path.getmtime(born) if os.path.exists(born) else 0
    # прежняя оценка трёхдневной давности хуже новой в любом случае: рынок ушёл
    if worse and have and (age < 3 * 86400 or not real):
        say('новая оценка хуже:', ', '.join(sorted(set(worse))), '- остаётся прежняя')
        if not dry:
            # следующая попытка - через те же три часа, и требования чуть мягче: удачная случайность не должна закрыть дорогу навсегда
            os.utime(os.path.join(GOOD, 'model.bin'))
            with open(LAST, 'w') as f: json.dump({k: [v[0], v[1] * (1.05 if k in worse else 1), v[2]] for k, v in old.items()}, f)
        return GOOD
    if dry: return new
    open(p('born'), 'w').close()
    shutil.rmtree(GOOD, ignore_errors=True); os.rename(new, GOOD)
    # сравниваем всегда с лучшей ошибкой за последнее время: иначе оценка портилась бы понемногу, каждый раз «почти не хуже»
    best = {k: [v[0], min(v[1], old[k][1] * 1.05) if not worse and k in old and old[k][0] >= 20 else v[1], v[2]] for k, v in real.items()}
    with open(LAST, 'w') as f: json.dump(best, f)
    return GOOD


def spread(dry):
    """Собирает базу и рассылает, если в ней есть что-то новое."""
    checks = os.path.join(SNAP, 'shared.jsonl')
    if os.path.exists(os.path.join(CONF, 'hub.url')): say('общая база:', run(sys.executable, os.path.join(ROOT, 'server/deploy.py'), 'pull', checks).strip())
    # чужие проверки дольше двух недель не держим: так обещано в README
    if os.path.exists(checks):
        with open(checks, encoding='utf-8') as f, open(checks + '.tmp', 'w', encoding='utf-8') as o:
            os.chmod(checks + '.tmp', 0o600)
            o.writelines(l for l in f if time.time() - json.loads(l)['t'] < 14 * 86400)
        os.replace(checks + '.tmp', checks)
    try: good = learn(dry)
    except (Exception, SystemExit) as e:
        # сорвалось обучение - найденные цены всё равно разошлём
        say('обучение не удалось:', e)
        if not os.path.exists(os.path.join(GOOD, 'freq.bin')): raise
        good = GOOD
    with tempfile.TemporaryDirectory(dir=SNAP) as t:
        p = lambda n: os.path.join(t, n)
        # привычки людей: вид вещи узнаёт сама программа разбора
        with open(p('checks.jsonl'), 'w', encoding='utf-8') as o:
            for x in snapshot.shared(checks): o.write(json.dumps({'who': x['src'], 'text': x['text'], 'rows': x['rows']}, ensure_ascii=False) + '\n')
        run(DEV, 'kinds', p('checks.jsonl'), p('kinds.json'))
        with open(p('picks.txt'), 'w', encoding='utf-8') as o: o.write(habits(p('kinds.json')))
        # цены наборов модов, которые уже нашли: сборщик и доверенные
        league = json.load(open(os.path.join(SNAP, 'about.json')))['league']
        r = snapshot.rates(league)
        k = snapshot.prices(SNAP, p('asks.jsonl'), league, {'divine': 1.0, 'exalted': 1 / r['exalted'], 'chaos': 1 / r['chaos']})
        same = hashlib.sha256()
        for f in (os.path.join(good, 'model.bin'), os.path.join(good, 'freq.bin'), p('picks.txt')): same.update(open(f, 'rb').read())
        # курсы валют меняются каждую минуту: новым считаем новый поиск, а не новый пересчёт старых
        for x in snapshot.lines(p('asks.jsonl')): same.update(f"{x['time']}{x['body']}".encode())
        if not dry and os.path.exists(SAME) and open(SAME).read() == same.hexdigest(): say('нового нет'); return
        # номер растёт всегда, даже если пересчитать дважды за час: файл с прежним номером люди второй раз не скачают
        n = max(int(time.time() // 3600), last_base() + 1)
        base = p(f'base-{n}.bin')
        run(DEV, 'base', base, str(n), os.path.join(good, 'model.bin'), os.path.join(good, 'freq.bin'), p('picks.txt'), p('asks.jsonl'))
        say(f'поисков {k},', run(DEV, 'base?', base, os.path.join(ROOT, 'tests/items')).strip().splitlines()[-1])
        if dry: say('проба: ничего не публикую'); shutil.rmtree(GOOD + '.new', ignore_errors=True); return
        publish(n, base)
        with open(SAME, 'w') as f: f.write(same.hexdigest())


def current():
    """Последний выпуск и его сводка, проверенная нашим же ключом."""
    tag = json.loads(run('gh', 'release', 'view', '--repo', REPO, '--json', 'tagName', wait=60))['tagName']
    with urllib.request.urlopen(f'{release.HOME}/releases/download/{tag}/feed.txt', timeout=60) as x: text = x.read().decode()
    release.need(release.check(text), 'сводка на GitHub подписана не нами')
    release.need(f'\nversion={tag[1:]}\n' in text, 'сводка не от последнего выпуска')
    return tag, text


def last_base():
    """Последний разосланный номер: и по сводке, и по своей записи. В сводке только что вышедшей версии базы ещё нет, а у людей она уже стоит."""
    m = re.search(r'^base=(\d+)$', current()[1], re.M)
    own = open(SENT).read().strip() if os.path.exists(SENT) else '0'
    return max(int(m[1]) if m else 0, int(own or 0))


def publish(n, base):
    """Кладёт базу в последний выпуск и переподписывает сводку. Сначала файл, потом сводка: программа не увидит ссылку в пустоту."""
    tag, text = current()
    keep = [l for l in text.splitlines() if not l.startswith(('sig=', 'base'))]
    new = '\n'.join(keep + release.base_lines(n, base, f'{release.HOME}/releases/download/{tag}')) + '\n'
    new += f'sig={release.sign(new)}\n'
    release.need(release.check(new), 'новая сводка не подписалась')
    feed = os.path.join(os.path.dirname(base), 'feed.txt')
    with open(feed, 'w', encoding='utf-8', newline='\n') as f: f.write(new)
    run('gh', 'release', 'upload', tag, base, '--repo', REPO, wait=180)
    run('gh', 'release', 'upload', tag, feed, '--repo', REPO, '--clobber', wait=180)
    # прошлую базу оставляем: кто-то мог прочитать прежнюю сводку минуту назад
    names = sorted((a['name'] for a in json.loads(run('gh', 'release', 'view', tag, '--repo', REPO, '--json', 'assets', wait=60))['assets'] if a['name'].startswith('base-')), reverse=True)
    for x in names[2:]: run('gh', 'release', 'delete-asset', tag, x, '--repo', REPO, '--yes', wait=60, ok=False)
    with open(SENT, 'w') as f: f.write(str(n))
    say('разослана база', n, 'к выпуску', tag)


def more():
    """Вопросы сборщику на следующие сутки. Таблички он перебирает сам, здесь - остальные виды вещей, а первым делом то, что искали люди:
    чужую цену проверяем, свою через полтора дня обновляем."""
    have = collections.Counter({c: 0 for c in snapshot.CATS if c != 'map.tablet'})
    for f in glob.glob(os.path.join(SNAP, 'floor', '*.jsonl*')):
        c = os.path.basename(f).split('.jsonl')[0]
        if c in have: have[c] += sum(1 for _ in snapshot.lines(f))
    # что люди проверяют чаще, о том и спрашиваем больше
    used = collections.Counter(x['cat'] for x in snapshot.shared(os.path.join(SNAP, 'shared.jsonl')) if x['cat'] in have and time.time() - x['time'] < 5 * 86400)
    often = max(used.values(), default=1)
    share = {c: 1 / (30 + have[c]) * (2 if c in ('jewel', 'accessory.ring', 'accessory.amulet', 'accessory.belt') else 1) * (1 + 3 * used[c] / often) for c in have}
    total = sum(share.values())
    want = {}
    for x in snapshot.shared(os.path.join(SNAP, 'shared.jsonl')):
        if x['p'][3] >= 1 and '"type":"count"' not in x['body'] and time.time() - x['time'] < 5 * 86400:
            old = want.get(x['body'])
            want[x['body']] = {'cat': x['cat'], 'text': x['text'] if x['own'] else '', 'body': x['body'], 'n': (old['n'] if old else 0) + 1, 'after': max(old['after'] if old else 0, x['time'] + (129600 if x['own'] else 0))}
    # срок обновить ещё не пришёл - спросим завтра; ответ, который новее этого срока, второй раз не спрашиваем
    first = [{'cat': c, 'text': '', 'body': b, 'after': time.time() - 129600} for c, b in WATCH] + sorted((x for x in want.values() if x['after'] < time.time()), key=lambda x: -x['n'])[:150]
    with tempfile.NamedTemporaryFile('w', dir=SNAP, suffix='.txt', delete=False) as t: pass
    try:
        run(sys.executable, os.path.join(ROOT, 'tools/snapshot.py'), 'text', SNAP, t.name)
        out = subprocess.run([DEV, 'asks', t.name] + [f'{c}:{max(5, round(700 * s / total))}' for c, s in share.items()], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, timeout=300)
    finally: os.remove(t.name)
    rest = [l for l in out.stdout.splitlines(True) if l.startswith('{')]
    if out.returncode or not rest: say('вопросы не составились'); return
    random.shuffle(rest)
    src = os.path.join(SNAP, 'asks.jsonl')
    with open(src + '.tmp', 'w', encoding='utf-8') as o: o.writelines([json.dumps(x, ensure_ascii=False) + '\n' for x in first] + rest)
    os.replace(src + '.tmp', src)
    say('вопросов от людей', len(first), 'и для оценки', len(rest))
    # сборщик работает без остановки и новый список увидит сам; запускаем, только если его нет: например, сервер перезагружали
    if 'snapshot.py explore' in run('ps', '-eo', 'args', ok=False): return
    log = os.path.join(SNAP, 'collect.log')
    if os.path.exists(log) and os.path.getsize(log) > 3_000_000: os.replace(log, log + '.old')
    with open(log, 'a') as o: subprocess.Popen([sys.executable, os.path.join(ROOT, 'tools/snapshot.py'), 'explore', SNAP], stdout=o, stderr=o, stdin=subprocess.DEVNULL, start_new_session=True)
    say('сборщик запущен')


if __name__ == '__main__': main(sys.argv[1:] == ['dry'])
