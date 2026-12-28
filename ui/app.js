{
const $ = id => document.getElementById(id);
const { core: { invoke, convertFileSrc }, event: { listen }, app: { getVersion }, window: { getCurrentWindow } } = window.__TAURI__;
const el = (t, text, cls) => { const e = document.createElement(t); if (text != null) e.textContent = text; if (cls) e.className = cls; return e };
const icon = n => { const v = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), u = document.createElementNS('http://www.w3.org/2000/svg', 'use'); u.setAttribute('href', '#i-' + n); v.append(u); return v };
const HOME = .35, TAU = Math.PI * 2;
let P = [], cur = null, ang = HOME, onlyFav = false, tag = '', drag = null, mini = false, found = null, busy = false;
/* 一覧で見ている種類。coord=衣装部屋のコーデ、look=エステ */
let kind = localStorage.kind === 'look' ? 'look' : 'coord';
const NOUN = { coord: 'コーデ', look: 'エステ' }, PIC = { coord: '立ち絵', look: '画像' };
let play = !matchMedia('(prefers-reduced-motion:reduce)').matches;

/* 未撮影のコーデには「NO IMAGE」の立体を出す（tools/blank で作成）。表裏が同じなので、半周60枚を2回使う */
const BLANK = 60;
const src = (p, i) => !p.frames ? `blank/${String(i % BLANK).padStart(2, '0')}.webp` : convertFileSrc(`${p.dir}\\${String(i).padStart(2, '0')}.webp`) + '?' + p.shot;

/* ---- 立ち絵 ---- */
let shots = [];
function load() {
  shots = [];
  if (!cur) return;
  shots = Array.from({ length: cur.frames || BLANK * 2 }, (_, i) => { const m = new Image(); if (!i || i === cur.front) m.onload = () => { place(); draw() }; m.src = src(cur, i); return m });
}
function draw() {
  if (!cur) return;
  if (document.activeElement !== $('turn') || play) $('turn').value = Math.round((((HOME - ang) / TAU % 1) + 1) % 1 * 360) % 360;
  const m = shots[shown()];
  if (m?.complete && m.naturalWidth && $('photo').src !== m.src) $('photo').src = m.src;
}
function fit(c) { const r = c.getBoundingClientRect(), d = Math.min(devicePixelRatio || 1, 2), w = Math.round(r.width * d), h = Math.round(r.height * d); if (c.width !== w || c.height !== h) { c.width = w; c.height = h } return w && h }
/* エステの画像は回さない。1枚目が3つの顔、2枚目（front）が一覧に出す人物 */
const flat = () => cur?.kind === 'look' && cur.frames > 0;
/* 今の向きのコマ。0度が正面（front） */
const shown = () => { if (flat()) return 0; const n = shots.length; return n ? (Math.round(phase() / TAU * n) + (cur.front ?? 0)) % n : 0 };
/* 写真の左端の色を横へ伸ばし、背景と写真の境目をなくす */
function place() {
  const m = shots[0], b = $('back'); if (!m?.naturalWidth || !fit(b)) return;
  const W = $('cut').clientWidth, H = $('cut').clientHeight;
  // 背の高い姿や帽子がふちに掛からないよう、立ち絵は頭の上をあける
  const k = H * (cur.frames && !flat() ? .93 : 1) / m.naturalHeight;
  const w = m.naturalWidth * k, h = m.naturalHeight * k, top = H - h;
  Object.assign($('photo').style, { width: w + 'px', height: h + 'px', left: (W - w) / 2 + 'px', top: top + 'px' });
  const t = document.createElement('canvas'); t.width = 1; t.height = 40;
  t.getContext('2d').drawImage(m, 0, 0, 24, m.naturalHeight, 0, 0, 1, 40);
  const x = b.getContext('2d'), d = b.height / H; x.imageSmoothingQuality = 'high';
  x.drawImage(t, 0, 0, 1, 1, 0, 0, b.width, Math.ceil(top * d) + 1);
  x.drawImage(t, 0, 0, 1, 40, 0, top * d, b.width, h * d);
}
/* 1周のつなぎ目に合わせて光を通す。真ん中を通る瞬間が、ちょうど最初のコマに戻るとき */
const SPEED = .0011, GLEAM = 800, still = matchMedia('(prefers-reduced-motion:reduce)');
const phase = () => (((HOME - ang) % TAU) + TAU) % TAU;
function gleam() {
  if (cur?.frames && !flat() && !still.matches) $('gleam').animate([{ opacity: 0, transform: 'translateX(-90%)' }, { opacity: 1, transform: 'none' }, { opacity: 0, transform: 'translateX(90%)' }], { duration: GLEAM, easing: 'linear' });
}
let last = 0;
function tick(t) {
  const dt = Math.min(t - last, 100);
  if (dt >= 30) { last = t; if (play && drag === null && !document.hidden) {
    // 撮り始めと撮り終わりのつなぎ目は、正面を決め直すと 0度から離れる
    const at = (1 - (cur?.front ?? 0) / (shots.length || 1)) * TAU - SPEED * GLEAM / 2, left = (((at - phase()) % TAU) + TAU) % TAU;
    if (left < dt * SPEED) gleam();
    ang -= dt * SPEED; draw();
  } }
  requestAnimationFrame(tick);
}

