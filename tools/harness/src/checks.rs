//! 경고만 하는 검사들 (항상 exit 0): integrity, memory, manifest.

use crate::util::*;
use regex::Regex;
use std::fs;
use std::path::Path;

// ---------------------------------------------------------------- integrity

const TEST_RE: &str = r"(^|/)(tests?|__tests__|spec|specs)/|[Tt]est[s]?\.[a-z]+$|[._]spec\.[a-z]+$|_test\.[a-z]+$";
const CONF_RE: &str = r"(^|/)(\.github/workflows/.+|\.gitlab-ci\.yml|Jenkinsfile|\.harness/project/verify\.conf|detekt.*\.yml|\.editorconfig)$";
const ASSERT_RE: &str = r"(?i)assert|expect\(|verify\(|should|@Test|\bit\(|\btest\(";
const RETRY_RE: &str = r"(?i)retry|retries|@Retry|RepeatedTest|RetryingTest|flaky|MAX_ATTEMPTS|maxAttempts|attempt[s]?[[:space:]]*[<>=+]|rerunFailingTests|--rerun";
const SKIP_RE: &str = r"(?i)@Ignore|@Disabled|\.skip\(|\bxit\(|\bxdescribe\(|\.only\(|pytest\.mark\.skip|@pytest\.mark\.xfail|t\.Skip\(|assumeTrue\(false";

fn secret_rules() -> Vec<(Regex, &'static str)> {
    let r = |p: &str| Regex::new(p).unwrap();
    vec![
        (r(r"-----BEGIN [A-Z ]*PRIVATE KEY-----"), "private key"),
        (r(r"AKIA[0-9A-Z]{16}"), "AWS access key"),
        (r(r"gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{22,}"), "GitHub token"),
        (r(r"xox[abprs]-[A-Za-z0-9-]{10,}"), "Slack token"),
        (r(r"AIza[0-9A-Za-z_-]{35}"), "Google API key"),
        (r(r"sk-(ant-|proj-)?[A-Za-z0-9_-]{20,}"), "API secret key (sk-)"),
        (
            r(r#"(?i)(password|passwd|secret|api_?key|access_?token|auth_?token|client_?secret)["']?[[:space:]]*[:=][[:space:]]*["'][^"'[:space:]$]{8,}["']"#),
            "hard-coded credential assignment",
        ),
    ]
}

fn secret_kinds(text: &str) -> Vec<&'static str> {
    let kept: Vec<&str> = text.lines().filter(|l| !l.contains("harness:allow-secret")).collect();
    secret_rules()
        .into_iter()
        .filter(|(re, _)| kept.iter().any(|l| re.is_match(l)))
        .map(|(_, k)| k)
        .collect()
}

fn diff_lines(diff: &str, sign: char) -> Vec<&str> {
    diff.lines()
        .filter(|l| {
            let mut c = l.chars();
            c.next() == Some(sign) && matches!(c.next(), Some(n) if n != sign)
        })
        .collect()
}

fn count(re: &Regex, ls: &[&str]) -> usize {
    ls.iter().filter(|l| re.is_match(l)).count()
}

