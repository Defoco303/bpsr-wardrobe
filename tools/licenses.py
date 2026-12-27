"""アプリに入る部品のライセンスを ui/licenses.txt にまとめる。部品を変えたら実行し直す: python tools/licenses.py"""
import hashlib, json, pathlib, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
run = lambda *a: subprocess.run(a, cwd=root / 'src-tauri', capture_output=True, text=True, encoding='utf8', check=True).stdout
WIN = 'x86_64-pc-windows-msvc'
used = {tuple(l.split()[:2]) for l in run('cargo', 'tree', '--target', WIN, '-e', 'normal', '--prefix', 'none', '-f', '{p}').splitlines() if l.strip()}
pk = [p for p in json.loads(run('cargo', 'metadata', '--format-version', '1', '--filter-platform', WIN))['packages']
      if (p['name'], 'v' + p['version']) in used and p['source']]
texts, missing = {}, []
# 文を同梱していない部品は、同じ作者・同じライセンスの部品の文か、配布元から写した文を使う
SAME = {'alloc-stdlib': 'alloc-no-stdlib', 'clipboard-win': 'error-code', 'selectors': 'cssparser'}
own = lambda d: [f for f in d.iterdir() if f.is_file() and f.name.lower().startswith(('licen', 'copying', 'notice', 'unlicense'))]
folder = {p['name']: pathlib.Path(p['manifest_path']).parent for p in pk}
for p in sorted(pk, key=lambda p: p['name']):
    d = pathlib.Path(p['manifest_path']).parent
    fs = own(d)
    if not fs and SAME.get(p['name']) in folder:
        fs = own(folder[SAME[p['name']]])
    if not fs and p['name'].startswith('webview2-com'):
        fs = [root / 'tools' / 'webview2-com.LICENSE']
    if p['name'] == 'libwebp-sys':  # 同梱しているC言語のlibwebp
        fs += [f for f in d.rglob('*') if f.is_file() and f.parent != d and f.name in ('COPYING', 'PATENTS')]
    if not fs:
        missing.append(p)
    for f in fs:
        t = f.read_text('utf8', 'replace').replace('\r\n', '\n').strip()
        texts.setdefault(hashlib.sha1(' '.join(t.split()).encode()).hexdigest(), (t, []))[1].append(f"{p['name']} {p['version']}")
out = ['BPSR Wardrobe は、次のオープンソースソフトウェアを使っています。', '']
out += [f"{p['name']} {p['version']}  ({p['license'] or 'ライセンス文を参照'})  {p['repository'] or 'https://crates.io/crates/' + p['name']}" for p in sorted(pk, key=lambda p: p['name'])]
for t, names in texts.values():
    out += ['', '=' * 60, ', '.join(dict.fromkeys(names)), '-' * 60, t]
(root / 'ui' / 'licenses.txt').write_text('\n'.join(out) + '\n', 'utf8', newline='\n')
print(len(pk), '個 /', len(texts), '種類の文 / 文が同梱されていない部品', [(p['name'], p['license']) for p in missing])
