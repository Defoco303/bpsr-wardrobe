//! シェアコード（衣装は `Fashion/`、エステは `Star/` のあとに base64 + gzip）の読み取り。
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use std::io::Read;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Part {
    pub slot: u32,
    pub item: u32,
}
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Dye {
    pub item: u32,
    pub area: u8,
    // 色相・彩度・明度と推定
    pub h: u32,
    pub s: u8,
    pub v: u8,
}
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub parts: Vec<Part>,
    pub dyes: Vec<Dye>,
}

const MARK: &str = "Fashion/";
const LOOK: &str = "Star/";

/// コードの種類。使うゲーム画面が違う
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// 衣装部屋の全身コーデ
    Coord,
    /// エステの顔や髪型
    Look,
}
pub fn kind(code: &str) -> Kind {
    if code.starts_with(LOOK) { Kind::Look } else { Kind::Coord }
}

/// 文章の中からコードを探す。戻り値は（ゲームに貼る文章, コード部分）
pub fn find(text: &str) -> Option<(String, String)> {
    let (at, mark) = [MARK, LOOK].into_iter().filter_map(|m| Some((text.find(m)?, m))).min()?;
    let body: String = text[at + mark.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || "+/=".contains(*c)).collect();
    unpack(&body)?;
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let code = format!("{mark}{body}");
    let head = text[line..at].trim_start();
    Some((if head.chars().count() <= 200 { format!("{head}{code}") } else { code.clone() }, code))
}

fn unpack(body: &str) -> Option<Vec<u8>> {
    if body.len() > 20_000 {
        return None;
    }
    let raw = STANDARD.decode(body).ok()?;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&raw[..]).take(65_536).read_to_end(&mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

/// 中身の一覧。ゲームの更新で形式が変わったときは空になる（コードの保存とコピーには影響しない）
pub fn info(code: &str) -> Info {
    code.strip_prefix(MARK).and_then(unpack).and_then(|d| layout(&d)).unwrap_or_default()
}

/// セットや脚部など、部位を1つだけシェアしたコードか。7バイト目からの4バイトが部位の番号で、全身コーデでは0
pub fn is_single(code: &str) -> bool {
    let Some(d) = code.strip_prefix(MARK).and_then(unpack) else { return false };
    layout(&d).is_some() && d[7..11] != [0; 4]
}

fn layout(d: &[u8]) -> Option<Info> {
    let (a, b, c) = (*d.get(11)? as usize, *d.get(12)? as usize, *d.get(13)? as usize);
    if d.len() != 14 + a * 8 + b * 11 + c * 5 {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
    let parts = (0..a).map(|k| 14 + k * 8).map(|i| Part { slot: u(i), item: u(i + 4) }).collect();
    let dyes = (0..b).map(|k| 14 + a * 8 + k * 11).map(|i| Dye { item: u(i), area: d[i + 4], h: u(i + 5), s: d[i + 9], v: d[i + 10] }).collect();
    Some(Info { parts, dyes })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub const SAMPLE: &str = "衣装コーデをシェアしました。ゲーム内の衣装部屋でインポートして試してみてね。Fashion/H4sIAAAAAAAACnNhYGBgYmICkgycrJwXgQwzljyGS0A6QjuP4TKQLgrKYzgOpJPuZ2idANJHduQwnATSq0/nMJwB0occchn2AmkR7myGs0D6b3ouWC0jyEyGUBATbHxAKEgHozdQXB3MZAIxbe1B+llATKtQkLWMILsYQRYxgmxhPAUiQOYygixh3Aci9oMIANTMR9S6AAAA";
    #[test]
    fn reads_sample() {
        let (text, code) = find(&format!("こんにちは\n{SAMPLE}\nよろしく")).unwrap();
        assert_eq!(text, SAMPLE);
        let i = info(&code);
        assert_eq!((i.parts.len(), i.dyes.len()), (9, 5));
        assert!(i.parts.contains(&Part { slot: 711, item: 711516002 }));
        assert_eq!(i.dyes[2], Dye { item: 7130027, area: 1, h: 331, s: 39, v: 85 });
    }
    #[test]
    fn tells_single_from_whole() {
        assert!(!is_single(&find(SAMPLE).unwrap().1));
        for t in [
            "セットの配色をシェアしました。ゲーム内の衣装部屋でインポートして試してみてね。Fashion/H4sIAAAAAAAACuNmYGBgZmLay8TAwMjACKImSV/QBHMBnIHbwBsAAAA=",
            "腕部の配色をシェアしました。ゲーム内の衣装部屋でインポートして試してみてね。Fashion/H4sIAAAAAAAAChNlYGBgZmI6zsTAwMjECKKS7mdogTAjAwiEgphMIFZAKFgRAAEEfvoxAAAA",
        ] {
            assert!(is_single(&find(t).unwrap().1), "{t}");
        }
    }
    #[test]
    fn reads_look() {
        let c = "Star/H4sIAAAAAAAACvNiYGBgZGRgYGKM0hRiSHnD8GaOUcqcoEJ+BmQQamXLyBjKEMzIACT9gEw3P0ZXC1sGhrB4IOFoEchYsdaWwYhBoM2WAaTz2ltdoLEyob8ZQkMzGENDgSaEbmZA54swtF0Bap/625bBWcmOwU9DhiHI044hxc2LEWbx4n47huOb5YBG6zJwGDEEBMQxLl4txxDCoMxgZMEgZ5bCCACA/mGfwQAAAA==";
        let (text, code) = find(c).unwrap();
        assert_eq!((text.as_str(), code.as_str(), kind(&code), is_single(&code)), (c, c, Kind::Look, false));
        assert_eq!(kind(&find(SAMPLE).unwrap().1), Kind::Coord);
        assert_eq!(find(&c[..c.len() - 20]), None);
    }
    #[test]
    fn rejects_broken() {
        for t in ["", "Fashion/", "Fashion/abc", "Fashion/H4sIAAAA", "Star/", "Star/abc", "ただの文章"] {
            assert_eq!(find(t), None, "{t}");
        }
        let cut = &SAMPLE[..SAMPLE.len() - 20];
        assert_eq!(find(cut), None);
    }
}
