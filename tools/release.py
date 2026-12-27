#!/usr/bin/env python3
"""Выпуск новой версии.

  release.py feed ПАПКА версия файл.exe [адрес [общая база]]   пишет ПАПКА/feed.txt: сводку выпуска с подписью
  release.py check ПАПКА/feed.txt                 проверяет подпись открытым ключом из src/update.rs

Закрытый ключ лежит вне проекта: ~/.config/pricecheck/release.pem. Без него выпустить обновление нельзя, поэтому его надо беречь:
потеряется - программы у людей перестанут обновляться сами, утечёт - кто угодно сможет подписать чужую сборку.
"""
import hashlib, os, re, subprocess, sys, tempfile, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KEY = os.path.expanduser('~/.config/pricecheck/release.pem')
HOME = 'https://github.com/Frizgh/rust-price-checkerPOE2'


def need(ok, what):
    if not ok: sys.exit('СТОП: ' + what)


def der_to_raw(d):
    """DER-подпись openssl -> r и s по 32 байта, как их ждёт Windows."""
    need(d[0] == 0x30, 'непонятная подпись')
    i, out = 2, b''
    for _ in range(2):
        need(d[i] == 2, 'непонятная подпись')
        n = d[i + 1]
        out += int.from_bytes(d[i + 2:i + 2 + n], 'big').to_bytes(32, 'big')
        i += 2 + n
    return out


def raw_to_der(r):
    def num(b):
        b = b.lstrip(b'\0') or b'\0'
        if b[0] & 0x80: b = b'\0' + b
        return b'\x02' + bytes([len(b)]) + b
    b = num(r[:32]) + num(r[32:])
    return b'\x30' + bytes([len(b)]) + b


def sign(text):
    d = subprocess.run(['openssl', 'dgst', '-sha256', '-sign', KEY], input=text.encode(), stdout=subprocess.PIPE, check=True).stdout
    return der_to_raw(d).hex()


def public():
    """Открытый ключ ровно тот, что вшит в программу."""
    s = open(os.path.join(ROOT, 'src/update.rs'), encoding='utf-8').read()
    b = bytes(int(x, 16) for x in re.findall(r'0x([0-9a-f]{2})\b', s[s.index('pub const KEY'):s.index('];', s.index('pub const KEY'))]))
    need(len(b) == 64, 'в src/update.rs не нашёлся открытый ключ')
    return b


def check(text):
    m = re.search(r'\nsig=([0-9a-f]{128})\n\Z', text)
    if not m: return False
    at = m.start() + 1
    der = bytes.fromhex('3059301306072a8648ce3d020106082a8648ce3d030107034200' + '04') + public()
    with tempfile.TemporaryDirectory() as t:
        for n, b in (('k.der', der), ('s.der', raw_to_der(bytes.fromhex(m.group(1)))), ('m', text[:at].encode())): open(os.path.join(t, n), 'wb').write(b)
        subprocess.run(['openssl', 'pkey', '-pubin', '-inform', 'DER', '-in', t + '/k.der', '-out', t + '/k.pem'], check=True)
        return subprocess.run(['openssl', 'dgst', '-sha256', '-verify', t + '/k.pem', '-signature', t + '/s.der', t + '/m'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0


def base_lines(i, f, base_url):
    """Строки сводки о базе цен."""
    d = open(f, 'rb').read()
    need(d[:4] == b'PCB1' and int.from_bytes(d[4:8], 'little') == int(i), 'номер в базе цен не тот')
    return [f'base={i}', f'base_url={base_url}/{os.path.basename(f)}', f'base_size={len(d)}', f'base_sha256={hashlib.sha256(d).hexdigest()}']


def carry():
    """Строки о базе цен из нынешней сводки. Ссылка на файл прошлого выпуска остаётся рабочей, и нет минут, когда новая программа уже вышла,
    а базы к ней ещё нет."""
    try:
        with urllib.request.urlopen(HOME + '/releases/latest/download/feed.txt', timeout=30) as x: t = x.read().decode()
    except OSError as e: print('прежняя сводка не прочиталась, выпуск будет без базы:', e, file=sys.stderr); return []
    return [l for l in t.splitlines() if l.startswith('base')] if check(t) else []


def feed(version, exe, base_url, share='', base=None, keep=()):
    need(re.fullmatch(r'\d+\.\d+\.\d+', version), 'версия должна быть вида 1.2.3')
    for u in (base_url, share, os.path.basename(exe)): need(re.fullmatch(r'[\w./:-]*', u, re.A), 'лишние знаки в адресе: ' + u)
    b = open(exe, 'rb').read()
    need(b[:2] == b'MZ', 'это не программа для Windows')
    # номер версии вшит в сведения о файле: старую сборку под новым номером не выпустить
    need(f'FileVersion\0{version}\0'.encode('utf-16-le') in b.replace('FileVersion\0\0'.encode('utf-16-le'), 'FileVersion\0'.encode('utf-16-le')), f'в файле нет версии {version}')
    t = f'PriceCheck feed 1\nversion={version}\nexe_url={base_url}/{os.path.basename(exe)}\nexe_size={len(b)}\nexe_sha256={hashlib.sha256(b).hexdigest()}\n'
    if share: t += f'share={share}\n'
    if base or keep: t += '\n'.join(base_lines(*base, base_url) if base else keep) + '\n'
    t += f'sig={sign(t)}\n'
    need(check(t), 'подпись не сходится с ключом, вшитым в программу')
    return t


if __name__ == '__main__':
    a = sys.argv[1:]
    if len(a) >= 4 and a[0] == 'feed':
        own = len(a) > 4 and a[4]
        t = feed(a[2], a[3], own or f'{HOME}/releases/download/v{a[2]}', a[5] if len(a) > 5 else '', keep=() if own else carry())
        open(os.path.join(a[1], 'feed.txt'), 'w', encoding='utf-8', newline='\n').write(t)
        print(t)
    elif len(a) == 2 and a[0] == 'check':
        ok = check(open(a[1], encoding='utf-8', newline='').read())
        print('подпись верна' if ok else 'ПОДПИСЬ НЕ СХОДИТСЯ')
        sys.exit(not ok)
    else: sys.exit(__doc__)
