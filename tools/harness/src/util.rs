use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 루트: HARNESS_ROOT(껍데기 스크립트가 넘김) → `.harness/`가 있는 상위 폴더 → 현재 폴더.
pub fn project_root() -> PathBuf {
    if let Some(r) = env_nonempty("HARNESS_ROOT") {
        return PathBuf::from(r);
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
        return r;
    }
    if let Some(r) = env_nonempty("HARNESS_ROOT") {
        return r;
    }
    let top = git_out(&["rev-parse", "--show-toplevel"]);
    let top = top.trim();
    if !top.is_empty() {
        return top.to_string();
    }
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into())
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

pub fn any_glob(pats: &[&str], s: &str) -> bool {
    pats.iter().any(|p| glob(p, s))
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
