//! 「1周して最初の向きに戻った」フレームを見つける。
use image::RgbImage;

/// d: 最初のフレームとの差, px: 累計ドラッグ量, noise: 静止中の揺れ（髪や粒子）の大きさ。
/// 差が一度大きくなったあと、十分小さくなって再び増え始めたら、その谷を1周とみなす。
pub fn find_turn(d: &[f32], px: &[i32], noise: f32, min_px: i32) -> Option<usize> {
    let (mut max, mut best): (f32, Option<usize>) = (0.0, None);
    for i in 0..d.len() {
        max = max.max(d[i]);
        if px[i] < min_px || max < noise * 3.0 {
            continue;
        }
        let limit = (max * 0.35).max(noise * 1.3);
        if d[i] <= limit && best.is_none_or(|b| d[i] < d[b]) {
            best = Some(i);
        }
        if let Some(b) = best
            && d[i] > d[b] + max * 0.15
        {
            return Some(b);
        }
    }
    None
}

/// 撮った時刻とドラッグ量に、マウスが実際に動き出した時刻を足す。
/// ボタンを押してから動かすまでは撮っていないので、間を直線で結ぶと、その間も動いていたことになってしまう
fn knots(px: &[i32], t: &[f32]) -> Vec<(f32, f32)> {
    let mut v = vec![];
    for i in 0..px.len() {
        if i > 0 && px[i] > px[i - 1] && (i == 1 || px[i - 1] == px[i - 2]) && i + 1 < px.len() && px[i + 1] > px[i] {
            // 動き出した直後の速さで、さかのぼる
            let e = (i + 3).min(px.len() - 1);
            let speed = (px[e] - px[i]) as f32 / (t[e] - t[i]).max(1e-4);
            let from = t[i] - (px[i] - px[i - 1]) as f32 / speed.max(1e-4);
            if from > t[i - 1] {
                v.push((from, px[i - 1] as f32));
            }
        }
        v.push((t[i], px[i] as f32));
    }
    v
}
/// マウスが最初に動き出した時刻
fn start(k: &[(f32, f32)]) -> Option<f32> {
    k.windows(2).find(|w| w[1].1 > w[0].1).map(|w| w[0].0)
}

/// マウスを動かしてからキャラが回り始めるまでの遅れを測り、その分だけ前のドラッグ量に付け替える。
/// これをしないと、最初の数枚が止まったままになり、ループのたびに一瞬止まって見える。
/// t: 撮った時刻（秒）, seen: `onset` で測った遅れ
pub fn unlag(d: &[f32], px: &[i32], t: &[f32], noise: f32, seen: Option<f32>) -> Vec<f32> {
    let raw: Vec<f32> = px.iter().map(|p| *p as f32).collect();
    let max = d.iter().fold(0f32, |a, b| a.max(*b));
    // 差が増え始めたところを直線で延ばし、動き出した時刻を求める
    let cross = |r: f32| {
        let v = noise + (max - noise) * r;
        let i = d.iter().position(|x| *x >= v)?;
        let k = if i > 0 && d[i] > d[i - 1] { (v - d[i - 1]) / (d[i] - d[i - 1]) } else { return None };
        Some(t[i - 1] + (t[i] - t[i - 1]) * k)
    };
    let k = knots(px, t);
    // 重いゲームでは、遅れも数コマ分まで延びる
    let slow = (t[t.len() - 1] / t.len() as f32 * 6.0).clamp(0.4, 1.0);
    let (Some(a), Some(b), Some(s)) = (cross(0.12), cross(0.3), start(&k)) else { return raw };
    let lag = (a - (b - a) * 0.12 / 0.18 - s).clamp(0.0, slow);
    // 直線で延ばす方法は、ゆっくり回すほど長く見積もりがちなので、実際に動き出した時刻を超えない
    let lag = seen.map_or(lag, |s| lag.min(s));
    let mut j = 0;
    t.iter()
        .map(|t1| {
            let want = t1 - lag;
            while j + 1 < k.len() && k[j + 1].0 <= want {
                j += 1;
            }
            if want <= t[0] || j + 1 >= k.len() {
                return if want <= t[0] { raw[0] } else { k[j].1 };
            }
            let ((t0, x0), (t1, x1)) = (k[j], k[j + 1]);
            x0 + (x1 - x0) * (want - t0) / (t1 - t0).max(1e-4)
        })
        .collect()
}

