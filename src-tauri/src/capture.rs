//! 画面の撮影と、立ち絵を回すためのマウス操作。ゲームのメモリ・通信・ファイルには触れない。
//! 操作を送る部分だけは管理者権限が必要なので、同じexeを `--capture` で起動して行う（elevate.rs）。
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use image::{RgbImage, RgbaImage, imageops};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::ClientToScreen},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::BOOL,
};
use windows_capture::{
    capture::{CaptureControl, Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    settings::*,
    window::Window,
};

use crate::{
    code::Kind,
    detect,
    elevate::{Job, Outcome},
    turn,
};

const FRAMES: usize = 72;
const OUT_H: u32 = 826;
// 立ち絵の範囲（ゲーム画面に対する割合 左,上,右,下）。上は、ゲームの上の帯を区切る線（0.098）のすぐ下
const BOX: [f32; 4] = [0.16, 0.102, 0.65, 0.985];
// ドラッグの始点・終点（割合）。始点は立ち絵の上、終点は右の一覧の手前
const DRAG: (f32, f32, f32) = (0.36, 0.70, 0.45);
const MAX_STROKES: usize = 6;
// 左上の服のボタン（画面の高さに対する割合。左端からの距離）
const TAB: (f32, f32) = (0.0647, 0.139);
// 左下の「取込」のボタン（同じ測り方）。画面によって高さが違う
pub fn import_at(k: Kind) -> (f32, f32) {
    if k == Kind::Look { (0.0628, 0.774) } else { (0.0648, 0.669) }
}
// エステのシェア画面の、左上の戻るボタン（同じ測り方）
const BACK: (f32, f32) = (0.040, 0.053);
// エステ画面の「シェア」のボタン（同じ測り方）
const SHARE: (f32, f32) = (0.0628, 0.901);
// シェア画面で写す範囲（中央からの左端と右端、上端、下端。高さに対する割合）。
// 人物を囲む枠の内側で、白い点線と左下の拡大ボタンが入らないところ
const BODY_BOX: [f32; 4] = [-0.203, 0.203, 0.155, 0.806];
// エステ画面で写す範囲。3つの顔が並ぶところ（中央からの左端と右端、上端、下端）
const FACE_BOX: [f32; 4] = [-0.667, 0.415, 0.0, 0.879];
// 左右のパネルが開いているときの、[C] [B] の見出しの位置と、人物側の端（それぞれの画面端からの距離）
const TABS: [(f32, f32, f32); 2] = [(0.62, 0.207, 0.65), (0.81, 0.170, 0.845)];
const LOOK_H: u32 = 1000;
// ボタンを押した直後は手を振るなどの動きが入るので、落ち着くまで待つ
const SETTLE: Duration = Duration::from_millis(3200);
const STROKE: Duration = Duration::from_millis(2600);
// ボタンを押したあと、画面が変わるのを待つ上限。遅いパソコンでは数秒かかることがある
const REACT: u64 = 6000;

pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Shot {
    at: Instant,
    px: i32,
    img: RgbImage,
    sig: Vec<u8>,
}
#[derive(Default)]
struct Shared {
    want_full: bool,
    full: Option<RgbaImage>,
    rec: bool,
    px: i32,
    shots: Vec<Shot>,
    /// 画面が届いた時刻と、届く間隔（秒）の平均。ゲームが重いほど長い
    last: Option<Instant>,
    gap: f32,
}
type Sh = Arc<Mutex<Shared>>;

#[derive(Clone, Copy, Debug)]
struct Area {
    // キャプチャ画像内でのゲーム画面の位置と、画面座標での左上
    ox: u32,
    oy: u32,
    w: u32,
    h: u32,
    sx: i32,
    sy: i32,
}

struct Cap(Sh, Area);
impl GraphicsCaptureApiHandler for Cap {
    type Flags = (Sh, Area);
    type Error = Box<dyn std::error::Error + Send + Sync>;
    fn new(c: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Cap(c.flags.0, c.flags.1))
    }
    fn on_frame_arrived(&mut self, f: &mut Frame, _: InternalCaptureControl) -> Result<(), Self::Error> {
        let (a, at) = (self.1, Instant::now());
        if f.width() < a.ox + a.w || f.height() < a.oy + a.h {
            return Ok(()); // 途中でサイズが変わった
        }
        let (full, rec, px) = {
            let mut s = self.0.lock().unwrap();
            if let Some(l) = s.last.replace(at) {
                let d = (at - l).as_secs_f32().min(1.0);
                s.gap = if s.gap == 0.0 { d } else { s.gap * 0.8 + d * 0.2 };
            }
            (s.want_full, s.rec, s.px)
        };
        if full {
            let img = grab(f, a.ox, a.oy, a.w, a.h)?;
            let mut s = self.0.lock().unwrap();
            s.full = Some(img);
            s.want_full = false;
        }
        if rec {
            let p = |r: f32, n: u32| (r * n as f32) as u32;
            let (x, y) = (p(BOX[0], a.w), p(BOX[1], a.h));
            let (w, h) = (p(BOX[2], a.w) - x, p(BOX[3], a.h) - y);
            let raw = grab(f, a.ox + x, a.oy + y, w, h)?;
            let oh = OUT_H.min(h);
            let small = imageops::resize(&raw, w * oh / h, oh, imageops::FilterType::Triangle);
            let sig = imageops::thumbnail(&small, 48, 56);
            let rgb = |i: RgbaImage| image::DynamicImage::ImageRgba8(i).into_rgb8();
            let shot = Shot { at, px, img: rgb(small), sig: rgb(sig).into_raw() };
            let mut s = self.0.lock().unwrap();
            if s.rec {
                s.shots.push(shot);
            }
        }
        Ok(())
    }
}
fn grab(f: &mut Frame, x: u32, y: u32, w: u32, h: u32) -> Res<RgbaImage> {
    let b = f.buffer_crop(x, y, x + w, y + h)?;
    let mut v = Vec::new();
    let data = b.as_nopadding_buffer(&mut v)[..(w * h * 4) as usize].to_vec();
    RgbaImage::from_raw(w, h, data).ok_or_else(|| "画像の変換に失敗しました".into())
}

