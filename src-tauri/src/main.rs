#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod capture;
mod code;
mod detect;
mod elevate;
mod store;
mod tip;
mod turn;

use code::Kind;
use elevate::Job;
use serde::Serialize;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use store::{Plate, Store, View};
use tauri::{AppHandle, Emitter, Manager, State, UserAttentionType, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tip::Tip;

type R<T> = Result<T, String>;
fn s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Default)]
struct App {
    busy: AtomicBool,
    mini: AtomicBool,
    /// 自分でコピーしたコード。検知の対象から外す
    mine: Mutex<String>,
}

#[derive(Serialize, Clone)]
struct Found {
    text: String,
    /// すでに登録済みなら、そのプレート
    known: Option<String>,
    kind: Kind,
}

/// ほかのウィンドウより手前に出す。裏で動いているアプリはフォーカスを奪えないことがあるので、
/// いったん「常に手前」にしてから戻し、重なりの順番だけは確実に上げる
fn front(win: &WebviewWindow) {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    let Ok(h) = win.hwnd() else { return };
    let h = HWND(h.0);
    let keep = win.state::<App>().mini.load(Ordering::SeqCst);
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let f = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, f);
        if !keep {
            let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, f);
        }
    }
    let _ = win.set_focus();
}

async fn work<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(s)?
}

