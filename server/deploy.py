#!/usr/bin/env python3
"""Ставит приёмник общей базы на Cloudflare: база D1, сам Worker, адрес *.workers.dev и ежедневная уборка. Повторный запуск обновляет.

  deploy.py                 поставить или обновить, в конце проверить живьём
  deploy.py pull ФАЙЛ       дописать в ФАЙЛ новые проверки (JSON по строкам), продолжая с места прошлой выгрузки

Ключ Cloudflare (права D1 Edit и Workers Scripts Edit): ~/.config/pricecheck/cloudflare.token. Ключ выгрузки создаётся сам: hub.key там же.
"""
import json, os, re, secrets, sys, time, urllib.error, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
CONF = os.path.expanduser('~/.config/pricecheck')
API = 'https://api.cloudflare.com/client/v4'
NAME = 'pricecheck'


def secret(name, make=None):
    p = os.path.join(CONF, name)
    if not os.path.exists(p):
        if not make: sys.exit(f'нет файла {p}')
        with os.fdopen(os.open(p, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'w') as f: f.write(make())
    return open(p).read().strip()


def call(method, path, body=None, kind='application/json', full=False):
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    r = urllib.request.Request(API + path, data=data, method=method, headers={'Authorization': 'Bearer ' + secret('cloudflare.token'), 'Content-Type': kind, 'User-Agent': 'pricecheck-deploy'})
    try:
        with OPEN.open(r, timeout=40) as x: j = json.loads(x.read())
    except urllib.error.HTTPError as e:
        t = e.read().decode(errors='replace')
        try: why = '; '.join(f"{x.get('code')} {x.get('message')}" for x in json.loads(t)['errors'])
        except (ValueError, KeyError): why = t[:200]
        if full: return e.code, why
        sys.exit(f'Cloudflare отказал: {method} {re.sub("[0-9a-f]{32}", "…", path)} -> {e.code} {why}')
    return (200, j['result']) if full else j['result']


class Stay(urllib.request.HTTPRedirectHandler):
    """С ключом в заголовке никуда не переходим: чужой адрес его увидеть не должен."""
    def redirect_request(self, *a): return None


OPEN = urllib.request.build_opener(Stay)


def upload(acc, db, key):
    meta = {'main_module': 'worker.js', 'compatibility_date': '2026-12-01', 'bindings': [{'type': 'd1', 'name': 'DB', 'id': db}, {'type': 'secret_text', 'name': 'KEY', 'text': key}]}
    b = 'pc' + secrets.token_hex(12)
    part = lambda name, kind, text, file='': f'--{b}\r\nContent-Disposition: form-data; name="{name}"{file}\r\nContent-Type: {kind}\r\n\r\n{text}\r\n'
    body = part('metadata', 'application/json', json.dumps(meta)) + part('worker.js', 'application/javascript+module', open(os.path.join(HERE, 'worker.js'), encoding='utf-8').read(), '; filename="worker.js"') + f'--{b}--\r\n'
    call('PUT', f'/accounts/{acc}/workers/scripts/{NAME}', body.encode(), f'multipart/form-data; boundary={b}')


def deploy():
    acc = call('GET', '/accounts')
    if len(acc) != 1: sys.exit(f'ключ видит аккаунтов: {len(acc)}, а нужен один')
    acc = acc[0]['id']
    found = [d for d in call('GET', f'/accounts/{acc}/d1/database?name={NAME}') if d['name'] == NAME]
    db = found[0]['uuid'] if found else call('POST', f'/accounts/{acc}/d1/database', {'name': NAME})['uuid']
    print('база', 'есть' if found else 'создана')
    schema = re.search(r'SCHEMA = `(.*?)`', open(os.path.join(HERE, 'worker.js'), encoding='utf-8').read(), re.S).group(1)
    for q in filter(str.strip, schema.split(';')): call('POST', f'/accounts/{acc}/d1/database/{db}/query', {'sql': q})
    upload(acc, db, secret('hub.key', lambda: secrets.token_urlsafe(36)))
    print('приёмник загружен')
    code, sub = call('GET', f'/accounts/{acc}/workers/subdomain', full=True)
    if code != 200 or not (sub or {}).get('subdomain'): sub = call('PUT', f'/accounts/{acc}/workers/subdomain', {'subdomain': 'pc-' + secrets.token_hex(4)})
    call('POST', f'/accounts/{acc}/workers/scripts/{NAME}/subdomain', {'enabled': True, 'previews_enabled': False})
    call('PUT', f'/accounts/{acc}/workers/scripts/{NAME}/schedules', [{'cron': '17 3 * * *'}])
    hub = f"https://{NAME}.{sub['subdomain']}.workers.dev"
    with open(os.path.join(CONF, 'hub.url'), 'w') as f: f.write(hub + '/v1\n')
    print('адрес', hub)
    # новый адрес начинает отвечать не сразу
    for i in range(30):
        try:
            with urllib.request.urlopen(urllib.request.Request(hub + '/v1/price?w=1&k=1', headers={'User-Agent': 'pricecheck-deploy'}), timeout=15) as x:
                if json.loads(x.read())['r'] == []: print('отвечает'); return
        except (urllib.error.URLError, OSError, ValueError, KeyError): pass
        time.sleep(4)
    sys.exit('адрес пока не отвечает, проверьте через несколько минут')


def pull(out):
    hub, place = secret('hub.url'), os.path.join(CONF, 'pulled')
    after = int(open(place).read()) if os.path.exists(place) else 0
    n = 0
    while True:
        r = urllib.request.Request(f'{hub}/pull?after={after}', headers={'Authorization': 'Bearer ' + secret('hub.key'), 'User-Agent': 'pricecheck-deploy'})
        with OPEN.open(r, timeout=60) as x: l = [s for s in x.read().decode().split('\n') if s]
        if not l: break
        with open(out, 'a', encoding='utf-8') as f: f.write('\n'.join(l) + '\n')
        n += len(l); after = json.loads(l[-1])['id']
        with open(place + '.tmp', 'w') as f: f.write(str(after))
        os.replace(place + '.tmp', place)
    # кто попросил забыть - убираем и из того, что уже выгружено
    r = urllib.request.Request(f'{hub}/pull?gone=1', headers={'Authorization': 'Bearer ' + secret('hub.key'), 'User-Agent': 'pricecheck-deploy'})
    with OPEN.open(r, timeout=60) as x: gone = set(x.read().decode().split())
    if gone and os.path.exists(out):
        with open(out, encoding='utf-8') as f, open(out + '.tmp', 'w', encoding='utf-8') as o: o.writelines(l for l in f if json.loads(l)['who'] not in gone)
        os.replace(out + '.tmp', out)
    print('новых проверок', n)


if __name__ == '__main__':
    os.umask(0o077)
    if sys.argv[1:2] == ['pull'] and len(sys.argv) == 3: pull(sys.argv[2])
    elif len(sys.argv) == 1: deploy()
    else: sys.exit(__doc__)