pub fn find_game() -> Option<HWND> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let (mut t, mut c) = ([0u16; 256], [0u16; 64]);
            let n = GetWindowTextW(h, &mut t) as usize;
            let m = GetClassNameW(h, &mut c) as usize;
            let (t, c) = (String::from_utf16_lossy(&t[..n]), String::from_utf16_lossy(&c[..m]));
            // 開発版だけ：ゲームの代わりにするウィンドウを名前で選べる
            #[cfg(debug_assertions)]
            if let Ok(f) = std::env::var("MIRAGE_FAKE_GAME") {
                if t == f && IsWindowVisible(h).as_bool() {
                    *(l.0 as *mut HWND) = h;
                    return false.into();
                }
                return true.into();
            }
            if c == "UnityWndClass" && (t.contains("スターレゾナンス") || t.contains("Star Resonance")) && IsWindowVisible(h).as_bool() {
                *(l.0 as *mut HWND) = h;
                return false.into();
            }
        }
        true.into()
    }
    let mut out = HWND::default();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    (!out.is_invalid()).then_some(out)
}

fn area(h: HWND) -> Res<Area> {
    unsafe {
        let (mut c, mut b, mut p) = (RECT::default(), RECT::default(), POINT::default());
        GetClientRect(h, &mut c)?;
        ClientToScreen(h, &mut p).ok()?;
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut b as *mut _ as _, size_of::<RECT>() as u32)?;
        Ok(Area { ox: (p.x - b.left).max(0) as u32, oy: (p.y - b.top).max(0) as u32, w: c.right as u32, h: c.bottom as u32, sx: p.x, sy: p.y })
    }
}

/// シェアの一覧（立ち絵の左に重なる黒いパネル）が開いたままか
fn menu_open(img: &RgbaImage) -> bool {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (mut dark, mut all) = (0, 0);
    for i in 0..20 {
        for j in 0..20 {
            let p = img.get_pixel((w * (0.075 + 0.0055 * i as f32)) as u32, (h * (0.62 + 0.011 * j as f32)) as u32);
            all += 1;
            dark += (p[0] as u32 + p[1] as u32 + p[2] as u32 <= 270) as i32;
        }
    }
    dark * 10 > all * 7
}

/// 服のボタンが選ばれているか。選ばれていると丸の中が白い
fn tab_on(img: &RgbaImage, k: Kind) -> bool {
    // エステのほうが白い部分が小さい
    let r = if k == Kind::Look { 0.0195 } else { 0.024 };
    let h = img.height() as f32;
    let n = (0..24)
        .filter(|i| {
            let (s, c) = (*i as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
            let p = img.get_pixel(((TAB.0 + c * r) * h) as u32, ((TAB.1 + s * r) * h) as u32);
            p.0[..3].iter().all(|v| *v > 170)
        })
        .count();
    n >= 14
}

fn full(sh: &Sh) -> Res<RgbaImage> {
    {
        let mut s = sh.lock().unwrap();
        s.full = None;
        s.want_full = true;
    }
    let t = Instant::now();
    loop {
        if let Some(img) = sh.lock().unwrap().full.take() {
            return Ok(img);
        }
        if t.elapsed() > Duration::from_secs(8) {
            return Err("ゲーム画面を撮影できませんでした。ゲームを画面に表示してください。".into());
        }
        sleep(20);
    }
}
fn need_room(sh: &Sh) -> Res<()> {
    if seen(sh, |i| detect::is_room_near(&detect::scores(i, Kind::Coord)))? {
        Ok(())
    } else {
        Err("ゲームで衣装部屋を開いてください。取込などの小窓が開いているときは閉じてください。".into())
    }
}
fn need_look(sh: &Sh) -> Res<()> {
    if seen(sh, |i| detect::is_studio(i) || detect::is_room_near(&detect::scores(i, Kind::Look)))? {
        Ok(())
    } else {
        Err("ゲームでエステ画面か、そのシェア画面を開いてください。取込などの小窓が開いているときは閉じてください。".into())
    }
}
/// 前面に出した直後などは描き直しが遅れるので、少しの間は見直す
fn seen(sh: &Sh, ok: impl Fn(&RgbaImage) -> bool) -> Res<bool> {
    let t = Instant::now();
    loop {
        if ok(&full(sh)?) {
            return Ok(true);
        }
        if t.elapsed() > Duration::from_millis(1200) {
            return Ok(false);
        }
        sleep(100);
    }
}
/// 重いゲームでも見落とされないように、`n` コマ分は待つ。軽ければ `ms` のまま
fn beat(sh: &Sh, ms: u64, n: f32) -> u64 {
    let g = sh.lock().unwrap().gap;
    ms.max((g * n * 1000.0).min(600.0) as u64)
}
/// 人物が出て、画面の切り替わりが落ち着くまで待つ。短くても `min` ミリ秒は待つ。
/// 髪などが動き続けていることもあるので、人物が出ていれば落ち着かなくても切り上げる。人物が出なければ false
fn calm(sh: &Sh, b: [f32; 4], min: u64, mut go: impl FnMut() -> Res<()>, there: impl Fn(&RgbaImage) -> bool) -> Res<bool> {
    let ms = Duration::from_millis;
    let (t, mut still) = (Instant::now(), Instant::now());
    let (mut old, mut since): (Vec<u8>, Option<Instant>) = (vec![], None);
    loop {
        go()?;
        let img = full(sh)?;
        let sig = detect::sig(&img, b);
        if old.is_empty() || turn::diff(&sig, &old) > 4.0 {
            still = Instant::now();
        }
        old = sig;
        since = if there(&img) { since.or(Some(Instant::now())) } else { None };
        if let Some(s) = since
            && t.elapsed() >= ms(min)
            && (still.elapsed() >= ms(500) || s.elapsed() >= ms(min.max(1500) + 2500))
        {
            return Ok(true);
        }
        if since.is_none() && t.elapsed() >= ms(min + 12000) {
            return Ok(false);
        }
        sleep(100);
    }
}
fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms))
}