pub fn integrity() -> i32 {
    if Path::new(".harness/harness.toml").is_file() {
        crate::gen::run(&["--check".into()]);
    } else if Path::new(".harness/skills").is_dir() {
        crate::sync::run(&["--check".into()]);
    }
    memory(&["-q".into()]);
    manifest(&["-q".into()]);
    if !git_ok(&["rev-parse", "--git-dir"]) {
        println!("INTEGRITY: skipped (not a git repo)");
        return 0;
    }
    if !git_ok(&["rev-parse", "HEAD"]) {
        println!("INTEGRITY: skipped (no commits yet)");
        return 0;
    }
    let (test_re, conf_re) = (Regex::new(TEST_RE).unwrap(), Regex::new(CONF_RE).unwrap());
    let (assert_re, retry_re, skip_re) =
        (Regex::new(ASSERT_RE).unwrap(), Regex::new(RETRY_RE).unwrap(), Regex::new(SKIP_RE).unwrap());
    let mut warns: Vec<String> = Vec::new();

    let files = lines(&git_out(&["diff", "HEAD", "--name-only", "--diff-filter=ACMRD"]));
    for f in &files {
        if conf_re.is_match(f) {
            warns.push(format!("verification config changed: {f}"));
        }
        if !test_re.is_match(f) {
            continue;
        }
        if !Path::new(f).exists() {
            warns.push(format!("test file deleted: {f}"));
            continue;
        }
        let diff = git_out(&["diff", "HEAD", "-U0", "--", f]);
        let (rem, add) = (diff_lines(&diff, '-'), diff_lines(&diff, '+'));
        let (r, a) = (count(&assert_re, &rem), count(&assert_re, &add));
        if r > a {
            warns.push(format!("assertion-like lines decreased in {f} (removed {r}, added {a})"));
        }
        let sk = count(&skip_re, &add);
        if sk > 0 {
            warns.push(format!("skip/disable/only added in {f} ({sk})"));
        }
        let rt = count(&retry_re, &add);
        if rt > 0 {
            warns.push(format!("retry-like construct added in {f} ({rt}) — a retry hides a failure instead of fixing it"));
        }
    }

    // 비밀 정보: 추가된 줄과 새 파일. 값은 출력하지 않는다.
    let secret_warn = |kinds: Vec<&str>, place: String, warns: &mut Vec<String>| {
        for k in kinds {
            warns.push(format!(
                "secret: {k} in {place} (value not shown) — remove it, or mark an intentional fake with harness:allow-secret"
            ));
        }
    };
    for f in &files {
        if !Path::new(f).is_file() || f.starts_with(".harness/state/") {
            continue;
        }
        let diff = git_out(&["diff", "HEAD", "-U0", "--", f]);
        let added: String = diff_lines(&diff, '+').iter().map(|l| format!("{l}\n")).collect();
        secret_warn(secret_kinds(&added), format!("added lines of {f}"), &mut warns);
    }
    for f in lines(&git_out(&["ls-files", "-o", "--exclude-standard"])) {
        if f.starts_with(".harness/state/") {
            continue;
        }
        match fs::read(&f) {
            Ok(b) if !b.contains(&0) => {
                secret_warn(secret_kinds(&String::from_utf8_lossy(&b)), format!("new file {f}"), &mut warns)
            }
            _ => {}
        }
    }

    // 범위 이탈: current.md 에 backtick 경로로 없는 변경 파일.
    if let Some(cur) = read_lossy(".harness/state/current.md") {
        let known = known_paths(&cur);
        for f in changed_files() {
            if !covered(&f, &known) {
                warns.push(format!(
                    "scope: {f} changed but is not in current.md (Plan / Pre-existing / Changed so far) — out of plan, or current.md is behind"
                ));
            }
        }
    }

    for w in &warns {
        println!("INTEGRITY WARN: {w}");
    }
    if warns.is_empty() {
        println!("INTEGRITY: no warnings");
    } else {
        println!("INTEGRITY: {} warning(s) — explain legitimacy in the completion report", warns.len());
    }
    0
}

// ---------------------------------------------------------------- memory

const CM: &str = ".harness/project/codemap.md";
const CM_LOCK: &str = ".harness/project/codemap.lock";

/// codemap 등에서 backtick 안의 경로처럼 보이는 토큰.
fn paths_in(file: &str) -> Vec<String> {
    let Some(text) = read_lossy(file) else { return vec![] };
    const EXT: &[&str] = &[
        ".kt", ".kts", ".java", ".py", ".ts", ".tsx", ".js", ".go", ".rs", ".sql", ".xml", ".yml", ".yaml", ".gradle", ".md",
    ];
    let mut v: Vec<String> = backtick_tokens(&text)
        .iter()
        .map(|t| strip_line_suffix(t))
        .filter(|p| {
            !(p.is_empty()
                || p.starts_with('/')
                || p.starts_with('<')
                || p.starts_with("http")
                || p.starts_with(".harness/")
                || p.contains(['*', '$', '<', '|'])
                || p.contains('…'))
                && (p.contains('/') || EXT.iter().any(|e| p.ends_with(e)))
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// 파일은 내용, 디렉터리는 바로 아래 항목 이름 목록 (숨김 제외, ls -1 과 같다).
fn fingerprint(p: &str) -> String {
    let path = Path::new(p);
    if path.is_dir() {
        let mut names: Vec<String> = fs::read_dir(path)
            .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.retain(|n| !n.starts_with('.'));
        names.sort();
        let listing: String = names.iter().map(|n| format!("{n}\n")).collect();
        cksum(listing.as_bytes()).to_string()
    } else {
        cksum(&fs::read(path).unwrap_or_default()).to_string()
    }
}

fn read_lock(p: &str) -> Vec<(String, String)> {
    read_lossy(p)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.to_string(), b.to_string())))
        .collect()
}

