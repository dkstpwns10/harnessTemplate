use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 루트: HARNESS_ROOT(껍데기 스크립트가 넘김) → `.harness/`가 있는 상위 폴더 → 현재 폴더.
pub fn project_root() -> PathBuf {
    if let Some(r) = env_nonempty("HARNESS_ROOT") {
        return PathBuf::from(native_path(&r));
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut d: Option<&Path> = Some(&cwd);
    while let Some(p) = d {
        if p.join(".harness").is_dir() {
            return p.to_path_buf();
        }
        d = p.parent();
    }
    cwd
}

/// hook용 루트: CLAUDE_PROJECT_DIR → HARNESS_ROOT → git 최상위 → 현재 폴더 (0.2.0과 같은 우선순위 + 껍데기 경로).
pub fn hook_root() -> String {
    if let Some(r) = env_nonempty("CLAUDE_PROJECT_DIR") {
        return native_path(&r);
    }
    if let Some(r) = env_nonempty("HARNESS_ROOT") {
        return native_path(&r);
    }
    let top = git_out(&["rev-parse", "--show-toplevel"]);
    let top = top.trim();
    if !top.is_empty() {
        return top.to_string();
    }
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into())
}

// ---------------------------------------------------------------- 경로 정규화 (Windows 형태 포함)
//
// Windows에서 들어오는 경로: `C:\Users\x`, `C:/Users/x`, Git Bash `/c/Users/x`, `/cygdrive/c/x`,
// `\\?\C:\x`(canonicalize 결과), 대소문자만 다른 같은 경로. 모두 글자만으로 같은 형태("C:/Users/x")로 만든다.
// `win`이 false면 POSIX 규칙(백슬래시는 파일 이름 글자, 대소문자 구분)이다. 단위 테스트는 어느 OS에서나 win=true를 시험한다.

/// OS가 Windows일 때만 정규화한 경로 (Git Bash `/c/x` → `C:/x`, 백슬래시 → `/`). 다른 OS는 그대로.
pub fn native_path(s: &str) -> String {
    if cfg!(windows) { norm_path(s, true) } else { s.to_string() }
}

fn drive_len(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// 글자만으로 경로를 정리한다: 구분자 통일, `.`·`..`·중복 `/` 제거, Windows는 접두사(`\\?\`, `/c/`) 정리.
/// 반환: 절대 경로는 `/…`, `C:/…`, `//서버/…`로 시작하고 상대 경로는 그대로 상대다 (`..`로 시작할 수 있음).
pub fn norm_path(s: &str, win: bool) -> String {
    let mut t = if win { s.replace('\\', "/") } else { s.to_string() };
    if win {
        for pre in ["//?/", "//./"] {
            if let Some(r) = t.strip_prefix(pre) {
                t = match r.strip_prefix("UNC/").or_else(|| r.strip_prefix("unc/")) {
                    Some(u) => format!("//{u}"),
                    None => r.to_string(),
                };
                break;
            }
        }
        let rest = t.strip_prefix("/cygdrive").unwrap_or(&t).to_string();
        let b = rest.as_bytes();
        // Git Bash / MSYS: `/c` 또는 `/c/…` → `C:/…`
        if b.len() >= 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b.len() == 2 || b[2] == b'/') {
            t = format!("{}:{}", (b[1] as char).to_ascii_uppercase(), &rest[2..]);
            if t.len() == 2 {
                t.push('/');
            }
        }
    }
    let (prefix, body): (String, &str) = if win && drive_len(&t) {
        let d = format!("{}:", (t.as_bytes()[0] as char).to_ascii_uppercase());
        match t[2..].strip_prefix('/') {
            Some(r) => (format!("{d}/"), r),
            None => (d, &t[2..]),
        }
    } else if win && t.starts_with("//") && !t.starts_with("///") {
        ("//".to_string(), &t[2..])
    } else if let Some(r) = t.strip_prefix('/') {
        ("/".to_string(), r)
    } else {
        (String::new(), &t[..])
    };
    let rooted = prefix.ends_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for c in body.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                if matches!(stack.last(), Some(l) if *l != "..") {
                    stack.pop();
                } else if !rooted {
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }
    let joined = stack.join("/");
    if joined.is_empty() && prefix.is_empty() { ".".into() } else { format!("{prefix}{joined}") }
}

/// 드라이브·루트가 있는 절대 경로인가. Windows에서는 `/etc/x`(드라이브 없는 루트 경로)도 절대로 본다 — 작업 폴더 상대로 붙이면 안 된다.
pub fn is_abs_str(s: &str, win: bool) -> bool {
    if win { s.starts_with('/') || s.starts_with('\\') || drive_len(s) } else { s.starts_with('/') }
}