fn send(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32) -> Res<()> {
    unsafe {
        let m = |i| GetSystemMetrics(i);
        let (vx, vy, vw, vh) = (m(SM_XVIRTUALSCREEN), m(SM_YVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN));
        let n = |v: i32, o: i32, s: i32| (((v - o) as i64 * 65536 + 32768) / s as i64) as i32;
        let i = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT { dx: n(x, vx, vw), dy: n(y, vy, vh), dwFlags: flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, ..Default::default() },
            },
        };
        if SendInput(&[i], size_of::<INPUT>() as i32) != 1 {
            return Err("マウス操作を送れませんでした。".into());
        }
    }
    Ok(())
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
/// 途中で失敗・中止しても、必ずボタンを離す
struct Held(bool);
impl Drop for Held {
    fn drop(&mut self) {
        if self.0 {
            let p = cursor();
            let _ = send(MOUSEEVENTF_LEFTUP, p.x, p.y);
        }
    }
}
fn game_at(h: HWND, x: i32, y: i32) -> bool {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == h }
}
fn guard(h: HWND, x: i32, y: i32) -> Res<()> {
    unsafe {
        if GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0 {
            return Err("Escキーで中止しました。".into());
        }
        let p = cursor();
        if (p.x - x).abs() > 40 || (p.y - y).abs() > 40 {
            return Err("マウスが動いたので、撮影を中止しました。".into());
        }
        if GetForegroundWindow() != h {
            return Err("別のウィンドウに切り替わったので中止しました。".into());
        }
    }
    Ok(())
}

/// ゲームが前面にあり、その場所が隠れていないときだけ1回クリックする
fn click(h: HWND, sh: &Sh, x: i32, y: i32) -> Res<()> {
    send(MOUSE_EVENT_FLAGS(0), x, y)?;
    sleep(beat(sh, 60, 1.5));
    if unsafe { GetForegroundWindow() } != h || !game_at(h, x, y) {
        return Err("ゲーム画面が隠れています。".into());
    }
    let mut held = Held(true);
    send(MOUSEEVENTF_LEFTDOWN, x, y)?;
    sleep(beat(sh, 50, 1.5));
    send(MOUSEEVENTF_LEFTUP, x, y)?;
    held.0 = false;
    Ok(())
}
fn key(vk: VIRTUAL_KEY, up: bool) {
    unsafe {
        let ki = KEYBDINPUT {
            wVk: vk,
            wScan: MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as u16,
            dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
            ..Default::default()
        };
        SendInput(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }], size_of::<INPUT>() as i32);
    }
}
/// 入力欄の明暗。文字が入ったかを前後で比べる
fn field(img: &RgbaImage, k: Kind) -> Vec<bool> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (cy, hw, hh) = detect::field(k);
    let mut v = vec![];
    for j in 0..24 {
        for i in 0..400 {
            let (x, y) = (w / 2.0 + (i as f32 / 199.5 - 1.0) * hw * h, (cy + (j as f32 / 11.5 - 1.0) * hh) * h);
            let p = img.get_pixel((x as u32).min(img.width() - 1), (y as u32).min(img.height() - 1));
            v.push(p[0] < 140);
        }
    }
    v
}
/// 「取込」を開いて、クリップボードのコードを貼り付ける。OKとキャンセルは押さない
fn paste(h: HWND, a: Area, sh: &Sh, k: Kind) -> Res<()> {
    let at = |r: f32| (r * a.h as f32) as i32;
    unsafe {
        let _ = SetForegroundWindow(h);
    }
    let wait = |ms: u64, want: Scene| -> Res<bool> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            if unsafe { GetForegroundWindow() != h || GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0 } {
                return Err("別の操作があったので中止しました。".into());
            }
            if scene_of(&full(sh)?, k) == want {
                return Ok(true);
            }
            sleep(60);
        }
        Ok(false)
    };
    if !wait(3000, Scene::Button)? {
        return Err("取込のボタンが見つかりません。".into());
    }
    // シェアの一覧が開いていると、1回目は一覧が閉じるだけのことがある。
    // そうでなければ反応が遅いだけなので、二重に押さないように長く待つ
    let mut opened = false;
    for n in 0..2 {
        let list = n == 0 && k == Kind::Coord && menu_open(&full(sh)?);
        click(h, sh, a.sx + at(import_at(k).0), a.sy + at(import_at(k).1))?;
        if list {
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(REACT) && menu_open(&full(sh)?) {
                sleep(60);
            }
        }
        opened = wait(if list { 1500 } else { REACT }, Scene::Dialog)?;
        if opened {
            break;
        }
    }
    if !opened {
        return Err("取込の小窓が開きませんでした。".into());
    }
    sleep(beat(sh, 150, 3.0));
    click(h, sh, a.sx + a.w as i32 / 2, a.sy + at(detect::field(k).0))?;
    sleep(beat(sh, 200, 4.0));
    let img = full(sh)?;
    if !detect::import_open(&img, k) || unsafe { GetForegroundWindow() } != h {
        return Err("取込の小窓が閉じました。".into());
    }
    let before = field(&img, k);
    key(VK_CONTROL, false);
    sleep(beat(sh, 30, 1.5));
    key(VK_V, false);
    sleep(beat(sh, 50, 1.5));
    key(VK_V, true);
    sleep(20);
    key(VK_CONTROL, true);
    // 二重に入らないように、貼り付けは1回だけにして、遅れて入るのを長めに待つ
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(REACT) && unsafe { GetForegroundWindow() } == h {
        sleep(80);
        let now = field(&full(sh)?, k);
        if now.iter().zip(&before).filter(|(a, b)| a != b).count() * 100 > before.len() * 3 {
            return Ok(());
        }
    }
    Err("貼り付けを確認できませんでした。".into())
}

