//! 管理者権限の撮影役（同じexeの `--capture`）の起動と、結果の受け渡し。
//!
//! インストール時に「最上位の特権で実行」のタスクを1つ登録しておき、撮影のときはそれを動かす。
//! これでWindowsの許可画面はインストール時の1回で済む。タスクがない環境では毎回許可を求める。
//! 結果はパイプで受け取る。管理者権限の側ではファイルを書かない。
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStringExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION},
        System::{Pipes::*, SystemInformation::GetSystemDirectoryW, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::{GetWindowThreadProcessId, SW_HIDE}},
    },
    core::{HSTRING, PCWSTR, w},
};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const TASK: &str = "BPSR Wardrobe Capture";
const PIPE: &str = if cfg!(debug_assertions) { r"\\.\pipe\bpsr-wardrobe-dev" } else { r"\\.\pipe\bpsr-wardrobe-capture" };
const MAX_FRAMES: u32 = 100;
const MAX_BYTES: u32 = 4_000_000;

/// 撮影役に頼む仕事。これ以外は受け付けない
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Job {
    Film = 1,
    Paste = 2,
    /// エステの人物と3つの顔を1枚ずつ撮る
    Still = 3,
    PasteLook = 4,
}

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Outcome {
    /// 1周を見つけられたか
    pub full_turn: bool,
    /// 正面を向いたコマの番号
    #[serde(default)]
    pub front: usize,
    pub error: Option<String>,
    #[serde(skip)]
    pub frames: Vec<Vec<u8>>,
}

fn put(w: &mut impl Write, b: &[u8]) -> io::Result<()> {
    w.write_all(&(b.len() as u32).to_le_bytes())?;
    w.write_all(b)
}
fn num(r: &mut impl Read, max: u32) -> io::Result<u32> {
    let mut n = [0; 4];
    r.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n);
    if n > max { Err(io::ErrorKind::InvalidData.into()) } else { Ok(n) }
}
fn take(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut b = vec![0; num(r, MAX_BYTES)? as usize];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn send(w: &mut impl Write, o: &Outcome) -> io::Result<()> {
    put(w, &serde_json::to_vec(o)?)?;
    w.write_all(&(o.frames.len() as u32).to_le_bytes())?;
    o.frames.iter().try_for_each(|f| put(w, f))
}
fn receive(r: &mut impl Read) -> io::Result<Outcome> {
    let mut o: Outcome = serde_json::from_slice(&take(r)?)?;
    for _ in 0..num(r, MAX_FRAMES)? {
        o.frames.push(take(r)?);
    }
    Ok(o)
}

/// 撮影役の側。アプリが待っているときだけ `job` を行う
pub fn serve(work: impl FnOnce(Job) -> Outcome) {
    // 相手がこちらの権限を借りられないようにして接続する
    let open = std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION.0).open(PIPE);
    if let Ok(mut p) = open {
        let mut j = [0];
        let job = match p.read_exact(&mut j).map(|_| j[0]) {
            Ok(1) => Job::Film,
            Ok(2) => Job::Paste,
            Ok(3) => Job::Still,
            Ok(4) => Job::PasteLook,
            _ => return,
        };
        let o = work(job);
        let _ = send(&mut p, &o);
        flush(&p);
        // アプリがウィンドウを出したら、フォーカスを渡す。管理者権限のゲームが前にいると、アプリ自身では取れない
        let mut b = [0; 8];
        if p.read_exact(&mut b).is_ok() {
            let h = HWND(i64::from_le_bytes(b) as isize as *mut _);
            let (mut app, mut own) = (0, 0);
            unsafe {
                let _ = GetNamedPipeServerProcessId(HANDLE(p.as_raw_handle()), &mut app);
                GetWindowThreadProcessId(h, Some(&mut own));
            }
            // 手前に出すのは、結果を渡した相手のウィンドウだけ
            if app != 0 && app == own {
                crate::capture::raise(h);
            }
        }
    }
}
/// 相手が読み終わるまで待つ
fn flush(p: &File) {
    unsafe {
        let _ = windows::Win32::Storage::FileSystem::FlushFileBuffers(HANDLE(p.as_raw_handle()));
    }
}