/// `p`가 `root` 안(같거나 아래)이면 root 기준 상대 경로("" = root 자신). 상대 `p`는 root 아래로 본다.
/// win이면 대소문자를 구분하지 않고 비교하되, 돌려주는 상대 경로는 `p`의 원래 글자다.
pub fn rel_to_root(root: &str, p: &str, win: bool) -> Option<String> {
    let nr = norm_path(root, win);
    let np = if is_abs_str(p, win) { norm_path(p, win) } else { norm_path(&format!("{nr}/{p}"), win) };
    let (a, b) = if win { (nr.to_lowercase(), np.to_lowercase()) } else { (nr.clone(), np.clone()) };
    if a.len() > b.len() || !b.starts_with(&a) || !np.is_char_boundary(a.len()) {
        return None;
    }
    let tail = &np[a.len()..];
    if tail.is_empty() {
        return Some(String::new());
    }
    if a.ends_with('/') {
        return Some(tail.to_string());
    }
    tail.strip_prefix('/').map(str::to_string)
}

pub fn env_nonempty(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

pub fn git_raw(args: &[&str]) -> Option<std::process::Output> {
    Command::new("git")
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
}

pub fn git_ok(args: &[&str]) -> bool {
    git_raw(args).map(|o| o.status.success()).unwrap_or(false)
}

/// 성공했을 때의 stdout. 실패하면 빈 문자열.
pub fn git_out(args: &[&str]) -> String {
    match git_raw(args) {
        Some(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => String::new(),
    }
}

pub fn git_bytes(args: &[&str]) -> Vec<u8> {
    match git_raw(args) {
        Some(o) if o.status.success() => o.stdout,
        _ => Vec::new(),
    }
}

pub fn lines(s: &str) -> Vec<String> {
    s.lines().filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// POSIX cksum (CRC-32, 길이 포함). 0.2.0의 lock 파일과 같은 값을 낸다.
pub fn cksum(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = (i as u32) << 24;
        for _ in 0..8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04C1_1DB7 } else { c << 1 };
        }
        *t = c;
    }
    let mut crc: u32 = 0;
    let step = |b: u8, crc: &mut u32| {
        *crc = (*crc << 8) ^ table[(((*crc >> 24) as u8) ^ b) as usize];
    };
    for &b in data {
        step(b, &mut crc);
    }
    let mut len = data.len() as u64;
    while len > 0 {
        step(len as u8, &mut crc);
        len >>= 8;
    }
    !crc
}