struct Run {
    /// 回り始めの遅れを除いたドラッグ量
    px: Vec<f32>,
    end: Option<usize>,
}
fn analyse(sh: &Sh, idle: usize, min_px: i32) -> Run {
    let s = sh.lock().unwrap();
    let base = &s.shots[idle - 1].sig;
    let noise = s.shots[..idle].iter().map(|x| turn::diff(&x.sig, base)).fold(0.3, f32::max);
    let d: Vec<f32> = s.shots[idle - 1..].iter().map(|x| turn::diff(&x.sig, base)).collect();
    let px: Vec<i32> = s.shots[idle - 1..].iter().map(|x| x.px).collect();
    let end = turn::find_turn(&d, &px, noise, min_px);
    let t: Vec<f32> = s.shots[idle - 1..].iter().map(|x| (x.at - s.shots[idle - 1].at).as_secs_f32()).collect();
    let step = |v: &[Shot]| -> Vec<f32> { v.windows(2).map(|w| turn::diff(&w[0].sig, &w[1].sig)).collect() };
    let moved: Vec<f32> = std::iter::once(0.0).chain(step(&s.shots[idle - 1..])).collect();
    let seen = turn::onset(&step(&s.shots[..idle]), &moved, &px, &t);
    Run { px: turn::unlag(&d, &px, &t, noise, seen), end }
}

