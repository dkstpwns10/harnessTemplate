//! Verification Contract 진입점.
//! exit: 0 PASS / 1 FAIL / 2 NOT_CONFIGURED·usage. status: 0 FRESH+PASS·UNKNOWN / 1 STALE·NONE·FAIL.

use crate::util::*;
use std::collections::HashMap;
use std::fs;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const STAMP: &str = ".harness/state/last-verify.stamp";
const CONF: &str = ".harness/project/verify.conf";
const LOG: &str = ".harness/state/last-verify.log";

pub fn run(args: &[String]) -> i32 {
    let mode = args.first().map(String::as_str).unwrap_or("quick");
    let scope = args.get(1).cloned().unwrap_or_default();
    match mode {
        "quick" | "full" => execute(mode, &scope),
        "status" => status(),
        _ => {
            eprintln!("usage: .harness/verify [quick|full|status] [scope]");
            2
        }
    }
}

/// 작업 트리 지문: HEAD + 미커밋 변경 + 추적 안 된 파일 내용 (.harness/state 제외). git이 없으면 "nogit".
pub fn tree_fp() -> String {
    if !git_ok(&["rev-parse", "--git-dir"]) {
        return "nogit".into();
    }
    let ex = ":(exclude).harness/state";
    let mut buf = Vec::new();
    if git_ok(&["rev-parse", "-q", "--verify", "HEAD"]) {
        buf.extend(git_bytes(&["rev-parse", "HEAD"]));
        buf.extend(git_bytes(&["diff", "HEAD", "--binary", "--", ".", ex]));
    } else {
        add_files(&mut buf, &git_bytes(&["ls-files", "-z", "-c", "--", ".", ex]));
    }
    add_files(&mut buf, &git_bytes(&["ls-files", "-z", "-o", "--exclude-standard", "--", ".", ex]));
    cksum(&buf).to_string()
}

fn add_files(buf: &mut Vec<u8>, z: &[u8]) {
    for name in z.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let p = String::from_utf8_lossy(name).into_owned();
        let c = fs::read(&p).map(|d| cksum(&d)).unwrap_or(0);
        buf.extend(format!("{c} {p}\n").into_bytes());
    }
}

fn status() -> i32 {
    let Some(text) = read_lossy(STAMP) else {
        println!("EVIDENCE: NONE (no verify run recorded — run .harness/verify full)");
        return 1;
    };
    let kv = parse_conf(&text);
    let get = |k: &str| kv.get(k).cloned().unwrap_or_default();
    let desc = format!("mode={} result={} scope={} at={}", get("mode"), get("result"), get("scope"), get("at"));
    let (now, was) = (tree_fp(), get("tree"));
    if now == "nogit" || was == "nogit" {
        println!("EVIDENCE: UNKNOWN {desc} (not a git repo — cannot tell whether code changed since; say so in the report)");
        return 0;
    }
    if now != was {
        println!("EVIDENCE: STALE {desc} (code changed since this verify run — run it again before reporting)");
        return 1;
    }
    println!("EVIDENCE: FRESH {desc}");
    if get("result") == "PASS" { 0 } else { 1 }
}

/// verify.conf 해석: `KEY='…'`, `KEY="…"`, `KEY=값`. 주석과 나머지 셸 문법은 무시한다 (값은 실행할 때 셸이 펼친다).
pub fn parse_conf(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for line in text.lines() {
        let mut s = line.trim_start();
        while !s.is_empty() && !s.starts_with('#') {
            let Some(eq) = s.find('=') else { break };
            let key = &s[..eq];
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                break;
            }
            let (val, rest) = read_value(&s[eq + 1..]);
            m.insert(key.to_string(), val);
            s = rest.trim_start();
        }
    }
    m
}

