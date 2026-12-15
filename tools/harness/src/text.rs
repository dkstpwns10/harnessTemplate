//! 문서 텍스트 층 (계획서 v2 N4): PDF·엑셀·워드·한글(hwpx)·파워포인트를 코드로 텍스트로 바꿔
//! `.harness/text/<원본 경로>.txt`에 두고, AI는 평소 원본 대신 이것을 읽는다 (원본을 열면 페이지·그림까지 읽어 비싸다).
//!
//! - `harness text sync [--json]`: 폴더 전체에서 새로 생기거나 바뀐 문서만 바꾼다 (앱이 폴더를 열 때 등).
//! - `harness text peek [--max N] [--chars N] [--json]`: 문서 몇 개의 앞부분 (파일 이름 없이 — 첫 규칙 만들기용).
//! - `harness hook guard-read`: AI가 원본 문서를 열려 하면 그 파일만 바로 바꾸고, 읽기 대상을 텍스트로 바꿔치기한다.
//!   같은 세션에서 같은 파일을 한 번 더 열면 원본을 연다 (숫자·표를 옮겨 적거나 모양이 필요할 때).
//!
//! 목록: `.harness/text/index.tsv` — 경로, 크기, 수정 시각, 방법, 상태(ok·empty·fail·big), 글자 수.
//! 원본 크기·수정 시각이 목록과 같으면 다시 바꾸지 않는다.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const DIR: &str = ".harness/text";
const INDEX: &str = ".harness/text/index.tsv";
const OPENED: &str = ".harness/state/text-opened";
const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_ROWS: usize = 2000;
const MAX_DOCS: usize = 5000;
const SKIP_DIRS: &[&str] = &["node_modules", "target", "__pycache__", "venv", "dist", "build"];

/// 코드로 바꿀 수 있는 문서 종류
pub fn convertible(rel: &str) -> bool {
    matches!(ext(rel).as_str(), "pdf" | "xlsx" | "xlsm" | "docx" | "hwpx" | "pptx")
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
    /// ok · empty(글자 없음 — 스캔 문서) · fail · big
    pub state: String,
    pub chars: usize,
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
        m.insert(f[0].to_string(), Entry { size: f[1].parse().unwrap_or(0), mtime: f[2].parse().unwrap_or(0), method: f[3].into(), state: f[4].into(), chars: f[5].parse().unwrap_or(0) });
    }
    m
}

fn write_index(root: &Path, m: &BTreeMap<String, Entry>) {
    let mut s = String::from("# 원본 경로\t크기\t수정 시각\t방법\t상태(ok·empty·fail·big)\t글자 수 — harness text 가 만든다. 직접 고치지 않는다.\n");
    for (k, e) in m {
        s += &format!("{k}\t{}\t{}\t{}\t{}\t{}\n", e.size, e.mtime, e.method, e.state, e.chars);
    }
    let _ = fs::create_dir_all(root.join(DIR));
    let _ = fs::write(root.join(INDEX), s);
}

/// 목록의 항목이 지금 원본과 같은가 (크기·수정 시각)
pub fn fresh(root: &Path, rel: &str, idx: &BTreeMap<String, Entry>) -> bool {
    match (idx.get(rel), stamp(&root.join(rel))) {
        (Some(e), Some((size, mtime))) => e.size == size && e.mtime == mtime && (e.state != "ok" || root.join(text_path(rel)).is_file()),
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

fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    // pdf 라이브러리는 망가진 파일에서 panic 할 수 있다 — 잡아서 실패로 기록한다
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes));
    std::panic::set_hook(prev);
    match r {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("읽는 중 멈춤".into()),
    }
}

/// 원본 하나를 바꾼다: (방법, 상태, 글)
pub fn convert(path: &Path) -> (String, String, String) {
    let e = ext(&path.to_string_lossy());
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        return ("추출".into(), "big".into(), String::new());
    }
    let r: Result<String, String> = match e.as_str() {
        "pdf" => fs::read(path).map_err(|e| e.to_string()).and_then(|b| pdf_text(&b)),
        _ => (|| {
            let f = fs::File::open(path).map_err(|e| e.to_string())?;
            let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
            Ok(match e.as_str() {
                "xlsx" | "xlsm" => xlsx_text(&mut z),
                "docx" => zip_entry(&mut z, "word/document.xml").map(|x| flow_text(&x)).unwrap_or_default(),
                "hwpx" => numbered(zip_names(&mut z), "Contents/section").iter().filter_map(|n| zip_entry(&mut z, n)).map(|x| flow_text(&x)).collect::<Vec<_>>().join("\n"),
                "pptx" => numbered(zip_names(&mut z), "ppt/slides/slide").iter().enumerate().filter_map(|(i, n)| zip_entry(&mut z, n).map(|x| format!("## 슬라이드 {}\n{}", i + 1, flow_text(&x)))).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            })
        })(),
    };
    match r {
        Ok(t) => {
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
            let state = if out.trim().is_empty() { "empty" } else { "ok" };
            ("추출".into(), state.into(), out)
        }
        Err(_) => ("추출".into(), "fail".into(), String::new()),
    }
}

