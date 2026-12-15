//! OCR (계획서 v2 N5): 스캔 PDF의 쪽 그림과 사진 속 글을 운영체제 기본 OCR로 읽는다 (사용량 0).
//!
//! - 윈도우: Windows.Media.Ocr (PowerShell로 부른다, 한국어 OCR 언어팩이 있어야 한다)
//! - 맥: Vision (osascript JavaScript로 부른다, macOS 13 이상이 한국어를 읽는다)
//! - 리눅스: tesseract 가 있고 kor 언어가 깔려 있을 때만
//!
//! 엔진이 없거나 실패하면 그 쪽은 "흐림"으로 두고, 필요할 때 싼 AI가 옮겨 적는다 (앱이 `harness text todo/fill`로).
//! `HARNESS_OCR=off` 로 끌 수 있다.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 이 값보다 낮은 쪽은 "흐림" — AI가 옮겨 적을 대상 (계획서 결정: 80%)
pub const LOW: f32 = 0.8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine {
    Tesseract,
    Windows,
    Vision,
}

/// 읽은 글과 품질(0~1). 실패면 None
pub type Read = Option<(String, f32)>;

pub fn engine() -> Option<Engine> {
    if std::env::var("HARNESS_OCR").map(|v| v == "off").unwrap_or(false) {
        return None;
    }
    if cfg!(windows) {
        return Some(Engine::Windows);
    }
    if cfg!(target_os = "macos") {
        return Some(Engine::Vision);
    }
    let out = Command::new("tesseract").arg("--list-langs").output().ok()?;
    let s = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    s.lines().any(|l| l.trim() == "kor").then_some(Engine::Tesseract)
}

fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// 그림 여러 장을 읽는다 (같은 길이로 돌려준다)
pub fn read_images(e: Engine, imgs: &[PathBuf]) -> Vec<Read> {
    if imgs.is_empty() {
        return vec![];
    }
    match e {
        Engine::Tesseract => imgs.iter().map(|p| tesseract(p)).collect(),
        Engine::Windows => batch_script(imgs, "ps1", WIN_PS, |script, list| {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).arg(list);
            c
        }),
        Engine::Vision => batch_script(imgs, "js", MAC_JS, |script, list| {
            let mut c = Command::new("osascript");
            c.args(["-l", "JavaScript"]).arg(script).arg(list);
            c
        }),
    }
}

fn tesseract(p: &Path) -> Read {
    let out = quiet(Command::new("tesseract").arg(p).args(["stdout", "-l", "kor+eng", "--psm", "4", "tsv"]).env("OMP_THREAD_LIMIT", "2")).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let (text, conf) = parse_tsv(&String::from_utf8_lossy(&out.stdout));
    let q = quality(&text, conf);
    Some((text, q))
}

/// tesseract tsv: 낱말(level 5)을 줄마다 모은다. 확신도는 글자 수로 가중 평균 (0~1).
/// 한글은 tsv에서 음절 묶음마다 끊겨 나온다 — 앞 낱말과의 간격이 글자 높이의 2/5보다 좁으면 붙여 쓴다.
pub fn parse_tsv(tsv: &str) -> (String, Option<f32>) {
    // 줄 → (앞 낱말 오른쪽 끝, 글)
    let mut lines: Vec<((u32, u32, u32, u32), i64, String)> = vec![];
    let (mut sum, mut n) = (0f32, 0f32);
    for l in tsv.lines().skip(1) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 12 || f[0] != "5" {
            continue;
        }
        let w = f[11].trim();
        let conf: f32 = f[10].parse().unwrap_or(-1.0);
        if w.is_empty() || conf < 0.0 {
            continue;
        }
        let num = |i: usize| f[i].parse::<i64>().unwrap_or(0);
        let key = (num(1) as u32, num(2) as u32, num(3) as u32, num(4) as u32);
        let (left, width, height) = (num(6), num(8), num(9).max(1));
        let k = w.chars().count() as f32;
        sum += conf / 100.0 * k;
        n += k;
        match lines.last_mut() {
            Some((lk, right, s)) if *lk == key => {
                // 낱말 사이 간격은 글자 높이의 0.45 안팎, 음절 사이는 0.3 아래 (실측)
                if (left - *right) * 5 > height * 2 {
                    s.push(' ');
                }
                s.push_str(w);
                *right = left + width;
            }
            _ => lines.push((key, left + width, w.to_string())),
        }
    }
    let text = lines.into_iter().map(|(_, _, s)| s).collect::<Vec<_>>().join("\n");
    (text, (n > 0.0).then(|| sum / n))
}

