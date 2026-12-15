//! 비개발자용 안전망: 수정 전 원본 자동 보관(backup)과 되돌리기(restore), 작업 폴더 밖 쓰기 판정.
//! 보관 위치: .harness/state/backup/ (git 제외). 색인: backup/index.tsv
//!   <unix초>\t<시각>\t<경로>\t<보관 파일 | ->\t<cksum>      ('-' = 그 시점에 파일이 없었음 → 되돌리면 지운다)

use crate::util::*;
use std::fs;
use std::path::{Path, PathBuf};

const DIR: &str = ".harness/state/backup";
const KEEP_DAYS: i64 = 14;
const KEEP_MAX: usize = 5000;
const MAX_BYTES: u64 = 20 * 1024 * 1024;

struct Entry {
    secs: i64,
    at: String,
    rel: String,
    stored: String,
    sum: String,
}

fn index_path(root: &Path) -> PathBuf {
    root.join(DIR).join("index.tsv")
}

fn read_index(root: &Path) -> Vec<Entry> {
    read_lossy(index_path(root))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            (f.len() == 5).then(|| Entry {
                secs: f[0].parse().unwrap_or(0),
                at: f[1].into(),
                rel: f[2].into(),
                stored: f[3].into(),
                sum: f[4].into(),
            })
        })
        .collect()
}

fn write_index(root: &Path, es: &[Entry]) {
    let text: String = es.iter().map(|e| format!("{}\t{}\t{}\t{}\t{}\n", e.secs, e.at, e.rel, e.stored, e.sum)).collect();
    let _ = fs::write(index_path(root), text);
}

/// 작업 폴더 안인가. 시스템 임시 폴더는 예외로 허용한다.
pub fn inside_workspace(root: &str, target: &str) -> bool {
    let tmp = std::env::temp_dir();
    // temp_dir()와 그 실제 경로, 그리고 TEMP/TMP/TMPDIR 환경변수가 가리키는 폴더 (Windows는 8.3 짧은 이름으로 오기도 한다)
    let mut tmps: Vec<String> = Vec::new();
    let mut cands = vec![tmp.to_string_lossy().into_owned(), fs::canonicalize(&tmp).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()];
    for k in ["TEMP", "TMP", "TMPDIR"] {
        if let Some(v) = crate::util::env_nonempty(k) {
            cands.push(crate::util::native_path(&v));
        }
    }
    for c in cands {
        if !c.is_empty() && !tmps.contains(&c) {
            tmps.push(c);
        }
    }
    let win = cfg!(windows);
    if inside_with(root, target, win, &tmps) {
        return true;
    }
    // Windows: 8.3 짧은 이름(RUNNER~1)·심볼릭 링크처럼 글자는 다르지만 같은 폴더인 경우 — 실제 경로로 한 번 더 비교한다
    win && inside_with(&canon_str(root), &canon_str(target), true, &tmps.iter().map(|t| canon_str(t)).collect::<Vec<_>>())
}

/// 글자 비교만 하는 판정 (단위 테스트용으로 분리).
pub fn inside_with(root: &str, target: &str, win: bool, tmps: &[String]) -> bool {
    if rel_to_root(root, target, win).is_some() {
        return true;
    }
    if !win && rel_to_root("/tmp", target, false).is_some() {
        return true;
    }
    tmps.iter().any(|t| !t.is_empty() && is_abs_str(target, win) && rel_to_root(t, target, win).is_some())
}

/// 존재하는 가장 가까운 상위 폴더까지 canonicalize 하고 나머지는 그대로 붙인다 (없는 파일도 비교할 수 있게).
fn canon_str(p: &str) -> String {
    let mut rest: Vec<String> = Vec::new();
    let mut cur = PathBuf::from(p);
    loop {
        if let Ok(c) = fs::canonicalize(&cur) {
            let mut out = c.to_string_lossy().into_owned();
            for r in rest.iter().rev() {
                out.push('/');
                out.push_str(r);
            }
            return out;
        }
        match (cur.file_name().map(|n| n.to_string_lossy().into_owned()), cur.parent().map(Path::to_path_buf)) {
            (Some(n), Some(par)) => {
                rest.push(n);
                cur = par;
            }
            _ => return p.to_string(),
        }
    }
}

/// 수정 직전에 부른다. 같은 내용이 이미 보관돼 있으면 건너뛴다. 실패해도 작업을 막지 않는다.
pub fn backup(root: &Path, rel: &str) {
    backup_many(root, &[rel.to_string()]);
}