fn read_value(s: &str) -> (String, &str) {
    let mut out = String::new();
    let mut it = s.char_indices().peekable();
    while let Some(&(i, c)) = it.peek() {
        match c {
            '\'' => {
                it.next();
                for (_, c) in it.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    out.push(c);
                }
            }
            '"' => {
                it.next();
                while let Some((_, c)) = it.next() {
                    match c {
                        '"' => break,
                        '\\' => match it.peek() {
                            Some(&(_, n)) if matches!(n, '"' | '\\' | '$' | '`') => {
                                out.push(n);
                                it.next();
                            }
                            _ => out.push('\\'),
                        },
                        _ => out.push(c),
                    }
                }
            }
            c if c.is_whitespace() || c == ';' => return (out, &s[i..]),
            _ => {
                out.push(c);
                it.next();
            }
        }
    }
    (out, "")
}

fn shell(cmd: &str) -> Command {
    let has_sh = Command::new("sh").arg("-c").arg("true").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
    let mut c = if has_sh || !cfg!(windows) {
        let mut c = Command::new("sh");
        c.arg("-c").arg(cmd);
        c
    } else {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(cmd);
        c
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    c
}

fn execute(mode: &str, scope: &str) -> i32 {
    let conf = read_lossy(CONF).map(|t| parse_conf(&t)).unwrap_or_default();
    let key = if mode == "quick" { "QUICK_CMD" } else { "FULL_CMD" };
    let cmd = conf.get(key).cloned().unwrap_or_default();
    if cmd.is_empty() {
        println!("VERIFY: NOT_CONFIGURED mode={mode} (set {key} in {CONF} — NOT a pass)");
        return 2;
    }
    let timeout: u64 = conf.get("VERIFY_TIMEOUT").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let _ = fs::create_dir_all(".harness/state");
    let start = Instant::now();
    let tree = tree_fp(); // 실행 전 지문: 검증 명령이 만드는 산출물은 증거 대상이 아니다
    let scope_label = if scope.is_empty() { "all".to_string() } else { scope.to_string() };

    let (rc, timed_out) = match fs::File::create(LOG).and_then(|f| Ok((f.try_clone()?, f))) {
        Ok((out, err)) => {
            let mut c = shell(&cmd);
            c.env("VERIFY_SCOPE", scope).stdin(Stdio::null()).stdout(out).stderr(err);
            match c.spawn() {
                Ok(mut child) => wait(&mut child, timeout),
                Err(e) => {
                    let _ = fs::write(LOG, format!("cannot start shell: {e}\n"));
                    (127, false)
                }
            }
        }
        Err(_) => (127, false),
    };
    let secs = start.elapsed().as_secs();
    let log = read_lossy(LOG).unwrap_or_default();
    let stamp = |result: &str| {
        let _ = fs::write(
            STAMP,
            format!("mode={mode}\nresult={result}\nscope={scope_label}\ntree={tree}\nat={}\n", now_iso()),
        );
    };
    if rc == 0 {
        stamp("PASS");
        print!("{}", tail(&log, 5));
        if mode == "full" {
            crate::checks::integrity();
        }
        println!("VERIFY: PASS mode={mode} scope={scope_label} time={secs}s log={LOG}");
        return 0;
    }
    stamp("FAIL");
    println!("---- last 40 lines of output ----");
    print!("{}", tail(&log, 40));
    println!("---- compare with .harness/project/baseline.md before calling it a new failure ----");
    if mode == "full" {
        crate::checks::integrity();
    }
    if timed_out {
        println!("---- timed out after {timeout}s (VERIFY_TIMEOUT in {CONF}) ----");
    }
    let reason = if timed_out { " reason=timeout" } else { "" };
    println!("VERIFY: FAIL mode={mode} exit={rc}{reason} scope={scope_label} time={secs}s log={LOG}");
    1
}

fn wait(child: &mut std::process::Child, timeout: u64) -> (i32, bool) {
    let deadline = (timeout > 0).then(|| Instant::now() + Duration::from_secs(timeout));
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return (st.code().unwrap_or(1), false),
            Ok(None) => {}
            Err(_) => return (1, false),
        }
        if let Some(d) = deadline {
            if Instant::now() >= d {
                kill_tree(child);
                return (124, true);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-s", "TERM", "--", &format!("-{}", child.id())])
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}