/// 품질: 엔진 확신도(있으면)와 "말이 되는 글자" 비율 중 낮은 값.
/// 윈도우 OCR은 확신도를 주지 않아 글자 비율만 본다 — 깨진 글자·기호가 많으면 낮아진다.
pub fn quality(text: &str, conf: Option<f32>) -> f32 {
    let cs: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if cs.is_empty() {
        return 0.0;
    }
    let mut bad = cs.iter().filter(|c| !plausible(**c)).count();
    // 한글이 대부분인 글에 섞인 영문 토막(ASS, HERE, fu…)은 대개 깨진 한글이다 — 흔한 약어만 봐준다
    let hangul = cs.iter().filter(|c| ('\u{AC00}'..='\u{D7A3}').contains(*c)).count();
    let latin = cs.iter().filter(|c| c.is_ascii_alphabetic()).count();
    if hangul > latin * 2 {
        for t in text.split(|c: char| !c.is_ascii_alphabetic()) {
            if !t.is_empty() && !COMMON.contains(&t.to_ascii_uppercase().as_str()) {
                bad += t.len();
            }
        }
    }
    let good = 1.0 - (bad.min(cs.len()) as f32 / cs.len() as f32);
    // 한 글자짜리 토막이 대부분이면 글자가 부서진 것 (숫자·기호 토막은 빼고 센다)
    let toks: Vec<&str> = text.split_whitespace().filter(|t| t.chars().any(|c| c.is_alphabetic())).collect();
    let frag = if toks.len() >= 8 { toks.iter().filter(|t| t.chars().count() == 1).count() as f32 / toks.len() as f32 } else { 0.0 };
    let shape = if frag > 0.5 { good * (1.0 - (frag - 0.5)) } else { good };
    match conf {
        Some(c) => shape.min(c),
        None => shape,
    }
}

const COMMON: &[&str] = &["PDF", "KB", "MB", "GB", "OK", "ID", "AI", "IT", "TV", "CCTV", "PC", "USB", "WIFI", "FAX", "TEL", "EMAIL", "E", "MAIL", "WWW", "COM", "HTTP", "HTTPS", "KR", "CO", "NO", "VAT", "QR", "SMS", "LED", "AM", "PM", "KG", "CM", "MM", "KM", "M", "G", "L", "ML", "A", "B", "C", "D", "X"];

fn plausible(c: char) -> bool {
    matches!(c,
        '\u{AC00}'..='\u{D7A3}'          // 한글 음절
        | '\u{4E00}'..='\u{9FFF}'        // 한자
        | 'a'..='z' | 'A'..='Z' | '0'..='9'
        | '.' | ',' | '(' | ')' | '-' | ':' | ';' | '/' | '%' | '~' | '·' | '\'' | '"' | '?' | '!'
        | '[' | ']' | '+' | '=' | '&' | '@' | '#' | '*' | '₩' | '\u{201C}' | '\u{201D}' | '\u{2018}' | '\u{2019}' | '…' | '|' | '_' | '<' | '>' | '※' | '○' | '●' | '□' | '■' | '▶' | '–' | '—' | '「' | '」' | '『' | '』' | '$')
}

fn batch_script(imgs: &[PathBuf], ext: &str, script: &str, make: impl Fn(&Path, &Path) -> Command) -> Vec<Read> {
    let d = std::env::temp_dir().join(format!("harness-ocr-{}", std::process::id()));
    let _ = fs::create_dir_all(&d);
    let sp = d.join(format!("ocr.{ext}"));
    let lp = d.join("list.txt");
    let list: String = imgs.iter().map(|p| format!("{}\n", p.to_string_lossy())).collect();
    let none = || imgs.iter().map(|_| None).collect::<Vec<Read>>();
    // PowerShell 5 는 BOM 없는 UTF-8 스크립트를 ANSI로 읽는다 — BOM을 붙인다
    if fs::write(&sp, format!("\u{FEFF}{script}")).is_err() || fs::write(&lp, format!("\u{FEFF}{list}")).is_err() {
        return none();
    }
    let out = quiet(&mut make(&sp, &lp)).output();
    let _ = fs::remove_dir_all(&d);
    let Ok(out) = out else { return none() };
    let s = String::from_utf8_lossy(&out.stdout);
    let mut v: Vec<Read> = s
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l.trim().trim_start_matches('\u{FEFF}')).ok())
        .filter(|j| j.get("ok").is_some())
        .map(|j| {
            if j["ok"] != true {
                return None;
            }
            let t = j["text"].as_str().unwrap_or("").to_string();
            let q = quality(&t, j["conf"].as_f64().map(|c| c as f32));
            Some((t, q))
        })
        .collect();
    v.resize(imgs.len(), None);
    v
}

