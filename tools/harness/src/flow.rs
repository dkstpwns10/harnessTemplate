//! harness flow: 반복 업무 흐름(흐름.md + 번호 붙은 단계 폴더)을 찾고 점검한다.
//! `list`는 앱이 JSON을 그대로 읽는다 (모양을 바꾸지 말 것). `check`는 "기억 없는 사람이 따라가 보기"의 기계 판정이다.

use regex::Regex;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

const SKIP_DIRS: [&str; 3] = ["node_modules", "target", "_archive"];
const MAX_DEPTH: usize = 3;
const FLOW_MAX_LINES: usize = 60;
const TOKEN_WARN: usize = 8000;
const SECTIONS: [&str; 4] = ["읽을 것", "할 일", "결과", "점검"];

pub fn run(args: &[String]) -> i32 {
    let json = args.iter().any(|a| a == "--json");
    let rest: Vec<&String> = args.iter().skip(1).filter(|a| !a.starts_with("--")).collect();
    match args.first().map(String::as_str).unwrap_or("") {
        "list" => list(Path::new("."), json),
        "check" => {
            let sel: Vec<String> = rest.iter().map(|s| s.to_string()).collect();
            check(Path::new("."), &sel, json)
        }
        _ => {
            eprintln!("usage: harness flow list [--json] | check [<흐름폴더>…] [--json]");
            2
        }
    }
}

// ---------- 찾기 ----------

fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "_보관" || SKIP_DIRS.contains(&name)
}