#[tauri::command]
fn list(st: State<Store>) -> Vec<View> {
    st.list()
}
#[tauri::command]
fn game_state() -> &'static str {
    capture::game_state()
}
fn known(st: &Store, code: &str) -> Option<String> {
    st.list().into_iter().find(|v| v.plate.code == code).map(|v| v.plate.id)
}
fn make(name: String, text: &str) -> R<Plate> {
    let (text, code) = code::find(text).ok_or("シェアコードが正しくありません。")?;
    Ok(Plate { id: store::new_id(), name, tags: vec![], fav: false, text, code, created: store::now(), frames: 0, front: 0, shot: 0 })
}
#[tauri::command]
fn add(name: String, text: String, st: State<Store>) -> R<String> {
    let p = make(name, &text)?;
    st.put(&p).map_err(s)?;
    Ok(p.id)
}
#[tauri::command]
fn update(id: String, name: String, tags: Vec<String>, fav: bool, front: usize, st: State<Store>) -> R<()> {
    let mut p = st.get(&id).map_err(s)?;
    p.name = name.chars().take(60).collect();
    p.tags = tags.into_iter().map(|t| t.trim().chars().take(20).collect::<String>()).filter(|t| !t.is_empty()).take(10).collect();
    p.fav = fav;
    p.front = front.min(p.frames.saturating_sub(1));
    st.put(&p).map_err(s)
}
#[tauri::command]
fn remove(id: String, st: State<Store>) -> R<()> {
    st.remove(&id).map_err(s)
}
#[tauri::command]
/// コピーしてゲームへ戻り、「取込」に貼り付けるところまで進める。ゲームへ戻れなければ false
async fn copy(id: String, h: AppHandle) -> R<bool> {
    // 撮影や貼り付けの途中で重ねて押されたら、何もしない
    if h.state::<App>().busy.swap(true, Ordering::SeqCst) {
        return Ok(true);
    }
    let h2 = h.clone();
    let r = work(move || {
        let p = h.state::<Store>().get(&id).map_err(s)?;
        let k = code::kind(&p.code);
        put_clip(&h, p)?;
        if !capture::focus_game() {
            return Ok(false);
        }
        behind_game(&h);
        let t = match capture::scene(k) {
            capture::Scene::Other => Tip::Room,
            capture::Scene::Dialog => Tip::Key,
            capture::Scene::Button => {
                tip::show(&h, Tip::Busy, k, 0);
                match elevate::paste(if k == Kind::Look { Job::PasteLook } else { Job::Paste }) {
                    Ok(()) => Tip::Ready,
                    // うまくいかなければ、続きを手でできるように今の画面に合わせて案内する
                    Err(_) => match capture::scene(k) {
                        capture::Scene::Button => Tip::Paste,
                        capture::Scene::Dialog => Tip::Key,
                        capture::Scene::Other => Tip::Room,
                    },
                }
            }
        };
        tip::guide(&h, t, k);
        Ok(true)
    })
    .await;
    h2.state::<App>().busy.store(false, Ordering::SeqCst);
    r
}
/// フォーカスだけ移って自分が手前に残らないように、ゲームのすぐ後ろへ下がる（小型表示は手前のまま）
fn behind_game(h: &AppHandle) {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
    if h.state::<App>().mini.load(Ordering::SeqCst) {
        return;
    }
    if let (Some(g), Some(w)) = (capture::find_game(), h.get_webview_window("main").and_then(|w| w.hwnd().ok())) {
        unsafe {
            let _ = SetWindowPos(HWND(w.0), Some(g), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}
fn put_clip(h: &AppHandle, p: Plate) -> R<()> {
    // 開発版だけ：確認のときに、使用中のクリップボードを書き換えない
    #[cfg(debug_assertions)]
    if std::env::var_os("MIRAGE_FAKE_GAME").is_some() {
        return Ok(());
    }
    *h.state::<App>().mine.lock().unwrap() = p.code;
    // ほかのアプリがクリップボードを使用中なら少し待つ
    let mut r = Ok(());
    for _ in 0..5 {
        r = arboard::Clipboard::new().and_then(|mut c| c.set_text(p.text.clone()));
        if r.is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    r.map_err(|_| "コピーできませんでした。もう一度押してください。".into())
}
#[tauri::command]
async fn precheck(look: bool) -> R<()> {
    #[cfg(debug_assertions)]
    if std::env::var_os("MIRAGE_FAKE_SHOTS").is_some() && !look {
        return Ok(());
    }
    work(move || capture::precheck(if look { Kind::Look } else { Kind::Coord }).map_err(s)).await
}

#[derive(Serialize)]
struct Shot {
    id: String,
    full_turn: bool,
}
/// id があれば撮り直し、なければ text から新しく登録する
#[tauri::command]
async fn shoot(id: Option<String>, name: String, text: Option<String>, win: WebviewWindow) -> R<Shot> {
    let h = win.app_handle().clone();
    if h.state::<App>().busy.swap(true, Ordering::SeqCst) {
        return Err("撮影中です。".into());
    }
    let h2 = h.clone();
    let r = work(move || {
        let st = h2.state::<Store>();
        let mut p = match &id {
            Some(i) => st.get(i).map_err(s)?,
            None => make(name, &text.unwrap_or_default())?,
        };
        let k = code::kind(&p.code);
        // ゲーム画面に重ならないように、自分は引っ込む
        // 撮影役がゲームを前に出せるように、前面に出す権利を譲る
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        let _ = win.minimize();
        tip::show(&h2, Tip::Film, k, 0);
        let mut shown = false;
        let r = elevate::film(if k == Kind::Look { Job::Still } else { Job::Film }, || {
            shown = true;
            tip::hide(&h2);
            front(&win);
            win.hwnd().map_or(0, |h| h.0 as isize)
        });
        if !shown {
            tip::hide(&h2);
            front(&win);
        }
        let r = r.and_then(|g| st.adopt(&mut p, &g.frames, g.front).map(|_| g.full_turn));
        r.map(|full_turn| Shot { id: p.id, full_turn }).map_err(s)
    })
    .await;
    h.state::<App>().busy.store(false, Ordering::SeqCst);
    r
}
#[tauri::command]
async fn backup(app: AppHandle) -> R<Option<usize>> {
    work(move || {
        let Some(f) = app.dialog().file().add_filter("バックアップ", &["zip"]).set_file_name("BPSR Wardrobe.zip").blocking_save_file() else { return Ok(None) };
        app.state::<Store>().export(&f.into_path().map_err(s)?).map(Some).map_err(s)
    })
    .await
}
#[tauri::command]
async fn restore(app: AppHandle) -> R<Option<(usize, usize)>> {
    work(move || {
        let Some(f) = app.dialog().file().add_filter("バックアップ", &["zip"]).blocking_pick_file() else { return Ok(None) };
        app.state::<Store>().import(&f.into_path().map_err(s)?).map(Some).map_err(s)
    })
    .await
}
#[tauri::command]
fn mini(on: bool, win: WebviewWindow) -> R<()> {
    win.state::<App>().mini.store(on, Ordering::SeqCst);
    win.set_always_on_top(on).map_err(s)?;
    let _ = win.unmaximize();
    let (w, h) = if on { (380.0, 720.0) } else { (1080.0, 820.0) };
    win.set_size(tauri::LogicalSize::new(w, h)).map_err(s)
}

/// ゲームのシェアでコードがコピーされたら画面へ知らせる
fn watch(h: AppHandle) {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
    let mut seq = unsafe { GetClipboardSequenceNumber() };
    loop {
        std::thread::sleep(Duration::from_millis(400));
        let n = unsafe { GetClipboardSequenceNumber() };
        if n == seq {
            continue;
        }
        let Ok(t) = arboard::Clipboard::new().and_then(|mut c| c.get_text()).or_else(|e| match e {
            // 使用中のときだけ次の回でやり直す
            arboard::Error::ClipboardOccupied => Err(()),
            _ => Ok(String::new()),
        }) else {
            continue;
        };
        seq = n;
        shared(&h, &t);
    }
}
fn shared(h: &AppHandle, t: &str) {
    let Some((text, code)) = code::find(t) else { return };
    // 登録するのは全身コーデだけ。部位ごとのシェアでは何もしない
    if code::is_single(&code) {
        return;
    }
    let app = h.state::<App>();
    if app.busy.load(Ordering::SeqCst) || *app.mine.lock().unwrap() == code {
        return;
    }
    let (known, kind) = (known(&h.state::<Store>(), &code), code::kind(&code));
    let _ = h.emit("found", Found { text, known, kind });
    if let Some(w) = h.get_webview_window("main") {
        front(&w);
        let _ = w.request_user_attention(Some(UserAttentionType::Informational));
    }
}
/// クリップボードを使わずに検知後の動きを確かめる（開発版だけ）
#[tauri::command]
fn fake_share(_text: String, _app: AppHandle) {
    #[cfg(debug_assertions)]
    shared(&_app, &_text);
}

/// 作者のXを、いつも使っているブラウザで開く。開けるのはこのアドレスだけ
#[tauri::command]
fn author() -> R<()> {
    use windows::{Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}, core::w};
    // 開発版だけ：確認のたびにブラウザを開かない
    if cfg!(debug_assertions) {
        println!("author");
        return Ok(());
    }
    let r = unsafe { ShellExecuteW(None, w!("open"), w!("https://x.com/defococo"), None, None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err("ブラウザを開けませんでした。".into()) }
}

/// 0.3 までのデータを引き継ぐ。開発版は本物のデータに触れないよう、指定されたフォルダだけを使う
fn inherit(id: &str) -> std::io::Result<()> {
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let base = std::path::PathBuf::from(unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)?.to_string() }.map_err(std::io::Error::other)?);
    let old = if cfg!(debug_assertions) { std::env::var_os("MIRAGE_OLD_DIR").map(Into::into) } else { Some(base.join("jp.mirageplates.app")) };
    old.map_or(Ok(()), |o: std::path::PathBuf| store::migrate(&o, &base.join(id)))
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--capture") => return elevate::serve(capture::helper),
        Some("--register") => std::process::exit(elevate::register().is_err() as i32),
        _ => {}
    }
    let ctx: tauri::Context = tauri::generate_context!();
    if let Err(e) = inherit(&ctx.config().identifier) {
        // 空のまま始めると、消えたように見えてしまう
        use windows::{Win32::UI::WindowsAndMessaging::*, core::{HSTRING, w}};
        let m = HSTRING::from(format!("前の版で登録したデータを引き継げませんでした。データは消えていません。\nパソコンを再起動してから、もう一度開いてください。\n\n{e}"));
        unsafe { MessageBoxW(None, &m, w!("BPSR Wardrobe"), MB_ICONWARNING) };
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|h, _, _| {
            if let Some(w) = h.get_webview_window("main") {
                front(&w);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .setup(|app| {
            let base = app.path().app_local_data_dir()?;
            let _ = std::fs::remove_dir_all(base.join("jobs"));
            std::fs::create_dir_all(base.join("plates"))?;
            // フォルダを作ってから許可する（実体のパスが違う環境でも画像を読めるように）
            app.asset_protocol_scope().allow_directory(base.join("plates"), true)?;
            app.manage(Store(base.join("plates")));
            let h = app.handle().clone();
            std::thread::spawn(move || watch(h));
            tip::build(app)?;
            Ok(())
        })
        .on_window_event(|w, e| {
            // 案内のウィンドウが残っていても、本体を閉じたら終わる
            if w.label() == "main" && matches!(e, tauri::WindowEvent::Destroyed) {
                w.app_handle().exit(0);
            }
        })
        .invoke_handler(tauri::generate_handler![list, game_state, add, update, remove, copy, precheck, shoot, backup, restore, mini, author, fake_share])
        .run(ctx)
        .expect("起動に失敗しました");
}