/// Windows.Media.Ocr — 한국어 엔진이 없으면 사용자 언어 엔진으로 (글자 비율 점검이 걸러 낸다)
const WIN_PS: &str = r#"param([string]$List)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics, ContentType = WindowsRuntime]
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function Await($op, [Type]$t) { $task = $asTask.MakeGenericMethod($t).Invoke($null, @($op)); $null = $task.Wait(-1); $task.Result }
$eng = $null
try { $lang = New-Object Windows.Globalization.Language 'ko'; if ([Windows.Media.Ocr.OcrEngine]::IsLanguageSupported($lang)) { $eng = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang) } } catch {}
if ($eng -eq $null) { $eng = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }
$max = [double][Windows.Media.Ocr.OcrEngine]::MaxImageDimension
foreach ($p in (Get-Content -LiteralPath $List -Encoding UTF8)) {
  if ([string]::IsNullOrWhiteSpace($p)) { continue }
  try {
    if ($eng -eq $null) { throw 'no engine' }
    $f = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($p)) ([Windows.Storage.StorageFile])
    $s = Await ($f.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
    $d = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($s)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $w = [double]$d.PixelWidth; $h = [double]$d.PixelHeight
    $k = [Math]::Min(1.0, $max / [Math]::Max($w, $h))
    $tr = New-Object Windows.Graphics.Imaging.BitmapTransform
    $tr.ScaledWidth = [uint32][Math]::Floor($w * $k); $tr.ScaledHeight = [uint32][Math]::Floor($h * $k)
    $bmp = Await ($d.GetSoftwareBitmapAsync([Windows.Graphics.Imaging.BitmapPixelFormat]::Bgra8, [Windows.Graphics.Imaging.BitmapAlphaMode]::Premultiplied, $tr, [Windows.Graphics.Imaging.ExifOrientationMode]::RespectExifOrientation, [Windows.Graphics.Imaging.ColorManagementMode]::DoNotColorManage)) ([Windows.Graphics.Imaging.SoftwareBitmap])
    $r = Await ($eng.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult])
    $lines = @($r.Lines | ForEach-Object { $_.Text })
    $s.Dispose()
    Write-Output (ConvertTo-Json -Compress @{ ok = $true; text = ($lines -join "`n") })
  } catch {
    Write-Output '{"ok":false}'
  }
}
"#;

/// Vision VNRecognizeTextRequest (정확 모드, 한국어·영어). 결과는 위에서 아래 순서로 정렬한다
const MAC_JS: &str = r#"ObjC.import('Foundation'); ObjC.import('Vision');
function run(argv) {
  const raw = $.NSString.stringWithContentsOfFileEncodingError(argv[0], $.NSUTF8StringEncoding, null).js;
  const out = [];
  for (const p0 of raw.split('\n')) {
    const p = p0.replace(/^﻿/, '').trim();
    if (!p) continue;
    try {
      const req = $.VNRecognizeTextRequest.alloc.init;
      req.recognitionLevel = 0;
      req.usesLanguageCorrection = true;
      req.recognitionLanguages = $(['ko-KR', 'en-US']);
      const h = $.VNImageRequestHandler.alloc.initWithURLOptions($.NSURL.fileURLWithPath(p), $({}));
      if (!h.performRequestsError($([req]), null)) throw 'fail';
      const res = req.results; const rows = [];
      for (let i = 0; i < res.count; i++) {
        const o = res.objectAtIndex(i); const c = o.topCandidates(1).objectAtIndex(0);
        let y = 0, x = 0; try { y = o.boundingBox.origin.y; x = o.boundingBox.origin.x; } catch (e) {}
        rows.push({ y: y, x: x, t: c.string.js });
      }
      rows.sort((a, b) => (Math.abs(a.y - b.y) > 0.01 ? b.y - a.y : a.x - b.x));
      out.push(JSON.stringify({ ok: true, text: rows.map(r => r.t).join('\n') }));
    } catch (e) { out.push('{"ok":false}'); }
  }
  return out.join('\n');
}
"#;