/* ---- 一覧と詳細 ---- */
function thumb(p) {
  const d = el('div', null, 'pic'), c = el('img', null, p.frames ? '' : 'blank');
  // 0.3.0 で撮ったエステは横長なので、大きい顔のあたりを見せる
  if (p.kind === 'look') c.onload = () => c.classList.toggle('wide', c.naturalWidth > c.naturalHeight);
  c.src = src(p, p.front ?? 0); c.alt = ''; d.append(c);
  return d;
}
const HOW = { coord: '衣装部屋の「シェア」から「全身コーデ」を選ぶと、ここに登録できます。', look: 'エステの「シェア」を開いて「シェアコードをコピー」を押すと、ここに登録できます。' };
const slim = () => document.body.classList.contains('slim');
function list() {
  const q = $('q').value.trim().toLowerCase(), L = $('list'), top = L.scrollTop, K = P.filter(p => p.kind === kind);
  document.body.classList.toggle('look', kind === 'look');
  document.querySelectorAll('#kinds button').forEach(b => { b.setAttribute('aria-pressed', b.dataset.k === kind); b.lastElementChild.textContent = P.filter(p => p.kind === b.dataset.k).length });
  // 使っているタグを、多い順に並べる
  const n = new Map(); for (const p of K) for (const t of p.tags) n.set(t, (n.get(t) ?? 0) + 1);
  if (!n.has(tag)) tag = '';
  $('chips').hidden = !n.size;
  $('chips').replaceChildren(...[...n].sort((a, b) => b[1] - a[1]).map(([t]) => { const b = el('button', t); b.setAttribute('aria-pressed', t === tag); b.onclick = () => { tag = t === tag ? '' : t; list() }; return b }));
  $('all').setAttribute('aria-pressed', !onlyFav); $('fav').setAttribute('aria-pressed', onlyFav);
  L.textContent = '';
  const v = K.filter(p => (!onlyFav || p.fav) && (!tag || p.tags.includes(tag)) && [p.name, ...p.tags].join(' ').toLowerCase().includes(q));
  for (const p of v) {
    const b = el('div', null, 'card'), o = el('button', null, 'open'), d = thumb(p);
    b.dataset.id = p.id; b.setAttribute('aria-current', p === cur);
    o.append(d, el('b', p.name)); o.title = slim() ? `${p.name}（クリックでゲームに反映）` : p.name;
    if (p.tags.length) o.append(el('small', p.tags.join('・')));
    if (p.fav) { const f = el('span', null, 'st'); f.append(icon('star')); o.append(f) }
    o.onclick = () => { pick(p); if (slim()) copy() };
    o.ondblclick = () => { if (!slim()) copy() };
    const k = el('button', null, 'quick'); k.append(icon(kind === 'look' ? 'look' : 'hanger')); k.title = 'ゲームに反映'; k.setAttribute('aria-label', `${p.name}をゲームに反映`);
    k.onclick = () => { pick(p); copy() };
    b.onpointermove = e => hover(p, e); b.onpointerleave = unhover;
    b.append(o, k); L.append(b);
  }
  if (!v.length && P.length) L.append(el('p', !K.length ? HOW[kind] : onlyFav && !q && !tag ? 'お気に入りはまだありません' : `条件に合う${NOUN[kind]}がありません`, 'nothing'));
  L.scrollTop = top;
}
/* 乗せたカードを右に出す。右のボタンへ向かう途中のカードには反応しないよう、動きがゆっくりになってから切り替える */
let over = null;
const unhover = () => { clearTimeout(over?.t); over = null };
function hover(p, e) {
  // 一覧のスクロールでカードのほうが動いたときは、選び直さない
  if (e.pointerType !== 'mouse' || !(e.movementX || e.movementY)) return;
  if (over?.p === p) { over.x = e.clientX; over.y = e.clientY; return }
  unhover();
  if (p === cur || slim() || e.buttons) return;
  const h = over = { p, x: e.clientX, y: e.clientY };
  const look = (x, y) => h.t = setTimeout(() => {
    if (over !== h) return;
    if (Math.hypot(h.x - x, h.y - y) > 20) return look(h.x, h.y);
    over = null;
    // 名前やタグの入力中に切り替えると、別のコーデに保存してしまう
    if (!['name', 'tags'].includes(document.activeElement?.id) && !$('dlg').open && P.includes(p) && !slim()) pick(p);
  }, 80);
  look(h.x, h.y);
}
function pick(p) {
  if (cur !== p) { cur = p; ang = HOME; load() }
  document.querySelectorAll('.card').forEach(c => c.setAttribute('aria-current', c.dataset.id === p.id));
  show();
}
function show() {
  document.body.classList.toggle('vacant', !P.length); document.body.classList.toggle('none', !cur && !!P.length);
  if (!cur) return;
  $('stage').classList.toggle('one', flat());
  $('stage').setAttribute('aria-label', flat() ? 'エステの画像' : '立ち絵。左右ドラッグで回転');
  $('copy').querySelector('use').setAttribute('href', kind === 'look' ? '#i-look' : '#i-hanger');
  $('face').hidden = !cur.frames;
  $('name').value = cur.name; $('tags').value = cur.tags.join(' ');
  const d = new Date(cur.created), z = n => String(n).padStart(2, '0');
  $('made').textContent = `${d.getFullYear()}/${z(d.getMonth() + 1)}/${z(d.getDate())} ${z(d.getHours())}:${z(d.getMinutes())}`; $('made').title = '登録した日時';
  $('star').setAttribute('aria-pressed', cur.fav); $('star').title = cur.fav ? 'お気に入りから外す' : 'お気に入りに入れる'; $('star').setAttribute('aria-label', $('star').title);
  $('again').title = cur.frames ? '撮り直す' : '撮影する'; $('again').setAttribute('aria-label', $('again').title);
  place(); draw();
}
async function reload(id) {
  await saving;
  P = await invoke('list');
  cur = P.find(p => p.id === (id ?? cur?.id)) ?? P.find(p => p.kind === kind) ?? null;
  if (cur) kind = cur.kind;
  if (id) { ang = HOME; $('q').value = ''; onlyFav = false; tag = '' }
  load(); list(); show();
}
function turnTo(k) {
  if (k === kind) return;
  localStorage.kind = kind = k; tag = ''; $('q').value = ''; onlyFav = false; ang = HOME;
  cur = P.find(p => p.kind === k) ?? null; $('list').scrollTop = 0;
  load(); list(); show();
}
let saving = Promise.resolve();
async function save() {
  if (!cur) return;
  const p = cur;
  list(); show();
  // 続けて変えたときに古い内容で上書きしないよう、1件ずつ順に保存する
  saving = saving.then(() => invoke('update', { id: p.id, name: p.name, tags: p.tags, fav: p.fav, front: p.front ?? 0 })).catch(e => toast(String(e)));
  await saving;
}