fn spin(h: HWND, a: Area, sh: &Sh) -> Res<(usize, Run)> {
    let at = |r: f32, n: u32| (r * n as f32) as i32;
    let (x0, x1, y) = (a.sx + at(DRAG.0, a.w), a.sx + at(DRAG.1, a.w), a.sy + at(DRAG.2, a.h));
    unsafe {
        let _ = SetForegroundWindow(h);
        let _ = BringWindowToTop(h);
    }
    sleep(700);
    let (tx, ty) = (a.sx + at(TAB.0, a.h), a.sy + at(TAB.1, a.h));
    if !game_at(h, tx, ty) {
        return Err("ゲーム画面の左上が、ほかのウィンドウに隠れています。全体が見える位置に動かしてください。".into());
    }
    for k in 0..=10 {
        if !game_at(h, x0 + (x1 - x0) * k / 10, y) {
            return Err("ゲーム画面の中央が、ほかのウィンドウに隠れているか画面の外に出ています。全体が見える位置に動かしてください。".into());
        }
    }
    need_room(sh)?;
    let min_px = at(0.1, a.w);
    send(MOUSE_EVENT_FLAGS(0), x0, y)?;
    sleep(200);
    // 前面に出すのと、開いたままのシェア一覧を閉じるのを兼ねて1回クリックする
    {
        let _held = Held(true);
        send(MOUSEEVENTF_LEFTDOWN, x0, y)?;
        sleep(beat(sh, 60, 1.5));
    }
    sleep(500);
    guard(h, x0, y)?;
    // アクセサリなどの画面ではアップになるので、服のボタンで遠景に戻す
    need_room(sh)?;
    send(MOUSE_EVENT_FLAGS(0), tx, ty)?;
    sleep(120);
    guard(h, tx, ty)?;
    {
        let _held = Held(true);
        send(MOUSEEVENTF_LEFTDOWN, tx, ty)?;
        sleep(beat(sh, 60, 1.5));
    }
    // ボタンの反応が遅れることがあるので、選ばれてから数える
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(REACT) && !tab_on(&full(sh)?, Kind::Coord) {
        guard(h, tx, ty)?;
        sleep(60);
    }
    // 立ち絵の真ん中あたり
    let cx = (BOX[0] + BOX[2]) / 2.0 * a.w as f32 / a.h as f32 - a.w as f32 / a.h as f32 / 2.0;
    let body = [cx - 0.15, cx + 0.15, 0.2, 0.9];
    if !calm(sh, body, SETTLE.as_millis() as u64, || guard(h, tx, ty), |i| detect::uneven(i, body))? {
        return Err("キャラクターの表示を確認できませんでした。立ち絵が出てから、もう一度撮影してください。".into());
    }
    send(MOUSE_EVENT_FLAGS(0), x0, y)?;
    sleep(200);
    guard(h, x0, y)?;
    let img = full(sh)?;
    if !tab_on(&img, Kind::Coord) {
        return Err("遠景に切り替えられませんでした。ゲームの左上の服のボタンを押してから、もう一度撮影してください。".into());
    }
    if !detect::is_room(&detect::scores(&img, Kind::Coord)) {
        return Err("衣装部屋が閉じたので中止しました。".into());
    }
    if menu_open(&img) {
        return Err("シェアの一覧が立ち絵に重なっています。ゲームで一覧を閉じてから、もう一度撮影してください。".into());
    }
    // 静止中の揺れを測る
    sh.lock().unwrap().rec = true;
    let t = Instant::now();
    let idle = loop {
        sleep(50);
        let n = sh.lock().unwrap().shots.len();
        if t.elapsed() >= Duration::from_millis(if n < 6 { 2500 } else { 700 }) {
            break n;
        }
    };
    // 重いゲームでは、コマが粗くならないようにゆっくり回す
    let stroke = STROKE.mul_f32((sh.lock().unwrap().gap / 0.045).clamp(1.0, 3.0));
    if idle < 3 {
        return Err("撮影の枚数が足りません。ゲームの動作が重くないか確認してください。".into());
    }
    let mut total = 0;
    for n in 0..MAX_STROKES {
        sh.lock().unwrap().rec = false;
        if n > 0 {
            if !detect::is_room(&detect::scores(&full(sh)?, Kind::Coord)) {
                return Err("撮影の途中で衣装部屋から離れたので中止しました。".into());
            }
            send(MOUSE_EVENT_FLAGS(0), x0, y)?;
            sleep(beat(sh, 120, 3.0));
        }
        guard(h, x0, y)?;
        if !game_at(h, x0, y) {
            return Err("ゲーム画面が隠れたので中止しました。".into());
        }
        let mut held = Held(true);
        send(MOUSEEVENTF_LEFTDOWN, x0, y)?;
        sleep(beat(sh, 80, 2.5));
        sh.lock().unwrap().rec = true;
        let t = Instant::now();
        let mut x = x0;
        let mut looked = Instant::now();
        while x < x1 {
            guard(h, x, y)?;
            let k = (t.elapsed().as_secs_f32() / stroke.as_secs_f32()).min(1.0);
            x = x0 + ((x1 - x0) as f32 * k) as i32;
            send(MOUSE_EVENT_FLAGS(0), x, y)?;
            sh.lock().unwrap().px = total + x - x0;
            if looked.elapsed() > Duration::from_millis(150) {
                looked = Instant::now();
                let r = analyse(sh, idle, min_px);
                if r.end.is_some() {
                    break;
                }
            }
            sleep(8);
        }
        total += x - x0;
        sleep(beat(sh, 180, 4.0)); // 動きが落ち着くまで待つ
        send(MOUSEEVENTF_LEFTUP, x, y)?;
        held.0 = false;
        let r = analyse(sh, idle, min_px);
        if r.end.is_some() || n + 1 == MAX_STROKES {
            sh.lock().unwrap().rec = false;
            return Ok((idle, r));
        }
    }
    unreachable!()
}

