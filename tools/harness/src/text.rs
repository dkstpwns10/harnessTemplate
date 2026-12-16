//! 문서 텍스트 층 (계획서 v2 N4): PDF·엑셀·워드·한글(hwpx)·파워포인트를 코드로 텍스트로 바꿔
//! `.harness/text/<원본 경로>.txt`에 두고, AI는 평소 원본 대신 이것을 읽는다 (원본을 열면 페이지·그림까지 읽어 비싸다).
//!
//! - `harness text sync [--json]`: 폴더 전체에서 새로 생기거나 바뀐 문서만 바꾼다 (앱이 폴더를 열 때 등).
//! - `harness text peek [--max N] [--chars N] [--json]`: 문서 몇 개의 앞부분 (파일 이름 없이 — 첫 규칙 만들기용).
//! - `harness hook guard-read`: AI가 원본 문서를 열려 하면 그 파일만 바로 바꾸고, 읽기 대상을 텍스트로 바꿔치기한다.
//!   같은 세션에서 같은 파일을 한 번 더 열면 원본을 연다 (숫자·표를 옮겨 적거나 모양이 필요할 때).
//!
//! - 스캔 PDF 쪽과 그림(png·jpg·tif·bmp)은 운영체제 OCR로 읽는다 (N5, `ocr.rs`). 쪽마다 품질을 재서
//!   80% 아래는 "흐림"으로 두고, AI가 그 파일을 처음 열 때 `wanted`에 적는다 → 앱이 싼 모델로 옮겨 적어
//!   `harness text fill`로 넣는다 (`harness text todo`가 할 일 목록). 쪽마다 결과는 `<원본>.pages.json`에 남아
//!   OCR이 시간 한도(기본 60초)에 걸려도 다음 sync가 이어서 한다.
//!
//! 목록: `.harness/text/index.tsv` — 경로, 크기, 수정 시각, 방법, 상태(ok·part·wait·empty·fail·big), 글자 수, 흐린 쪽.
//! 원본 크기·수정 시각이 목록과 같으면 다시 바꾸지 않는다.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const DIR: &str = ".harness/text";
const INDEX: &str = ".harness/text/index.tsv";
const OPENED: &str = ".harness/state/text-opened";
const WANTED: &str = ".harness/text/wanted";
const LOCK: &str = ".harness/text/.lock";
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "tif", "tiff", "bmp"];
/// 이보다 작은 그림은 아이콘·장식으로 보고 읽지 않는다
const MIN_IMAGE: u64 = 10 * 1024;
const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_ROWS: usize = 2000;
const MAX_DOCS: usize = 5000;
const SKIP_DIRS: &[&str] = &["node_modules", "target", "__pycache__", "venv", "dist", "build", KEEP_DIR];
/// 처음 파일 보관 폴더 (사용자에게 보이는 곳, N6)
pub const KEEP_DIR: &str = "_보관";
const KEEP_FIRST: &str = "_보관/처음";
/// 한 대화 안에서 쌓는 글 버전 수 (넘으면 처음 것을 남기고 오래된 것부터 지운다)
const MAX_VERSIONS: u32 = 20;

/// 코드로 바꿀 수 있는 문서 종류
pub fn convertible(rel: &str) -> bool {
    matches!(ext(rel).as_str(), "pdf" | "xlsx" | "xlsm" | "docx" | "hwpx" | "pptx") || is_image(rel)
}

pub fn is_image(rel: &str) -> bool {
    IMAGES.contains(&ext(rel).as_str())
}

/// 실제 파일 기준: 작은 그림은 뺀다
fn worth(root: &Path, rel: &str) -> bool {
    convertible(rel) && (!is_image(rel) || fs::metadata(root.join(rel)).map(|m| m.len() >= MIN_IMAGE).unwrap_or(false))
}

fn pages_path(rel: &str) -> String {
    format!("{DIR}/{rel}.pages.json")
}

fn img_dir(rel: &str) -> String {
    format!("{DIR}/{rel}.img")
}

fn ver_dir(rel: &str) -> String {
    format!("{DIR}/{rel}.v")
}

fn versions(root: &Path, rel: &str) -> Vec<u32> {
    let mut v: Vec<u32> = fs::read_dir(root.join(ver_dir(rel))).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".txt").and_then(|n| n.parse().ok())).collect();
    v.sort();
    v
}

/// 원본이 바뀌어 글을 새로 만들기 직전: 지금 글을 다음 버전으로 남긴다 (1 = 처음)
fn push_version(root: &Path, rel: &str) {
    let tp = root.join(text_path(rel));
    if !tp.is_file() {
        return;
    }
    let vs = versions(root, rel);
    let dir = root.join(ver_dir(rel));
    let _ = fs::create_dir_all(&dir);
    let next = vs.last().copied().unwrap_or(0) + 1;
    let _ = fs::rename(&tp, dir.join(format!("{next}.txt")));
    // 너무 많으면 처음(1)은 두고 오래된 것부터
    let mut vs = versions(root, rel);
    while vs.len() as u32 > MAX_VERSIONS {
        let _ = fs::remove_file(dir.join(format!("{}.txt", vs[1])));
        vs.remove(1);
    }
}

/// 대화가 새로 시작되면 중간 버전을 지운다: 처음(1)과 지금 글만 남는다
pub fn tidy_versions(root: &Path) {
    for rel in read_index(root).keys() {
        let vs = versions(root, rel);
        for n in vs.iter().skip(1) {
            let _ = fs::remove_file(root.join(ver_dir(rel)).join(format!("{n}.txt")));
        }
    }
}

fn ext(p: &str) -> String {
    p.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

pub fn text_path(rel: &str) -> String {
    format!("{DIR}/{rel}.txt")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub size: u64,
    pub mtime: u64,
    pub method: String,
    /// ok · part(흐린 쪽이 있음) · wait(OCR 남음) · empty(글자 없음) · fail · big
    pub state: String,
    pub chars: usize,
    /// 흐려서 아직 못 읽은 쪽 (그림 파일은 1)
    pub low: Vec<u32>,
}

fn stamp(p: &Path) -> Option<(u64, u64)> {
    let m = fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((m.len(), t))
}

pub fn read_index(root: &Path) -> BTreeMap<String, Entry> {
    let mut m = BTreeMap::new();
    let Ok(s) = fs::read_to_string(root.join(INDEX)) else { return m };
    for l in s.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 6 {
            continue;
        }
        let low = f.get(6).map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect()).unwrap_or_default();
        m.insert(f[0].to_string(), Entry { size: f[1].parse().unwrap_or(0), mtime: f[2].parse().unwrap_or(0), method: f[3].into(), state: f[4].into(), chars: f[5].parse().unwrap_or(0), low });
    }
    m
}

fn write_index(root: &Path, m: &BTreeMap<String, Entry>) {
    let mut s = String::from("# 원본 경로\t크기\t수정 시각\t방법\t상태(ok·part·wait·empty·fail·big)\t글자 수\t흐린 쪽 — harness text 가 만든다. 직접 고치지 않는다.\n");
    for (k, e) in m {
        let low = if e.low.is_empty() { "-".to_string() } else { e.low.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",") };
        s += &format!("{k}\t{}\t{}\t{}\t{}\t{}\t{low}\n", e.size, e.mtime, e.method, e.state, e.chars);
    }
    let _ = fs::create_dir_all(root.join(DIR));
    let _ = fs::write(root.join(INDEX), s);
}

/// 목록의 항목이 지금 원본과 같은가 (크기·수정 시각)
pub fn fresh(root: &Path, rel: &str, idx: &BTreeMap<String, Entry>) -> bool {
    match (idx.get(rel), stamp(&root.join(rel))) {
        (Some(e), Some((size, mtime))) => e.size == size && e.mtime == mtime && e.state != "wait" && (!matches!(e.state.as_str(), "ok" | "part") || root.join(text_path(rel)).is_file()),
        _ => false,
    }
}

