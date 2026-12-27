//! 衣装部屋とエステの画面かどうかを、左側にある3つの目印で判定する。
use crate::code::Kind;
use image::{GrayImage, RgbaImage, imageops};

const P: i32 = 14; // 位置ずれの許容（高さ720換算）
const PASS: f32 = 0.7;
// 目印の左上座標（高さ720換算）
type Marks = [(&'static [u8], i32, i32); 3];
const MARKS: Marks = [
    (include_bytes!("../assets/title.png"), 32, 18),
    (include_bytes!("../assets/import.png"), 28, 460),
    (include_bytes!("../assets/share.png"), 28, 540),
];
const LOOK_MARKS: Marks = [
    (include_bytes!("../assets/look_title.png"), 30, 20),
    (include_bytes!("../assets/look_import.png"), 23, 534),
    (include_bytes!("../assets/look_share.png"), 23, 626),
];

fn edges(g: &GrayImage) -> (Vec<f32>, i32, i32) {
    let (w, h) = (g.width() as i32, g.height() as i32);
    let at = |x: i32, y: i32| g.get_pixel(x.clamp(0, w - 1) as u32, y.clamp(0, h - 1) as u32)[0] as f32;
    let mut v = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let dx = at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1) - at(x - 1, y - 1) - 2.0 * at(x - 1, y) - at(x - 1, y + 1);
            let dy = at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1) - at(x - 1, y - 1) - 2.0 * at(x, y - 1) - at(x + 1, y - 1);
            v.push(dx.hypot(dy));
        }
    }
    (v, w, h)
}

fn best(a: &(Vec<f32>, i32, i32), t: &(Vec<f32>, i32, i32), x0: i32, y0: i32) -> f32 {
    let n = t.0.len() as f32;
    let tm = t.0.iter().sum::<f32>() / n;
    let tv = t.0.iter().map(|v| (v - tm).powi(2)).sum::<f32>();
    let mut top = 0f32;
    for oy in (y0 - P).max(0)..=(y0 + P).min(a.2 - t.2) {
        for ox in (x0 - P).max(0)..=(x0 + P).min(a.1 - t.1) {
            let (mut s, mut ss, mut st) = (0f32, 0f32, 0f32);
            for y in 0..t.2 {
                let ra = &a.0[((oy + y) * a.1 + ox) as usize..][..t.1 as usize];
                let rt = &t.0[(y * t.1) as usize..][..t.1 as usize];
                for (p, q) in ra.iter().zip(rt) {
                    s += p;
                    ss += p * p;
                    st += p * (q - tm);
                }
            }
            let var = ss - s * s / n;
            if var > 1.0 {
                top = top.max(st / (var * tv).sqrt());
            }
        }
    }
    top
}

/// 3つの目印の一致度（0〜1）。16:9以外に備え、高さ基準と幅基準の両方で試す。
pub fn scores(client: &RgbaImage, k: Kind) -> [f32; 3] {
    let marks = if k == Kind::Look { &LOOK_MARKS } else { &MARKS };
    let (w, h) = client.dimensions();
    let by_h = 720.0 / h as f32;
    let by_w = 1280.0 / w as f32;
    let mut tries = vec![by_h];
    if (by_w / by_h - 1.0).abs() > 0.02 {
        tries.push(by_w);
    }
    let left = imageops::crop_imm(client, 0, 0, (h / 3).min(w), h).to_image();
    let gray = imageops::grayscale(&left);
    let mut top = [0f32; 3];
    for s in tries {
        let (nw, nh) = ((gray.width() as f32 * s) as u32, (h as f32 * s).round() as u32);
        let a = edges(&imageops::resize(&gray, nw, nh, imageops::FilterType::Triangle));
        let mut r = [0f32; 3];
        for (i, (png, x, y)) in marks.iter().enumerate() {
            let t = edges(&image::load_from_memory(png).unwrap().to_luma8());
            r[i] = best(&a, &t, *x, *y);
        }
        if r.iter().sum::<f32>() > top.iter().sum::<f32>() {
            top = r;
        }
    }
    top
}

/// 遠景の衣装部屋か
pub fn is_room(s: &[f32; 3]) -> bool {
    s.iter().all(|v| *v >= PASS)
}
/// 見出しだけで見る。アップのときは髪などが「取込」「シェア」に重なるため
pub fn is_room_near(s: &[f32; 3]) -> bool {
    s[0] >= PASS
}

