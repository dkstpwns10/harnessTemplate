//! 결과물 점검 (계획서 v2 N8): AI 대신 코드가 잰다 (사용량 0).
//!
//! - 합계: 표의 합계·총계·소계 줄이 위 숫자들의 합과 같은지 (엑셀·워드·한글·마크다운 표)
//! - 날짜: 없는 날짜(2월 30일), 날짜와 요일이 안 맞는 것("12월 18일(목)" — 2026년이면 금요일)
//! - 분량·꼭 들어갈 말·쓰면 안 되는 말·링크: `.harness/project/checks.toml` 에 적힌 것만
//!
//! `harness check [--since <초>] [--json] [--no-links] [파일...]` — since 이후 바뀐 결과물(숨은 폴더·_보관 제외)
//! `harness hook check-stop` (Claude Stop): 이번 답에서 바뀐 결과물에 걸린 것이 있으면 한 번만 돌려보낸다.

use crate::util::glob;
use std::fs;
use std::path::Path;

pub const CONF: &str = ".harness/project/checks.toml";
const TURN_START: &str = ".harness/state/turn-start";
const CHECKABLE: &[&str] = &["md", "txt", "csv", "tsv", "html", "htm", "pdf", "xlsx", "xlsm", "docx", "hwpx", "pptx"];

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub file: String,
    pub kind: &'static str,
    pub msg: String,
}

#[derive(Debug, Default)]
pub struct Len {
    pub files: String,
    pub min: Option<usize>,
    pub max: Option<usize>,
    pub spaces: bool,
}

#[derive(Debug, Default)]
pub struct Words {
    pub files: String,
    pub words: Vec<String>,
}

#[derive(Debug)]
pub struct Conf {
    pub sums: bool,
    pub dates: bool,
    pub links: bool,
    pub length: Vec<Len>,
    pub required: Vec<Words>,
    pub banned: Vec<Words>,
}

impl Default for Conf {
    fn default() -> Self {
        Conf { sums: true, dates: true, links: false, length: vec![], required: vec![], banned: vec![] }
    }
}

pub fn parse_conf(s: &str) -> Conf {
    let mut c = Conf::default();
    let Ok(v) = s.parse::<toml::Table>() else { return c };
    let b = |k: &str, d: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(d);
    c.sums = b("sums", true);
    c.dates = b("dates", true);
    c.links = b("links", false);
    let files = |t: &toml::Value| t.get("files").and_then(|x| x.as_str()).unwrap_or("*").to_string();
    for t in v.get("length").and_then(|x| x.as_array()).into_iter().flatten() {
        let n = |k: &str| t.get(k).and_then(|x| x.as_integer()).filter(|n| *n > 0).map(|n| n as usize);
        c.length.push(Len { files: files(t), min: n("min"), max: n("max"), spaces: t.get("spaces").and_then(|x| x.as_bool()).unwrap_or(true) });
    }
    for (key, out) in [("required", &mut c.required), ("banned", &mut c.banned)] {
        for t in v.get(key).and_then(|x| x.as_array()).into_iter().flatten() {
            let words: Vec<String> = t.get("words").and_then(|x| x.as_array()).into_iter().flatten().filter_map(|w| w.as_str()).map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
            if !words.is_empty() {
                out.push(Words { files: files(t), words });
            }
        }
    }
    c
}

pub fn load(root: &Path) -> Conf {
    fs::read_to_string(root.join(CONF)).map(|s| parse_conf(&s)).unwrap_or_default()
}