// ---------------------------------------------------------------- 바꾸기

fn zip_entry(z: &mut zip::ZipArchive<fs::File>, name: &str) -> Option<String> {
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    f.read_to_string(&mut s).ok()?;
    Some(s)
}

fn zip_names(z: &mut zip::ZipArchive<fs::File>) -> Vec<String> {
    (0..z.len()).filter_map(|i| z.by_index(i).ok().and_then(|f| f.name().ok().map(|n| n.to_string()))).collect()
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map(|(_, l)| l).unwrap_or(name)
}

/// 글자 조각 (0.42: 엔터티는 따로 오는 GeneralRef 이벤트)
fn text_of(t: &quick_xml::events::BytesText) -> String {
    t.xml10_content().into_owned()
}

fn ref_of(g: &quick_xml::events::BytesRef) -> String {
    if let Ok(Some(c)) = g.resolve_char_ref() {
        return c.to_string();
    }
    match g.borrow().into_inner().as_ref() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
    .to_string()
}

/// 워드·한글(hwpx)·파워포인트 공통: 문단(p)마다 한 줄, 글자(t), 탭, 표(tr 줄·tc 칸 `|`).
pub fn flow_text(xml: &str) -> String {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut line = String::new();
    let mut in_t = false;
    let mut table = 0usize;
    let mut heading = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                "t" => in_t = true,
                "tbl" => table += 1,
                "pStyle" => heading = style_heading(&e),
                _ => {}
            },
            Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                "tab" => line.push('\t'),
                "br" | "lineBreak" => line.push(' '),
                "pStyle" => heading = style_heading(&e),
                _ => {}
            },
            Ok(Event::Text(t)) if in_t => line.push_str(&text_of(&t)),
            Ok(Event::GeneralRef(g)) if in_t => line.push_str(&ref_of(&g)),
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                "t" => in_t = false,
                "p" if table == 0 => {
                    let l = line.trim_end();
                    if !l.is_empty() {
                        if heading {
                            out.push_str("# ");
                        }
                        out.push_str(l);
                        out.push('\n');
                    }
                    line.clear();
                    heading = false;
                }
                "p" => line.push(' '),
                "tc" => {
                    let l = line.trim().to_string();
                    line.clear();
                    out.push_str(&l);
                    out.push_str(" | ");
                }
                "tr" => {
                    while out.ends_with(' ') || out.ends_with('|') {
                        out.pop();
                    }
                    out.push('\n');
                }
                "tbl" => table = table.saturating_sub(1),
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let l = line.trim();
    if !l.is_empty() {
        out.push_str(l);
        out.push('\n');
    }
    out
}

fn style_heading(e: &quick_xml::events::BytesStart) -> bool {
    e.attributes().flatten().any(|a| {
        let v = a.value.to_lowercase();
        local(a.key.as_ref()) == "val" && (v.starts_with("heading") || v.starts_with("title") || v.contains("제목"))
    })
}

fn attr(e: &quick_xml::events::BytesStart, key: &str) -> Option<String> {
    e.attributes().flatten().find(|a| local(a.key.as_ref()) == key).map(|a| quick_xml::escape::unescape(&a.value).map(|v| v.into_owned()).unwrap_or_else(|_| a.value.to_string()))
}

/// 엑셀 공유 문자열 (<si> 하나 = 글 하나)
pub fn shared_strings(xml: &str) -> Vec<String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut v = vec![];
    let mut cur = String::new();
    let mut in_t = false;
    let mut in_rph = false;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                "si" => cur.clear(),
                "t" => in_t = true,
                "rPh" => in_rph = true, // 일본어 읽기 표시는 뺀다
                _ => {}
            },
            Ok(Event::Text(t)) if in_t && !in_rph => cur.push_str(&text_of(&t)),
            Ok(Event::GeneralRef(g)) if in_t && !in_rph => cur.push_str(&ref_of(&g)),
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                "t" => in_t = false,
                "rPh" => in_rph = false,
                "si" => v.push(std::mem::take(&mut cur)),
                _ => {}
            },
            Ok(Event::Empty(e)) if local(e.name().as_ref()) == "si" => v.push(String::new()),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    v
}