/// 実際に回り始めるまでの遅れ（秒）。隣り合うコマの差が、静止中より回転中に近くなった最初のコマで見る。
/// 静止中も同じくらい動いていて見分けがつかなければ None。
/// rest: 静止中の隣同士の差, step: 1つ前のコマとの差（先頭は使わない）
pub fn onset(rest: &[f32], step: &[f32], px: &[i32], t: &[f32]) -> Option<f32> {
    let mid = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    };
    let s = px.iter().position(|p| *p > 0)?.max(1);
    let run: Vec<usize> = (s + 1..px.len()).filter(|i| px[*i] > px[i - 1]).collect();
    let turning = mid(run.iter().map(|i| step[*i]).collect())?;
    let dt = mid(run.iter().map(|i| t[*i] - t[i - 1]).collect())?;
    let rest = mid(rest.to_vec()).unwrap_or(0.0);
    if turning < rest * 2.0 + 0.2 {
        return None;
    }
    let i = (s..step.len()).find(|i| step[*i] > (rest + turning) / 2.0)?;
    // そのコマまでに動いた分だけ、さかのぼる
    let began = t[i] - dt.min(t[i] - t[i - 1]) * (step[i] / turning).min(1.0);
    Some((began - start(&knots(px, t))?).max(0.0))
}

/// 0..end の間から、ドラッグ量が等間隔になる n 枚を選ぶ。
pub fn pick(px: &[f32], end: usize, n: usize) -> Vec<usize> {
    let total = px[end];
    (0..n)
        .map(|k| {
            let want = total * k as f32 / n as f32;
            (0..end.max(1))
                .min_by(|&a, &b| (px[a] - want).abs().total_cmp(&(px[b] - want).abs()))
                .unwrap()
        })
        .collect()
}