pub fn memory(args: &[String]) -> i32 {
    let arg = args.first().map(String::as_str).unwrap_or("");
    if arg == "--stamp" {
        let Some(text) = read_lossy(CM) else {
            println!("MEMORY: no codemap");
            return 0;
        };
        let rows: Vec<String> = paths_in(CM)
            .into_iter()
            .filter(|p| Path::new(p).exists())
            .map(|p| format!("{}\t{p}\n", fingerprint(&p)))
            .collect();
        let head = "# codemap.md 가 가리키는 경로의 내용 지문. .harness/memory-check --stamp 가 만든다. 직접 고치지 않는다.\n";
        let _ = fs::write(CM_LOCK, format!("{head}{}", rows.concat()));
        let today = today();
        let re = Regex::new(r"(?m)^Last verified:.*$").unwrap();
        let _ = fs::write(CM, re.replace_all(&text, format!("Last verified: {today}").as_str()).as_bytes());
        println!("MEMORY: stamped {} path(s), Last verified: {today}", rows.len());
        return 0;
    }
    let mut out: Vec<String> = Vec::new();
    for f in [CM, ".harness/state/current.md"] {
        for p in paths_in(f) {
            if !Path::new(&p).exists() {
                out.push(format!("MEMORY WARN: {f} references missing path: {p}"));
            }
        }
    }
    let cm_paths = paths_in(CM);
    if Path::new(CM).is_file() && Path::new(CM_LOCK).is_file() {
        let lock = read_lock(CM_LOCK);
        for (sum, p) in &lock {
            if Path::new(p).exists() && cm_paths.contains(p) && &fingerprint(p) != sum {
                out.push(format!(
                    "MEMORY WARN: {p} changed since codemap was last verified — re-check the codemap entries that mention it"
                ));
            }
        }
        for p in &cm_paths {
            if Path::new(p).exists() && !lock.iter().any(|(_, q)| q == p) {
                out.push(format!("MEMORY WARN: codemap entry not yet verified (no stamp): {p}"));
            }
        }
    } else if Path::new(CM).is_file() && !cm_paths.is_empty() {
        out.push("MEMORY WARN: codemap has never been stamped — content changes cannot be detected (verify it, then run .harness/memory-check --stamp)".into());
    }
    if let Some(text) = read_lossy(CM) {
        if git_ok(&["rev-parse", "HEAD"]) {
            let re = Regex::new(r"(?m)^Last verified:.*?([0-9]{4}-[0-9]{2}-[0-9]{2})").unwrap();
            if let Some(c) = re.captures(&text) {
                let limit: usize =
                    env_nonempty("MEMORY_STALE_COMMITS").and_then(|v| v.parse().ok()).unwrap_or(50);
                let n = lines(&git_out(&["log", "--oneline", &format!("--since={} 23:59:59", &c[1])])).len();
                if n >= limit {
                    out.push(format!(
                        "MEMORY WARN: codemap last verified {}, {n} commits since — new modules may be missing from it",
                        &c[1]
                    ));
                }
            }
        }
    }
    if out.is_empty() {
        if arg != "-q" {
            println!("MEMORY: no warnings");
        }
    } else {
        for l in &out {
            println!("{l}");
        }
        println!("MEMORY: {} warning(s) — treat the referenced notes as unverified until re-checked", out.len());
    }
    0
}

// ---------------------------------------------------------------- manifest

const MANIFEST_LOCK: &str = ".harness/manifest.lock";