fn col_index(r: &str) -> usize {
    let mut n = 0usize;
    for c in r.chars().take_while(|c| c.is_ascii_alphabetic()) {
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    n.saturating_sub(1)
}

/// 엑셀 시트 하나 → 줄마다 칸을 탭으로. 빈 칸 자리는 지킨다. MAX_ROWS 줄까지.
#[cfg(test)]
pub fn sheet_text(xml: &str, ss: &[String]) -> (String, usize) {
    sheet_text_with(xml, ss, &[])
}

/// 엑셀 날짜 일련번호 → YYYY-MM-DD (1900 체계, 1899-12-30 기준)
pub fn excel_date(serial: f64) -> Option<String> {
    if !(1.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let days = serial.floor() as i64 - 25569; // 1970-01-01 까지
    // civil_from_days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Some(format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d))
}

/// styles.xml 에서 날짜 서식인 셀 스타일 번호 (cellXfs 순서)
pub fn date_styles(xml: &str) -> Vec<bool> {
    let custom: std::collections::HashMap<String, bool> = regex::Regex::new(r#"<numFmt\b[^>]*numFmtId="(\d+)"[^>]*formatCode="([^"]*)""#)
        .unwrap()
        .captures_iter(xml)
        .map(|c| {
            let code = regex::Regex::new(r#"\[[^\]]*\]|"[^"]*""#).unwrap().replace_all(&c[2], "").to_lowercase();
            (c[1].to_string(), (code.contains('y') || code.contains('d')) && !code.contains('h') || code.contains("yy"))
        })
        .collect();
    let Some(xfs) = xml.find("<cellXfs").map(|i| &xml[i..]).and_then(|t| t.find("</cellXfs>").map(|j| &t[..j])) else { return vec![] };
    regex::Regex::new(r"<xf\b[^>]*>").unwrap().find_iter(xfs).map(|m| {
        let id = regex::Regex::new(r#"numFmtId="(\d+)""#).unwrap().captures(m.as_str()).map(|c| c[1].to_string()).unwrap_or_default();
        match id.parse::<u32>() {
            Ok(14..=17) | Ok(22) | Ok(27..=36) | Ok(50..=58) => true,
            _ => custom.get(&id).copied().unwrap_or(false),
        }
    }).collect()
}

pub fn sheet_text_with(xml: &str, ss: &[String], dates: &[bool]) -> (String, usize) {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = String::new();
    let mut row: Vec<String> = vec![];
    let mut rows = 0usize;
    let (mut col, mut kind, mut val, mut in_v, mut style) = (0usize, String::new(), String::new(), false, 0usize);
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                "row" => row.clear(),
                "c" => {
                    col = attr(&e, "r").map(|a| col_index(&a)).unwrap_or(row.len());
                    kind = attr(&e, "t").unwrap_or_default();
                    style = attr(&e, "s").and_then(|v| v.parse().ok()).unwrap_or(0);
                    val.clear();
                }
                "v" | "t" => in_v = true,
                _ => {}
            },
            Ok(Event::Text(t)) if in_v => val.push_str(&text_of(&t)),
            Ok(Event::GeneralRef(g)) if in_v => val.push_str(&ref_of(&g)),
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                "v" | "t" => in_v = false,
                "c" => {
                    let text = match kind.as_str() {
                        "s" => val.trim().parse::<usize>().ok().and_then(|i| ss.get(i).cloned()).unwrap_or_default(),
                        "b" => if val.trim() == "1" { "TRUE".into() } else { "FALSE".into() },
                        "" | "n" if dates.get(style).copied().unwrap_or(false) => val.trim().parse::<f64>().ok().and_then(excel_date).unwrap_or_else(|| val.clone()),
                        _ => val.clone(),
                    };
                    if col > 200 {
                        continue;
                    }
                    if row.len() <= col {
                        row.resize(col + 1, String::new());
                    }
                    row[col] = text.replace(['\t', '\n', '\r'], " ");
                }
                "row" => {
                    rows += 1;
                    if rows <= MAX_ROWS && row.iter().any(|c| !c.is_empty()) {
                        out.push_str(row.join("\t").trim_end());
                        out.push('\n');
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    (out, rows)
}

fn xlsx_text(z: &mut zip::ZipArchive<fs::File>) -> String {
    let ss = zip_entry(z, "xl/sharedStrings.xml").map(|x| shared_strings(&x)).unwrap_or_default();
    let dates = zip_entry(z, "xl/styles.xml").map(|x| date_styles(&x)).unwrap_or_default();
    // 시트 이름과 파일: workbook.xml 의 <sheet name r:id> + rels 의 Id → Target
    let wb = zip_entry(z, "xl/workbook.xml").unwrap_or_default();
    let rels = zip_entry(z, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let target = |id: &str| -> Option<String> {
        let re = regex::Regex::new(&format!(r#"<Relationship[^>]*Id="{}"[^>]*Target="([^"]+)""#, regex::escape(id))).ok()?;
        let alt = regex::Regex::new(&format!(r#"<Relationship[^>]*Target="([^"]+)"[^>]*Id="{}""#, regex::escape(id))).ok()?;
        let t = re.captures(&rels).or_else(|| alt.captures(&rels))?[1].to_string();
        Some(if let Some(t) = t.strip_prefix('/') { t.to_string() } else { format!("xl/{t}") })
    };
    let sheet_re = regex::Regex::new(r#"<sheet\b[^>]*>"#).unwrap();
    let name_re = regex::Regex::new(r#"\bname="([^"]*)""#).unwrap();
    let id_re = regex::Regex::new(r#"\br:id="([^"]*)""#).unwrap();
    let mut sheets: Vec<(String, String)> = sheet_re
        .find_iter(&wb)
        .filter_map(|m| {
            let tag = m.as_str();
            let name = name_re.captures(tag).map(|c| c[1].to_string()).unwrap_or_default();
            let id = id_re.captures(tag)?[1].to_string();
            Some((quick_xml::escape::unescape(&name).map(|c| c.into_owned()).unwrap_or(name), target(&id)?))
        })
        .collect();
    if sheets.is_empty() {
        let mut names: Vec<String> = zip_names(z).into_iter().filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml")).collect();
        names.sort();
        sheets = names.into_iter().enumerate().map(|(i, n)| (format!("시트{}", i + 1), n)).collect();
    }
    let mut out = String::new();
    for (name, path) in sheets {
        let Some(xml) = zip_entry(z, &path) else { continue };
        let (t, rows) = sheet_text_with(&xml, &ss, &dates);
        out += &format!("## 시트: {name}\n{t}");
        if rows > MAX_ROWS {
            out += &format!("(이하 {}줄 생략 — 원본을 확인한다)\n", rows - MAX_ROWS);
        }
        out.push('\n');
    }
    out
}

fn numbered(names: Vec<String>, prefix: &str) -> Vec<String> {
    let num = |s: &str| s.trim_start_matches(prefix).trim_end_matches(".xml").parse::<usize>().unwrap_or(usize::MAX);
    let mut v: Vec<String> = names.into_iter().filter(|n| n.starts_with(prefix) && n.ends_with(".xml")).collect();
    v.sort_by_key(|n| num(n));
    v
}

/// pdf 라이브러리는 망가진 파일에서 panic 할 수 있다 — 잡아서 실패로 기록한다
fn no_panic<T>(f: impl FnOnce() -> Result<T, String> + std::panic::UnwindSafe) -> Result<T, String> {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = std::panic::catch_unwind(f);
    std::panic::set_hook(prev);
    r.unwrap_or_else(|_| Err("읽는 중 멈춤".into()))
}

/// 쪽마다 글자 (글자 층이 없는 쪽은 빈 글)
fn pdf_pages(bytes: &[u8]) -> Result<Vec<String>, String> {
    no_panic(|| pdf_extract::extract_text_from_mem_by_pages(bytes).map_err(|e| e.to_string()))
}

fn tidy(t: &str) -> String {
    // 줄 끝 공백과 연속 빈 줄 정리
    let mut out = String::new();
    let mut blank = 0;
    for l in t.lines() {
        let l = l.trim_end();
        if l.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// 바꾼 결과. headed=true 면 text 에 머리말이 이미 들어 있다 (쪽마다 방법이 다른 문서)
pub struct Conv {
    pub method: String,
    pub state: String,
    pub text: String,
    pub low: Vec<u32>,
    pub headed: bool,
}

fn plain(method: &str, r: Result<String, String>) -> Conv {
    let (state, text) = match r {
        Ok(t) => {
            let t = tidy(&t);
            (if t.trim().is_empty() { "empty" } else { "ok" }, t)
        }
        Err(_) => ("fail", String::new()),
    };
    Conv { method: method.into(), state: state.into(), text, low: vec![], headed: false }
}

/// OCR을 언제 돌릴지: engine 이 없으면 스캔 쪽은 바로 "흐림", deadline 이 없으면(hook) OCR을 미룬다(wait)
#[derive(Clone, Copy)]
pub struct Ocr {
    pub engine: Option<crate::ocr::Engine>,
    pub deadline: Option<std::time::Instant>,
}

impl Ocr {
    pub fn later() -> Self {
        Ocr { engine: crate::ocr::engine(), deadline: None }
    }
    pub fn now(secs: u64) -> Self {
        Ocr { engine: crate::ocr::engine(), deadline: Some(std::time::Instant::now() + std::time::Duration::from_secs(secs)) }
    }
    fn can_run(&self) -> bool {
        self.deadline.map(|d| std::time::Instant::now() < d).unwrap_or(false)
    }
}

/// 원본 하나를 바꾼다
pub fn convert(root: &Path, rel: &str, ocr: Ocr) -> Conv {
    let path = root.join(rel);
    let e = ext(rel);
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        return Conv { method: "추출".into(), state: "big".into(), text: String::new(), low: vec![], headed: false };
    }
    if is_image(rel) {
        return scanned(root, rel, 1, &BTreeMap::new(), ocr);
    }
    if e == "pdf" {
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => return plain("추출", Err(e.to_string())),
        };
        let pages = match pdf_pages(&bytes) {
            Ok(p) => p,
            // 글자 층을 못 읽으면 쪽 수만 알아내 모두 스캔 쪽으로 본다
            Err(err) => match no_panic(|| lopdf::Document::load_mem(&bytes).map_err(|e| e.to_string())) {
                Ok(d) => vec![String::new(); d.get_pages().len()],
                Err(_) => return plain("추출", Err(err)),
            },
        };
        let has_text = |t: &String| t.chars().filter(|c| !c.is_whitespace()).count() >= 10;
        if pages.iter().all(has_text) || pages.is_empty() {
            return plain("추출", Ok(pages.concat()));
        }
        let text_pages: BTreeMap<u32, String> = pages.iter().enumerate().filter(|(_, t)| has_text(t)).map(|(i, t)| (i as u32 + 1, tidy(t))).collect();
        return scanned(root, rel, pages.len() as u32, &text_pages, ocr);
    }
    let r = (|| {
        let f = fs::File::open(&path).map_err(|e| e.to_string())?;
        let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        Ok(match e.as_str() {
            "xlsx" | "xlsm" => xlsx_text(&mut z),
            "docx" => zip_entry(&mut z, "word/document.xml").map(|x| flow_text(&x)).unwrap_or_default(),
            "hwpx" => numbered(zip_names(&mut z), "Contents/section").iter().filter_map(|n| zip_entry(&mut z, n)).map(|x| flow_text(&x)).collect::<Vec<_>>().join("\n"),
            "pptx" => numbered(zip_names(&mut z), "ppt/slides/slide").iter().enumerate().filter_map(|(i, n)| zip_entry(&mut z, n).map(|x| format!("## 슬라이드 {}\n{}", i + 1, flow_text(&x)))).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        })
    })();
    plain("추출", r)
}

/// 점검용: 코드로만 뽑은 글 (OCR·파일 쓰기 없음). 글 문서·표·PDF 글자 층·글 파일. 못 읽으면 None
pub fn plain_text(path: &Path) -> Option<String> {
    let e = ext(&path.to_string_lossy());
    if fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    match e.as_str() {
        "md" | "txt" | "csv" | "tsv" | "html" | "htm" => fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned()),
        "pdf" => pdf_pages(&fs::read(path).ok()?).ok().map(|p| p.concat()),
        "xlsx" | "xlsm" | "docx" | "hwpx" | "pptx" => {
            let mut z = zip::ZipArchive::new(fs::File::open(path).ok()?).ok()?;
            Some(match e.as_str() {
                "xlsx" | "xlsm" => xlsx_text(&mut z),
                "docx" => flow_text(&zip_entry(&mut z, "word/document.xml")?),
                "hwpx" => numbered(zip_names(&mut z), "Contents/section").iter().filter_map(|n| zip_entry(&mut z, n)).map(|x| flow_text(&x)).collect::<Vec<_>>().join("\n"),
                _ => numbered(zip_names(&mut z), "ppt/slides/slide").iter().filter_map(|n| zip_entry(&mut z, n)).map(|x| flow_text(&x)).collect::<Vec<_>>().join("\n"),
            })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- 스캔 쪽: 쪽마다 기록 (pages.json)

/// 쪽 하나: by = text(글자 층) · ocr · ai · low(흐림) · blank(글자 없음) · wait(아직)
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub by: String,
    pub q: f32,
    pub t: String,
}

fn load_pages(root: &Path, rel: &str) -> Option<(u64, u64, BTreeMap<u32, Page>)> {
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(root.join(pages_path(rel))).ok()?).ok()?;
    let mut m = BTreeMap::new();
    for (k, p) in v["pages"].as_object()? {
        m.insert(k.parse().ok()?, Page { by: p["by"].as_str()?.into(), q: p["q"].as_f64().unwrap_or(0.0) as f32, t: p["t"].as_str().unwrap_or("").into() });
    }
    Some((v["size"].as_u64()?, v["mtime"].as_u64()?, m))
}

fn save_pages(root: &Path, rel: &str, stamp: (u64, u64), pages: &BTreeMap<u32, Page>) {
    let mut o = serde_json::Map::new();
    for (n, p) in pages {
        o.insert(n.to_string(), serde_json::json!({"by": p.by, "q": (p.q * 100.0).round() / 100.0, "t": p.t}));
    }
    let p = root.join(pages_path(rel));
    let _ = fs::create_dir_all(p.parent().unwrap());
    let _ = fs::write(p, serde_json::json!({"size": stamp.0, "mtime": stamp.1, "pages": o}).to_string());
}

fn judge(r: crate::ocr::Read) -> Page {
    match r {
        None => Page { by: "low".into(), q: 0.0, t: String::new() },
        Some((t, _)) if t.chars().filter(|c| !c.is_whitespace()).count() < 5 => Page { by: "blank".into(), q: 1.0, t: String::new() },
        Some((t, q)) if q < crate::ocr::LOW => Page { by: "low".into(), q, t },
        Some((t, q)) => Page { by: "ocr".into(), q, t: tidy(&t) },
    }
}

/// 스캔 PDF(쪽 n개, 글자 층이 있는 쪽은 text_pages) 또는 그림 하나(n=1)
fn scanned(root: &Path, rel: &str, n: u32, text_pages: &BTreeMap<u32, String>, ocr: Ocr) -> Conv {
    let Some(st) = stamp(&root.join(rel)) else { return plain("OCR", Err("없음".into())) };
    let mut pages = match load_pages(root, rel) {
        Some((s, m, p)) if (s, m) == st => p,
        _ => {
            let _ = fs::remove_dir_all(root.join(img_dir(rel)));
            BTreeMap::new()
        }
    };
    for (k, t) in text_pages {
        pages.insert(*k, Page { by: "text".into(), q: 1.0, t: t.clone() });
    }
    let todo: Vec<u32> = (1..=n).filter(|k| !pages.contains_key(k)).collect();
    if !todo.is_empty() {
        match ocr.engine {
            None => {
                // OCR 엔진이 없으면 흐린 쪽처럼 — 필요할 때 AI가 옮겨 적는다. 그 때 줄 쪽 그림은 꺼내 둔다
                if !is_image(rel) {
                    if let Ok(b) = fs::read(root.join(rel)) {
                        if let Ok(doc) = no_panic(|| lopdf::Document::load_mem(&b).map_err(|e| e.to_string())) {
                            crate::ocr::pdf_page_images(&doc, &todo, &root.join(img_dir(rel)));
                        }
                    }
                }
                for k in &todo {
                    pages.insert(*k, judge(None));
                }
            }
            Some(eng) if ocr.can_run() => {
                if is_image(rel) {
                    let r = crate::ocr::read_images(eng, &[root.join(rel)]).pop().flatten();
                    pages.insert(1, judge(r));
                } else if let Ok(b) = fs::read(root.join(rel)) {
                    let doc = no_panic(|| lopdf::Document::load_mem(&b).map_err(|e| e.to_string())).ok();
                    let dir = root.join(img_dir(rel));
                    // 몇 쪽씩: 시간 한도가 지나면 멈추고 기록해 둔다 (다음 sync가 이어서)
                    for chunk in todo.chunks(4) {
                        if !ocr.can_run() {
                            break;
                        }
                        let imgs = doc.as_ref().map(|d| crate::ocr::pdf_page_images(d, chunk, &dir)).unwrap_or_default();
                        let list: Vec<(u32, PathBuf)> = imgs.into_iter().collect();
                        let reads = crate::ocr::read_images(eng, &list.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
                        for k in chunk {
                            let r = list.iter().position(|(n, _)| n == k).and_then(|i| reads.get(i).cloned().flatten());
                            let pg = judge(r);
                            // 흐린 쪽의 그림만 남긴다 (AI가 옮겨 적을 때 쓴다)
                            if pg.by != "low" {
                                if let Some((_, p)) = list.iter().find(|(n, _)| n == k) {
                                    let _ = fs::remove_file(p);
                                }
                            }
                            pages.insert(*k, pg);
                        }
                        save_pages(root, rel, st, &pages);
                    }
                }
            }
            _ => {}
        }
        save_pages(root, rel, st, &pages);
        // 흐린 쪽이 없으면 빈 그림 폴더를 남기지 않는다
        let _ = fs::remove_dir(root.join(img_dir(rel)));
    }
    if (1..=n).any(|k| !pages.contains_key(&k)) {
        return Conv { method: "OCR".into(), state: "wait".into(), text: String::new(), low: vec![], headed: true };
    }
    assemble(rel, n, &pages)
}

/// 쪽 기록으로 글을 만든다
pub fn assemble(rel: &str, n: u32, pages: &BTreeMap<u32, Page>) -> Conv {
    let image = is_image(rel);
    let low: Vec<u32> = pages.iter().filter(|(_, p)| p.by == "low").map(|(k, _)| *k).collect();
    let mut by: Vec<&str> = vec![];
    for p in pages.values() {
        let m = match p.by.as_str() {
            "text" => "추출",
            "ai" => "AI",
            _ => "OCR",
        };
        if !by.contains(&m) {
            by.push(m);
        }
    }
    let method = by.join("+");
    if pages.values().all(|p| p.by == "blank") {
        return Conv { method, state: "empty".into(), text: String::new(), low, headed: true };
    }
    let mut s = if image {
        format!("<!-- 원본: {rel} · 그림 속 글을 harness text 가 읽어 둔 것 (모양·그림은 빠짐). 숫자를 결과물에 옮길 때는 원본을 확인한다. -->\n")
    } else {
        format!("<!-- 원본: {rel} · 스캔이 섞인 PDF라 쪽마다 읽은 방법을 적었다 (표시 없음=글자 층, OCR, AI가 옮김). 숫자·표를 결과물에 옮길 때는 원본을 확인한다. -->\n")
    };
    for k in 1..=n {
        let p = &pages[&k];
        let head = |tag: &str| if image { if tag.is_empty() { String::new() } else { format!("({tag})\n") } } else if tag.is_empty() { format!("## {k}쪽\n") } else { format!("## {k}쪽 ({tag})\n") };
        match p.by.as_str() {
            "low" if image => s += "(흐려서 아직 못 읽음: 원본 그림을 직접 본다)\n",
            "low" => s += &format!("## {k}쪽 — 흐려서 아직 못 읽음: 필요하면 원본 PDF의 {k}쪽을 직접 본다\n"),
            "blank" => s += &head("글자 없음"),
            "text" => s += &format!("{}{}", head(""), p.t),
            "ai" => s += &format!("{}{}", head("AI가 옮김 — 안 보이는 글자는 [판독 불가]"), p.t),
            _ => s += &format!("{}{}", head("OCR"), p.t),
        }
        if !s.ends_with('\n') {
            s.push('\n');
        }
    }
    let state = if low.is_empty() { "ok" } else { "part" };
    Conv { method, state: state.into(), text: s, low, headed: true }
}

/// 한 파일을 (필요하면) 바꾸고 목록을 갱신한다. 돌려주는 값: 그 파일의 항목
pub fn ensure(root: &Path, rel: &str, idx: &mut BTreeMap<String, Entry>, ocr: Ocr) -> Option<Entry> {
    if fresh(root, rel, idx) {
        return idx.get(rel).cloned();
    }
    let src = root.join(rel);
    let (size, mtime) = stamp(&src)?;
    let c = convert(root, rel, ocr);
    write_conv(root, rel, (size, mtime), &c, idx)
}

fn write_conv(root: &Path, rel: &str, (size, mtime): (u64, u64), c: &Conv, idx: &mut BTreeMap<String, Entry>) -> Option<Entry> {
    let tp = root.join(text_path(rel));
    // 원본이 바뀌었으면(고쳐졌으면) 지금 글을 버전으로 남긴다 — 고칠 때 앞 버전과 견줄 수 있게
    if idx.get(rel).map(|e| (e.size, e.mtime) != (size, mtime)).unwrap_or(false) {
        push_version(root, rel);
    }
    if c.state == "ok" || c.state == "part" {
        let _ = fs::create_dir_all(tp.parent().unwrap());
        let mut body = if c.headed {
            c.text.clone()
        } else {
            format!("<!-- 원본: {rel} · harness text 가 코드로 바꾼 글 (표는 탭·|로 구분, 모양·그림은 빠짐). 숫자·표를 결과물에 옮길 때는 원본을 확인한다. -->\n{}", c.text)
        };
        let vs = versions(root, rel);
        if let Some(last) = vs.last() {
            let which = if *last == 1 { "1.txt = 처음".to_string() } else { format!("1.txt = 처음, {last}.txt = 바로 앞") };
            let note = format!("<!-- 고치기 전 글: {}/ ({which}) -->\n", ver_dir(rel));
            let at = body.find('\n').map(|i| i + 1).unwrap_or(0);
            body.insert_str(at, &note);
        }
        let _ = fs::write(&tp, body);
    } else {
        let _ = fs::remove_file(&tp);
    }
    let e = Entry { size, mtime, method: c.method.clone(), state: c.state.clone(), chars: c.text.chars().count(), low: c.low.clone() };
    idx.insert(rel.to_string(), e.clone());
    Some(e)
}
fn walk(root: &Path, d: &Path, depth: usize, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name.starts_with('~') || SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < 8 {
                walk(root, &e.path(), depth + 1, out);
            }
        } else if ft.is_file() && out.len() < MAX_DOCS {
            let rel = e.path().strip_prefix(root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
            if worth(root, &rel) {
                out.push(rel);
            }
        }
    }
}

pub struct SyncReport {
    pub converted: usize,
    pub total: usize,
    pub empty: usize,
    pub failed: usize,
    /// OCR이 아직 남은 문서 (시간 한도) — 다시 sync 하면 이어서 한다
    pub pending: usize,
    /// 흐린 쪽이 남은 문서
    pub low: usize,
    /// 다른 sync 가 OCR 중이라 이번엔 OCR을 건너뜀
    pub busy: bool,
}

/// OCR은 한 번에 하나만: 잠금 파일 (10분 넘은 잠금은 죽은 것으로 본다)
fn lock(root: &Path) -> bool {
    let p = root.join(LOCK);
    let _ = fs::create_dir_all(root.join(DIR));
    if let Ok(m) = fs::metadata(&p) {
        let old = m.modified().ok().and_then(|t| t.elapsed().ok()).map(|d| d.as_secs() > 600).unwrap_or(true);
        if !old {
            return false;
        }
        let _ = fs::remove_file(&p);
    }
    fs::OpenOptions::new().write(true).create_new(true).open(&p).is_ok()
}

pub fn sync(root: &Path) -> SyncReport {
    let secs = std::env::var("HARNESS_OCR_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    sync_with(root, secs)
}

pub fn sync_with(root: &Path, ocr_secs: u64) -> SyncReport {
    let mut docs = vec![];
    walk(root, root, 0, &mut docs);
    // 빨리 끝나는 문서 먼저, OCR이 드는 그림·PDF는 뒤에
    docs.sort_by_key(|r| (is_image(r), ext(r) == "pdf"));
    let mut idx = read_index(root);
    let locked = lock(root);
    let ocr = if locked { Ocr::now(ocr_secs) } else { Ocr::later() };
    let mut converted = 0;
    for rel in &docs {
        if !fresh(root, rel, &idx) {
            ensure(root, rel, &mut idx, ocr);
            converted += 1;
        }
    }
    // 사라진 원본의 글은 지운다
    let gone: Vec<String> = idx.keys().filter(|k| !docs.contains(k)).cloned().collect();
    for k in gone {
        let _ = fs::remove_file(root.join(text_path(&k)));
        let _ = fs::remove_file(root.join(pages_path(&k)));
        let _ = fs::remove_dir_all(root.join(img_dir(&k)));
        let _ = fs::remove_dir_all(root.join(ver_dir(&k)));
        idx.remove(&k);
    }
    write_index(root, &idx);
    if locked {
        let _ = fs::remove_file(root.join(LOCK));
    }
    let count = |s: &str| idx.values().filter(|e| e.state == s).count();
    SyncReport { converted, total: docs.len(), empty: count("empty"), failed: count("fail"), pending: count("wait"), low: count("part"), busy: !locked }
}

/// 문서 몇 개의 앞부분 (파일 이름은 넣지 않는다): (종류, 앞부분)
pub fn peek(root: &Path, max: usize, chars: usize) -> Vec<(String, String)> {
    let idx = read_index(root);
    let kind = |rel: &str| match ext(rel).as_str() {
        _ if is_image(rel) => "그림 속 글",
        "xlsx" | "xlsm" => "표",
        "docx" | "hwpx" => "문서",
        "pptx" => "발표 자료",
        _ => "PDF",
    };
    // 종류가 고르게 섞이도록: 종류마다 돌아가며 하나씩
    let mut by: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for (rel, e) in &idx {
        if e.state == "ok" || e.state == "part" {
            by.entry(kind(rel)).or_default().push(rel);
        }
    }
    let mut out = vec![];
    let mut i = 0;
    while out.len() < max && by.values().any(|v| v.len() > i) {
        for (k, v) in &by {
            if out.len() >= max {
                break;
            }
            if let Some(rel) = v.get(i) {
                let t = fs::read_to_string(root.join(text_path(rel))).unwrap_or_default();
                let mark = |l: &str| l.starts_with("<!--") || (l.starts_with("## ") && l.contains("쪽")) || (l.starts_with('(') && l.ends_with(')'));
                let body: String = t.lines().filter(|l| !mark(l) && !l.trim().is_empty()).collect::<Vec<_>>().join(" / ");
                let s: String = body.chars().take(chars).collect();
                if !s.is_empty() {
                    out.push((k.to_string(), s));
                }
            }
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------- hook: 원본 대신 텍스트

/// Claude Read 의 대상이 바꿀 수 있는 문서면: 텍스트를 만들고(필요하면) 읽기 대상을 그 텍스트로 바꿔치기한다.
/// 막고 돌려보내면 AI가 한 번 더 왕복해(대화 전체를 다시 읽어) 작은 문서에서는 오히려 비싸다 — 그래서 입력만 바꾼다.
/// 텍스트 첫 줄이 원본 경로와 "숫자·표는 원본 확인"을 알려 준다. 같은 세션에서 같은 파일을 다시 열거나 쪽을 집어 열면(pages) 원본을 연다.
/// 글자가 없거나 바꾸지 못한 문서, OCR이 아직인 문서는 원본을 연다 (hook 안에서는 OCR을 돌리지 않는다).
/// 흐린 쪽이 있는 문서는 `wanted`에 적는다 → 앱이 싼 모델로 옮겨 적어 다음부터는 텍스트로 읽는다.
/// 흐린 그림 파일은 원본을 그대로 연다 (텍스트에 쓸 글이 없다).
pub fn guard_read() -> i32 {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&input) else { return 0 };
    let Some(p) = v["tool_input"]["file_path"].as_str() else { return 0 };
    let root = crate::util::hook_root();
    let rel = crate::guard::rel_path(&root, p);
    // 텍스트 층의 글이나 쪽 그림을 직접 열어도 "열어 본 문서"로 친다 (흐린 쪽을 옮겨 적을 대상)
    if let Some(src) = text_source(&rel) {
        let root_p = PathBuf::from(&root);
        if read_index(&root_p).get(&src).map(|e| e.state == "part").unwrap_or(false) {
            want(&root_p, &src);
        }
        return 0;
    }
    if rel.starts_with('/') || rel.contains(':') || rel.starts_with("..") || !convertible(&rel) || rel.starts_with(".harness/") {
        return 0;
    }
    let root_p = PathBuf::from(&root);
    if !root_p.join(&rel).is_file() || !worth(&root_p, &rel) {
        return 0;
    }
    let opened_p = root_p.join(OPENED);
    let opened = fs::read_to_string(&opened_p).unwrap_or_default();
    // 같은 세션에서 두 번째로 열거나, 쪽을 집어 연다(pages) = 원본의 모양이 필요하다
    let pages = v["tool_input"]["pages"].as_str().map(|p| !p.trim().is_empty()).unwrap_or(false);
    if opened.lines().any(|l| l == rel) || pages {
        if pages && read_index(&root_p).get(&rel).map(|e| e.state == "part").unwrap_or(false) {
            want(&root_p, &rel);
        }
        return 0;
    }
    let mut idx = read_index(&root_p);
    let Some(e) = ensure(&root_p, &rel, &mut idx, Ocr::later()) else { return 0 };
    write_index(&root_p, &idx);
    if e.state == "part" {
        want(&root_p, &rel);
    }
    if !(e.state == "ok" || (e.state == "part" && !is_image(&rel))) {
        return 0;
    }
    let _ = fs::create_dir_all(opened_p.parent().unwrap());
    let _ = fs::write(&opened_p, format!("{opened}{rel}\n"));
    println!("{}", redirect_json(&root_p.join(text_path(&rel)).to_string_lossy()));
    0
}

/// PreToolUse 출력: 읽기 대상을 텍스트 파일로 바꾼다 (Claude Code hookSpecificOutput.updatedInput)
pub fn redirect_json(text_abs: &str) -> String {
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "permissionDecisionReason": "원본 문서 대신 코드로 바꿔 둔 텍스트를 읽는다 (사용량 절약). 원본이 꼭 필요하면 같은 파일을 한 번 더 연다.",
            "updatedInput": { "file_path": text_abs }
        }
    })
    .to_string()
}

/// `.harness/text/<원본>.txt` 또는 `.harness/text/<원본>.img/<쪽>.<확장자>` → 원본 경로
pub fn text_source(rel: &str) -> Option<String> {
    let r = rel.strip_prefix(&format!("{DIR}/"))?;
    if let Some(src) = r.strip_suffix(".txt") {
        return Some(src.to_string());
    }
    let (src, _) = r.rsplit_once(".img/")?;
    Some(src.to_string())
}

fn want(root: &Path, rel: &str) {
    let p = root.join(WANTED);
    let cur = fs::read_to_string(&p).unwrap_or_default();
    if !cur.lines().any(|l| l == rel) {
        let _ = fs::create_dir_all(root.join(DIR));
        let _ = fs::write(&p, format!("{cur}{rel}\n"));
    }
}

/// AI가 옮겨 적을 쪽: 열어 본 적 있는(wanted) 문서의 흐린 쪽. img 는 AI에게 줄 그림(png·jpg), 없으면 None (원본 PDF의 그 쪽을 읽게)
pub fn todo(root: &Path, all: bool, max_pages: usize) -> Vec<(String, Vec<(u32, Option<PathBuf>)>)> {
    let idx = read_index(root);
    let wanted = fs::read_to_string(root.join(WANTED)).unwrap_or_default();
    let mut out = vec![];
    let mut left = max_pages;
    let rels: Vec<String> = if all { idx.keys().cloned().collect() } else { wanted.lines().map(String::from).collect() };
    for rel in rels {
        let Some(e) = idx.get(&rel) else { continue };
        if e.state != "part" || left == 0 || !fresh(root, &rel, &idx) {
            continue;
        }
        let mut ps = vec![];
        for &n in e.low.iter().take(left) {
            let img = if is_image(&rel) {
                Some(root.join(&rel)).filter(|p| crate::ocr::ai_readable(p))
            } else {
                ["png", "jpg"].iter().map(|x| root.join(img_dir(&rel)).join(format!("{n}.{x}"))).find(|p| p.is_file())
            };
            ps.push((n, img));
        }
        left -= ps.len();
        out.push((rel, ps));
    }
    out
}

/// AI가 옮겨 적은 글을 넣는다: {"3": "글", ...}. 원본이 그 사이 바뀌었으면 넣지 않는다
pub fn fill(root: &Path, rel: &str, got: &serde_json::Value) -> Result<Entry, String> {
    let st = stamp(&root.join(rel)).ok_or("원본이 없어요")?;
    let (s, m, mut pages) = load_pages(root, rel).ok_or("쪽 기록이 없어요")?;
    if (s, m) != st {
        return Err("원본이 바뀌었어요".into());
    }
    let obj = got.as_object().ok_or("형식이 달라요")?;
    for (k, v) in obj {
        let (Ok(n), Some(t)) = (k.trim_end_matches('쪽').parse::<u32>(), v.as_str()) else { continue };
        if pages.get(&n).map(|p| p.by == "low").unwrap_or(false) && !t.trim().is_empty() {
            pages.insert(n, Page { by: "ai".into(), q: 1.0, t: tidy(t.trim()) });
            for x in ["png", "jpg", "tif"] {
                let _ = fs::remove_file(root.join(img_dir(rel)).join(format!("{n}.{x}")));
            }
        }
    }
    save_pages(root, rel, st, &pages);
    let n = if is_image(rel) { 1 } else { pages.keys().max().copied().unwrap_or(1) };
    let c = assemble(rel, n, &pages);
    let mut idx = read_index(root);
    let e = write_conv(root, rel, st, &c, &mut idx).ok_or("기록하지 못했어요")?;
    write_index(root, &idx);
    if e.low.is_empty() {
        let p = root.join(WANTED);
        let rest: String = fs::read_to_string(&p).unwrap_or_default().lines().filter(|l| *l != rel).map(|l| format!("{l}\n")).collect();
        let _ = fs::write(&p, rest);
        let _ = fs::remove_dir(root.join(img_dir(rel)));
    }
    Ok(e)
}

/// 처음 파일로 보관할 문서 종류 (그림은 빼고 문서만)
fn keepable(rel: &str) -> bool {
    matches!(ext(rel).as_str(), "pdf" | "xlsx" | "xlsm" | "xls" | "docx" | "doc" | "hwpx" | "hwp" | "pptx" | "ppt")
}

/// since 이후 고쳐진 문서의 "처음 파일"을 `_보관/처음/<경로>`에 둔다 (이미 있으면 그대로 — 처음 것을 지킨다).
/// 처음 파일은 고치기 직전 자동 보관본에서 꺼낸다. 돌려주는 값: 새로 보관한 경로
pub fn keep_firsts(root: &Path, since: i64) -> Vec<String> {
    let mut out = vec![];
    for c in crate::safety::turn_diff(root, since) {
        if c.kind != "modified" || !keepable(&c.rel) || c.rel.starts_with(&format!("{KEEP_DIR}/")) {
            continue;
        }
        let dest_rel = format!("{KEEP_FIRST}/{}", c.rel);
        let dest = root.join(&dest_rel);
        if dest.exists() {
            continue;
        }
        let Some(src) = c.entry.and_then(|i| crate::safety::stored_path(root, i)) else { continue };
        let _ = fs::create_dir_all(dest.parent().unwrap());
        if fs::copy(&src, &dest).is_ok() {
            out.push(dest_rel);
        }
    }
    out
}

/// 보관한 처음 파일을 지운다: 지우기 전에 되돌리기 보관소에 넣어 두므로 `restore`로 되살릴 수 있다
pub fn unkeep(root: &Path, rel: &str) -> Result<(), String> {
    let rel = rel.replace('\\', "/");
    if !rel.starts_with(&format!("{KEEP_FIRST}/")) || rel.contains("..") {
        return Err("보관 폴더의 파일만 지울 수 있어요".into());
    }
    let p = root.join(&rel);
    if !p.is_file() {
        return Ok(());
    }
    crate::safety::backup(root, &rel);
    fs::remove_file(&p).map_err(|e| e.to_string())?;
    // 빈 폴더 정리 (_보관 까지)
    let mut d = p.parent().map(Path::to_path_buf);
    while let Some(dir) = d {
        if dir == root.join(KEEP_DIR).parent().unwrap_or(root) || fs::remove_dir(&dir).is_err() {
            break;
        }
        d = dir.parent().map(Path::to_path_buf);
    }
    Ok(())
}

/// 세션이 시작되면 "한 번 열어 본 원본" 기록을 비운다
pub fn reset_opened(root: &Path) {
    let _ = fs::remove_file(root.join(OPENED));
}

pub fn run(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let num = |k: &str, d: usize| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(d);
    let root = PathBuf::from(".");
    match args.first().map(String::as_str) {
        Some("sync") => {
            let r = sync(&root);
            if json {
                println!("{}", serde_json::json!({"converted": r.converted, "total": r.total, "empty": r.empty, "failed": r.failed, "pending": r.pending, "low": r.low, "busy": r.busy}));
            } else {
                println!("HARNESS TEXT: 문서 {}개 중 {}개를 새로 바꿈 (글자 없음 {}, 실패 {}, 흐린 쪽 있음 {}, OCR 남음 {}) → {DIR}/", r.total, r.converted, r.empty, r.failed, r.low, r.pending);
            }
            0
        }
        Some("todo") => {
            let v = todo(&root, args.iter().any(|a| a == "--all"), num("--max", 20));
            let abs = |p: &Path| fs::canonicalize(p).map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string()).unwrap_or_else(|_| p.to_string_lossy().into_owned());
            if json {
                let arr: Vec<serde_json::Value> = v
                    .iter()
                    .map(|(rel, ps)| serde_json::json!({"rel": rel, "abs": abs(&root.join(rel)), "image": is_image(rel), "pages": ps.iter().map(|(n, img)| serde_json::json!({"n": n, "img": img.as_ref().map(|p| abs(p))})).collect::<Vec<_>>()}))
                    .collect();
                println!("{}", serde_json::Value::Array(arr));
            } else {
                for (rel, ps) in v {
                    println!("- {rel}: {}쪽", ps.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>().join(","));
                }
            }
            0
        }
        Some("keep") => {
            let since = args.iter().position(|a| a == "--since").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i64>().ok());
            let Some(since) = since else {
                eprintln!("usage: harness text keep --since <유닉스 초> [--json]");
                return 2;
            };
            let v = keep_firsts(&root, since);
            if json {
                println!("{}", serde_json::json!(v));
            } else if v.is_empty() {
                println!("HARNESS TEXT: 새로 보관한 처음 파일 없음");
            } else {
                println!("HARNESS TEXT: 처음 파일 {}개를 {KEEP_FIRST}/ 에 보관함", v.len());
            }
            0
        }
        Some("unkeep") => {
            let mut code = 0;
            for rel in args.iter().skip(1).filter(|a| !a.starts_with("--")) {
                if let Err(m) = unkeep(&root, rel) {
                    eprintln!("HARNESS TEXT: {m}: {rel}");
                    code = 1;
                }
            }
            code
        }
        Some("fill") => {
            let (Some(rel), Some(f)) = (args.get(1), args.get(2)) else {
                eprintln!("usage: harness text fill <원본 경로> <json 파일: {{\"3\": \"글\"}}>");
                return 2;
            };
            let got = fs::read_to_string(f).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).unwrap_or_default();
            match fill(&root, rel, &got) {
                Ok(e) => {
                    println!("{}", serde_json::json!({"state": e.state, "low": e.low}));
                    0
                }
                Err(m) => {
                    eprintln!("HARNESS TEXT: {m}");
                    1
                }
            }
        }
        Some("peek") => {
            let v = peek(&root, num("--max", 5), num("--chars", 200));
            if json {
                println!("{}", serde_json::Value::Array(v.into_iter().map(|(k, t)| serde_json::json!({"kind": k, "text": t})).collect()));
            } else {
                for (k, t) in v {
                    println!("- {k}: {t}");
                }
            }
            0
        }
        _ => {
            eprintln!("usage: harness text <sync|peek [--max N] [--chars N]|todo [--all] [--max N]|fill <원본> <json>|keep --since <초>|unkeep <보관 경로>...> [--json]");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_paragraphs_tables_headings() {
        let xml = r#"<w:document xmlns:w="x"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>월간 보고</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">매출은 </w:t></w:r><w:r><w:t>1,200만 원 &amp; 증가</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>거래처</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>금액</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:p><w:r><w:t>한빛</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>300</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:t>끝</w:t></w:r></w:p></w:body></w:document>"#;
        assert_eq!(flow_text(xml), "# 월간 보고\n매출은 1,200만 원 & 증가\n거래처 | 금액\n한빛 | 300\n끝\n");
    }

    #[test]
    fn hwpx_section() {
        let xml = r#"<hs:sec xmlns:hs="a" xmlns:hp="b"><hp:p><hp:run><hp:t>소독 안내</hp:t></hp:run></hp:p><hp:p><hp:run><hp:t>일시: 12월 18일</hp:t></hp:run></hp:p></hs:sec>"#;
        assert_eq!(flow_text(xml), "소독 안내\n일시: 12월 18일\n");
    }

    #[test]
    fn xlsx_shared_strings_and_gaps() {
        let ss = shared_strings(r#"<sst><si><t>날짜</t></si><si><r><t>거래</t></r><r><t>처</t></r></si><si><t>금액</t></si><si><t>한빛 &amp; 누리</t><rPh><t>ハン</t></rPh></si></sst>"#);
        assert_eq!(ss, vec!["날짜", "거래처", "금액", "한빛 & 누리"]);
        let (t, rows) = sheet_text(r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c></row><row r="2"><c r="A2"><v>45640</v></c><c r="C2"><v>1200</v></c></row><row r="3"><c r="B3" t="s"><v>3</v></c><c r="D3" t="inlineStr"><is><t>메모</t></is></c><c r="E3" t="b"><v>1</v></c></row></sheetData></worksheet>"#, &ss);
        assert_eq!(rows, 3);
        assert_eq!(t, "날짜\t거래처\t금액\n45640\t\t1200\n\t한빛 & 누리\t\t메모\tTRUE\n");
    }

    fn docx(path: &Path, text: &str) {
        use std::io::Write;
        let f = fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        z.write_all(format!(r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>"#).as_bytes()).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn versions_and_first_file_kept() {
        let d = std::env::temp_dir().join(format!("harness-ver-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(d.join("자료")).unwrap();
        let f = d.join("자료/계약.docx");
        docx(&f, "처음 계약서 금액 100");
        sync(&d);
        crate::safety::checkpoint(&d, true);
        let since = crate::util::now_secs();
        // AI가 고친 것처럼: 내용과 수정 시각이 바뀐다
        std::thread::sleep(std::time::Duration::from_millis(1100));
        docx(&f, "고친 계약서 금액 120");
        sync(&d);
        let cur = fs::read_to_string(d.join(".harness/text/자료/계약.docx.txt")).unwrap();
        assert!(cur.contains("고친 계약서") && cur.contains(".harness/text/자료/계약.docx.v/ (1.txt = 처음)"), "{cur}");
        assert!(fs::read_to_string(d.join(".harness/text/자료/계약.docx.v/1.txt")).unwrap().contains("처음 계약서"));
        std::thread::sleep(std::time::Duration::from_millis(1100));
        docx(&f, "또 고친 계약서 금액 130");
        sync(&d);
        assert_eq!(versions(&d, "자료/계약.docx"), vec![1, 2]);
        // 처음 파일 보관: 고치기 전 보관본을 _보관/처음/ 에, 두 번째에는 그대로
        assert_eq!(keep_firsts(&d, since), vec!["_보관/처음/자료/계약.docx".to_string()]);
        let kept = d.join("_보관/처음/자료/계약.docx");
        let mut z = zip::ZipArchive::new(fs::File::open(&kept).unwrap()).unwrap();
        assert!(zip_entry(&mut z, "word/document.xml").unwrap().contains("처음 계약서"));
        assert!(keep_firsts(&d, since).is_empty());
        // 보관 폴더는 텍스트로 바꾸지 않는다
        sync(&d);
        assert!(!read_index(&d).keys().any(|k| k.starts_with("_보관")));
        // 새 대화: 처음(1)만 남긴다
        tidy_versions(&d);
        assert_eq!(versions(&d, "자료/계약.docx"), vec![1]);
        // 지우기: 되돌리기 보관소에 넣고 지운다, 보관 폴더 밖은 못 지운다
        assert!(unkeep(&d, "자료/계약.docx").is_err());
        unkeep(&d, "_보관/처음/자료/계약.docx").unwrap();
        assert!(!kept.exists() && !d.join("_보관").exists());
        assert!(fs::read_to_string(d.join(".harness/state/backup/index.tsv")).unwrap().contains("_보관/처음/자료/계약.docx"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn text_layer_paths_map_back() {
        assert_eq!(text_source(".harness/text/스캔/a.pdf.txt").as_deref(), Some("스캔/a.pdf"));
        assert_eq!(text_source(".harness/text/스캔/a.pdf.img/2.jpg").as_deref(), Some("스캔/a.pdf"));
        assert_eq!(text_source(".harness/text/index.tsv"), None);
        assert_eq!(text_source("스캔/a.pdf"), None);
    }

    #[test]
    fn redirect_output_shape() {
        let v: serde_json::Value = serde_json::from_str(&redirect_json("/p/.harness/text/a.pdf.txt")).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(v["hookSpecificOutput"]["updatedInput"]["file_path"], "/p/.harness/text/a.pdf.txt");
    }

    #[test]
    fn excel_dates_from_styles() {
        assert_eq!(excel_date(45992.0).as_deref(), Some("2025-12-01"));
        assert_eq!(excel_date(45292.5).as_deref(), Some("2024-01-01"));
        assert_eq!(excel_date(0.0), None);
        let st = r##"<styleSheet><numFmts count="2"><numFmt numFmtId="164" formatCode="yyyy&quot;년&quot; m&quot;월&quot; d&quot;일&quot;"/><numFmt numFmtId="165" formatCode="#,##0&quot;원&quot;"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>"##;
        assert_eq!(date_styles(st), vec![false, true, true, false]);
        let (t, _) = sheet_text_with(r#"<sheetData><row r="1"><c r="A1" s="1"><v>45992</v></c><c r="B1" s="2"><v>45995</v></c><c r="C1" s="3"><v>1200000</v></c><c r="D1"><v>45999</v></c></row></sheetData>"#, &[], &date_styles(st));
        assert_eq!(t, "2025-12-01\t2025-12-04\t1200000\t45999\n");
    }

    #[test]
    fn convert_real_files_and_index() {
        let d = std::env::temp_dir().join(format!("harness-text-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(d.join("자료")).unwrap();
        // 최소한의 docx (zip)
        {
            use std::io::Write;
            let f = fs::File::create(d.join("자료/보고.docx")).unwrap();
            let mut z = zip::ZipWriter::new(f);
            z.start_file("word/document.xml", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
            z.write_all(r#"<w:document xmlns:w="x"><w:body><w:p><w:r><w:t>안녕하세요</w:t></w:r></w:p></w:body></w:document>"#.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        fs::write(d.join("자료/깨진.xlsx"), "zip 아님").unwrap();
        fs::write(d.join("메모.txt"), "그대로 읽는 파일").unwrap();
        let r = sync(&d);
        assert_eq!((r.total, r.converted, r.failed), (2, 2, 1));
        let t = fs::read_to_string(d.join(".harness/text/자료/보고.docx.txt")).unwrap();
        assert!(t.starts_with("<!-- 원본: 자료/보고.docx") && t.ends_with("안녕하세요\n"));
        let idx = read_index(&d);
        assert_eq!(idx["자료/보고.docx"].state, "ok");
        assert_eq!(idx["자료/깨진.xlsx"].state, "fail");
        assert!(!idx.contains_key("메모.txt"));
        // 다시 돌리면 바꾸지 않는다
        assert_eq!(sync(&d).converted, 0);
        // peek 은 파일 이름 없이 종류와 앞부분만
        assert_eq!(peek(&d, 5, 200), vec![("문서".to_string(), "안녕하세요".to_string())]);
        // 원본이 사라지면 글도 지운다
        fs::remove_file(d.join("자료/보고.docx")).unwrap();
        sync(&d);
        assert!(!d.join(".harness/text/자료/보고.docx.txt").exists());
        let _ = fs::remove_dir_all(d);
    }
}