// ---------------------------------------------------------------- PDF 쪽 그림 꺼내기

/// 쪽 그림 파일의 종류 (AI 옮겨 적기에 그대로 줄 수 있는 것은 png·jpg)
pub fn ai_readable(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("png" | "jpg" | "jpeg"))
}

/// 스캔 PDF의 쪽마다 가장 큰 그림을 파일로 꺼낸다: 쪽 번호 → 파일. 꺼내지 못한 쪽(JBIG2·JPX 등)은 빠진다.
pub fn pdf_page_images(doc: &lopdf::Document, pages: &[u32], dir: &Path) -> BTreeMap<u32, PathBuf> {
    let mut out = BTreeMap::new();
    let all = doc.get_pages();
    let _ = fs::create_dir_all(dir);
    for &n in pages {
        let Some(&pid) = all.get(&n) else { continue };
        let Some(s) = biggest_image(doc, pid) else { continue };
        if let Some(p) = write_image(s, &dir.join(format!("{n}"))) {
            out.insert(n, p);
        }
    }
    out
}

fn biggest_image(doc: &lopdf::Document, pid: lopdf::ObjectId) -> Option<&lopdf::Stream> {
    let (own, inherited) = doc.get_page_resources(pid).ok()?;
    let mut dicts: Vec<&lopdf::Dictionary> = own.into_iter().collect();
    dicts.extend(inherited.iter().filter_map(|id| doc.get_dictionary(*id).ok()));
    let mut best: Option<(i64, &lopdf::Stream)> = None;
    for r in dicts {
        let Ok(xo) = r.get(b"XObject") else { continue };
        let Ok((_, xo)) = doc.dereference(xo) else { continue };
        let Ok(xo) = xo.as_dict() else { continue };
        for (_, v) in xo.iter() {
            let Ok((_, o)) = doc.dereference(v) else { continue };
            let Ok(s) = o.as_stream() else { continue };
            if s.dict.get(b"Subtype").and_then(|x| x.as_name()).ok() != Some(b"Image".as_slice()) {
                continue;
            }
            let w = s.dict.get(b"Width").and_then(|x| x.as_i64()).unwrap_or(0);
            let h = s.dict.get(b"Height").and_then(|x| x.as_i64()).unwrap_or(0);
            if w * h >= 300 * 300 && best.map(|(a, _)| w * h > a).unwrap_or(true) {
                best = Some((w * h, s));
            }
        }
    }
    best.map(|(_, s)| s)
}

fn filters(s: &lopdf::Stream) -> Vec<Vec<u8>> {
    match s.dict.get(b"Filter") {
        Ok(lopdf::Object::Name(n)) => vec![n.clone()],
        Ok(lopdf::Object::Array(a)) => a.iter().filter_map(|o| o.as_name().ok().map(|n| n.to_vec())).collect(),
        _ => vec![],
    }
}

fn parms(s: &lopdf::Stream) -> Option<&lopdf::Dictionary> {
    match s.dict.get(b"DecodeParms").ok()? {
        lopdf::Object::Dictionary(d) => Some(d),
        lopdf::Object::Array(a) => a.iter().rev().find_map(|o| o.as_dict().ok()),
        _ => None,
    }
}