fn walk(dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// 하네스 파일 목록 (템플릿 소유). 프로젝트 소유·상태·문서 텍스트 층·생성된 skill·개인 설정·바이너리는 제외.
pub fn harness_files() -> Vec<String> {
    let mut v: Vec<String> = ["AGENTS.md", "CLAUDE.md"].iter().filter(|f| Path::new(f).is_file()).map(|s| s.to_string()).collect();
    if Path::new(".geminiignore").is_file() {
        v.push(".geminiignore".into());
    }
    let mut found = Vec::new();
    for d in [".claude", ".codex", ".gemini", ".harness"] {
        walk(Path::new(d), &mut found);
    }
    found.retain(|f| {
        !(f.starts_with(".claude/skills/")
            || f.starts_with(".harness/project/")
            || f.starts_with(".harness/state/")
            || f.starts_with(".harness/text/")
            || f.starts_with(".harness/bin/")
            || f == MANIFEST_LOCK
            || f == ".claude/settings.local.json"
            || f.ends_with(".DS_Store"))
    });
    found.sort();
    v.extend(found);
    v
}

/// generate가 만든 파일만 지문을 새로 적는다 (원본이 아니라 원본에서 만든 결과라서).
/// 원본(.harness/ 안 하네스 파일)의 지문은 건드리지 않으므로 원본을 몰래 바꾼 것은 그대로 경고된다.
/// manifest.lock이 없으면 아무것도 하지 않는다.
pub fn restamp(written: &[String], removed: &[String]) {
    if !Path::new(MANIFEST_LOCK).is_file() {
        return;
    }
    let sum = |f: &str| cksum(&fs::read(f).unwrap_or_default()).to_string();
    let tracked = harness_files();
    let mut lock = read_lock(MANIFEST_LOCK);
    lock.retain(|(_, f)| !removed.contains(f));
    for f in written.iter().filter(|f| tracked.contains(f)) {
        let s = sum(f);
        match lock.iter_mut().find(|(_, q)| q == f) {
            Some(row) => row.0 = s,
            None => lock.push((s, f.clone())),
        }
    }
    let rows: String = lock.iter().map(|(s, f)| format!("{s}\t{f}\n")).collect();
    let _ = fs::write(MANIFEST_LOCK, format!("# 하네스 파일 지문. .harness/manifest --update 가 만든다. 직접 고치지 않는다.\n{rows}"));
}

pub fn manifest(args: &[String]) -> i32 {
    let arg = args.first().map(String::as_str).unwrap_or("");
    let sum = |f: &str| cksum(&fs::read(f).unwrap_or_default()).to_string();
    if arg == "--update" {
        let files = harness_files();
        let rows: String = files.iter().map(|f| format!("{}\t{f}\n", sum(f))).collect();
        let _ = fs::write(
            MANIFEST_LOCK,
            format!("# 하네스 파일 지문. .harness/manifest --update 가 만든다. 직접 고치지 않는다.\n{rows}"),
        );
        println!("HARNESS: manifest updated ({} file(s))", files.len());
        return 0;
    }
    if !Path::new(MANIFEST_LOCK).is_file() {
        if arg != "-q" {
            println!("HARNESS: no manifest (.harness/manifest --update to create one)");
        }
        return 0;
    }
    let lock = read_lock(MANIFEST_LOCK);
    let mut out = Vec::new();
    for (s, f) in &lock {
        if !Path::new(f).is_file() {
            out.push(format!("HARNESS WARN: missing harness file: {f}"));
        } else if &sum(f) != s {
            out.push(format!("HARNESS WARN: harness file changed since manifest: {f}"));
        }
    }
    for f in harness_files() {
        if !lock.iter().any(|(_, q)| *q == f) {
            out.push(format!("HARNESS WARN: harness file not in manifest: {f}"));
        }
    }
    if out.is_empty() {
        if arg != "-q" {
            println!("HARNESS: manifest ok");
        }
    } else {
        for l in &out {
            println!("{l}");
        }
        println!(
            "HARNESS: {} warning(s) — harness files changed outside an approved update. Tell the user; if intended, they approve .harness/manifest --update",
            out.len()
        );
    }
    0
}