pub fn read_lossy(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// backtick 안의 공백 없는 토큰 (grep -o '`[^` ]*`' 와 같다).
pub fn backtick_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'`' {
                let mut j = i + 1;
                while j < b.len() && b[j] != b'`' && b[j] != b' ' {
                    j += 1;
                }
                if j < b.len() && b[j] == b'`' {
                    out.push(line[i + 1..j].to_string());
                    i = j + 1;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

/// `path:12`, `path:3-5` 같은 줄 표시를 뗀다.
pub fn strip_line_suffix(t: &str) -> String {
    let re = regex::Regex::new(r":[0-9][0-9,:-]*$").unwrap();
    re.replace(t, "").into_owned()
}

/// current.md 의 backtick 경로 (범위 비교용으로 정규화).
pub fn known_paths(cur: &str) -> Vec<String> {
    let mut v: Vec<String> = backtick_tokens(cur)
        .iter()
        .map(|t| {
            let s = strip_line_suffix(t);
            let s = s.strip_prefix("./").unwrap_or(&s).to_string();
            s.strip_suffix('/').unwrap_or(&s).to_string()
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

pub fn covered(f: &str, known: &[String]) -> bool {
    known.iter().any(|k| f == k || f.starts_with(&format!("{k}/")))
}

/// 미커밋 변경 + 추적 안 된 파일 (.harness/state 제외).
pub fn changed_files() -> Vec<String> {
    let mut v = lines(&git_out(&["diff", "HEAD", "--name-only"]));
    if !git_ok(&["rev-parse", "-q", "--verify", "HEAD"]) {
        v = lines(&git_out(&["diff", "--cached", "--name-only"]));
    }
    v.extend(lines(&git_out(&["ls-files", "-o", "--exclude-standard"])));
    v.retain(|f| !f.starts_with(".harness/state/"));
    v.sort();
    v.dedup();
    v
}

/// 셸 glob의 `*`만 지원한다 (`*`는 `/`도 포함) — case 패턴과 같은 의미.
pub fn glob(pat: &str, s: &str) -> bool {
    let (p, t) = (pat.as_bytes(), s.as_bytes());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn today() -> String {
    cmd_out("date", &["+%Y-%m-%d"]).unwrap_or_else(|| civil(now_secs()).0)
}

pub fn now_iso() -> String {
    cmd_out("date", &["+%Y-%m-%dT%H:%M:%S"]).unwrap_or_else(|| {
        let (d, t) = civil(now_secs());
        format!("{d}T{t}")
    })
}

fn cmd_out(c: &str, a: &[&str]) -> Option<String> {
    let o = Command::new(c).args(a).stderr(Stdio::null()).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// UTC 날짜·시각 (date 명령이 없을 때만 쓴다).
fn civil(secs: i64) -> (String, String) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (
        format!("{y:04}-{m:02}-{d:02}"),
        format!("{:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60),
    )
}

pub fn tail(text: &str, n: usize) -> String {
    let v: Vec<&str> = text.lines().collect();
    let start = v.len().saturating_sub(n);
    v[start..].iter().map(|l| format!("{l}\n")).collect()
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn norm_windows_forms() {
        for (i, o) in [
            (r"C:\Users\x\p", "C:/Users/x/p"),
            ("C:/Users/x/p", "C:/Users/x/p"),
            ("c:/Users/x/p/", "C:/Users/x/p"),
            ("/c/Users/x/p", "C:/Users/x/p"),
            ("/cygdrive/d/work", "D:/work"),
            (r"\\?\C:\Users\x", "C:/Users/x"),
            (r"\\?\UNC\srv\share\a", "//srv/share/a"),
            ("C:/a/./b/../c", "C:/a/c"),
            (r"C:\a\..\..\b", "C:/b"),
            ("/c", "C:/"),
            ("src\\A.kt", "src/A.kt"),
            ("../x", "../x"),
            ("a/../../x", "../x"),
        ] {
            assert_eq!(norm_path(i, true), o, "{i}");
        }
        // POSIX: 백슬래시·대소문자는 그대로
        assert_eq!(norm_path(r"/p/a\b/../C", false), r"/p/C");
        assert_eq!(norm_path("/p/./a//b/", false), "/p/a/b");
        assert_eq!(norm_path("/p/../outside.txt", false), "/outside.txt");
        assert_eq!(norm_path("/../x", false), "/x");
    }

    #[test]
    fn rel_windows() {
        let r = |root: &str, p: &str| rel_to_root(root, p, true);
        let root = r"C:\Users\Me\proj";
        assert_eq!(r(root, r"C:\Users\Me\proj\AGENTS.md").as_deref(), Some("AGENTS.md"));
        assert_eq!(r(root, "C:/Users/Me/proj/.harness/x.md").as_deref(), Some(".harness/x.md"));
        assert_eq!(r(root, "/c/Users/Me/proj/src/A.kt").as_deref(), Some("src/A.kt"));
        assert_eq!(r(root, r"\\?\C:\Users\Me\proj\CLAUDE.md").as_deref(), Some("CLAUDE.md"));
        assert_eq!(r(root, "c:/users/me/PROJ/Agents.md").as_deref(), Some("Agents.md")); // 대소문자 무시
        assert_eq!(r("/c/Users/Me/proj", r"C:\Users\Me\proj\a.txt").as_deref(), Some("a.txt")); // 루트가 Git Bash 형태
        assert_eq!(r(root, "src/A.kt").as_deref(), Some("src/A.kt")); // 상대는 root 아래
        assert_eq!(r(root, "C:/Users/Me/proj").as_deref(), Some(""));
        assert_eq!(r(root, "C:/Users/Me/project/a").as_deref(), None); // 이름만 비슷한 형제 폴더
        assert_eq!(r(root, "C:/Users/Me/proj/../outside.txt"), None);
        assert_eq!(r(root, "../escape.txt"), None);
        assert_eq!(r(root, "D:/Users/Me/proj/a"), None); // 다른 드라이브
        assert_eq!(r(root, "/etc/hosts"), None); // 드라이브 없는 루트 경로는 작업 폴더가 아니다
        assert_eq!(r(r"\\?\C:\Users\Me\proj", "/c/users/me/proj/x").as_deref(), Some("x"));
        // POSIX 규칙
        assert_eq!(rel_to_root("/p", "/p/AGENTS.md", false).as_deref(), Some("AGENTS.md"));
        assert_eq!(rel_to_root("/p", "/P/AGENTS.md", false), None);
        assert_eq!(rel_to_root("/p", "/p/../outside.txt", false), None);
        assert_eq!(rel_to_root("/", "/etc/x", false).as_deref(), Some("etc/x"));
    }

    #[test]
    fn abs_forms() {
        assert!(is_abs_str("/etc/hosts", true) && is_abs_str(r"C:\a", true) && is_abs_str("c:/a", true) && is_abs_str(r"\\?\C:\a", true));
        assert!(!is_abs_str("src/a", true) && !is_abs_str(r"src\a", true));
        assert!(!is_abs_str(r"C:\a", false));
    }
}