/* ---- お知らせ ---- */
let tt;
function toast(m, ms = 2800) { $('toast').textContent = m; $('toast').classList.add('on'); clearTimeout(tt); tt = setTimeout(() => $('toast').classList.remove('on'), ms) }
function dialog(t, body, btns) {
  $('dt').textContent = t; $('db').replaceChildren(...body); $('dbt').textContent = '';
  for (const [l, f, main] of btns) { const b = el('button', l, 'btn' + (main ? ' pri' : '')); b.onclick = f; $('dbt').append(b) }
  if (!$('dlg').open) $('dlg').showModal();
}
const close = () => $('dlg').close();
const para = t => el('p', t), wait = () => el('div', null, 'wait');

async function copy() {
  if (!cur) return;
  $('stage').classList.remove('go'); void $('stage').offsetWidth; $('stage').classList.add('go');
  // ふだんはゲームへ戻って、ゲーム画面の上に案内を出す。戻れないときだけここに出す
  try { if (!await invoke('copy', { id: cur.id })) toast('コピーしました。ゲームの「取込」に貼り付けてください', 3200) } catch (e) { toast(String(e)) }
}

/* ---- 登録と撮影 ---- */
const autoName = k => { const d = new Date(), z = n => String(n).padStart(2, '0'); return `${NOUN[k]} ${d.getMonth() + 1}/${d.getDate()} ${z(d.getHours())}:${z(d.getMinutes())}` };
function setFound(f) {
  found = f; $('found').hidden = true; if (!f) return;
  if ($('dlg').open) close();
  void $('found').offsetWidth; $('found').hidden = false;
  const k = P.find(p => p.id === f.known);
  $('fmsg').textContent = k ? `この${NOUN[f.kind]}は登録済みです` : `シェアした${NOUN[f.kind]}を見つけました`;
  $('fsub').textContent = k ? `「${k.name}」として保存しています。` : f.kind === 'look' ? '枠の中の姿がサムネになります。ゲームはそのままで「撮影して登録」を押してください。' : '衣装部屋を開いたまま「撮影して登録」を押してください。';
  $('fshoot').textContent = k ? '撮り直す' : '撮影して登録'; $('fadd').hidden = !!k;
}
/* 立ち絵がすでにあるときは、置き換えてよいか先に聞く */
function reshoot(id, text) {
  const p = P.find(p => p.id === id);
  const k = p?.kind ?? found.kind;
  if (!p?.frames) return shoot(id, text, k);
  dialog(`${PIC[k]}を撮り直しますか？`, [
    para(`「${p.name}」の${PIC[k]}を、新しく撮ったものに置き換えます。前の${PIC[k]}には戻せません。`),
    para(k === 'look' ? 'エステ画面をこの見た目にしてから始めてください。' : '衣装部屋でこのコーデを着てから始めてください。')],
    [['キャンセル', close], ['撮り直す', () => shoot(id, text, k), 1]]);
}
async function shoot(id, text, k) {
  if (busy) return;
  busy = true;
  const again = () => shoot(id, text, k), key = k === 'look' ? 'guidedLook' : 'guided';
  try {
    dialog('ゲーム画面を確認しています', [wait()], []);
    try { await invoke('precheck', { look: k === 'look' }) } catch (e) { return dialog('撮影できません', [para(String(e))], [['閉じる', close], ['もう一度確認', again, 1]]) }
    if (localStorage[key]) return void setTimeout(() => run(id, text, k, again));
    dialog(k === 'look' ? 'これからエステを撮影します' : 'これから回転撮影をします', [
      para(k === 'look' ? 'シェア画面の人物と、エステ画面の顔を続けて撮影します。画面の切り替えは自動で、10秒ほどで終わります。' : 'ゲームの立ち絵を自動でドラッグして、1周撮影します。最初に遠景へ切り替えるので、長くて35秒ほどかかります。'),
      para('終わるまでマウスに触らないでください。'),
      para('途中で止めたいときは、マウスを大きく動かしてください。')],
      [['やめる', close], ['撮影を始める', () => { localStorage[key] = 1; run(id, text, k, again) }, 1]]);
  } finally { busy = false }
}
async function run(id, text, k, again) {
  if (busy) return;
  busy = true;
  dialog('撮影しています', [para('終わるまでマウスに触らないでください。'), wait()], []);
  try {
    const r = await invoke('shoot', { id, name: autoName(k), text });
    setFound(null); await reload(r.id);
    const d = thumb(cur), box = el('div', null, 'done'), t = el('div'), l = el('label', '名前'), f = el('input', null, 'field');
    f.value = cur.name; f.maxLength = 60; l.append(f);
    // 正面の自動判定は外れることがあるので、サムネの向きをその場で直せるようにする
    const n = cur.frames, a0 = cur.front ?? 0, g = el('div', null, 'aim'), a = el('input'), pic = d.querySelector('img');
    a.type = 'range'; a.min = -Math.floor(n / 2); a.max = Math.ceil(n / 2) - 1; a.value = 0; a.setAttribute('aria-label', 'サムネの向き');
    a.oninput = () => { cur.front = (((a0 + +a.value) % n) + n) % n; ang = HOME; pic.src = src(cur, cur.front); draw() };
    a.onchange = () => save();
    let x0 = null, v0 = 0;
    d.onpointerdown = e => { x0 = e.clientX; v0 = +a.value; d.setPointerCapture(e.pointerId); e.preventDefault() };
    d.onpointermove = e => { if (x0 !== null) { a.value = v0 + Math.round((e.clientX - x0) / d.clientWidth * n / 2); a.oninput() } };
    d.onpointerup = d.onpointercancel = () => { if (x0 !== null) { x0 = null; save() } };
    if (k !== 'look') g.append(d, a, el('small', 'サムネの向き')); else { g.append(d); d.onpointerdown = null; d.style.cursor = 'default' }
    t.append(para(id ? `新しい${PIC[k]}を保存しました。` : `${NOUN[k]}を登録しました。`), l); box.append(g, t);
    const ok = () => { const v = f.value.trim(); close(); if (v && v !== cur.name) { cur.name = v; save() } };
    f.onkeydown = e => { if (e.key === 'Enter' && !e.isComposing) ok() };
    dialog('撮影が終わりました', [box, ...(r.full_turn ? [] : [para('1周を見つけられませんでした。回転のつながりが不自然なときは撮り直してください。')])], [['完了', ok, 1]]);
    f.select();
  } catch (e) { dialog('撮影できませんでした', [para(String(e))], [['閉じる', close], ['もう一度撮影', again, 1]]) }
  finally { busy = false }
}
async function addOnly(text, k) {
  try { const id = await invoke('add', { name: autoName(k), text }); setFound(null); close(); await reload(id); toast('登録しました') } catch (e) { toast(String(e)) }
}
$('fshoot').onclick = () => reshoot(found.known, found.text);
$('fadd').onclick = () => addOnly(found.text, found.kind);
$('fno').onclick = () => setFound(null);
$('again').onclick = () => reshoot(cur.id, null);
$('del').onclick = () => {
  dialog(`この${NOUN[kind]}を削除しますか？`, [para(`「${cur.name}」と${PIC[kind]}を削除します。元には戻せません。`)], [['キャンセル', close], ['削除', async () => {
    try { await invoke('remove', { id: cur.id }); close(); cur = null; await reload(); toast('削除しました') } catch (e) { toast(String(e)) }
  }]]);
  $('dbt').lastElementChild.classList.add('bad');
};
const THEMES = [['dark', 'ダーク'], ['light', 'ライト'], ['midnight', 'ミッドナイト'], ['lavender', 'ラベンダー'], ['sakura', 'サクラ']];
function themes() {
  const w = el('div', null, 'themes'), g = el('div');
  g.setAttribute('role', 'radiogroup'); g.setAttribute('aria-label', '画面テーマ');
  for (const [v, t] of THEMES) {
    const l = el('label'), r = el('input'), i = el('i');
    r.type = 'radio'; r.name = 'theme'; r.value = v; r.checked = document.documentElement.dataset.theme === v; i.dataset.theme = v; r.autofocus = r.checked;
    r.onchange = () => { document.documentElement.dataset.theme = localStorage.theme = v };
    l.append(r, i, el('span', t)); g.append(l);
  }
  w.append(el('span', '画面テーマ'), g);
  return w;
}
$('menu').onclick = () => {
  const box = el('div', null, 'menu'), l = el('label', '表示倍率'), s = el('select');
  s.id = 'scale'; for (const [v, t] of [['auto', '自動'], ['80', '80%'], ['100', '100%'], ['125', '125%'], ['150', '150%']]) { const o = el('option', t); o.value = v; s.append(o) }
  s.value = localStorage.scale ?? 'auto'; s.onchange = () => { localStorage.scale = s.value; layout() }; l.append(s);
  const io = (label, act, cmd, msg) => { const w = el('div'), b = el('button', act, 'btn'); w.append(el('span', label), b); b.onclick = async () => { try { const r = await invoke(cmd); if (r === null) return; close(); await reload(); toast(msg(r)) } catch (e) { toast(String(e), 5000) } }; return w };
  box.append(themes(), l, io('コーデとエステをすべて書き出す', '保存', 'backup', n => `${n}件を保存しました`),
    io('書き出したファイルから戻す', '読み込む', 'restore', ([a, k]) => k ? `${a}件を追加しました（${k}件は登録済み）` : `${a}件を追加しました`));
  const a = el('div', null, 'about'), v = el('b', 'BPSR Wardrobe'), lic = el('button', 'ライセンス'), by = el('p', '制作：defoco'), x = el('button', 'X @defococo'), ln = el('div', null, 'links');
  x.title = 'https://x.com/defococo'; x.onclick = () => invoke('author').catch(toast); ln.append(x, lic);
  getVersion().then(n => v.textContent = `BPSR Wardrobe ${n}`);
  lic.onclick = async () => {
    const t = el('pre', '読み込んでいます', 'lic'); t.tabIndex = 0;
    dialog('ライセンス', [t], [['戻る', () => $('menu').onclick(), 1]]);
    try { t.textContent = await (await fetch('licenses.txt')).text() } catch { t.textContent = '読み込めませんでした。' }
  };
  a.append(v, by, el('p', '『ブループロトコル：スターレゾナンス』の非公式ツールです。ゲームの開発・運営会社とは関係ありません。'), ln);
  dialog('設定', [box, a], [['閉じる', close, 1]]);
};