fn ext(p: &str) -> String {
    p.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// since 이후 생기거나 바뀐 결과물 (숨은 폴더·보관 폴더·점검 메모 폴더 제외)
pub fn targets(root: &Path, since: i64) -> Vec<String> {
    crate::safety::turn_diff(root, since)
        .into_iter()
        .filter(|c| c.kind != "deleted")
        .map(|c| c.rel)
        .filter(|r| !r.split('/').any(|p| p.starts_with('.')) && !r.starts_with("_보관/") && !r.starts_with("_점검/") && CHECKABLE.contains(&ext(r).as_str()))
        .collect()
}

// ---------------------------------------------------------------- 합계

/// "1,200" "₩1,200원" "(300)" "-3.5" "12%" → 숫자. 날짜·전화번호 같은 것은 None
pub fn num(s: &str) -> Option<f64> {
    let mut t = s.trim().replace([',', ' '], "");
    t = t.trim_start_matches(['₩', '$', '￦']).to_string();
    for suf in ["천원", "만원", "원정", "원", "개", "건", "명", "회", "%", "円"] {
        if let Some(x) = t.strip_suffix(suf) {
            t = x.to_string();
            break;
        }
    }
    let neg = t.starts_with('(') && t.ends_with(')');
    let t = t.trim_matches(['(', ')']);
    if t.is_empty() || !t.chars().enumerate().all(|(i, c)| c.is_ascii_digit() || c == '.' || (i == 0 && c == '-')) || t.matches('.').count() > 1 || t == "-" {
        return None;
    }
    t.parse::<f64>().ok().map(|v| if neg { -v } else { v })
}

fn cells(line: &str) -> Option<Vec<String>> {
    if line.contains('\t') {
        return Some(line.split('\t').map(|c| c.trim().to_string()).collect());
    }
    let l = line.trim();
    if l.contains(" | ") || (l.starts_with('|') && l.ends_with('|') && l.len() > 2) {
        let inner = l.trim_start_matches('|').trim_end_matches('|');
        if inner.chars().all(|c| matches!(c, '-' | ':' | '|' | ' ')) {
            return Some(vec![]); // 마크다운 구분 줄
        }
        return Some(inner.split('|').map(|c| c.trim().to_string()).collect());
    }
    None
}

fn total_kind(cells: &[String]) -> Option<(bool, String)> {
    let re = regex::Regex::new(r"(?i)^(합\s*계|총\s*계|총\s*합\s*계?|계|소\s*계|total|sum|subtotal)$").unwrap();
    for c in cells.iter().filter(|c| !c.is_empty()).take(2) {
        let c = c.trim_matches(['*', ' ', '[', ']']);
        if re.is_match(c) {
            let sub = c.replace(' ', "").starts_with("소계") || c.eq_ignore_ascii_case("subtotal");
            return Some((sub, c.to_string()));
        }
    }
    None
}

fn fmt(v: f64) -> String {
    let neg = v < 0.0;
    let r = (v.abs() * 100.0).round() / 100.0;
    let int = r.trunc() as u64;
    let frac = r - r.trunc();
    let s = int.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if frac > 0.0 {
        out += &format!("{:.2}", frac)[1..];
    }
    if neg {
        format!("-{out}")
    } else {
        out
    }
}

/// 표마다 합계·소계 줄을 위 숫자와 맞춰 본다
pub fn check_sums(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut table: Vec<Vec<String>> = vec![];
    let mut sheet = String::new();
    let mut flush = |table: &mut Vec<Vec<String>>, sheet: &str| {
        check_table(table, sheet, &mut out);
        table.clear();
    };
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("## 시트: ") {
            flush(&mut table, &sheet);
            sheet = name.trim().to_string();
            continue;
        }
        match cells(line) {
            Some(c) if c.is_empty() => {}
            Some(c) if c.len() >= 2 => table.push(c),
            _ => flush(&mut table, &sheet),
        }
    }
    flush(&mut table, &sheet);
    out
}