/// 그림 하나를 파일로: JPEG는 그대로, CCITT 팩스는 TIFF로 감싸고, 압축 풀린 화소는 PNG로
fn write_image(s: &lopdf::Stream, base: &Path) -> Option<PathBuf> {
    let f = filters(s);
    let last = f.last().map(|v| v.as_slice());
    let w = s.dict.get(b"Width").and_then(|x| x.as_i64()).ok()? as u32;
    let h = s.dict.get(b"Height").and_then(|x| x.as_i64()).ok()? as u32;
    match last {
        Some(b"DCTDecode") if f.len() == 1 => {
            let p = base.with_extension("jpg");
            fs::write(&p, &s.content).ok()?;
            Some(p)
        }
        Some(b"CCITTFaxDecode") if f.len() == 1 => {
            let d = parms(s);
            let get = |k: &[u8], def: i64| d.and_then(|d| d.get(k).ok()).and_then(|o| o.as_i64().ok()).unwrap_or(def);
            let black1 = d.and_then(|d| d.get(b"BlackIs1").ok()).and_then(|o| o.as_bool().ok()).unwrap_or(false);
            let cols = get(b"Columns", w as i64) as u32;
            let rows = match get(b"Rows", 0) {
                r if r > 0 => r as u32,
                _ => h,
            };
            let p = base.with_extension("tif");
            fs::write(&p, ccitt_tiff(&s.content, cols, rows, get(b"K", 0), black1)).ok()?;
            Some(p)
        }
        Some(b"FlateDecode" | b"LZWDecode") | None => {
            let data = s.decompressed_content().ok()?;
            let bpc = s.dict.get(b"BitsPerComponent").and_then(|x| x.as_i64()).unwrap_or(8);
            let mask = s.dict.get(b"ImageMask").and_then(|x| x.as_bool()).unwrap_or(false);
            let comps = if mask { 1 } else { color_comps(s)? };
            let invert = s.dict.get(b"Decode").and_then(|x| x.as_array()).ok().and_then(|a| a.first()).and_then(|o| o.as_float().ok().or(o.as_i64().ok().map(|i| i as f32))).map(|v| v > 0.5).unwrap_or(false);
            let png = encode_png(&data, w, h, comps, bpc as u8, invert)?;
            let p = base.with_extension("png");
            fs::write(&p, png).ok()?;
            Some(p)
        }
        _ => None,
    }
}

fn color_comps(s: &lopdf::Stream) -> Option<u8> {
    let cs = s.dict.get(b"ColorSpace").ok()?;
    let name = match cs {
        lopdf::Object::Name(n) => n.clone(),
        lopdf::Object::Array(a) => a.first()?.as_name().ok()?.to_vec(),
        _ => return None,
    };
    match name.as_slice() {
        b"DeviceGray" | b"CalGray" => Some(1),
        b"DeviceRGB" | b"CalRGB" => Some(3),
        // ICCBased 는 /N 을 봐야 하지만 대부분 1 또는 3 — 데이터 길이로 가린다 (encode_png 에서 확인)
        b"ICCBased" => Some(0),
        _ => None,
    }
}

/// 화소를 PNG로. comps=0 은 데이터 길이로 1·3 중 고른다
pub fn encode_png(data: &[u8], w: u32, h: u32, comps: u8, bpc: u8, invert: bool) -> Option<Vec<u8>> {
    let row = |c: u32| (w * c * bpc as u32).div_ceil(8) as usize;
    let comps = match comps {
        0 if data.len() >= row(3) * h as usize => 3,
        0 => 1,
        c => c,
    };
    let need = row(comps as u32) * h as usize;
    if data.len() < need || !(bpc == 8 || (bpc == 1 && comps == 1)) {
        return None;
    }
    let mut px = data[..need].to_vec();
    if invert {
        px.iter_mut().for_each(|b| *b = !*b);
    }
    let mut out = vec![];
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(if comps == 3 { png::ColorType::Rgb } else { png::ColorType::Grayscale });
        e.set_depth(if bpc == 1 { png::BitDepth::One } else { png::BitDepth::Eight });
        let mut wr = e.write_header().ok()?;
        wr.write_image_data(&px).ok()?;
    }
    Some(out)
}