struct Pipe(File);
impl Pipe {
    fn new() -> Res<Self> {
        let h = unsafe {
            CreateNamedPipeW(&HSTRING::from(PIPE), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 65536, 0, None)
        };
        if h.is_invalid() {
            return Err("撮影の準備ができませんでした。少し待ってから、もう一度試してください。".into());
        }
        Ok(Pipe(unsafe { File::from_raw_handle(h.0) }))
    }
    /// `alive` が false になるまで接続を待つ
    fn wait(&self, alive: impl Fn(Duration) -> bool) -> bool {
        let h = HANDLE(self.0.as_raw_handle());
        let t = Instant::now();
        loop {
            let e = unsafe { ConnectNamedPipe(h, None) }.err().map(|e| e.code());
            if e == Some(ERROR_PIPE_CONNECTED.to_hresult()) {
                return unsafe { SetNamedPipeHandleState(h, Some(&PIPE_WAIT), None, None) }.is_ok();
            }
            if !alive(t.elapsed()) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// 撮影する。`ready` は終わったところで呼ぶ。自分のウィンドウを出して、その番号を返す
pub fn film(job: Job, ready: impl FnOnce() -> isize) -> Res<Outcome> {
    let mut p = Pipe::new()?;
    if !(start() && p.wait(|t| t < Duration::from_secs(20))) {
        let proc = ask()?;
        let ok = p.wait(|t| t < Duration::from_secs(20) && unsafe { WaitForSingleObject(proc, 0) } == WAIT_TIMEOUT);
        unsafe {
            let _ = CloseHandle(proc);
        }
        if !ok {
            return Err("撮影を始められませんでした。もう一度試してください。".into());
        }
    }
    let o = order(&mut p.0, job, ready).map_err(|_| "撮影が途中で終わりました。もう一度試してください。")?;
    match o.error {
        Some(e) => Err(e.into()),
        None if o.frames.is_empty() => Err("画像を受け取れませんでした。もう一度試してください。".into()),
        None => Ok(o),
    }
}
/// 「取込」に貼り付ける。タスクが使えないときは、許可画面を出さずにあきらめる
pub fn paste(job: Job) -> Res<()> {
    let mut p = Pipe::new()?;
    if !(start() && p.wait(|t| t < Duration::from_secs(15))) {
        return Err("貼り付けを始められませんでした。".into());
    }
    match order(&mut p.0, job, || 0)?.error {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}
fn order(p: &mut File, job: Job, ready: impl FnOnce() -> isize) -> io::Result<Outcome> {
    p.write_all(&[job as u8])?;
    let o = receive(p)?;
    if p.write_all(&(ready() as i64).to_le_bytes()).is_ok() {
        flush(p);
    }
    Ok(o)
}

fn start() -> bool {
    // 開発版だけ：模擬撮影では、インストール済みのタスクを使わず自分を起動する
    #[cfg(debug_assertions)]
    if std::env::var_os("MIRAGE_FAKE_SHOTS").is_some() {
        return Command::new(std::env::current_exe().unwrap()).arg("--capture").spawn().is_ok();
    }
    schtasks(&["/run", "/tn", TASK])
}

/// 許可画面を出して起動する（タスクが使えないとき）
fn ask() -> Res<HANDLE> {
    let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: w!("--capture"),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut i) } {
        Ok(()) => Ok(i.hProcess),
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Err("Windowsの許可画面で「いいえ」が選ばれたので、撮影しませんでした。".into()),
        Err(e) => Err(format!("撮影を始められませんでした。({e})").into()),
    }
}

fn schtasks(args: &[&str]) -> bool {
    let mut b = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    let exe = PathBuf::from(std::ffi::OsString::from_wide(&b[..n])).join("schtasks.exe");
    Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW.0).output().is_ok_and(|o| o.status.success())
}

fn xml(user: &str, exe: &str) -> String {
    let e = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>BPSR Wardrobeの撮影と貼り付け。アプリで操作したときだけ動きます。</Description></RegistrationInfo>
  <Triggers />
  <Principals><Principal id="Author"><UserId>{}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <ExecutionTimeLimit>PT2M</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{}</Command><Arguments>--capture</Arguments></Exec></Actions>
</Task>"#,
        e(user),
        e(exe)
    )
}

/// インストーラーから管理者権限で呼ばれる
pub fn register() -> Res<()> {
    let exe = std::env::current_exe()?;
    // 誰でも書き換えられる場所のexeを、管理者権限のタスクにしない
    let pf = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None) }?;
    let pf = PathBuf::from(unsafe { pf.to_string() }?);
    if !exe.starts_with(&pf) {
        return Err("Program Files にインストールされていません。".into());
    }
    let user = format!("{}\\{}", std::env::var("USERDOMAIN")?, std::env::var("USERNAME")?);
    let f = exe.with_file_name("task.xml");
    let text: Vec<u8> = std::iter::once(0xfeff).chain(xml(&user, &exe.to_string_lossy()).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(&f, text)?;
    let ok = schtasks(&["/create", "/tn", TASK, "/xml", &f.to_string_lossy(), "/f"]);
    let _ = std::fs::remove_file(f);
    if ok { Ok(()) } else { Err("タスクを登録できませんでした。".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pipe_roundtrip() {
        let mut p = Pipe::new().unwrap();
        assert!(!p.wait(|t| t < Duration::from_millis(100)), "誰もつながないのに接続した");
        let t = std::thread::spawn(|| serve(|j| Outcome { full_turn: j == Job::Film, front: 5, error: None, frames: (0..72).map(|i| vec![i as u8; 90_000]).collect() }));
        assert!(p.wait(|t| t < Duration::from_secs(5)));
        p.0.write_all(&[Job::Film as u8]).unwrap();
        let o = receive(&mut p.0).unwrap();
        assert!(o.full_turn && o.front == 5 && o.frames.len() == 72 && o.frames[71] == vec![71; 90_000]);
        // ウィンドウの番号を受け取れなくても、撮影役は終わる
        drop(p);
        t.join().unwrap();
        // アプリが待っていないときは何もしない
        serve(|_| panic!("呼ばれてはいけない"));
    }
    #[test]
    fn task_xml() {
        let x = xml("PC\\A&B", r"C:\Program Files\BPSR Wardrobe\bpsr-wardrobe.exe");
        assert!(x.contains("A&amp;B"));
        if let Ok(f) = std::env::var("TASK_XML") {
            let me = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap(), std::env::var("USERNAME").unwrap());
            std::fs::write(f, xml(&me, r"C:\Program Files\BPSR Wardrobe\bpsr-wardrobe.exe")).unwrap();
        }
    }
}