/// 여러 파일을 한 번에 보관한다 (색인을 한 번만 읽고 쓴다). 새로 보관한 수를 돌려준다.
pub fn backup_many(root: &Path, rels: &[String]) -> usize {
    let dir = root.join(DIR);
    if fs::create_dir_all(&dir).is_err() {
        return 0;
    }
    let mut es = read_index(root);
    let mut latest: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for e in &es {
        latest.insert(e.rel.clone(), e.sum.clone());
    }
    let secs = now_secs();
    let at = now_iso();
    let mut added = 0;
    for rel in rels {
        if rel.starts_with(".harness/state/") || rel.starts_with(".git/") || rel.contains("/.git/") {
            continue;
        }
        let src = root.join(rel);
        if src.is_dir() {
            continue;
        }
        let (stored_bytes, sum) = match fs::metadata(&src) {
            Ok(m) if m.len() > MAX_BYTES => continue, // 너무 큰 파일은 보관하지 않는다
            Ok(_) => match fs::read(&src) {
                Ok(b) => {
                    let s = cksum(&b).to_string();
                    (Some(b), s)
                }
                Err(_) => continue,
            },
            Err(_) => (None, "-".to_string()),
        };
        if latest.get(rel) == Some(&sum) {
            continue;
        }
        let stored = match stored_bytes {
            Some(b) => {
                let name = format!("{secs}-{}-{added}/{rel}", es.len());
                let p = dir.join(&name);
                if let Some(parent) = p.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if fs::write(&p, b).is_err() {
                    continue;
                }
                name
            }
            None => "-".into(),
        };
        latest.insert(rel.clone(), sum.clone());
        es.push(Entry { secs, at: at.clone(), rel: rel.clone(), stored, sum });
        added += 1;
    }
    if added > 0 {
        prune(&dir, &mut es, secs);
        write_index(root, &es);
    }
    added
}

// ---------------------------------------------------------------- checkpoint (CLI·도구와 무관한 보관)

// .harness/text 는 원본에서 다시 만들 수 있는 글이라 보관하지 않는다 (_보관 은 이미 보관한 처음 파일)
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", ".harness/state", ".harness/bin", ".harness/text", "_보관", ".venv", "__pycache__"];

fn skipped(rel: &str) -> bool {
    SKIP_DIRS.iter().any(|d| rel.starts_with(&format!("{d}/")))
}

/// 보관 색인 번호의 보관 파일 (그 시점에 파일이 없었으면 None)
pub fn stored_path(root: &Path, i: usize) -> Option<PathBuf> {
    let es = read_index(root);
    let e = es.get(i)?;
    (e.stored != "-").then(|| root.join(DIR).join(&e.stored))
}
const CHECKPOINT_MAX_FILES: usize = 3000;
const CHECKPOINT_MAX_BYTES: u64 = 300 * 1024 * 1024;

/// 작업 폴더의 파일 목록 (건너뛰는 폴더 제외). 한도를 넘으면 None.
fn workspace_files(root: &Path) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(rd) = fs::read_dir(root.join(&rel)) else { continue };
        for e in rd.flatten() {
            let r = rel.join(e.file_name());
            let rs = r.to_string_lossy().replace('\\', "/");
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if !SKIP_DIRS.iter().any(|s| rs == *s) {
                    stack.push(r);
                }
            } else if ft.is_file() {
                let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                if len > MAX_BYTES {
                    continue;
                }
                total += len;
                out.push(rs);
                if out.len() > CHECKPOINT_MAX_FILES || total > CHECKPOINT_MAX_BYTES {
                    return None;
                }
            }
        }
    }
    out.sort();
    Some(out)
}

/// 바뀐 파일만 보관한다. 세션 시작·프롬프트 제출·앱의 턴 시작 때 부른다.
pub fn checkpoint(root: &Path, quiet: bool) -> i32 {
    match workspace_files(root) {
        Some(files) => {
            let n = backup_many(root, &files);
            // 완전한 checkpoint 시각: 이 시각 이전부터 있던 파일은 모두 보관 기록이 있다 (turn-diff가 '새 파일'을 판정할 근거)
            let _ = fs::create_dir_all(root.join(DIR));
            if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(root.join(DIR).join("checkpoints")) {
                use std::io::Write;
                let _ = writeln!(f, "{}", now_secs());
            }
            if !quiet {
                println!("CHECKPOINT: {} 파일 중 {n}개를 새로 보관했습니다", files.len());
            }
            0
        }
        None => {
            if !quiet {
                println!("CHECKPOINT: 파일이 너무 많거나 커서 건너뜁니다 ({CHECKPOINT_MAX_FILES}개 / {}MB 초과). 파일 도구로 고치는 것은 계속 보관됩니다", CHECKPOINT_MAX_BYTES / 1024 / 1024);
            }
            0
        }
    }
}

pub struct Change {
    pub rel: String,
    pub kind: &'static str, // modified | created | deleted
    pub entry: Option<usize>,
}