fn subdirs(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false)).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// 작업 폴더 루트 기준 `/` 경로 목록. 깊이 3까지, `흐름.md`가 있는 폴더 (그 안쪽은 더 찾지 않는다).
pub fn find_flows(root: &Path) -> Vec<String> {
    fn go(root: &Path, rel: &str, depth: usize, out: &mut Vec<String>) {
        for name in subdirs(&root.join(rel)) {
            if skip_dir(&name) {
                continue;
            }
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if root.join(&r).join("흐름.md").is_file() {
                out.push(r);
            } else if depth < MAX_DEPTH {
                go(root, &r, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    go(root, "", 1, &mut out);
    out
}

fn is_stage_name(n: &str) -> bool {
    let c: Vec<char> = n.chars().collect();
    c.len() >= 3 && c[0].is_ascii_digit() && c[1].is_ascii_digit() && c[2] == '_'
}

fn stages(flow: &Path) -> Vec<String> {
    subdirs(flow).into_iter().filter(|n| is_stage_name(n)).collect()
}

fn first_title(p: &Path) -> Option<String> {
    let text = crate::util::read_lossy(p)?;
    let mut fence = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        if l.trim_start().starts_with("```") {
            fence = !fence;
        }
        if !fence {
            if let Some(t) = l.strip_prefix("# ") {
                let t = t.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

fn strip_num(s: &str) -> &str {
    if is_stage_name(s) { &s[3..] } else { s }
}

fn count_files(dir: &Path, top: bool) -> usize {
    let Ok(rd) = fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        // .gitkeep 같은 숨김 파일은 결과가 아니다
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if t.is_dir() {
            n += count_files(&e.path(), false);
        } else if !(top && e.file_name().to_string_lossy() == "점검.md") {
            n += 1;
        }
    }
    n
}

/// 점검.md 첫 줄 → ("pass"|"fail", 이유)
fn read_check(p: &Path) -> Option<(&'static str, Option<String>)> {
    let text = crate::util::read_lossy(p)?;
    let first = text.trim_start_matches('\u{feff}').lines().find(|l| !l.trim().is_empty())?.trim().to_string();
    let low = first.to_lowercase();
    if first.starts_with("통과") || low == "pass" || low.starts_with("pass ") || low.starts_with("pass:") {
        return Some(("pass", None));
    }
    let reason = |s: &str| {
        let r = s.trim().trim_start_matches([':', '：']).trim().to_string();
        if r.is_empty() { None } else { Some(r) }
    };
    if let Some(r) = first.strip_prefix("실패") {
        return Some(("fail", reason(r)));
    }
    if low.starts_with("fail") {
        return Some(("fail", reason(&first[4..])));
    }
    None
}

// ---------- list ----------

fn flow_value(root: &Path, dir: &str) -> Value {
    let fp = root.join(dir);
    let title = first_title(&fp.join("흐름.md")).unwrap_or_else(|| dir.rsplit('/').next().unwrap_or(dir).to_string());
    let mut st = Vec::new();
    for s in stages(&fp) {
        let sp = fp.join(&s);
        let contract = sp.join("단계.md").is_file();
        let raw = if contract { first_title(&sp.join("단계.md")) } else { None };
        let stitle = match raw {
            Some(t) => strip_num(&t).to_string(),
            None => strip_num(&s).to_string(),
        };
        let outputs = count_files(&sp.join("결과"), true);
        let (check, reason) = match read_check(&sp.join("결과").join("점검.md")) {
            Some((c, r)) => (json!(c), r.map(Value::from).unwrap_or(Value::Null)),
            None => (Value::Null, Value::Null),
        };
        st.push(json!({"dir": s, "title": stitle, "contract": contract, "outputs": outputs, "check": check, "reason": reason}));
    }
    json!({"dir": dir, "title": title, "stages": st})
}

fn list(root: &Path, json_out: bool) -> i32 {
    let flows: Vec<Value> = find_flows(root).iter().map(|d| flow_value(root, d)).collect();
    if json_out {
        println!("{}", json!({"flows": flows}));
        return 0;
    }
    if flows.is_empty() {
        println!("아직 반복 업무 흐름이 없어요. (`흐름.md`가 있는 폴더를 흐름으로 봐요)");
        return 0;
    }
    println!("반복 업무 흐름 {}개", flows.len());
    for f in &flows {
        let sts = f["stages"].as_array().cloned().unwrap_or_default();
        println!("- {} ({}) - 단계 {}개", f["title"].as_str().unwrap_or(""), f["dir"].as_str().unwrap_or(""), sts.len());
        for s in &sts {
            let state = match (s["check"].as_str(), s["reason"].as_str()) {
                (Some("pass"), _) => "점검 통과".to_string(),
                (Some("fail"), Some(r)) => format!("점검 실패: {r}"),
                (Some("fail"), None) => "점검 실패".to_string(),
                _ => "아직 점검 전".to_string(),
            };
            let note = if s["contract"].as_bool() == Some(true) { "" } else { " (단계.md 없음)" };
            println!("    {}: {} - 결과 {}개, {}{}", s["dir"].as_str().unwrap_or(""), s["title"].as_str().unwrap_or(""), s["outputs"], state, note);
        }
    }
    0
}

// ---------- check ----------

struct Issue {
    error: bool,
    flow: String,
    file: String,
    msg: String,
}

fn est_tokens(text: &str) -> usize {
    let (mut cjk, mut other) = (0usize, 0usize);
    for c in text.chars() {
        let u = c as u32;
        let wide = (0xAC00..=0xD7AF).contains(&u)
            || (0x1100..=0x11FF).contains(&u)
            || (0x3130..=0x318F).contains(&u)
            || (0x3040..=0x30FF).contains(&u)
            || (0x3400..=0x9FFF).contains(&u)
            || (0xFF00..=0xFFEF).contains(&u);
        if wide { cjk += 1 } else { other += 1 }
    }
    cjk + other.div_ceil(4)
}

/// 단계.md를 `## ` 절로 나눈다 (코드 블록 안의 `##`는 제목이 아니다).
fn sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut fence = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        if l.trim_start().starts_with("```") {
            fence = !fence;
        }
        if !fence {
            if let Some(h) = l.strip_prefix("## ") {
                out.push((h.trim().to_string(), Vec::new()));
                continue;
            }
        }
        if let Some(last) = out.last_mut() {
            last.1.push(l.to_string());
        }
    }
    out
}

fn first_backtick(s: &str) -> Option<String> {
    let a = s.find('`')?;
    let b = s[a + 1..].find('`')?;
    let t = s[a + 1..a + 1 + b].trim();
    if t.is_empty() { None } else { Some(t.to_string()) }
}

fn exists_any(stage: &Path, flow: &Path, p: &str) -> bool {
    stage.join(p).exists() || flow.join(p).exists()
}

fn md_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let name = e.file_name().to_string_lossy().to_string();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if name.starts_with('.') || name == "결과" || name == "_보관" {
                continue;
            }
            md_files(&e.path(), out);
        } else if name.ends_with(".md") {
            out.push(e.path());
        }
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).to_string()
}

fn check_links(root: &Path, flow: &str, issues: &mut Vec<Issue>) {
    let link = Regex::new(r"\[[^\]]*\]\(\s*<?([^)\s>]+)>?[^)]*\)").unwrap();
    let code = Regex::new(r"`[^`]*`").unwrap();
    let mut files = Vec::new();
    md_files(&root.join(flow), &mut files);
    for f in files {
        let Some(text) = crate::util::read_lossy(&f) else { continue };
        let rel = f.strip_prefix(root).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        let mut fence = false;
        for l in text.lines() {
            if l.trim_start().starts_with("```") {
                fence = !fence;
                continue;
            }
            if fence {
                continue;
            }
            let l = code.replace_all(l, "");
            for c in link.captures_iter(&l) {
                let raw = &c[1];
                let low = raw.to_lowercase();
                if raw.contains('{') || raw.starts_with('#') || raw.starts_with('/') || low.contains("://") || low.starts_with("mailto:") || low.starts_with("tel:") {
                    continue;
                }
                let t = raw.split(['#', '?']).next().unwrap_or("");
                if t.is_empty() {
                    continue;
                }
                let t = pct_decode(t);
                if !f.parent().unwrap_or(root).join(&t).exists() {
                    issues.push(Issue { error: true, flow: flow.to_string(), file: rel.clone(), msg: format!("링크 `{raw}` 가 가리키는 곳이 없어요.") });
                }
            }
        }
    }
}

fn check_flow(root: &Path, flow: &str, issues: &mut Vec<Issue>) {
    let fp = root.join(flow);
    let mut add = |error: bool, file: String, msg: String| issues.push(Issue { error, flow: flow.to_string(), file, msg });
    let guide = fp.join("흐름.md");
    if !guide.is_file() {
        add(true, flow.to_string(), "`흐름.md` 안내판이 없어요.".into());
        return;
    }
    let n = crate::util::read_lossy(&guide).map(|t| t.lines().count()).unwrap_or(0);
    if n > FLOW_MAX_LINES {
        add(false, format!("{flow}/흐름.md"), format!("`흐름.md`가 {n}줄이에요. {FLOW_MAX_LINES}줄 이하로 줄이고 내용은 다른 파일을 가리키게 하세요."));
    }
    let sts = stages(&fp);
    if sts.is_empty() {
        add(false, format!("{flow}/흐름.md"), "단계 폴더(`01_이름` 처럼 번호로 시작하는 폴더)가 하나도 없어요.".into());
    }
    for s in &sts {
        let sp = fp.join(s);
        let cfile = format!("{flow}/{s}/단계.md");
        let Some(text) = (if sp.join("단계.md").is_file() { crate::util::read_lossy(sp.join("단계.md")) } else { None }) else {
            add(true, format!("{flow}/{s}"), format!("`{s}` 폴더에 `단계.md`(할 일 계약서)가 없어요."));
            continue;
        };
        if !sp.join("결과").is_dir() {
            add(false, format!("{flow}/{s}"), format!("`{s}` 폴더에 `결과/` 폴더가 없어요. 만들어 두면 좋아요."));
        }
        let secs = sections(&text);
        let mut tokens = est_tokens(&text);
        for want in SECTIONS {
            match secs.iter().find(|(h, _)| h.starts_with(want)) {
                None => add(true, cfile.clone(), format!("`단계.md`에 '## {want}' 절이 없어요.")),
                Some((_, body)) if body.iter().all(|l| l.trim().is_empty()) => add(true, cfile.clone(), format!("'## {want}' 절이 비어 있어요.")),
                _ => {}
            }
        }
        if let Some((_, body)) = secs.iter().find(|(h, _)| h.starts_with("읽을 것")) {
            for l in body {
                let t = l.trim().trim_start_matches(['-', '*', ' ']).trim_start_matches("**");
                if t.starts_with("읽지 말 것") {
                    continue;
                }
                let head = t.split('`').next().unwrap_or("");
                let Some(p) = first_backtick(t) else { continue };
                if p.contains('{') {
                    continue;
                }
                let p = p.trim_end_matches('/').to_string();
                if head.contains("매번") {
                    if exists_any(&sp, &fp, &p) {
                        for base in [&sp, &fp] {
                            let full = base.join(&p);
                            if full.is_file() {
                                tokens += crate::util::read_lossy(&full).map(|x| est_tokens(&x)).unwrap_or(0);
                                break;
                            }
                        }
                    } else {
                        add(true, cfile.clone(), format!("'읽을 것'의 매번 쓰는 파일 `{p}` 이 없어요."));
                    }
                } else if head.contains("이번 작업") || head.contains("이번 회차") {
                    let parent = Path::new(&p).parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                    if !parent.is_empty() && !exists_any(&sp, &fp, &parent) {
                        add(true, cfile.clone(), format!("'읽을 것'의 이번 작업 파일 `{p}` 의 상위 폴더도 없어요."));
                    }
                }
            }
        }
        if tokens > TOKEN_WARN {
            add(false, cfile.clone(), format!("`단계.md`와 매번 읽는 파일이 합쳐 약 {tokens} 토큰이에요. 한 번에 읽기엔 많으니 단계를 나누거나 자료를 줄이세요."));
        }
    }
    check_links(root, flow, issues);
}

fn norm_arg(a: &str) -> String {
    let s = a.replace('\\', "/");
    let s = s.trim_start_matches("./").trim_end_matches('/');
    s.to_string()
}

fn check(root: &Path, sel: &[String], json_out: bool) -> i32 {
    let flows: Vec<String> = if sel.is_empty() { find_flows(root) } else { sel.iter().map(|s| norm_arg(s)).collect() };
    let mut issues = Vec::new();
    for f in &flows {
        check_flow(root, f, &mut issues);
    }
    let errors = issues.iter().filter(|i| i.error).count();
    if json_out {
        let v: Vec<Value> = issues
            .iter()
            .map(|i| json!({"level": if i.error {"error"} else {"warn"}, "flow": i.flow, "file": i.file, "msg": i.msg}))
            .collect();
        println!("{}", json!({"ok": errors == 0, "issues": v}));
    } else {
        if flows.is_empty() {
            println!("점검할 흐름이 없어요.");
        }
        for i in &issues {
            println!("{} {}: {}", if i.error { "고쳐야 해요" } else { "참고" }, i.file, i.msg);
        }
        if !flows.is_empty() {
            if errors == 0 {
                println!("흐름 {}개 점검 끝: 고쳐야 할 곳이 없어요.{}", flows.len(), if issues.is_empty() { "" } else { " (참고 사항은 위를 보세요)" });
            } else {
                println!("흐름 {}개 점검 끝: 고쳐야 할 곳 {errors}군데.", flows.len());
            }
        }
    }
    if errors > 0 { 1 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("harness-flow-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn w(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    const STAGE: &str = "# 01_조사 - 자료 모으기\n\n## 읽을 것\n- 이번 작업: `../요청.md`\n- 매번: `../_자료/말투.md`\n읽지 말 것: 다른 작업\n\n## 할 일\n1. 읽을 것이 없거나 비어 있으면 멈춘다.\n\n## 결과\n`결과/조사.md`\n\n## 점검\n사람이 훑어본다.\n";
    fn good(root: &Path) {
        w(root, "블로그-글/흐름.md", "# 블로그 글\n\n목적\n\n[조사](01_조사/단계.md)\n");
        w(root, "블로그-글/_자료/말투.md", "친근하게\n");
        w(root, "블로그-글/01_조사/단계.md", STAGE);
        w(root, "블로그-글/01_조사/결과/조사.md", "x");
        w(root, "블로그-글/01_조사/결과/점검.md", "통과\n");
        w(root, "블로그-글/02_초안/단계.md", &STAGE.replace("01_조사", "02_초안").replace("`../요청.md`", "`../01_조사/결과/조사.md`"));
        w(root, "블로그-글/02_초안/결과/점검.md", "실패: 분량 초과\n");
        w(root, "블로그-글/02_초안/결과/.gitkeep", "");
    }
    fn errs(root: &Path, flow: &str) -> Vec<String> {
        let mut v = Vec::new();
        check_flow(root, flow, &mut v);
        v.into_iter().filter(|i| i.error).map(|i| i.msg).collect()
    }

    #[test]
    fn good_flow_passes_and_lists() {
        let r = tmp("good");
        good(&r);
        w(&r, "블로그-글/_보관/2024/흐름.md", "# 옛날\n");
        assert_eq!(find_flows(&r), vec!["블로그-글"]);
        assert!(errs(&r, "블로그-글").is_empty(), "{:?}", errs(&r, "블로그-글"));
        let v = flow_value(&r, "블로그-글");
        assert_eq!(v["title"], "블로그 글");
        assert_eq!(v["stages"].as_array().unwrap().len(), 2);
        assert_eq!(v["stages"][0]["title"], "조사 - 자료 모으기");
        assert_eq!(v["stages"][0]["outputs"], 1);
        assert_eq!(v["stages"][0]["check"], "pass");
        assert_eq!(v["stages"][1]["check"], "fail");
        assert_eq!(v["stages"][1]["reason"], "분량 초과");
        assert_eq!(v["stages"][1]["outputs"], 0);
    }

    #[test]
    fn missing_section_and_inputs() {
        let r = tmp("bad");
        good(&r);
        w(&r, "블로그-글/01_조사/단계.md", &STAGE.replace("## 점검\n사람이 훑어본다.\n", ""));
        assert!(errs(&r, "블로그-글").iter().any(|m| m.contains("## 점검")));
        w(&r, "블로그-글/01_조사/단계.md", &STAGE.replace("말투.md", "없는.md"));
        assert!(errs(&r, "블로그-글").iter().any(|m| m.contains("../_자료/없는.md")));
        // 이번 작업 입력은 파일이 없어도 상위 폴더가 있으면 통과
        w(&r, "블로그-글/01_조사/단계.md", STAGE);
        assert!(errs(&r, "블로그-글").is_empty());
        w(&r, "블로그-글/01_조사/단계.md", &STAGE.replace("`../요청.md`", "`../없는폴더/요청.md`"));
        assert!(errs(&r, "블로그-글").iter().any(|m| m.contains("상위 폴더")));
    }

    #[test]
    fn links_checked_except_code_and_results() {
        let r = tmp("links");
        good(&r);
        w(&r, "블로그-글/흐름.md", "# 블로그 글\n[깨짐](없는.md) [웹](https://x.y) [앵커](#a) [틀](`{x}.md`)\n`[코드](없음.md)`\n```\n[블록](없음.md)\n```\n");
        w(&r, "블로그-글/01_조사/결과/조사.md", "[결과속](없음.md)");
        let e = errs(&r, "블로그-글");
        assert_eq!(e.len(), 1, "{e:?}");
        assert!(e[0].contains("없는.md"));
    }

    #[test]
    fn warnings() {
        let r = tmp("warn");
        good(&r);
        w(&r, "블로그-글/흐름.md", &"# 길다\n".repeat(61));
        let mut v = Vec::new();
        check_flow(&r, "블로그-글", &mut v);
        assert!(v.iter().any(|i| !i.error && i.msg.contains("줄이에요")));
        fs::remove_dir_all(r.join("블로그-글/02_초안/결과")).unwrap();
        let mut v = Vec::new();
        check_flow(&r, "블로그-글", &mut v);
        assert!(v.iter().any(|i| !i.error && i.msg.contains("`결과/` 폴더가 없어요")));
        assert!(est_tokens("가나다라") == 4 && est_tokens("abcdefgh") == 2);
    }
}
