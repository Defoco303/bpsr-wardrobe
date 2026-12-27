//! プレートの保存。1プレート = plates/<id>/ に plate.json と連番画像。
use crate::code::{self, Info};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Plate {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub fav: bool,
    /// ゲームに貼り付ける文章
    pub text: String,
    pub code: String,
    pub created: u64,
    #[serde(default)]
    pub frames: usize,
    /// 正面のコマ。サムネと回転の始まりに使う
    #[serde(default)]
    pub front: usize,
    /// 撮り直しで画像の読み込みを更新するための番号
    #[serde(default)]
    pub shot: u64,
}
#[derive(Serialize)]
pub struct View {
    #[serde(flatten)]
    pub plate: Plate,
    pub info: Info,
    pub kind: code::Kind,
    pub dir: String,
}

pub struct Store(pub PathBuf);

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
pub fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{:x}{:02x}", now(), N.fetch_add(1, Ordering::Relaxed) & 0xff)
}
fn good_id(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}
fn good_frame(n: &str) -> bool {
    n.len() == 7 && n.ends_with(".webp") && n.as_bytes()[..2].iter().all(u8::is_ascii_digit)
}

/// 0.3 までの保存フォルダを、新しい名前に引き継ぐ。すでに新しいほうを使っていれば何もしない
pub fn migrate(old: &Path, new: &Path) -> io::Result<()> {
    if !old.join("plates").is_dir() || new.join("plates").exists() {
        return Ok(());
    }
    // 前の版が閉じた直後は、まだファイルが使用中のことがある
    for _ in 0..20 {
        if new.exists() {
            break;
        }
        if fs::rename(old, new).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // 名前を変えられなければ写す。途中で止まっても半端に使わないよう、写し終えてから本来の名前にする。元は残す
    let tmp = new.join("plates.tmp");
    let _ = fs::remove_dir_all(&tmp);
    copy_dir(&old.join("plates"), &tmp)?;
    fs::rename(tmp, new.join("plates"))
}
fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()))?;
        } else {
            fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

impl Store {
    pub fn dir(&self, id: &str) -> Res<PathBuf> {
        if !good_id(id) {
            return Err("登録データの番号が正しくありません。".into());
        }
        Ok(self.0.join(id))
    }
    pub fn get(&self, id: &str) -> Res<Plate> {
        let mut p: Plate = serde_json::from_slice(&fs::read(self.dir(id)?.join("plate.json"))?)?;
        p.id = id.into();
        Ok(p)
    }
    pub fn put(&self, p: &Plate) -> Res<()> {
        let d = self.dir(&p.id)?;
        fs::create_dir_all(&d)?;
        fs::write(d.join("plate.tmp"), serde_json::to_vec_pretty(p)?)?;
        Ok(fs::rename(d.join("plate.tmp"), d.join("plate.json"))?)
    }
    pub fn view(&self, plate: Plate) -> View {
        View { info: code::info(&plate.code), kind: code::kind(&plate.code), dir: self.0.join(&plate.id).to_string_lossy().into(), plate }
    }
    pub fn list(&self) -> Vec<View> {
        let mut v: Vec<_> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| self.get(&e.file_name().to_string_lossy()).ok())
            .map(|p| self.view(p))
            .collect();
        v.sort_by(|a, b| b.plate.created.cmp(&a.plate.created));
        v
    }
    pub fn remove(&self, id: &str) -> Res<()> {
        Ok(fs::remove_dir_all(self.dir(id)?)?)
    }
    /// 撮り終えた画像をプレートへ入れる。全部書けてから差し替える
    pub fn adopt(&self, p: &mut Plate, frames: &[Vec<u8>], front: usize) -> Res<()> {
        let d = self.dir(&p.id)?;
        fs::create_dir_all(&d)?;
        for (i, b) in frames.iter().enumerate() {
            fs::write(d.join(format!("{i:02}.tmp")), b)?;
        }
        for i in 0..frames.len() {
            fs::rename(d.join(format!("{i:02}.tmp")), d.join(format!("{i:02}.webp")))?;
        }
        p.frames = frames.len();
        p.front = front.min(frames.len().saturating_sub(1));
        p.shot = now();
        self.put(p)
    }

    pub fn export(&self, to: &Path) -> Res<usize> {
        let tmp = to.with_extension("tmp");
        let mut z = zip::ZipWriter::new(io::BufWriter::new(fs::File::create(&tmp)?));
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let all = self.list();
        for v in &all {
            let p = &v.plate;
            z.start_file(format!("{}/plate.json", p.id), o)?;
            z.write_all(&serde_json::to_vec_pretty(p)?)?;
            for i in 0..p.frames {
                let n = format!("{i:02}.webp");
                if let Ok(b) = fs::read(self.dir(&p.id)?.join(&n)) {
                    z.start_file(format!("{}/{n}", p.id), o)?;
                    z.write_all(&b)?;
                }
            }
        }
        z.finish()?.flush()?;
        fs::rename(tmp, to)?;
        Ok(all.len())
    }
    /// 戻り値は（追加した数, すでにあった数）。今あるプレートは上書きしない
    pub fn import(&self, from: &Path) -> Res<(usize, usize)> {
        const BAD: &str = "このファイルはバックアップとして読み込めませんでした。";
        let mut z = zip::ZipArchive::new(io::BufReader::new(fs::File::open(from)?)).map_err(|_| BAD)?;
        let ids: Vec<String> = z.file_names().filter_map(|n| n.strip_suffix("/plate.json")).filter(|i| good_id(i)).map(Into::into).collect();
        if ids.is_empty() {
            return Err(BAD.into());
        }
        let (mut add, mut skip) = (0, 0);
        for id in ids {
            let mut json = Vec::new();
            z.by_name(&format!("{id}/plate.json"))?.take(100_000).read_to_end(&mut json)?;
            let mut p: Plate = serde_json::from_slice(&json).map_err(|_| BAD)?;
            let (text, code) = code::find(&p.text).ok_or(BAD)?;
            (p.id, p.text, p.code) = (id.clone(), text, code);
            if self.dir(&id)?.exists() {
                skip += 1;
                continue;
            }
            fs::create_dir_all(self.dir(&id)?)?;
            let mut n = 0;
            while n < p.frames.min(100) {
                let name = format!("{n:02}.webp");
                let Ok(f) = z.by_name(&format!("{id}/{name}")) else { break };
                let mut b = Vec::new();
                f.take(3_000_000).read_to_end(&mut b)?;
                if !good_frame(&name) || !b.starts_with(b"RIFF") {
                    break;
                }
                fs::write(self.dir(&id)?.join(name), b)?;
                n += 1;
            }
            p.frames = n;
            self.put(&p)?;
            add += 1;
        }
        Ok((add, skip))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_old_folder() {
        let base = std::env::temp_dir().join(format!("wardrobe-test-{}", new_id()));
        let put = |d: &Path, id: &str, v: &str| {
            fs::create_dir_all(d.join("plates").join(id)).unwrap();
            fs::write(d.join("plates").join(id).join("plate.json"), v).unwrap();
        };
        let get = |d: &Path, id: &str| fs::read_to_string(d.join("plates").join(id).join("plate.json")).ok();
        // 名前を変えるだけで済むとき
        let (old, new) = (base.join("a-old"), base.join("a-new"));
        put(&old, "aa", "1");
        fs::write(old.join("other"), "設定").unwrap();
        migrate(&old, &new).unwrap();
        assert!(get(&new, "aa").as_deref() == Some("1") && new.join("other").exists() && !old.exists());
        // 2回目や、両方あるときは、新しいほうに触らない
        put(&old, "aa", "古い");
        migrate(&old, &new).unwrap();
        assert!(get(&new, "aa").as_deref() == Some("1") && get(&old, "aa").as_deref() == Some("古い"));
        // 前の版が使用中で動かせないときは写し、元は残す
        let (old, new) = (base.join("b-old"), base.join("b-new"));
        put(&old, "bb", "2");
        let lock = fs::File::open(old.join("plates/bb/plate.json")).unwrap();
        migrate(&old, &new).unwrap();
        assert!(get(&new, "bb").as_deref() == Some("2") && get(&old, "bb").as_deref() == Some("2"));
        drop(lock);
        // 初めて使う人には何もしない
        migrate(&base.join("none"), &base.join("c-new")).unwrap();
        assert!(!base.join("c-new").exists());
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn backup_roundtrip() {
        let base = std::env::temp_dir().join(format!("mirage-test-{}", new_id()));
        let (a, b) = (Store(base.join("a")), Store(base.join("b")));
        fs::create_dir_all(&b.0).unwrap();
        let img = image::RgbImage::from_pixel(40, 40, image::Rgb([200, 40, 90]));
        let shots = crate::capture::encode(&[&img; 72]);
        let (text, code) = code::find(code::tests::SAMPLE).unwrap();
        let mut p = Plate { id: new_id(), name: "試し".into(), tags: vec!["夏".into()], fav: true, text, code, created: now(), frames: 0, front: 0, shot: 0 };
        a.adopt(&mut p, &shots, 0).unwrap();
        let zip = base.join("x.zip");
        assert_eq!(a.export(&zip).unwrap(), 1);
        assert_eq!(b.import(&zip).unwrap(), (1, 0));
        assert_eq!(b.import(&zip).unwrap(), (0, 1));
        let v = &b.list()[0];
        assert_eq!((v.plate.name.as_str(), v.plate.frames, v.info.parts.len()), ("試し", 72, 9));
        assert!(b.dir(&p.id).unwrap().join("71.webp").exists());
        a.remove(&p.id).unwrap();
        assert!(a.list().is_empty());
        assert!(a.dir("../x").is_err());
        fs::write(&zip, b"nope").unwrap();
        assert!(b.import(&zip).is_err());
        fs::remove_dir_all(base).unwrap();
    }
}
