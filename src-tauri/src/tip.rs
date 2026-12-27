//! ゲーム画面に重ねる案内。クリックは素通しし、フォーカスも取らない。
//! 撮影はゲームのウィンドウだけを写すので、案内が立ち絵に写り込むことはない。
use std::{
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

use crate::{capture, code::Kind};

const LABEL: &str = "tip";
static TURN: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tip {
    /// 撮影中
    Film,
    /// 自動で貼り付けている間
    Busy,
    /// 貼り付け終わり。OKかキャンセルを待つ
    Ready,
    /// 小窓は開いているが、貼り付けは手でしてもらう
    Key,
    /// 「取込」のボタンの横
    Paste,
    /// 衣装部屋かエステ画面が開いていないとき
    Room,
}

pub fn build(app: &tauri::App) -> tauri::Result<()> {
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("tip.html".into()))
        .title("BPSR Wardrobe の案内")
        .inner_size(400.0, 80.0)
        .visible(false)
        .focused(false)
        .focusable(false)
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .build()?;
    w.set_ignore_cursor_events(true)
}

/// ゲーム画面の中での位置（左, 上, 幅, 高さ）。上部中央か、左下の「取込」のすぐ右
fn place(t: Tip, k: Kind, w: i32, h: i32) -> [i32; 4] {
    let f = |r: f32| (r * h as f32) as i32;
    match t {
        Tip::Paste => [f(0.098), f(capture::import_at(k).1 + 0.011) - f(0.06), f(0.30), f(0.12)],
        _ => {
            let tw = f(0.60).min(w);
            [(w - tw) / 2, f(0.008), tw, f(0.088)]
        }
    }
}

/// 貼り付けの案内を出し、ゲームの様子に合わせて片付ける。
/// 小窓が閉じたら（OKでもキャンセルでも）消し、手で「取込」を開いたら次の案内に替える
pub fn guide(app: &AppHandle, t: Tip, k: Kind) {
    show(app, t, k, 10);
    let (app, mut turn) = (app.clone(), TURN.load(Ordering::SeqCst));
    std::thread::spawn(move || {
        let (mut t, mut gone) = (t, 0);
        capture::follow(k, |open| {
            if TURN.load(Ordering::SeqCst) != turn {
                return false;
            }
            match (t, open) {
                (Tip::Paste | Tip::Room, true) => {
                    t = Tip::Key;
                    show(&app, t, k, 10);
                    turn = TURN.load(Ordering::SeqCst);
                }
                (Tip::Ready | Tip::Key, false) => gone += 1,
                _ => gone = 0,
            }
            gone < 2
        });
        if TURN.load(Ordering::SeqCst) == turn {
            hide(&app);
        }
    });
}
/// 案内を出す。`secs` を過ぎたら消す（0なら `hide` まで出したまま）
pub fn show(app: &AppHandle, t: Tip, k: Kind, secs: u64) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let (Some(win), Some((x, y, w, h))) = (app.get_webview_window(LABEL), capture::game_rect()) else { return };
    let Ok(hw) = win.hwnd() else { return };
    let name = match t {
        Tip::Film => "film",
        Tip::Busy => "busy",
        Tip::Ready => "ready",
        Tip::Key => "key",
        Tip::Paste => "paste",
        Tip::Room => "room",
    };
    let look = if k == Kind::Look { " look" } else { "" };
    // いったん空にして、同じ案内でも動きを最初から見せる
    let _ = win.eval(format!("document.body.className='';void document.body.offsetWidth;document.body.className='{name}{look}'"));
    let [l, t, tw, th] = place(t, k, w, h);
    unsafe {
        // 拡大率の違う画面へ移ると大きさが変わることがあるので、2回合わせる
        for _ in 0..2 {
            let _ = SetWindowPos(HWND(hw.0), Some(HWND_TOPMOST), x + l, y + t, tw, th, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
    if secs > 0 {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(secs));
            if TURN.load(Ordering::SeqCst) == turn {
                hide(&app);
            }
        });
    }
}
pub fn hide(app: &AppHandle) {
    TURN.fetch_add(1, Ordering::SeqCst);
    if let Some(h) = app.get_webview_window(LABEL).and_then(|w| w.hwnd().ok()) {
        unsafe {
            let _ = ShowWindow(HWND(h.0), SW_HIDE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stays_clear() {
        for (w, h) in [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440), (1920, 1200)] {
            let f = place(Tip::Film, Kind::Coord, w, h);
            assert!(f[0] >= 0 && f[0] + f[2] <= w);
            // 立ち絵の撮影範囲（上から13%より下）と、左上の服のボタンにかからない
            assert!(f[1] + f[3] < h * 13 / 100 && f[0] > h / 9, "{w}x{h}");
            for k in [Kind::Coord, Kind::Look] {
                let p = place(Tip::Paste, k, w, h);
                assert!(p[0] > h * 9 / 100 && p[1] + p[3] < h, "ボタンに重なる");
            }
        }
    }
}