fn check_table(rows: &[Vec<String>], sheet: &str, out: &mut Vec<String>) {
    if rows.len() < 3 {
        return;
    }
    let header: Vec<String> = if rows[0].iter().all(|c| num(c).is_none()) { rows[0].clone() } else { vec![] };
    let mut seg_start = 0; // 소계 구간 시작
    for (i, r) in rows.iter().enumerate() {
        let Some((sub, label)) = total_kind(r) else { continue };
        let label_col = r.iter().position(|c| c.trim_matches(['*', ' ', '[', ']']) == label).unwrap_or(0);
        for (j, cell) in r.iter().enumerate() {
            if j == label_col || cell.contains('%') {
                continue;
            }
            let Some(t) = num(cell) else { continue };
            let from = if sub { seg_start } else { 0 };
            let vals: Vec<f64> = rows[from..i].iter().filter(|x| total_kind(x).is_none()).filter_map(|x| x.get(j).and_then(|c| num(c))).collect();
            if vals.len() < 2 {
                continue;
            }
            let s: f64 = vals.iter().sum();
            if (s - t).abs() > (t.abs() * 0.0005).max(1.0) {
                let col = header.get(j).filter(|h| !h.is_empty()).map(|h| format!("'{h}' ")).unwrap_or_default();
                let at = if sheet.is_empty() { String::new() } else { format!("시트 '{sheet}' ") };
                out.push(format!("{at}'{label}' 줄 {col}— 적힌 값 {}, 위 숫자 {}개의 합 {}", fmt(t), vals.len(), fmt(s)));
            }
        }
        if sub {
            seg_start = i + 1;
        }
    }
}

// ---------------------------------------------------------------- 날짜

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in(y: i64, m: i64) -> i64 {
    match m {
        2 if leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 0=일 … 6=토
pub fn weekday(y: i64, m: i64, d: i64) -> usize {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + t[(m - 1) as usize] + d) % 7) as usize
}

const WD: [char; 7] = ['일', '월', '화', '수', '목', '금', '토'];

fn this_year() -> i64 {
    // 1970-01-01 부터 날 수로 연도 (윤년 반영)
    let mut days = crate::util::now_secs() / 86400;
    let mut y = 1970;
    loop {
        let n = if leap(y) { 366 } else { 365 };
        if days < n {
            return y;
        }
        days -= n;
        y += 1;
    }
}

pub fn check_dates(text: &str, fallback_year: i64) -> Vec<String> {
    let wd = r"(?:\(\s*([월화수목금토일])(?:요일)?\s*\)|\s([월화수목금토일])요일)?";
    let full = regex::Regex::new(&format!(r"((?:19|20)\d\d)\s*[.\-/년]\s*(\d{{1,2}})\s*[.\-/월]\s*(\d{{1,2}})\s*일?\.?\s*{wd}")).unwrap();
    let short = regex::Regex::new(&format!(r"(\d{{1,2}})\s*월\s*(\d{{1,2}})\s*일\s*{wd}")).unwrap();
    // 문서에 가장 많이 나온 연도를 연도 없는 날짜의 연도로 본다
    let mut years: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    for c in regex::Regex::new(r"((?:19|20)\d\d)\s*(?:년|[.\-/]\s*\d)").unwrap().captures_iter(text) {
        *years.entry(c[1].parse().unwrap_or(0)).or_default() += 1;
    }
    let doc_year = years.iter().max_by_key(|(_, n)| **n).map(|(y, _)| *y);
    let year = doc_year.unwrap_or(fallback_year);
    let mut out = vec![];
    let mut spans = vec![];
    let mut judge = |y: i64, m: i64, d: i64, w: Option<char>, shown: &str, assumed: bool| {
        if !(1..=12).contains(&m) || d < 1 || d > days_in(y, m) {
            if !(assumed && m == 2 && d == 29) {
                out.push(format!("'{shown}' — 없는 날짜"));
            }
            return;
        }
        if let Some(w) = w {
            let real = WD[weekday(y, m, d)];
            if real != w {
                let note = if assumed { format!(" ({y}년으로 봄)") } else { String::new() };
                out.push(format!("'{shown}' — {y}년 {m}월 {d}일은 {real}요일{note}"));
            }
        }
    };
    for c in full.captures_iter(text) {
        let m0 = c.get(0).unwrap();
        spans.push((m0.start(), m0.end()));
        let n = |i: usize| c.get(i).and_then(|x| x.as_str().parse::<i64>().ok()).unwrap_or(0);
        let w = c.get(4).or(c.get(5)).and_then(|x| x.as_str().chars().next());
        judge(n(1), n(2), n(3), w, m0.as_str().trim(), false);
    }
    for c in short.captures_iter(text) {
        let m0 = c.get(0).unwrap();
        if spans.iter().any(|(s, e)| m0.start() < *e && m0.end() > *s) {
            continue;
        }
        // "2026.12월 18일" 처럼 앞에 연도가 붙은 것은 위에서 봤다
        let n = |i: usize| c.get(i).and_then(|x| x.as_str().parse::<i64>().ok()).unwrap_or(0);
        let w = c.get(3).or(c.get(4)).and_then(|x| x.as_str().chars().next());
        judge(year, n(1), n(2), w, m0.as_str().trim(), true);
    }
    out.dedup();
    out
}