/// シェア画面の枠の中の人物と、エステ画面の3つの顔を撮る。戻り値は（顔, 人物）。
/// エステ画面にいるときは先にシェア画面を開く。どちらから始めても、最後はエステ画面にいる
fn still(h: HWND, a: Area, sh: &Sh) -> Res<(RgbImage, RgbImage)> {
    let at = |r: f32| (r * a.h as f32) as i32;
    unsafe {
        let _ = SetForegroundWindow(h);
        let _ = BringWindowToTop(h);
    }
    sleep(500);
    need_look(sh)?;
    let press = |x: i32, y: i32| -> Res<(i32, i32)> {
        click(h, sh, a.sx + x, a.sy + y).map_err(|_| "ゲーム画面の端が、ほかのウィンドウに隠れています。全体が見える位置に動かしてください。")?;
        Ok((a.sx + x, a.sy + y))
    };
    // 押したあとは、そのままの位置で待つ。マウスが動くか、Escキーで中止する
    let until = |(x, y): (i32, i32), ms: u64, ok: &dyn Fn(&RgbaImage) -> bool| -> Res<bool> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(ms) {
            guard(h, x, y)?;
            if ok(&full(sh)?) {
                return Ok(true);
            }
            sleep(60);
        }
        Ok(false)
    };
    let p = cursor();
    let (mut p, mut min) = ((p.x, p.y), 600);
    if !detect::is_studio(&full(sh)?) {
        p = press(at(SHARE.0), at(SHARE.1))?;
        if !until(p, 15000, &detect::is_studio)? {
            return Err("シェア画面を開けませんでした。ゲームでエステの「シェア」を開いてから、もう一度撮影してください。".into());
        }
        min = 2500;
    }
    // 人物に重なるパネルだけを閉じる。見出しを押しても閉じなければ、書かれているキーを使う
    for (right, vk) in [(false, VK_C), (true, VK_B)] {
        let (x, y, edge) = TABS[right as usize];
        let shut = |i: &RgbaImage| !detect::panel_open(i, right);
        if a.w as f32 / 2.0 - BODY_BOX[1] * a.h as f32 > edge * a.h as f32 || shut(&full(sh)?) {
            continue;
        }
        p = press(if right { a.w as i32 - at(x) } else { at(x) }, at(y))?;
        // 遅れて閉じたところへキーを送ると、また開いてしまうので長めに待つ
        if !until(p, REACT, &shut)? {
            guard(h, p.0, p.1)?;
            key(vk, false);
            sleep(beat(sh, 50, 1.5));
            key(vk, true);
            if !until(p, REACT, &shut)? {
                return Err("左右のパネルを閉じられませんでした。ゲームで [B] と [C] を押してパネルを閉じてから、もう一度撮影してください。".into());
            }
        }
    }
    let there = calm(sh, BODY_BOX, min, || guard(h, p.0, p.1), detect::figure)?;
    let img = full(sh)?;
    if !detect::is_studio(&img) {
        return Err("シェア画面が閉じたので中止しました。".into());
    }
    if !there {
        return Err("キャラクターの表示を確認できませんでした。枠の中に姿が出てから、もう一度撮影してください。".into());
    }
    let body = cut(&img, BODY_BOX);
    let look = |i: &RgbaImage| detect::is_room(&detect::scores(i, Kind::Look));
    p = press(at(BACK.0), at(BACK.1))?;
    if !until(p, 15000, &look)? {
        return Err("エステ画面に戻れませんでした。ゲームでエステ画面に戻してから、もう一度撮影してください。".into());
    }
    // 髪型などを開いていると顔が1つだけになるので、いちばん上のボタンで3つの顔が並ぶ画面にする
    if !tab_on(&full(sh)?, Kind::Look) {
        p = press(at(TAB.0), at(TAB.1))?;
        until(p, REACT, &|i| tab_on(i, Kind::Look))?;
    }
    // 画面の切り替わりと、顔の動きが落ち着くまで待つ。見るのは手前の大きな顔のあたり
    let there = calm(sh, [-0.02, 0.4, 0.1, 0.8], 2200, || guard(h, p.0, p.1), |i| detect::uneven(i, [-0.02, 0.25, 0.45, 0.8]))?;
    let img = full(sh)?;
    if !look(&img) || !tab_on(&img, Kind::Look) {
        return Err("エステ画面を確認できなかったので中止しました。左上のいちばん上のボタンを押してから、もう一度撮影してください。".into());
    }
    if !there {
        return Err("顔の表示を確認できませんでした。3つの顔が出てから、もう一度撮影してください。".into());
    }
    Ok((cut(&img, FACE_BOX), body))
}
fn cut(img: &RgbaImage, b: [f32; 4]) -> RgbImage {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = |r: f32| (w / 2.0 + r * h).clamp(0.0, w) as u32;
    let (x0, x1, y0, y1) = (x(b[0]), x(b[1]), (b[2] * h) as u32, (b[3] * h) as u32);
    let c = imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image();
    let oh = LOOK_H.min(y1 - y0);
    let c = if oh < y1 - y0 { imageops::resize(&c, (x1 - x0) * oh / (y1 - y0), oh, imageops::FilterType::Triangle) } else { c };
    image::DynamicImage::ImageRgba8(c).into_rgb8()
}

pub fn game_state() -> &'static str {
    match find_game() {
        None => "off",
        Some(h) if unsafe { IsIconic(h) }.as_bool() => "min",
        _ => "ok",
    }
}

/// ゲーム画面の位置と大きさ（左, 上, 幅, 高さ）
pub fn game_rect() -> Option<(i32, i32, i32, i32)> {
    let h = find_game().filter(|h| !unsafe { IsIconic(*h) }.as_bool())?;
    area(h).ok().map(|a| (a.sx, a.sy, a.w as i32, a.h as i32))
}
/// ゲームへフォーカスを移す。移せたら true
pub fn focus_game() -> bool {
    let Some(h) = find_game() else { return false };
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
            SwitchToThisWindow(h, true);
        }
        let _ = SetForegroundWindow(h);
        (0..100).any(|_| {
            sleep(20);
            GetForegroundWindow() == h && !IsIconic(h).as_bool()
        })
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Scene {
    /// 「取込」のボタンが見えている
    Button,
    /// 「取込」の小窓が開いている
    Dialog,
    Other,
}
fn scene_of(i: &RgbaImage, k: Kind) -> Scene {
    if detect::import_open(i, k) {
        Scene::Dialog
    } else if detect::can_import(&detect::scores(i, k)) {
        Scene::Button
    } else {
        Scene::Other
    }
}
/// 案内を出している間、ゲームの様子を見る。`go` が false を返すか、別のウィンドウに移ったら終わる。
/// 渡す値は（取込の小窓が開いているか）
pub fn follow(k: Kind, mut go: impl FnMut(bool) -> bool) {
    let Ok((h, _, sh, c)) = open() else { return };
    while unsafe { GetForegroundWindow() } == h {
        let Ok(i) = full(&sh) else { break };
        if !go(detect::field_seen(&i, k)) {
            break;
        }
        sleep(100);
    }
    let _ = c.stop();
}
pub fn scene(k: Kind) -> Scene {
    let Ok((_, _, sh, c)) = open() else { return Scene::Other };
    let r = full(&sh).map_or(Scene::Other, |i| scene_of(&i, k));
    let _ = c.stop();
    r
}
/// ウィンドウを前面に出してフォーカスを渡す。直前に入力を送ったプログラムだけが許されるので、空の入力を先に送る
pub fn raise(h: HWND) {
    for _ in 0..10 {
        unsafe {
            SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(h);
            sleep(30);
            if GetForegroundWindow() == h {
                return;
            }
        }
    }
}