/// since(유닉스 초) 이후 바뀐 파일과, 그 시점 상태를 담은 보관본 번호.
pub fn turn_diff(root: &Path, since: i64) -> Vec<Change> {
    let es = read_index(root);
    let mut before: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for (i, e) in es.iter().enumerate() {
        if e.secs <= since {
            before.insert(e.rel.clone(), i);
        }
    }
    let mut out = Vec::new();
    for (rel, i) in &before {
        if skipped(rel) {
            continue;
        }
        let e = &es[*i];
        let p = root.join(rel);
        let cur = fs::read(&p).ok().map(|b| cksum(&b).to_string());
        match (e.stored == "-", cur) {
            (true, Some(_)) => out.push(Change { rel: rel.clone(), kind: "created", entry: Some(*i) }),
            (false, None) => out.push(Change { rel: rel.clone(), kind: "deleted", entry: Some(*i) }),
            (false, Some(s)) if s != e.sum => out.push(Change { rel: rel.clone(), kind: "modified", entry: Some(*i) }),
            _ => {}
        }
    }
    // 그 시점 기록이 없는데 그 뒤에 생긴 파일 — 그 시점 이전에 완전한 checkpoint가 있을 때만 판정한다.
    // (checkpoint가 없으면 "기록 없음"이 "없던 파일"을 뜻하지 않는다. 그런 파일을 지우면 사용자 작업을 잃는다)
    let covered = read_lossy(root.join(DIR).join("checkpoints"))
        .map(|t| t.lines().filter_map(|l| l.trim().parse::<i64>().ok()).any(|c| c <= since))
        .unwrap_or(false);
    let unknown = if covered { workspace_files(root).unwrap_or_default() } else { Vec::new() };
    for rel in unknown {
        if before.contains_key(&rel) {
            continue;
        }
        let modified = fs::metadata(root.join(&rel)).and_then(|m| m.modified()).ok();
        let secs = modified.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
        if secs >= since {
            out.push(Change { rel, kind: "created", entry: None });
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

fn restore_entry(root: &Path, rel: &str, e: Option<&Entry>) -> bool {
    let dest = root.join(rel);
    match e {
        Some(e) if e.stored != "-" => match fs::read(root.join(DIR).join(&e.stored)) {
            Ok(b) => {
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                fs::write(&dest, b).is_ok()
            }
            Err(_) => false,
        },
        _ => fs::remove_file(&dest).is_ok() || !dest.exists(),
    }
}

/// harness turn-diff --since <초> [--json]
pub fn turn_diff_cmd(args: &[String]) -> i32 {
    let since = arg_since(args);
    let root = PathBuf::from(".");
    let ch = turn_diff(&root, since);
    if args.iter().any(|a| a == "--json") {
        let v: Vec<serde_json::Value> = ch.iter().map(|c| serde_json::json!({"path": c.rel, "change": c.kind})).collect();
        println!("{}", serde_json::Value::Array(v));
    } else if ch.is_empty() {
        println!("TURN: 바뀐 파일 없음");
    } else {
        for c in &ch {
            println!("{}\t{}", c.kind, c.rel);
        }
    }
    0
}

/// harness undo-turn --since <초>: 그 시점 이후 바뀐 파일을 모두 그 시점 상태로 (되돌리기 전 상태도 보관).
pub fn undo_turn(args: &[String]) -> i32 {
    let since = arg_since(args);
    let root = PathBuf::from(".");
    let ch = turn_diff(&root, since);
    if ch.is_empty() {
        println!("UNDO: 되돌릴 변경이 없습니다");
        return 0;
    }
    backup_many(&root, &ch.iter().map(|c| c.rel.clone()).collect::<Vec<_>>());
    let es = read_index(&root);
    let mut failed = 0;
    for c in &ch {
        let ok = restore_entry(&root, &c.rel, c.entry.and_then(|i| es.get(i)));
        if !ok {
            failed += 1;
        }
        println!("UNDO: {} {}{}", match c.kind { "created" => "지움", "deleted" => "되살림", _ => "되돌림" }, c.rel, if ok { "" } else { " (실패)" });
    }
    println!("UNDO: {}개 파일을 되돌렸습니다. 되돌리기 전 상태도 보관했습니다", ch.len() - failed);
    i32::from(failed > 0)
}

fn arg_since(args: &[String]) -> i64 {
    args.iter().position(|a| a == "--since").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(0)
}

fn prune(dir: &Path, es: &mut Vec<Entry>, now: i64) {
    let cut = now - KEEP_DAYS * 86400;
    let over = es.len().saturating_sub(KEEP_MAX);
    let mut i = 0;
    es.retain(|e| {
        let drop = e.secs < cut || i < over;
        i += 1;
        if drop && e.stored != "-" {
            let _ = fs::remove_file(dir.join(&e.stored));
        }
        !drop
    });
}

/// harness restore [--list] | <번호> | <파일 경로>
pub fn restore(args: &[String]) -> i32 {
    let root = PathBuf::from(".");
    let es = read_index(&root);
    let arg = args.first().map(String::as_str).unwrap_or("--list");
    if arg == "--list" || arg == "-l" {
        if es.is_empty() {
            println!("RESTORE: 보관된 원본이 없습니다 (AI가 파일을 고치기 전에 자동으로 보관됩니다).");
            return 0;
        }
        println!("RESTORE: 최근 보관 목록 (위가 최신). 되돌리려면: .harness/restore <번호> 또는 .harness/restore <파일 경로>");
        let mut shown = 0;
        for (n, e) in es.iter().enumerate().rev() {
            // 그 파일의 가장 최근 보관본인데 지금 내용과 같으면 되돌려도 바뀌는 게 없다 → 숨김
            let newest = !es[n + 1..].iter().any(|x| x.rel == e.rel);
            let cur = fs::read(root.join(&e.rel)).ok().map(|b| cksum(&b).to_string()).unwrap_or_else(|| "-".into());
            if newest && cur == e.sum {
                continue;
            }
            shown += 1;
            if shown > 30 {
                break;
            }
            let note = if e.stored == "-" { "  (이때는 없던 파일 — 되돌리면 지웁니다)" } else { "" };
            println!("{:>4}  {}  {}{note}", n + 1, e.at, e.rel);
        }
        return 0;
    }
    let idx = match arg.parse::<usize>() {
        Ok(n) if n >= 1 && n <= es.len() => Some(n - 1),
        Ok(_) => None,
        Err(_) => {
            let rel = crate::guard::rel_path(&std::env::current_dir().unwrap_or_default().to_string_lossy(), arg);
            es.iter().rposition(|e| e.rel == rel)
        }
    };
    let Some(i) = idx else {
        eprintln!("RESTORE: '{arg}'에 해당하는 보관본이 없습니다. 목록: .harness/restore --list");
        return 1;
    };
    let (rel, stored) = (es[i].rel.clone(), es[i].stored.clone());
    backup(&root, &rel); // 되돌리기도 되돌릴 수 있게 지금 상태를 먼저 보관한다
    let dest = root.join(&rel);
    if stored == "-" {
        let _ = fs::remove_file(&dest);
        println!("RESTORE: {rel} — 이 시점에는 없던 파일이라 지웠습니다 ({}).", es[i].at);
        return 0;
    }
    match fs::read(root.join(DIR).join(&stored)) {
        Ok(b) => {
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::write(&dest, b).is_err() {
                eprintln!("RESTORE: {rel} 을(를) 쓸 수 없습니다.");
                return 1;
            }
            println!("RESTORE: {rel} 을(를) {} 상태로 되돌렸습니다. 되돌리기 전 상태도 보관했습니다.", es[i].at);
            0
        }
        Err(_) => {
            eprintln!("RESTORE: 보관 파일이 없습니다 ({stored}).");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::inside_with;

    #[test]
    fn workspace_windows_forms() {
        let root = r"C:\Users\Me\proj";
        let tmps = vec![r"C:\Users\Me\AppData\Local\Temp".to_string()];
        let inside = |t: &str| inside_with(root, t, true, &tmps);
        assert!(inside("C:/Users/Me/proj/a.txt"));
        assert!(inside(r"C:\Users\Me\proj\sub\a.txt"));
        assert!(inside("/c/Users/Me/proj/a.txt"));
        assert!(inside("c:/users/me/PROJ/a.txt"));
        assert!(inside("src/a.txt"));
        assert!(inside("C:/Users/Me/AppData/Local/Temp/x.txt")); // 임시 폴더 예외
        assert!(!inside("/etc/hosts"));
        assert!(!inside(r"C:\Windows\System32\drivers\etc\hosts"));
        assert!(!inside("C:/Users/Me/proj/../outside.txt"));
        assert!(!inside("../escape.txt"));
        assert!(!inside("D:/Users/Me/proj/a.txt"));
        assert!(!inside("/tmp/x")); // Windows 에서 /tmp 는 예외가 아니다
        // POSIX
        assert!(inside_with("/p", "/p/a", false, &[]));
        assert!(inside_with("/p", "/tmp/x", false, &[]));
        assert!(!inside_with("/p", "/etc/hosts", false, &[]));
        assert!(!inside_with("/p", "/p/../outside.txt", false, &[]));
        assert!(!inside_with("/p", "../escape.txt", false, &[]));
    }
}