/// 한 파일을 (필요하면) 바꾸고 목록을 갱신한다. 돌려주는 값: 그 파일의 항목
pub fn ensure(root: &Path, rel: &str, idx: &mut BTreeMap<String, Entry>) -> Option<Entry> {
    if fresh(root, rel, idx) {
        return idx.get(rel).cloned();
    }
    let src = root.join(rel);
    let (size, mtime) = stamp(&src)?;
    let (method, state, text) = convert(&src);
    let tp = root.join(text_path(rel));
    if state == "ok" {
        let _ = fs::create_dir_all(tp.parent().unwrap());
        let head = format!("<!-- 원본: {rel} · harness text 가 코드로 바꾼 글 (표는 탭·|로 구분, 모양·그림은 빠짐). 숫자·표를 결과물에 옮길 때는 원본을 확인한다. -->\n");
        let _ = fs::write(&tp, format!("{head}{text}"));
    } else {
        let _ = fs::remove_file(&tp);
    }
    let e = Entry { size, mtime, method, state, chars: text.chars().count() };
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
            if convertible(&rel) {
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
}

pub fn sync(root: &Path) -> SyncReport {
    let mut docs = vec![];
    walk(root, root, 0, &mut docs);
    let mut idx = read_index(root);
    let mut converted = 0;
    for rel in &docs {
        if !fresh(root, rel, &idx) {
            ensure(root, rel, &mut idx);
            converted += 1;
        }
    }
    // 사라진 원본의 글은 지운다
    let gone: Vec<String> = idx.keys().filter(|k| !docs.contains(k)).cloned().collect();
    for k in gone {
        let _ = fs::remove_file(root.join(text_path(&k)));
        idx.remove(&k);
    }
    write_index(root, &idx);
    SyncReport { converted, total: docs.len(), empty: idx.values().filter(|e| e.state == "empty").count(), failed: idx.values().filter(|e| e.state == "fail").count() }
}

/// 문서 몇 개의 앞부분 (파일 이름은 넣지 않는다): (종류, 앞부분)
pub fn peek(root: &Path, max: usize, chars: usize) -> Vec<(String, String)> {
    let idx = read_index(root);
    let kind = |rel: &str| match ext(rel).as_str() {
        "xlsx" | "xlsm" => "표",
        "docx" | "hwpx" => "문서",
        "pptx" => "발표 자료",
        _ => "PDF",
    };
    // 종류가 고르게 섞이도록: 종류마다 돌아가며 하나씩
    let mut by: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for (rel, e) in &idx {
        if e.state == "ok" {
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
                let body: String = t.lines().filter(|l| !l.starts_with("<!--") && !l.trim().is_empty()).collect::<Vec<_>>().join(" / ");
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
/// 텍스트 첫 줄이 원본 경로와 "숫자·표는 원본 확인"을 알려 준다. 같은 세션에서 같은 파일을 다시 열면 원본을 연다.
/// 글자가 없거나 바꾸지 못한 문서는 원본을 연다.
pub fn guard_read() -> i32 {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&input) else { return 0 };
    let Some(p) = v["tool_input"]["file_path"].as_str() else { return 0 };
    let root = crate::util::hook_root();
    let rel = crate::guard::rel_path(&root, p);
    if rel.starts_with('/') || rel.contains(':') || rel.starts_with("..") || !convertible(&rel) || rel.starts_with(".harness/") {
        return 0;
    }
    let root_p = PathBuf::from(&root);
    if !root_p.join(&rel).is_file() {
        return 0;
    }
    let opened_p = root_p.join(OPENED);
    let opened = fs::read_to_string(&opened_p).unwrap_or_default();
    if opened.lines().any(|l| l == rel) {
        return 0;
    }
    let mut idx = read_index(&root_p);
    let Some(e) = ensure(&root_p, &rel, &mut idx) else { return 0 };
    write_index(&root_p, &idx);
    if e.state != "ok" {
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
                println!("{}", serde_json::json!({"converted": r.converted, "total": r.total, "empty": r.empty, "failed": r.failed}));
            } else {
                println!("HARNESS TEXT: 문서 {}개 중 {}개를 새로 바꿈 (글자 없음 {}, 실패 {}) → {DIR}/", r.total, r.converted, r.empty, r.failed);
            }
            0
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
            eprintln!("usage: harness text <sync|peek [--max N] [--chars N]> [--json]");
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