/// 1周のコマから、正面を向いたコマを選ぶ。撮り始めがほぼ正面か、見分けがつかないときは 0（撮り始め）のまま。
/// 顔の肌が見えるのは正面側の半周だけなので、その真ん中を求め、頭の左右がいちばん対称なコマに合わせる
pub fn front(imgs: &[&RgbImage]) -> usize {
    let n = imgs.len();
    if n < 12 {
        return 0;
    }
    const W: usize = 170;
    const H: usize = 200;
    let small: Vec<RgbImage> = imgs.iter().map(|i| image::imageops::thumbnail(*i, W as u32, H as u32)).collect();
    let px = |i: usize, x: usize, y: usize| small[i].get_pixel(x as u32, y as u32).0.map(|v| v as f32);
    // 背景は左端の色。行ごとに全コマの平均をとる
    let bg: Vec<[f32; 3]> = (0..H).map(|y| std::array::from_fn(|c| (0..n).map(|i| px(i, 1, y)[c]).sum::<f32>() / n as f32)).collect();
    let body = |p: [f32; 3], y: usize| (0..3).any(|c| (p[c] - bg[y][c]).abs() > 26.0);
    // 回転の中心と、頭の上から足元まで
    let (mut sx, mut all) = (0.0, 0.0);
    for i in 0..n {
        for y in 0..H {
            for x in (0..W).filter(|x| body(px(i, *x, y), y)) {
                sx += x as f32;
                all += 1.0;
            }
        }
    }
    if all == 0.0 {
        return 0;
    }
    let cx = ((sx / all) as usize).clamp(40, W - 40);
    let solid = |y: &usize| (0..n).map(|i| (cx - 6..cx + 6).filter(|x| body(px(i, *x, *y), *y)).count()).sum::<usize>() > n * 6;
    let (Some(top), Some(bot)) = ((0..H).find(solid), (0..H).rev().find(solid)) else { return 0 };
    let tall = bot - top;
    if tall < H / 3 {
        return 0;
    }
    let (head, half) = (top..top + tall * 26 / 100, (tall * 12 / 100).min(cx - 5).min(W - cx - 5));
    let skin = |i: usize| {
        let mut k = 0;
        for y in head.clone() {
            for x in cx - half..cx + half {
                let p = px(i, x, y);
                let d = p[0] - p[2];
                k += (body(p, y) && p[0] > 90.0 && p[0] > p[1] && p[1] > p[2] && d > p[0] * 0.08 && d < p[0] * 0.55) as usize;
            }
        }
        k as f32 / (head.len() * half * 2) as f32
    };
    let v: Vec<f32> = (0..n).map(skin).collect();
    let (lo, hi) = v.iter().fold((f32::MAX, 0f32), |a, x| (a.0.min(*x), a.1.max(*x)));
    let at = |i: usize| i as f32 / n as f32 * std::f32::consts::TAU;
    let (mut c, mut s, mut w) = (0.0, 0.0, 0.0);
    for (i, x) in v.iter().enumerate() {
        c += (x - lo) * at(i).cos();
        s += (x - lo) * at(i).sin();
        w += x - lo;
    }
    let mid = (s.atan2(c).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * n as f32).round() as usize % n;
    // 着ぐるみ、金髪、丸刈り、仮面などでは、顔と後頭部の差がはっきりしない。
    // 真後ろの半分の範囲で肌がほとんど消えるときだけ信じ、あとは撮り始めの向きに任せる
    let back = (0..=n / 4).map(|k| v[(mid + n * 3 / 8 + k) % n]).sum::<f32>() / (n / 4 + 1) as f32;
    #[cfg(test)]
    println!("  肌 最大{hi:.3} 後ろ{back:.3} まとまり{:.2}", c.hypot(s) / w.max(1e-6));
    if hi < 0.03 || back > hi * 0.3 || c.hypot(s) < w * 0.35 {
        return 0;
    }
    let skew = |i: usize| {
        (cx - 4..=cx + 4)
            .map(|m| head.clone().flat_map(|y| (0..half).map(move |k| (y, k))).map(|(y, k)| diff3(px(i, m - 1 - k, y), px(i, m + k, y))).sum::<f32>())
            .fold(f32::MAX, f32::min)
    };
    let r = n / 15;
    let best = (0..=2 * r).map(|k| (mid + n + k - r) % n).min_by(|a, b| skew(*a).total_cmp(&skew(*b))).unwrap();
    // 撮り始めが正面から30度以内なら、そのまま使う
    if best.min(n - best) * 12 <= n { 0 } else { best }
}
fn diff3(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).sum()
}