/// CCITT 팩스 압축 자료를 TIFF 한 장으로 감싼다 (K<0: G4, 그 밖: G3)
pub fn ccitt_tiff(data: &[u8], cols: u32, rows: u32, k: i64, black_is_1: bool) -> Vec<u8> {
    let g4 = k < 0;
    // (태그, 종류(3=SHORT, 4=LONG), 값)
    let mut tags: Vec<(u16, u16, u32)> = vec![
        (256, 4, cols),
        (257, 4, rows),
        (258, 3, 1),
        (259, 3, if g4 { 4 } else { 3 }),
        (262, 3, if black_is_1 { 1 } else { 0 }),
        (273, 4, 0), // 자리: 자료 위치
        (277, 3, 1),
        (278, 4, rows),
        (279, 4, data.len() as u32),
    ];
    tags.push(if g4 { (293, 4, 0) } else { (292, 4, if k > 0 { 1 } else { 0 }) });
    let ifd_len = 2 + tags.len() * 12 + 4;
    let data_off = (8 + ifd_len) as u32;
    let mut b = vec![b'I', b'I', 42, 0, 8, 0, 0, 0];
    b.extend((tags.len() as u16).to_le_bytes());
    for (t, ty, v) in tags {
        let v = if t == 273 { data_off } else { v };
        b.extend(t.to_le_bytes());
        b.extend(ty.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        if ty == 3 {
            b.extend((v as u16).to_le_bytes());
            b.extend([0, 0]);
        } else {
            b.extend(v.to_le_bytes());
        }
    }
    b.extend(0u32.to_le_bytes());
    b.extend(data);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsv_lines_and_confidence() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
1\t1\t0\t0\t0\t0\t0\t0\t100\t100\t-1\t\n\
5\t1\t1\t1\t1\t1\t0\t0\t30\t20\t96\t관리\n\
5\t1\t1\t1\t1\t2\t32\t0\t10\t20\t96\t비\n\
5\t1\t1\t1\t1\t3\t52\t0\t20\t20\t90\t안내\n\
5\t1\t1\t1\t2\t1\t0\t30\t70\t20\t60\t12,000원\n";
        let (t, c) = parse_tsv(tsv);
        assert_eq!(t, "관리비 안내\n12,000원");
        let c = c.unwrap();
        assert!((c - (0.96 * 3.0 + 0.90 * 2.0 + 0.60 * 7.0) / 12.0).abs() < 1e-4, "{c}");
    }

    #[test]
    fn quality_catches_garbage() {
        let good = "관리사무소 안내문\n12월 18일(목) 오전 10시부터 소독을 실시합니다. 문의: 관리사무소 (031-123-4567)";
        assert!(quality(good, None) > 0.95);
        assert!(quality(good, Some(0.7)) <= 0.7);
        let junk = "ㅣ ㄱ 「 ~ ㅁ 의 ¶ ‡ 은 ㅅ ㄹ ° 한 ¥ ㄴ ㅇ 가";
        assert!(quality(junk, None) < LOW, "{}", quality(junk, None));
        let broken = "관 리 사 무 소 안 내 문 소 독 을 실 시";
        assert!(quality(broken, None) < LOW);
        let latin = "소독 실시 안내\n128 18월(덱| 오전 10시부터 오후 4시퍼지 AE CEE 실시합니다 부재 시에는 잔리사무소에 이\n리 연착해 주세요 HOM PARES 소독 0 DOF BT 한기한 뒤 들어가 주시기 eu.";
        assert!(quality(latin, None) < LOW, "{}", quality(latin, None));
        assert!(quality("PDF 파일과 CCTV 영상은 관리사무소 PC에 보관합니다. 문의 TEL 031-123-4567", None) > 0.95);
        assert_eq!(quality("   ", None), 0.0);
    }

    #[test]
    fn png_gray_and_bilevel() {
        let p = encode_png(&[0, 255, 128, 64], 2, 2, 1, 8, false).unwrap();
        assert_eq!(&p[1..4], b"PNG");
        // 1비트: 한 줄 3화소 → 1바이트로 채움
        assert!(encode_png(&[0b1010_0000, 0b0100_0000], 3, 2, 1, 1, true).is_some());
        // 모자란 자료는 만들지 않는다
        assert!(encode_png(&[0, 1], 2, 2, 1, 8, false).is_none());
        // ICCBased(0): 길이로 RGB 판단
        assert!(encode_png(&[0; 12], 2, 2, 0, 8, false).is_some());
    }

    #[test]
    fn tiff_header_for_g4() {
        let t = ccitt_tiff(&[1, 2, 3], 1728, 2200, -1, false);
        assert_eq!(&t[..4], &[b'I', b'I', 42, 0]);
        let n = u16::from_le_bytes([t[8], t[9]]) as usize;
        assert_eq!(n, 10);
        let tag = |i: usize| (u16::from_le_bytes([t[10 + i * 12], t[11 + i * 12]]), u32::from_le_bytes(t[18 + i * 12..22 + i * 12].try_into().unwrap()));
        assert_eq!(tag(0), (256, 1728));
        assert_eq!(tag(3).0, 259);
        assert_eq!(t[18 + 3 * 12], 4); // G4
        let off = tag(5).1 as usize;
        assert_eq!(&t[off..], &[1, 2, 3]);
    }
}