type Ctl = CaptureControl<Cap, Box<dyn std::error::Error + Send + Sync>>;
fn open() -> Res<(HWND, Area, Sh, Ctl)> {
    let h = find_game().ok_or("ゲームが見つかりません。スターレゾナンスを起動してください。")?;
    if unsafe { IsIconic(h) }.as_bool() {
        return Err("ゲームが最小化されています。画面に表示してください。".into());
    }
    let a = area(h)?;
    if a.w < 640 || a.h < 360 {
        return Err("ゲーム画面が小さすぎて撮影できません。".into());
    }
    let sh: Sh = Default::default();
    let cap = |b| {
        Cap::start_free_threaded(Settings::new(
            Window::from_raw_hwnd(h.0),
            CursorCaptureSettings::WithoutCursor,
            b,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Custom(Duration::from_millis(33)),
            DirtyRegionSettings::Default,
            ColorFormat::Rgba8,
            (sh.clone(), a),
        ))
    };
    // 古いWindows 10では枠線なしを選べない
    let c = cap(DrawBorderSettings::WithoutBorder).or_else(|_| cap(DrawBorderSettings::Default))?;
    Ok((h, a, sh, c))
}

/// 撮影前の確認。操作はしない
pub fn precheck(k: Kind) -> Res<()> {
    let (_, _, sh, c) = open()?;
    let r = if k == Kind::Look { need_look(&sh) } else { need_room(&sh) };
    let _ = c.stop();
    r
}