/// 「取込」のボタンが押せる状態か
pub fn can_import(s: &[f32; 3]) -> bool {
    s[0] >= PASS && s[1] >= PASS
}
/// 「取込」の小窓の入力欄（画面の高さに対する割合で、中央の高さと幅の半分・高さの半分）
pub fn field(k: Kind) -> (f32, f32, f32) {
    // エステは下に「QRコードを読み込む」があるぶん、入力欄が高い
    (if k == Kind::Look { 0.4485 } else { 0.4835 }, 0.34, 0.02)
}
/// 画面中央からの横位置と、上からの位置（どちらも高さに対する割合）の明るさ
fn light(img: &RgbaImage, dx: f32, y: f32) -> u32 {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let p = img.get_pixel((w / 2.0 + dx * h).clamp(0.0, w - 1.0) as u32, (y * h).min(h - 1.0) as u32);
    (p[0] as u32 + p[1] as u32 + p[2] as u32) / 3
}
/// 白い入力欄が見えているか。文字が入っていても分かるように、文字の上下の余白を見る
pub fn field_seen(img: &RgbaImage, k: Kind) -> bool {
    let y = field(k).0;
    [-0.33, -0.15, 0.15, 0.33].iter().all(|x| [-0.019, 0.019].iter().all(|d| light(img, *x, y + d) > 225))
}
/// 「取込」の小窓が開いているか。暗い窓の中の白い入力欄と、下に並ぶ2つの明るいボタンで見分ける
pub fn import_open(img: &RgbaImage, k: Kind) -> bool {
    let at = |x, y| light(img, x, y);
    field_seen(img, k)
        && [-0.33, -0.12, 0.12, 0.33].iter().all(|x| at(*x, 0.74) > 205)
        && [(-0.3, 0.40), (0.3, 0.40), (-0.3, 0.57), (0.3, 0.57), (0.0, 0.74)].iter().all(|(x, y)| at(*x, *y) < 90)
}

/// エステの「シェア」で開く撮影画面か。左上のオレンジの戻るボタンと、右下に並ぶ2つの明るいボタンで見分ける
pub fn is_studio(img: &RgbaImage) -> bool {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let at = |x: f32, y: f32| img.get_pixel(x.clamp(0.0, w - 1.0) as u32, (y * h).min(h - 1.0) as u32).0.map(i32::from);
    let grid = |x0: f32, x1: f32, y0: f32, y1: f32, ok: &dyn Fn([i32; 4]) -> bool| {
        (0..100).filter(|i| ok(at(x0 + (x1 - x0) * (i % 10) as f32 / 9.0, y0 + (y1 - y0) * (i / 10) as f32 / 9.0))).count()
    };
    let orange = |p: [i32; 4]| p[0] > 200 && p[1] < 150 && p[2] < 100 && p[0] - p[2] > 130;
    let pale = |p: [i32; 4]| p[..3].iter().all(|v| *v > 205) && p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap() < 16;
    grid(0.006 * h, 0.074 * h, 0.032, 0.074, &orange) >= 60
        && [(0.43, 0.25), (0.222, 0.042)].iter().all(|(a, b)| grid(w - a * h, w - b * h, 0.94, 0.966, &pale) >= 50)
}

/// 撮影画面の左右のパネル（左が[C]、右が[B]）が開いているか。開いていると、端に水色の縦線が出る
pub fn panel_open(img: &RgbaImage, right: bool) -> bool {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let (a, b) = if right { (w - 0.80 * h, w - 0.77 * h) } else { (0.575 * h, 0.60 * h) };
    let cyan = |x: u32, y: u32| {
        let p = img.get_pixel(x.min(img.width() - 1), y.min(img.height() - 1)).0.map(i32::from);
        p[0] > 130 && p[1] > 215 && p[2] > 215 && p[2] - p[0] > 15
    };
    (a.max(0.0) as u32..=b.max(0.0) as u32).any(|x| (0..40).filter(|i| cyan(x, ((0.2 + 0.016 * *i as f32) * h) as u32)).count() >= 24)
}

