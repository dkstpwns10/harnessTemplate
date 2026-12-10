//! 비개발자용 안전망: 수정 전 원본 자동 보관(backup)과 되돌리기(restore), 작업 폴더 밖 쓰기 판정.
//! 보관 위치: .harness/state/backup/ (git 제외). 색인: backup/index.tsv
//!   <unix초>\t<시각>\t<경로>\t<보관 파일 | ->\t<cksum>      ('-' = 그 시점에 파일이 없었음 → 되돌리면 지운다)

use crate::util::*;
use std::fs;
use std::path::{Component, Path, PathBuf};

const DIR: &str = ".harness/state/backup";
const KEEP_DAYS: i64 = 14;
const KEEP_MAX: usize = 500;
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

/// 경로를 글자 그대로 정리한다 (`a/./b/../c` → `a/c`). 실제 파일이 없어도 된다.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 작업 폴더 안인가. 시스템 임시 폴더는 예외로 허용한다.
pub fn inside_workspace(root: &str, target: &str) -> bool {
    let root = normalize(Path::new(root));
    let t = Path::new(target);
    let abs = if t.is_absolute() { normalize(t) } else { normalize(&root.join(t)) };
    if abs.starts_with(&root) {
        return true;
    }
    let tmp = normalize(&std::env::temp_dir());
    let canon_tmp = fs::canonicalize(&tmp).unwrap_or(tmp.clone());
    abs.starts_with(&tmp) || abs.starts_with(&canon_tmp) || abs.starts_with("/tmp")
}

/// 수정 직전에 부른다. 같은 내용이 이미 보관돼 있으면 건너뛴다. 실패해도 작업을 막지 않는다.
pub fn backup(root: &Path, rel: &str) {
    if rel.starts_with(".harness/state/") || rel.starts_with(".git/") || rel.contains("/.git/") {
        return;
    }
    let src = root.join(rel);
    if src.is_dir() {
        return;
    }
    let dir = root.join(DIR);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut es = read_index(root);
    let (stored_bytes, sum) = match fs::metadata(&src) {
        Ok(m) if m.len() > MAX_BYTES => return, // 너무 큰 파일은 보관하지 않는다
        Ok(_) => match fs::read(&src) {
            Ok(b) => {
                let s = cksum(&b).to_string();
                (Some(b), s)
            }
            Err(_) => return,
        },
        Err(_) => (None, "-".to_string()),
    };
    if es.iter().rev().find(|e| e.rel == rel).map(|e| e.sum == sum).unwrap_or(false) {
        return;
    }
    let secs = now_secs();
    let stored = match stored_bytes {
        Some(b) => {
            let name = format!("{secs}-{}/{rel}", es.len());
            let p = dir.join(&name);
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::write(&p, b).is_err() {
                return;
            }
            name
        }
        None => "-".into(),
    };
    es.push(Entry { secs, at: now_iso(), rel: rel.into(), stored, sum });
    prune(&dir, &mut es, secs);
    write_index(root, &es);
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
        for (n, e) in es.iter().enumerate().rev().take(30) {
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