pub fn diff(a: &[u8], b: &[u8]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as f32).sum::<f32>() / a.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    // 1周 turn px。背面（半周）で差が half まで下がる衣装を模擬
    fn wave(turn: f32, half: f32, upto: i32) -> (Vec<f32>, Vec<i32>) {
        let px: Vec<i32> = (0..upto).step_by(15).collect();
        let d = px
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let t = p as f32 / turn * std::f32::consts::TAU;
                let side = t.sin().abs() * 20.0;
                let back = (1.0 - t.cos()) / 2.0 * half;
                side.max(back) + 1.5 + (i as f32 * 1.7).sin() * 0.5
            })
            .collect();
        (d, px)
    }
    /// 押してから動かすまでの間があっても、その間を遅れに数えない（1回目も、持ち替えた2回目も）
    #[test]
    fn pause_is_not_lag() {
        // 0.25秒押したままにしてから、毎秒100ずつ動かす。1秒後に持ち替えて、また0.4秒空く
        let at = |x: f32| if x < 0.25 { 0.0 } else if x < 1.25 { (x - 0.25) * 100.0 } else if x < 1.85 { 100.0 } else { 100.0 + (x - 1.85) * 100.0 };
        let mut t = vec![0.0];
        t.extend((0..15).map(|i| 0.28 + i as f32 / 15.0));
        t.extend([1.3, 1.4]);
        t.extend((0..15).map(|i| 1.9 + i as f32 / 15.0));
        let px: Vec<i32> = t.iter().map(|x| at(*x) as i32).collect();
        // 遅れなしで回るなら、向きはドラッグ量どおり
        let d: Vec<f32> = px.iter().map(|p| (*p as f32 * 0.2).min(20.0)).collect();
        let step: Vec<f32> = std::iter::once(0.0).chain(px.windows(2).map(|w| (w[1] - w[0]) as f32 * 0.5)).collect();
        let seen = onset(&[0.1; 8], &step, &px, &t);
        for (a, b) in unlag(&d, &px, &t, 0.3, seen).iter().zip(&px) {
            assert!((a - *b as f32).abs() < 4.0, "{a} と {b}（{seen:?}）");
        }
    }
    /// 回り始めの遅れを、動き出したコマから測る。静止中と見分けがつかなければ測らない
    #[test]
    fn onset_from_motion() {
        let t: Vec<f32> = (0..40).map(|i| i as f32 / 15.0).collect();
        let px: Vec<i32> = (0..40).map(|i| (i - 2).max(0) * 7).collect();
        let step: Vec<f32> = (0..40).map(|i| if i < 6 { 0.3 } else { 4.0 }).collect();
        let lag = onset(&[0.3; 8], &step, &px, &t).unwrap();
        assert!((lag - 3.0 / 15.0).abs() < 1e-3, "{lag}");
        assert!(onset(&[3.0; 8], &step, &px, &t).is_none());
    }
    #[test]
    fn finds_full_turn_not_half() {
        for turn in [700.0, 1200.0, 2400.0] {
            let (d, px) = wave(turn, 14.0, (turn * 1.4) as i32);
            let i = find_turn(&d, &px, 2.0, 300).expect("1周が見つからない");
            assert!((px[i] as f32 - turn).abs() < turn * 0.04, "{turn}: {}", px[i]);
        }
    }
    #[test]
    fn none_when_not_rotating_or_short() {
        let px: Vec<i32> = (0..3000).step_by(15).collect();
        let d: Vec<f32> = (0..px.len()).map(|i| 1.5 + (i as f32).sin() * 0.5).collect();
        assert_eq!(find_turn(&d, &px, 2.0, 300), None);
        let (d, px) = wave(1200.0, 14.0, 900);
        assert_eq!(find_turn(&d, &px, 2.0, 300), None);
    }
    // 遅れて回る立ち絵を1周撮り、選んだコマの本当の角度が等間隔になるか
    #[test]
    fn no_pause_at_loop() {
        for (lag, turn) in [(0.0, 900.0), (0.08, 900.0), (0.15, 700.0), (0.25, 1100.0)] {
            let speed = 340.0;
            // 0.6秒静止してから、1画面分ごとに持ち替えて回す
            let hand = |t: f32| {
                let (stroke, rest) = (2.6, 0.5);
                let u = (t - 0.6).max(0.0);
                let n = (u / (stroke + rest)).floor();
                (n * stroke + (u - n * (stroke + rest)).min(stroke)) * speed
            };
            let t: Vec<f32> = (0..400).map(|i| i as f32 * 0.033).collect();
            let px: Vec<i32> = t.iter().map(|t| hand(*t) as i32).collect();
            let real: Vec<f32> = t.iter().map(|t| hand(t - lag)).collect();
            let d: Vec<f32> = real.iter().enumerate().map(|(i, p)| (p / turn * std::f32::consts::PI).sin().abs() * 20.0 + 1.5 + (i as f32 * 1.7).sin() * 0.3).collect();
            let end = find_turn(&d, &px, 1.8, 200).expect("1周が見つからない");
            let step = |v: Vec<usize>| {
                let a: Vec<f32> = v.iter().map(|i| real[*i]).collect();
                (0..3).map(|i| (a[i + 1] - a[i]) / (turn / 72.0)).sum::<f32>() / 3.0
            };
            let raw: Vec<f32> = px.iter().map(|p| *p as f32).collect();
            let (old, new) = (step(pick(&raw, end, 72)), step(pick(&unlag(&d, &px, &t, 1.8, None), end, 72)));
            println!("遅れ{lag}秒 最初の3コマの動き: 前 {old:.2} → 後 {new:.2}（1が理想）");
            assert!((0.6..1.45).contains(&new), "{lag}: {new}");
        }
    }
    // SPINS のフォルダ（; 区切り。どれも正面から撮った1周）を、いろいろな向きから撮り始めたことにして試す
    #[test]
    fn finds_front() {
        let Ok(dirs) = std::env::var("SPINS") else { return };
        for d in dirs.split(';') {
            let imgs: Vec<RgbImage> = (0..72).map_while(|i| std::fs::read(format!("{d}/{i:02}.webp")).ok()).map(|b| image::imageops::thumbnail(&crate::capture::decode(&b), 340, 400)).collect();
            let n = imgs.len();
            let off: Vec<i32> = (0..n)
                .step_by(n / 12)
                .map(|s| {
                    let v: Vec<&RgbImage> = (0..n).map(|i| &imgs[(i + s) % n]).collect();
                    let a = ((front(&v) + s) % n * 360 / n) as i32;
                    if a > 180 { a - 360 } else { a }
                })
                .collect();
            println!("正面からのずれ（度） {off:?}");
            assert!(off.iter().all(|a| a.abs() <= 35), "{d}");
        }
    }
    // 髪や毛の色を変えて別のキャラに見立てる。自信がなければ撮り始めのまま、選ぶなら正面であること
    #[test]
    fn front_is_right_or_untouched() {
        let Ok(dirs) = std::env::var("SPINS") else { return };
        let d = dirs.split(';').next().unwrap();
        let base: Vec<RgbImage> = (0..36).map_while(|i| std::fs::read(format!("{d}/{i:02}.webp")).ok()).map(|b| image::imageops::thumbnail(&crate::capture::decode(&b), 170, 200)).collect();
        let n = base.len();
        for (name, tint, all) in [("金髪", [1.0, 0.86, 0.6], false), ("茶髪", [0.7, 0.5, 0.36], false), ("白髪", [0.85, 0.85, 0.86], false), ("黒髪", [0.25, 0.24, 0.26], false), ("着ぐるみ", [0.95, 0.85, 0.78], true), ("仮面", [0.8, 0.8, 0.82], false)] {
            let imgs: Vec<RgbImage> = base
                .iter()
                .map(|m| {
                    let mut m = m.clone();
                    for (_, y, p) in m.enumerate_pixels_mut() {
                        let [r, g, b] = p.0.map(|v| v as f32);
                        // ピンクの髪、または（着ぐるみは）頭の色つき部分すべて
                        let hair = name != "仮面" && r > g + 12.0 && b > g + 4.0;
                        // 仮面は、耳の下から首の上までの肌を灰色にする
                        if name == "仮面" && (32..52).contains(&y) && r > g && g > b {
                            p.0 = tint.map(|t: f32| (r * t) as u8);
                        }
                        if hair || (all && y < 65 && (r - b).abs().max((r - g).abs()) > 8.0) {
                            let l = r.max(b);
                            p.0 = tint.map(|t: f32| (l * t) as u8);
                        }
                    }
                    m
                })
                .collect();
            let r: Vec<String> = (0..n)
                .step_by(3)
                .map(|s| {
                    let f = front(&(0..n).map(|i| &imgs[(i + s) % n]).collect::<Vec<_>>());
                    let a = ((f + s) % n * 360 / n) as i32;
                    let a = if a > 180 { a - 360 } else { a };
                    assert!(f == 0 || a.abs() <= 35, "{name}: {a}度を正面と誤った");
                    if f == 0 { "そのまま".into() } else { format!("{a}度") }
                })
                .collect();
            println!("{name} {r:?}");
        }
    }
    #[test]
    fn picks_even_steps() {
        let px: Vec<f32> = (0..=720).step_by(5).map(|p| p as f32).collect();
        let v = pick(&px, px.len() - 1, 36);
        assert_eq!(v.len(), 36);
        assert!(v.windows(2).all(|w| px[w[1]] - px[w[0]] == 20.0));
    }
}