/// 範囲（中央からの左端と右端、上端、下端。高さに対する割合）を小さく縮める
fn small(img: &RgbaImage, b: [f32; 4], w: u32, h: u32) -> RgbaImage {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let x = |r: f32| (iw / 2.0 + r * ih).clamp(0.0, iw) as u32;
    let (x0, y0) = (x(b[0]), (b[2] * ih) as u32);
    let v = image::imageops::crop_imm(img, x0, y0, (x(b[1]) - x0).max(1), ((b[3] * ih) as u32 - y0).max(1));
    image::imageops::thumbnail(&*v, w, h)
}
/// 動いているかを前後で比べるための縮小画像
pub fn sig(img: &RgbaImage, b: [f32; 4]) -> Vec<u8> {
    small(img, b, 40, 48).pixels().flat_map(|p| [p[0], p[1], p[2]]).collect()
}
/// 上下になめらかな背景の前に、人物や顔が出ているか。横に並ぶ明るさのむらで見る
pub fn uneven(img: &RgbaImage, b: [f32; 4]) -> bool {
    let (w, h) = (48, 48);
    let s = small(img, b, w, h);
    let mut sum = 0.0;
    for y in 0..h {
        let v: Vec<f32> = (0..w).map(|x| s.get_pixel(x, y).0[..3].iter().map(|c| *c as f32).sum::<f32>() / 3.0).collect();
        let m = v.iter().sum::<f32>() / w as f32;
        sum += v.iter().map(|x| (x - m).powi(2)).sum::<f32>();
    }
    (sum / (w * h) as f32).sqrt() > 6.0
}
/// シェア画面の枠の中に人物が出ているか。背景に模様があるので、両端のどこにもない色が真ん中にあるかで見る
pub fn figure(img: &RgbaImage) -> bool {
    let mid = small(img, [-0.06, 0.06, 0.25, 0.78], 24, 48);
    let side = [small(img, [-0.2, -0.15, 0.16, 0.8], 10, 60), small(img, [0.15, 0.2, 0.16, 0.8], 10, 60)];
    let far = |p: &image::Rgba<u8>| side.iter().all(|s| s.pixels().all(|q| (0..3).any(|c| p[c].abs_diff(q[c]) > 28)));
    mid.pixels().filter(|p| far(p)).count() * 50 > 24 * 48
}

#[cfg(test)]
mod tests {
    use crate::code::Kind::*;
    /// LOOK_IMAGES のフォルダにある look_* / dialog_* / studio_* / room_*（ゲーム画面だけの画像）
    #[test]
    fn look_images() {
        let mut all = vec![];
        for v in ["LOOK_IMAGES", "ROOM_IMAGES"] {
            let Ok(dir) = std::env::var(v) else { return };
            all.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
        }
        for p in all {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let img = image::open(&p).unwrap().to_rgba8();
            let (s, r) = (super::scores(&img, Look), super::scores(&img, Coord));
            println!("{name} エステ{s:.2?} 衣装部屋{r:.2?}");
            assert_eq!(super::is_room(&s), name.starts_with("look"), "{name}");
            assert_eq!(super::is_room_near(&s), name.starts_with("look"), "{name}");
            assert_eq!(super::import_open(&img, Look), name.starts_with("dialog"), "{name}");
            assert_eq!(super::is_studio(&img), name.starts_with("studio"), "{name}");
            if name.starts_with("look") || name.starts_with("dialog") || name.starts_with("studio") {
                assert!(!super::is_room_near(&r) && !super::import_open(&img, Coord), "{name}");
            }
            if name.starts_with("studio") {
                let open = !name.contains("closed");
                assert_eq!([false, true].map(|r| super::panel_open(&img, r)), [open; 2], "{name}");
            }
            if name.starts_with("room") {
                assert!(super::is_room(&r), "{name}");
            }
        }
    }
    /// ROOM_IMAGES のフォルダにある ok_*.png / ng_*.png（ゲーム画面だけの画像）で判定を確かめる
    #[test]
    fn images() {
        let Ok(dir) = std::env::var("ROOM_IMAGES") else { return };
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            let img = image::open(&p).unwrap().to_rgba8();
            assert_eq!(super::import_open(&img, Coord), name.starts_with("ng_"), "{name}");
            let s = super::scores(&img, Coord);
            println!("{name} {s:.2?}");
            if !name.starts_with("near") {
                assert_eq!(super::is_room(&s), name.starts_with("ok"), "{name}");
            }
            assert_eq!(super::is_room_near(&s), !name.starts_with("ng"), "{name}");
        }
    }
}