/* ---- 配置。自動の倍率は画面の広さから決める ---- */
function layout() {
  const v = localStorage.scale ?? 'auto', k = v === 'auto' ? Math.max(.9, Math.min(1.6, innerWidth / 1040, innerHeight / 780)) : v / 100;
  document.documentElement.style.fontSize = 16 * k + 'px';
  const w = innerWidth / k, c = document.body.classList;
  c.toggle('slim', mini || w < 640);
  list(); place(); draw();
}
const STATE = { ok: ['', 'ゲーム起動中'], min: ['idle', 'ゲームは最小化中'], off: ['idle', 'ゲーム未起動'] };
async function state() { const [c, t] = STATE[await invoke('game_state')]; $('state').className = 'state ' + c; $('state').lastElementChild.textContent = t }

document.querySelectorAll('#kinds button').forEach(b => b.onclick = () => turnTo(b.dataset.k));
$('q').oninput = list;
$('fav').onclick = () => { onlyFav = true; list() };
$('all').onclick = () => { onlyFav = false; list() };
$('name').onchange = e => { cur.name = e.target.value.trim() || cur.name; save() };
$('tags').onchange = e => { cur.tags = [...new Set(e.target.value.split(/[、,，\s]+/).filter(Boolean))].slice(0, 10); save() };
for (const i of ['name', 'tags']) $(i).onkeydown = e => { if (e.key === 'Enter' && !e.isComposing) e.target.blur() };
$('star').onclick = () => { cur.fav = !cur.fav; save() };
$('copy').onclick = copy;
const playText = () => { $('play').querySelector('use').setAttribute('href', play ? '#i-pause' : '#i-play'); $('play').title = play ? '回転を止める' : '自動で回転'; $('play').setAttribute('aria-label', $('play').title) }; playText();
$('play').onclick = () => { play = !play; playText() };
$('turn').oninput = e => { play = false; playText(); ang = HOME - e.target.value / 360 * TAU; draw() };
$('face').onclick = () => { cur.front = shown(); ang = HOME; save(); toast('この向きを正面にしました') };
const miniText = () => { $('mini').title = mini ? '通常表示に戻す' : '小型表示（常に手前）'; $('mini').setAttribute('aria-label', $('mini').title); $('mini').setAttribute('aria-pressed', mini) }; miniText();
const win = getCurrentWindow();
$('wmin').onclick = () => win.minimize(); $('wmax').onclick = () => win.toggleMaximize(); $('wx').onclick = () => win.close();
$('mini').onclick = async () => { mini = !mini; miniText(); await invoke('mini', { on: mini }); layout() };
$('stage').onpointerdown = e => { if (!cur || e.target.closest('.spin')) return; drag = e.clientX; $('stage').setPointerCapture(e.pointerId) };
$('stage').onpointermove = e => { if (drag === null) return; ang -= (e.clientX - drag) * .012; drag = e.clientX; draw() };
$('stage').onpointerup = $('stage').onpointercancel = () => drag = null;
$('dlg').oncancel = e => { if (busy) e.preventDefault() };
addEventListener('resize', layout);
listen('found', e => { if (!busy) setFound(e.payload) });
layout(); reload(); state(); setInterval(state, 3000); requestAnimationFrame(tick);
}