#[cfg(debug_assertions)]
pub fn decode(b: &[u8]) -> RgbImage {
    let m = webp::Decoder::new(b).decode().unwrap();
    let c = m.len() / (m.width() * m.height()) as usize;
    RgbImage::from_fn(m.width(), m.height(), |x, y| {
        let i = (y * m.width() + x) as usize * c;
        image::Rgb([m[i], m[i + 1], m[i + 2]])
    })
}
pub fn encode(imgs: &[&RgbImage]) -> Vec<Vec<u8>> {
    let n = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 6));
    let one = |m: &RgbImage| webp::Encoder::from_rgb(m, m.width(), m.height()).encode(86.0).to_vec();
    std::thread::scope(|s| {
        let hs: Vec<_> = imgs.chunks(imgs.len().div_ceil(n).max(1)).map(|c| s.spawn(move || c.iter().map(|m| one(m)).collect::<Vec<_>>())).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// 管理者権限で起動された側の処理
pub fn helper(job: Job) -> Outcome {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if job == Job::Still {
        let r = open().and_then(|(h, a, sh, c)| {
            let back = cursor();
            let r = still(h, a, &sh);
            let _ = c.stop();
            let _ = send(MOUSE_EVENT_FLAGS(0), back.x, back.y);
            let (face, body) = r?;
            Ok(encode(&[&face, &body]))
        });
        return match r {
            // 2枚目の人物を一覧に使う
            Ok(frames) => Outcome { full_turn: true, front: 1, frames, ..Default::default() },
            Err(e) => Outcome { error: Some(e.to_string()), ..Default::default() },
        };
    }
    if matches!(job, Job::Paste | Job::PasteLook) {
        let r = open().and_then(|(h, a, sh, c)| {
            let back = cursor();
            let r = paste(h, a, &sh, if job == Job::PasteLook { Kind::Look } else { Kind::Coord });
            let _ = c.stop();
            let _ = send(MOUSE_EVENT_FLAGS(0), back.x, back.y);
            r
        });
        return Outcome { error: r.err().map(|e| e.to_string()), ..Default::default() };
    }
    // 開発版だけ：マウス操作をせず、用意した画像で撮影後の流れを確かめる
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("MIRAGE_FAKE_SHOTS").filter(|_| std::env::var_os("MIRAGE_FAKE_SPIN").is_none()) {
        focus_game();
        sleep(2500);
        let skip: usize = std::env::var("MIRAGE_FAKE_TURN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let frames: Vec<_> = (0..36).map(|i| std::fs::read(std::path::Path::new(&d).join(format!("{:02}.webp", (i + skip) % 36))).unwrap()).collect();
        let imgs: Vec<_> = frames.iter().map(|b| decode(b)).collect();
        return Outcome { full_turn: true, front: turn::front(&imgs.iter().collect::<Vec<_>>()), error: None, frames };
    }
    let r = (|| -> Res<Outcome> {
        let (h, a, sh, c) = open()?;
        let back = cursor();
        let r = spin(h, a, &sh);
        let _ = c.stop();
        let (idle, r) = r?;
        let _ = send(MOUSE_EVENT_FLAGS(0), back.x, back.y);
        let s = sh.lock().unwrap();
        let end = r.end.unwrap_or(r.px.len() - 1);
        let imgs: Vec<_> = turn::pick(&r.px, end, FRAMES).into_iter().map(|i| &s.shots[idle - 1 + i].img).collect();
        let front = if r.end.is_some() { turn::front(&imgs) } else { 0 };
        Ok(Outcome { full_turn: r.end.is_some(), front, error: None, frames: encode(&imgs) })
    })();
    r.unwrap_or_else(|e| Outcome { error: Some(e.to_string()), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn look_cut() {
        let Ok(dir) = std::env::var("LOOK_IMAGES") else { return };
        for f in ["studio_closed_25.png", "studio_closed_1280.png"] {
            let c = cut(&image::open(Path::new(&dir).join(f)).unwrap().to_rgba8(), BODY_BOX);
            assert!((c.width() as f32 / c.height() as f32 - 0.6237).abs() < 0.01, "{f}");
            // 白い点線と拡大ボタンが入っていない
            let white = |x: u32, y: u32| c.get_pixel(x, y).0.iter().all(|v| *v > 215);
            let (w, h) = c.dimensions();
            let edge = (0..h).filter(|y| white(0, *y) || white(w - 1, *y)).count() + (0..w).filter(|x| white(*x, 0)).count();
            assert_eq!(edge, 0, "{f}");
            assert!(!(0..w / 8).any(|x| (h * 9 / 10..h).any(|y| white(x, y))), "{f}");
        }
    }
    /// 人物が出ているかの見分け。背景だけの画面は、人物のところに端の背景を写して作る
    #[test]
    fn someone_there() {
        let wipe = |i: &RgbaImage, from: f32, to: [f32; 2]| {
            let (mut o, w, h) = (i.clone(), i.width() as f32, i.height() as f32);
            for y in (h * 0.05) as u32..(h * 0.95) as u32 {
                let x0 = (w / 2.0 + to[0] * h) as u32;
                for x in x0..(w / 2.0 + to[1] * h) as u32 {
                    o.put_pixel(x, y, *i.get_pixel((w / 2.0 + from * h) as u32 + (x - x0) % (h * 0.05) as u32, y));
                }
            }
            o
        };
        if let Ok(dir) = std::env::var("LOOK_IMAGES") {
            let get = |f: &str| image::open(Path::new(&dir).join(f)).unwrap().to_rgba8();
            for f in ["studio_1280.png", "studio_22.png", "studio_2560.png", "studio_27.png", "studio_closed_1280.png", "studio_closed_25.png"] {
                assert!(detect::figure(&get(f)), "{f}");
                assert!(!detect::figure(&wipe(&get(f), -0.2, [-0.14, 0.14])), "{f} 人物なし");
            }
            let face = [-0.02, 0.25, 0.45, 0.8];
            for f in ["look_1280.png", "look_1917.png", "look_3840.png"] {
                assert!(detect::uneven(&get(f), face), "{f}");
                assert!(!detect::uneven(&wipe(&get(f), 0.41, [-0.42, 0.4]), face), "{f} 顔なし");
            }
        }
        if let Ok(dir) = std::env::var("ROOM_IMAGES") {
            for f in ["ok_1280.png", "ok_1920.png", "ok_3840.png", "ok_im1.png", "ok_im3.png", "ok_im7.png"] {
                let i = image::open(Path::new(&dir).join(f)).unwrap().to_rgba8();
                let c = ((BOX[0] + BOX[2]) / 2.0 - 0.5) * i.width() as f32 / i.height() as f32;
                let b = [c - 0.15, c + 0.15, 0.2, 0.9];
                assert!(detect::uneven(&i, b), "{f}");
                assert!(!detect::uneven(&wipe(&i, c + 0.38, [c - 0.35, c + 0.37]), b), "{f} 人物なし");
            }
        }
    }
    #[test]
    fn look_faces() {
        let Ok(dir) = std::env::var("LOOK_IMAGES") else { return };
        for f in ["look_1917.png", "look_1280.png", "look_3840.png"] {
            let img = image::open(Path::new(&dir).join(f)).unwrap().to_rgba8();
            assert!(tab_on(&img, Kind::Look), "{f}");
            let c = cut(&img, FACE_BOX);
            assert!((c.width() as f32 / c.height() as f32 - 1.231).abs() < 0.01, "{f}");
        }
    }
    #[test]
    fn menu() {
        let Ok(dir) = std::env::var("ROOM_IMAGES") else { return };
        for (f, want) in [("ok_im1.png", false), ("ok_im3.png", true), ("ok_1280.png", false)] {
            let img = image::open(Path::new(&dir).join(f)).unwrap().to_rgba8();
            assert_eq!(menu_open(&img), want, "{f}");
        }
        for (f, want) in [("ok_im1.png", true), ("ok_im3.png", true), ("ok_im7.png", true), ("ok_1280.png", true), ("ok_3840.png", true), ("near_acc.png", false)] {
            let img = image::open(Path::new(&dir).join(f)).unwrap().to_rgba8();
            assert_eq!(tab_on(&img, Kind::Coord), want, "{f}");
        }
    }
}