// ---------------------------------------------------------------- 분량·낱말·링크

fn count(text: &str, spaces: bool) -> usize {
    text.lines().filter(|l| !l.starts_with("<!--")).map(|l| l.chars().filter(|c| if spaces { *c != '\r' } else { !c.is_whitespace() }).count()).sum()
}

fn snippet(text: &str, at: usize, w: &str) -> String {
    let before: String = text[..at].chars().rev().take(12).collect::<Vec<_>>().into_iter().rev().collect();
    let after: String = text[at + w.len()..].chars().take(12).collect();
    format!("…{}{w}{}…", before.replace('\n', " "), after.replace('\n', " "))
}

fn links(text: &str) -> Vec<String> {
    let re = regex::Regex::new(r#"https?://[^\s<>"'\)\]|]+"#).unwrap();
    let mut v: Vec<String> = re.find_iter(text).map(|m| m.as_str().trim_end_matches(['.', ',', ';']).to_string()).collect();
    v.sort();
    v.dedup();
    v.truncate(20);
    v
}

/// curl 로 연다 (없으면 None — 점검 못 함). 4xx·5xx·연결 실패면 Some(코드)
fn dead_link(url: &str) -> Option<Option<String>> {
    let out = std::process::Command::new("curl").args(["-s", "-o", if cfg!(windows) { "NUL" } else { "/dev/null" }, "-w", "%{http_code}", "-L", "--max-time", "8", "-A", "Mozilla/5.0", url]).output().ok()?;
    let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let n: u32 = code.parse().unwrap_or(0);
    Some(if n == 0 || n >= 400 { Some(if n == 0 { "열리지 않음".into() } else { format!("{n}") }) } else { None })
}

/// 파일 하나 점검
pub fn check_file(root: &Path, rel: &str, c: &Conf, with_links: bool) -> Vec<Finding> {
    let mut out = vec![];
    let Some(text) = crate::text::plain_text(&root.join(rel)) else { return out };
    let mut push = |kind: &'static str, msg: String| out.push(Finding { file: rel.to_string(), kind, msg });
    if c.sums {
        for m in check_sums(&text) {
            push("합계", m);
        }
    }
    if c.dates {
        for m in check_dates(&text, this_year()) {
            push("날짜", m);
        }
    }
    for l in c.length.iter().filter(|l| glob(&l.files, rel)) {
        let n = count(&text, l.spaces);
        let unit = if l.spaces { "자(공백 포함)" } else { "자(공백 빼고)" };
        let range = match (l.min, l.max) {
            (Some(a), Some(b)) => format!("{a}~{b}자"),
            (Some(a), None) => format!("{a}자 이상"),
            (None, Some(b)) => format!("{b}자 이하"),
            _ => continue,
        };
        if l.min.map(|a| n < a).unwrap_or(false) || l.max.map(|b| n > b).unwrap_or(false) {
            push("분량", format!("글자 수 {n}{unit} — 기준 {range}"));
        }
    }
    let lower = text.to_lowercase();
    for w in c.required.iter().filter(|w| glob(&w.files, rel)) {
        let miss: Vec<&String> = w.words.iter().filter(|x| !lower.contains(&x.to_lowercase())).collect();
        if !miss.is_empty() {
            push("빠진 항목", format!("꼭 들어갈 말이 없음: {}", miss.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")));
        }
    }
    for w in c.banned.iter().filter(|w| glob(&w.files, rel)) {
        for x in &w.words {
            if let Some(at) = text.find(x.as_str()) {
                push("쓰면 안 되는 말", format!("'{x}' {}", snippet(&text, at, x)));
            }
        }
    }
    if c.links && with_links {
        for u in links(&text) {
            match dead_link(&u) {
                None => break, // curl 없음
                Some(Some(code)) => push("링크", format!("{u} — {code}")),
                Some(None) => {}
            }
        }
    }
    out
}

pub fn check_all(root: &Path, files: &[String], with_links: bool) -> Vec<Finding> {
    let c = load(root);
    files.iter().flat_map(|f| check_file(root, f, &c, with_links)).collect()
}

/// 답(턴)이 시작될 때 부른다 (prompt-submit)
pub fn mark_turn_start(root: &Path) {
    let p = root.join(TURN_START);
    let _ = fs::create_dir_all(p.parent().unwrap());
    let _ = fs::write(p, crate::util::now_secs().to_string());
}

/// Claude Stop hook: 이번 답에서 바뀐 결과물에 걸린 것이 있으면 한 번 돌려보낸다 (두 번째 멈춤은 막지 않는다)
pub fn stop_hook() -> i32 {
    use std::io::Read;
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let v: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    if v["stop_hook_active"] == true {
        return 0;
    }
    let root = std::path::PathBuf::from(crate::util::hook_root());
    let Some(since) = fs::read_to_string(root.join(TURN_START)).ok().and_then(|s| s.trim().parse::<i64>().ok()) else { return 0 };
    let files = targets(&root, since);
    let found = check_all(&root, &files, false);
    if found.is_empty() {
        return 0;
    }
    let mut reason = String::from("코드 점검에서 확인할 곳이 나왔다. 실제로 틀렸으면 고치고, 맞다면(일부러 그런 값 등) 고치지 말고 답에 이유를 한 줄 적고 끝낸다.\n");
    for f in found.iter().take(8) {
        reason += &format!("- {} [{}] {}\n", f.file, f.kind, f.msg);
    }
    if found.len() > 8 {
        reason += &format!("- 그 밖에 {}곳\n", found.len() - 8);
    }
    println!("{}", serde_json::json!({"decision": "block", "reason": reason}));
    0
}

pub fn run(args: &[String]) -> i32 {
    let root = Path::new(".");
    let json = args.iter().any(|a| a == "--json");
    let since = args.iter().position(|a| a == "--since").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i64>().ok());
    let skip: Vec<usize> = args.iter().position(|a| a == "--since").map(|i| vec![i, i + 1]).unwrap_or_default();
    let mut files: Vec<String> = args.iter().enumerate().filter(|(i, a)| !a.starts_with("--") && !skip.contains(i)).map(|(_, a)| a.replace('\\', "/")).collect();
    if let Some(s) = since {
        files.extend(targets(root, s));
    }
    files.sort();
    files.dedup();
    files.retain(|f| root.join(f).is_file());
    let found = check_all(root, &files, !args.iter().any(|a| a == "--no-links"));
    if json {
        let c = load(root);
        let mut kinds = vec![];
        if c.sums {
            kinds.push("합계");
        }
        if c.dates {
            kinds.push("날짜");
        }
        if !c.length.is_empty() {
            kinds.push("분량");
        }
        if !c.required.is_empty() {
            kinds.push("빠진 항목");
        }
        if !c.banned.is_empty() {
            kinds.push("쓰면 안 되는 말");
        }
        if c.links {
            kinds.push("링크");
        }
        println!("{}", serde_json::json!({"files": files, "kinds": kinds, "findings": found.iter().map(|f| serde_json::json!({"file": f.file, "kind": f.kind, "msg": f.msg})).collect::<Vec<_>>()}));
    } else if found.is_empty() {
        println!("CHECK: 결과물 {}개 점검 — 걸린 것 없음", files.len());
    } else {
        println!("CHECK: 결과물 {}개 점검 — 확인할 곳 {}개", files.len(), found.len());
        for f in &found {
            println!("- {} [{}] {}", f.file, f.kind, f.msg);
        }
    }
    if found.is_empty() {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(num("1,200"), Some(1200.0));
        assert_eq!(num("₩48,300원"), Some(48300.0));
        assert_eq!(num("(300)"), Some(-300.0));
        assert_eq!(num("-3.5"), Some(-3.5));
        assert_eq!(num("2026-12-01"), None);
        assert_eq!(num("031-123-4567"), None);
        assert_eq!(num("청소비"), None);
        assert_eq!(num(""), None);
    }

    #[test]
    fn sums_in_sheet_and_markdown() {
        let xlsx = "## 시트: 11월\n항목\t금액\t건수\n일반관리비\t48,300\t1\n청소비\t12,500\t1\n승강기\t7,200\t1\n합계\t68,000\t3\n\n## 시트: 12월\n항목\t금액\n가\t100\n나\t200\n소계\t300\n다\t50\n라\t50\n소계\t90\n합계\t400\n";
        let f = check_sums(xlsx);
        assert_eq!(f, vec!["시트 '12월' '소계' 줄 '금액' — 적힌 값 90, 위 숫자 2개의 합 100".to_string()], "{f:?}");
        let md = "| 항목 | 금액 |\n|---|---|\n| 가 | 1,000원 |\n| 나 | 2,500원 |\n| **합계** | 3,600원 |\n";
        assert_eq!(check_sums(md), vec!["'합계' 줄 '금액' — 적힌 값 3,600, 위 숫자 2개의 합 3,500".to_string()]);
        // 비율 칸과 숫자 하나뿐인 칸은 보지 않는다
        assert!(check_sums("항목\t비율\t금액\n가\t40%\t10\n나\t50%\t20\n합계\t100%\t30\n").is_empty());
    }

    #[test]
    fn dates_and_weekdays() {
        assert_eq!(WD[weekday(2026, 12, 18)], '금');
        assert_eq!(WD[weekday(2024, 2, 29)], '목');
        let t = "2026년 11월분 관리비 안내\n12월 18일(목) 오전 10시 소독\n2026. 12. 25.(금) 납부\n2027-02-30 마감\n12월 1일 회의";
        let f = check_dates(t, 2030);
        assert_eq!(f, vec!["'2027-02-30' — 없는 날짜".to_string(), "'12월 18일(목)' — 2026년 12월 18일은 금요일 (2026년으로 봄)".to_string()], "{f:?}");
        assert!(check_dates("2026년 12월 18일 금요일", 2026).is_empty());
    }

    #[test]
    fn conf_length_words() {
        let c = parse_conf("sums = false\nlinks = true\n[[length]]\nfiles = \"*.md\"\nmin = 10\nmax = 20\n[[required]]\nwords = [\"참고문헌\"]\n[[banned]]\nwords = [\"반드시 보상\", \"\"]\n");
        assert!(!c.sums && c.dates && c.links);
        assert_eq!((c.length[0].min, c.length[0].max, c.length[0].files.as_str()), (Some(10), Some(20), "*.md"));
        assert_eq!(c.banned[0].words, vec!["반드시 보상"]);
        let d = std::env::temp_dir().join(format!("harness-check-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("답장.md"), "불편을 드려 죄송합니다. 반드시 보상해 드리겠습니다.").unwrap();
        let f = check_file(&d, "답장.md", &c, false);
        let kinds: Vec<&str> = f.iter().map(|x| x.kind).collect();
        assert_eq!(kinds, vec!["분량", "빠진 항목", "쓰면 안 되는 말"], "{f:?}");
        assert!(f[0].msg.starts_with("글자 수 2") && f[2].msg.contains("반드시 보상"));
        let _ = fs::remove_dir_all(d);
    }
}
