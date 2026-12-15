//! PreToolUse 가드. exit 2 = 차단 (stderr가 모델에게 전달된다).
//! 목적: 되돌릴 수 없는 행동과 비밀 노출만 막는다. 정규식 기반이라 보안 경계가 아니다 (실수 방지용).

use crate::util::*;
use regex::Regex;
use std::io::Read;

fn stdin_all() -> String {
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    s
}

/// 명령 위치 앵커: 명령의 시작, 구분자 뒤, JSON의 "command":" 뒤, \n 뒤, $( 뒤. sudo·env 같은 래퍼와 셸 키워드는 건너뛴다.
/// 커밋 메시지나 검색어 안의 같은 문자열을 오탐하지 않으려는 것이다.
const C: &str = r##"(^|[;&|(`{]|"command"[[:space:]]*:[[:space:]]*"|\\n|\$\()[[:space:]]*((sudo|command|time|nohup|env|if|then|else|elif|do|while|until|!)[[:space:]]+)*"##;
const SECRET_FILE: &str = r##"(\.env([^.a-zA-Z_-]|$|\.local|\.prod|\.dev|\.staging)|\.pem|id_rsa|id_ed25519|\.p12|\.jks|credentials(\.json)?([[:space:]"]|$))"##;
const PROD: &str = r##"(-h[[:space:]]*|--host[= ]|@|://)[a-zA-Z0-9._-]*(prod|production)|--profile[= ]prod|-Dspring\.profiles\.active=prod|--context[= ][a-zA-Z0-9._-]*prod"##;

pub fn bash_rules() -> Vec<(String, &'static str)> {
    let at = |p: &str| format!("(?m){C}{p}");
    vec![
        (at(r##"git[[:space:]]+push[^";&|]*(--force|--force-with-lease|[[:space:]]-f([[:space:]"]|$))"##), "force push"),
        (at(r##"git[[:space:]]+push[^";&|]*[[:space:]]\+[A-Za-z0-9_./*:-]"##), "force push (+refspec)"),
        (at(r##"git[[:space:]]+reset[[:space:]]+[^";&|]*--hard"##), "git reset --hard (미커밋 변경 손실)"),
        (at(r##"git[[:space:]]+clean[[:space:]]+[^";&|]*-[a-z]*f"##), "git clean -f (추적되지 않은 파일 삭제)"),
        (at(r##"git[[:space:]]+(checkout|restore)[[:space:]]+(--[[:space:]]+)?\.([[:space:]"]|$)"##), "전체 변경 되돌리기"),
        (at(r##"git[[:space:]]+(rebase|filter-branch|filter-repo)"##), "history 재작성"),
        (at(r##"git[[:space:]]+branch[[:space:]]+-D"##), "branch 강제 삭제"),
        (
            at(r##"rm[[:space:]]+(-[a-zA-Z]+[[:space:]]+)*-[a-zA-Z]*[rR][a-zA-Z]*[[:space:]]+(-[a-zA-Z]+[[:space:]]+)*(/|~|~/|\$HOME|\*|\.|\./)([[:space:]"]|$)"##),
            "rm -r 대상이 위험함",
        ),
        (
            at(&format!(r##"(cat|less|more|head|tail|bat|grep|rg|sed|awk|strings|xxd|od|base64|cp|scp|source|\.)[[:space:]][^|;&]*{SECRET_FILE}"##)),
            "비밀 파일 내용 노출",
        ),
        (at(r##"(printenv|export[[:space:]]+-p|env)[[:space:]]*(["|;&>]|$)"##), "환경변수 전체 출력"),
        (at(r##"(echo|printf)[^|;&]*\$\{?[A-Za-z_]*(SECRET|TOKEN|PASSWORD|PASSWD|API_?KEY|PRIVATE)"##), "비밀 환경변수 출력"),
        (at(r##"git[[:space:]]+add[[:space:]]+(-A|--all|\.)([[:space:]"]|$)"##), "git add -A/. (비밀/무관 파일 포함 위험) — 파일을 지정해서 add"),
        (at(&format!(r##"git[[:space:]]+add[^";&|]*{SECRET_FILE}"##)), "비밀 파일 git add"),
        (format!("(?m){PROD}"), "운영 환경 대상 명령"),
    ]
}

pub fn bash() -> i32 {
    let input = stdin_all();
    for (re, why) in bash_rules() {
        if Regex::new(&re).expect("guard regex").is_match(&input) {
            eprintln!("BLOCKED by harness guard: {why} — 사용자에게 설명하고 직접 실행을 요청하세요. 우회하지 마세요.");
            return 2;
        }
    }
    let parsed = serde_json::from_str::<serde_json::Value>(&input).ok();
    let cmd = parsed.as_ref().and_then(|v| v["tool_input"]["command"].as_str().map(str::to_string)).unwrap_or_else(|| input.clone());
    // git 전역 옵션(-C, -c, --git-dir …)·셸 구문 분해·sh -c 안의 git도 같은 규칙으로 본다
    let norm = normalized_git(&cmd);
    if !norm.is_empty() {
        for (re, why) in bash_rules().into_iter().filter(|(re, _)| re.contains("git[[:space:]]+")) {
            if Regex::new(&re).expect("guard regex").is_match(&norm) {
                eprintln!("BLOCKED by harness guard: {why} — 사용자에게 설명하고 직접 실행을 요청하세요. 우회하지 마세요.");
                return 2;
            }
        }
    }
    let root = hook_root();
    let (workspace_only, _) = safety_flags(&root);
    if workspace_only {
        let cwd = parsed.as_ref().and_then(|v| v["cwd"].as_str().map(str::to_string)).unwrap_or_else(|| root.clone());
        let out = outside_writes(&cmd, &cwd, &root);
        if let Some(t) = out.first() {
            eprintln!("BLOCKED by harness guard: 작업 폴더 밖에 쓰거나 지우는 명령입니다 ({t}). 필요하면 사용자에게 경로와 이유를 말하고 직접 하도록 요청하세요. 우회하지 마세요.");
            return 2;
        }
    }
    backup_bash_targets(&input);
    0
}

const WRAPPERS: [&str; 8] = ["sudo", "command", "nohup", "env", "time", "exec", "nice", "builtin"];

/// 래퍼(sudo, env …)와 `VAR=x` 대입을 건너뛴 명령 위치.
fn cmd_start(words: &[String]) -> usize {
    let mut i = 0;
    while i < words.len() && (WRAPPERS.contains(&words[i].as_str()) || words[i].contains('=') && !words[i].starts_with('-')) {
        i += 1;
    }
    i
}

fn base_name(w: &str) -> String {
    w.rsplit(['/', '\\']).next().unwrap_or(w).to_string()
}

/// 단어에서 리다이렉트를 떼어 (명령 단어, 리다이렉트 대상)으로 나눈다.
fn split_redirects(seg: Vec<String>) -> (Vec<String>, Vec<String>) {
    let (mut words, mut targets) = (Vec::new(), Vec::new());
    let mut it = seg.into_iter();
    while let Some(w) = it.next() {
        // 리다이렉트: > f, >> f, >f, 1>f, &>f (2>&1, /dev/null 제외)
        let redirect = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        if let Some(rest) = redirect.strip_prefix(">>").or_else(|| redirect.strip_prefix(">|")).or_else(|| redirect.strip_prefix('>')) {
            let target = if rest.is_empty() { it.next().unwrap_or_default() } else { rest.to_string() };
            if !target.starts_with('&') && !target.is_empty() && target != "/dev/null" {
                targets.push(target);
            }
            continue;
        }
        words.push(w);
    }
    (words, targets)
}

/// 구분자로 나눈 명령 조각. `sh -c '…'`, `eval …` 안의 명령도 풀어서 함께 돌려준다.
fn expand_segments(cmd: &str, depth: usize) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for seg in split_commands(cmd) {
        let (words, _) = split_redirects(seg.clone());
        out.push(seg);
        let i = cmd_start(&words);
        let Some(name) = words.get(i).map(|w| base_name(w)) else { continue };
        if depth >= 3 {
            continue;
        }
        if ["sh", "bash", "zsh", "dash", "ksh"].contains(&name.as_str()) {
            if let Some(k) = words.iter().skip(i + 1).position(|w| w.starts_with('-') && !w.starts_with("--") && w.contains('c')) {
                if let Some(script) = words.get(i + 1 + k + 1) {
                    out.extend(expand_segments(script, depth + 1));
                }
            }
        } else if name == "eval" && words.len() > i + 1 {
            out.extend(expand_segments(&words[i + 1..].join(" "), depth + 1));
        }
    }
    out
}

/// git 전역 옵션을 뗀 `git <하위명령> <인자…>` 줄들 (조각마다 한 줄). 규칙 정규식이 같은 모양으로 볼 수 있게 한다.
/// 공백·셸 기호가 든 인자(커밋 메시지 등)는 `_`로 바꿔 규칙이 메시지 안의 글자를 오탐하지 않게 한다.
pub fn normalized_git(cmd: &str) -> String {
    const OPT_ARG: [&str; 9] = ["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path", "--super-prefix", "--config-env", "--attr-source"];
    let mut lines = Vec::new();
    for seg in expand_segments(cmd, 0) {
        let (words, _) = split_redirects(seg);
        let i = cmd_start(&words);
        let Some(first) = words.get(i) else { continue };
        let name = base_name(first);
        if name != "git" && name != "git.exe" {
            continue;
        }
        let mut j = i + 1;
        while j < words.len() && words[j].starts_with('-') {
            j += if OPT_ARG.contains(&words[j].as_str()) { 2 } else { 1 };
        }
        let Some(sub) = words.get(j) else { continue };
        let mut line = format!("git {sub}");
        for a in &words[j + 1..] {
            let a = a.as_str();
            let safe = !a.is_empty() && !a.contains(|c: char| c.is_whitespace() || ";&|\"'()`$<>".contains(c));
            if !safe {
                line += " _";
            } else if sub == "push" && a.starts_with('-') && !a.starts_with("--") && a[1..].contains('f') {
                line += " -f"; // -fu 처럼 묶인 짧은 옵션
            } else {
                line += &format!(" {a}");
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

fn home_dir() -> String {
    env_nonempty("HOME").or_else(|| env_nonempty("USERPROFILE")).map(|h| native_path(&h)).unwrap_or_else(|| "/~home".to_string())
}

/// 셸 명령이 작업 폴더(와 임시 폴더) 밖에 쓰거나 지우는 대상 목록. 변수($VAR)가 든 경로는 판단하지 못해 건너뛴다 (HOME 제외).
/// `cd`는 순서대로 따라간다. 명확한 쓰기 대상만 본다: 리다이렉트, rm·mv·tee·touch·mkdir·rmdir의 인자, cp·ln·install의 마지막 인자, sed -i, dd of=.
pub fn outside_writes(cmd: &str, cwd: &str, root: &str) -> Vec<String> {
    let win = cfg!(windows);
    let home = home_dir();
    let mut cur = cwd.to_string();
    let mut out = Vec::new();
    for seg in expand_segments(cmd, 0) {
        let (words, redirs) = split_redirects(seg);
        let i = cmd_start(&words);
        let name = words.get(i).map(|w| base_name(w)).unwrap_or_default();
        let mut targets = redirs;
        if name == "cd" || name == "pushd" {
            let arg = words.iter().skip(i + 1).find(|a| !a.starts_with('-')).cloned().unwrap_or_else(|| "~".into());
            if arg == "-" || arg.contains(['$', '`']) && !arg.starts_with("$HOME") {
                continue;
            }
            let p = expand_home(&arg, &home);
            cur = if is_abs_str(&p, win) { p } else { format!("{cur}/{p}") };
            continue;
        }
        targets.extend(seg_targets(&words, true));
        for t in targets {
            if t.is_empty() || t.starts_with("/dev/") || t.starts_with('&') {
                continue;
            }
            let mut p = expand_home(&t, &home);
            if p.contains(['$', '`']) {
                continue;
            }
            // 글롭은 그 앞의 폴더까지만 본다
            if let Some(g) = p.find(['*', '?', '[', '{']) {
                p = match p[..g].rfind('/') {
                    Some(k) => p[..=k].to_string(),
                    None => ".".to_string(),
                };
            }
            // Windows 셸(Git Bash)의 /tmp 는 사용자 임시 폴더(%TEMP%)를 가리킨다 — 임시 폴더 예외와 같게 본다
            if win && (p == "/tmp" || p.starts_with("/tmp/")) {
                continue;
            }
            let abs = if is_abs_str(&p, win) { p } else { format!("{cur}/{p}") };
            if !crate::safety::inside_workspace(root, &abs) {
                out.push(t);
            }
        }
    }
    out
}

fn expand_home(t: &str, home: &str) -> String {
    for pre in ["~", "$HOME", "${HOME}"] {
        if let Some(r) = t.strip_prefix(pre) {
            if r.is_empty() || r.starts_with('/') {
                return format!("{home}{r}");
            }
        }
    }
    t.to_string()
}

/// 셸 명령이 쓰거나 지울 파일을 실행 전에 보관한다 (리다이렉트, rm, mv, cp, tee, sed -i, truncate).
/// 최선 노력이다: 변수·글롭·하위 셸 안의 경로는 찾지 못한다. 막지는 않는다.
fn backup_bash_targets(input: &str) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(input) else { return };
    let Some(cmd) = v["tool_input"]["command"].as_str() else { return };
    let root = hook_root();
    let (_, keep_backup) = safety_flags(&root);
    if !keep_backup {
        return;
    }
    let cwd = v["cwd"].as_str().map(str::to_string).unwrap_or_else(|| root.clone());
    for t in bash_write_targets(cmd) {
        let abs = if is_abs_str(&t, cfg!(windows)) { t.clone() } else { format!("{cwd}/{t}") };
        // 작업 폴더 밖은 보관하지 않는다 (workspace_only 와 무관하게 root 아래만)
        let Some(rel) = rel_to_root(&root, &abs, cfg!(windows)) else { continue };
        backup_tree(std::path::Path::new(&root), &rel, 0);
    }
}

/// 디렉터리면 안의 파일을 (깊이·개수 제한 안에서) 보관한다.
fn backup_tree(root: &std::path::Path, rel: &str, depth: usize) {
    let p = root.join(rel);
    if p.is_dir() {
        if depth > 6 || rel.starts_with(".git") || rel.contains("/.git") || rel.contains("node_modules") {
            return;
        }
        let Ok(rd) = std::fs::read_dir(&p) else { return };
        for e in rd.flatten().take(200) {
            let name = e.file_name().to_string_lossy().into_owned();
            let child = if rel.is_empty() { name } else { format!("{}/{name}", rel.trim_end_matches('/')) };
            backup_tree(root, &child, depth + 1);
        }
    } else {
        crate::safety::backup(root, rel);
    }
}

/// 셸 명령에서 쓰기·삭제 대상 경로를 뽑는다 (보관용).
pub fn bash_write_targets(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    for seg in expand_segments(cmd, 0) {
        let (words, redirs) = split_redirects(seg);
        out.extend(redirs);
        out.extend(seg_targets(&words, false));
    }
    out.retain(|p| !p.is_empty() && !p.contains(['$', '*', '?', '`']) && !p.starts_with("/dev/"));
    out.sort();
    out.dedup();
    out
}

/// 한 명령(리다이렉트 뺀 단어)이 쓰거나 지우는 인자. block이면 막을지 판단하는 데 쓰므로 mkdir·touch·rmdir·cp -t도 본다.
fn seg_targets(words: &[String], block: bool) -> Vec<String> {
    let mut out = Vec::new();
    let i = cmd_start(words);
    let Some(name) = words.get(i).map(|w| base_name(w)) else { return out };
    let args: Vec<&String> = words[i + 1..].iter().collect();
    // 일반 인자 (-e 다음의 스크립트는 빼고)
    let mut plain: Vec<String> = Vec::new();
    let mut skip_next = false;
    for a in &args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if *a == "-e" || *a == "--expression" {
            skip_next = true;
        } else if !a.starts_with('-') {
            plain.push(a.to_string());
        }
    }
    let dir_opt = || -> Option<String> {
        let p = args.iter().position(|a| **a == "-t" || **a == "--target-directory");
        match p {
            Some(k) => args.get(k + 1).map(|a| a.to_string()),
            None => args.iter().find_map(|a| a.strip_prefix("--target-directory=").map(str::to_string)),
        }
    };
    match name.as_str() {
        "rm" | "unlink" | "truncate" | "shred" | "tee" | "mv" => out.extend(plain),
        "mkdir" | "touch" | "rmdir" if block => out.extend(plain),
        "cp" | "install" | "ln" => match if block { dir_opt() } else { None } {
            Some(d) => out.push(d),
            None => out.extend(plain.last().cloned()),
        },
        // -i, -i.bak, -0pi 처럼 묶인 짧은 옵션 안의 i
        "sed" | "perl" if args.iter().any(|a| *a == "--in-place" || a.starts_with('-') && !a.starts_with("--") && a.contains('i')) => {
            // -e 가 없으면 첫 일반 인자가 스크립트다
            let has_e = args.iter().any(|a| *a == "-e" || *a == "--expression" || a.starts_with('-') && !a.starts_with("--") && a.ends_with('e'));
            out.extend(plain.into_iter().skip(if has_e { 0 } else { 1 }));
        }
        "dd" => out.extend(args.iter().filter_map(|a| a.strip_prefix("of=").map(str::to_string))),
        _ => {}
    }
    out
}

/// ; && || | 줄바꿈으로 나누고, 따옴표를 풀어 단어로 자른다.
fn split_commands(cmd: &str) -> Vec<Vec<String>> {
    let (mut segs, mut words, mut cur) = (Vec::new(), Vec::new(), String::new());
    let mut chars = cmd.chars().peekable();
    let mut quote: Option<char> = None;
    let flush_word = |cur: &mut String, words: &mut Vec<String>| {
        if !cur.is_empty() {
            words.push(std::mem::take(cur));
        }
    };
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (None, ';' | '\n' | '|' | '(' | ')' | '`') => {
                flush_word(&mut cur, &mut words);
                segs.push(std::mem::take(&mut words));
            }
            (None, '&') if chars.peek() == Some(&'&') => {
                chars.next();
                flush_word(&mut cur, &mut words);
                segs.push(std::mem::take(&mut words));
            }
            (None, '&') if chars.peek() != Some(&'>') => {
                flush_word(&mut cur, &mut words);
                segs.push(std::mem::take(&mut words));
            }
            (None, '>') => {
                // > 앞의 숫자·& 는 같은 단어로 둔다 (2>&1), 대상은 다음 단어
                if !cur.chars().all(|x| x.is_ascii_digit() || x == '&') {
                    flush_word(&mut cur, &mut words);
                }
                cur.push('>');
                if matches!(chars.peek(), Some('>') | Some('|')) {
                    cur.push(chars.next().unwrap());
                }
                if chars.peek() == Some(&'&') {
                    cur.push(chars.next().unwrap());
                    while matches!(chars.peek(), Some(d) if d.is_ascii_digit()) {
                        cur.push(chars.next().unwrap());
                    }
                }
                flush_word(&mut cur, &mut words);
            }
            (None, c) if c.is_whitespace() => flush_word(&mut cur, &mut words),
            (None, c) => cur.push(c),
        }
    }
    flush_word(&mut cur, &mut words);
    segs.push(words);
    segs.into_iter().filter(|s| !s.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::bash_write_targets as t;

    #[test]
    fn finds_write_targets() {
        assert_eq!(t("printf 'x' > notes/a.txt"), vec!["notes/a.txt"]);
        assert_eq!(t("echo hi >> \"my notes/b.txt\" 2>&1"), vec!["my notes/b.txt"]);
        assert_eq!(t("mkdir -p 원고 && printf '테스트\\n' > 원고/메모.txt && cat 원고/메모.txt"), vec!["원고/메모.txt"]);
        assert_eq!(t("rm -f a.txt b.txt; mv c.txt d.txt"), vec!["a.txt", "b.txt", "c.txt", "d.txt"]);
        assert_eq!(t("cp src.txt dst.txt"), vec!["dst.txt"]);
        assert_eq!(t("sed -i 's/a/b/' x.md y.md"), vec!["x.md", "y.md"]);
        assert_eq!(t("cat a | tee -a log.txt >/dev/null"), vec!["log.txt"]);
        assert!(t("ls -la; grep -r foo . 2>/dev/null").is_empty());
        assert!(t("rm -rf $DIR/*").is_empty());
        assert_eq!(t("perl -0pi -e 's/a/b/' '원고/1화.md'"), vec!["원고/1화.md"]);
        assert_eq!(t("sed -i.bak -e 's/a/b/' x.md"), vec!["x.md"]);
    }

    #[test]
    fn git_global_options_and_shell_forms() {
        use super::normalized_git as n;
        assert_eq!(n("git -C . push -f"), "git push -f");
        assert_eq!(n("git -c x=y push --force origin main"), "git push --force origin main");
        assert_eq!(n("git --git-dir=.git --no-pager push -fu origin"), "git push -f origin");
        assert_eq!(n("echo a; (git -C sub push --force-with-lease) && ls"), "git push --force-with-lease");
        assert_eq!(n("bash -c 'git -C x push -f'"), "git push -f");
        assert_eq!(n("git commit -m 'git push -f'"), "git commit -m _");
        assert_eq!(n("ls | /usr/bin/git --git-dir x push origin +main"), "git push origin +main");
        assert_eq!(n("git -C sub status"), "git status");
    }

    #[test]
    fn outside_writes_detected() {
        use super::outside_writes as o;
        let (cwd, root) = ("/p", "/p");
        for c in ["echo x > ../x", "echo x >> /etc/x", "cat a | tee ../x", "cp a /etc/b", "mv a ../b", "mv ../a .", "rm ../x", "rm -rf /var/x", "touch ~/x", "mkdir -p /home/u/d", "cd .. && echo x > y", "cd /etc; touch y", "bash -c 'echo x > ../x'", "rm ../*.txt", "echo $(echo x > /etc/q)", "cp -t /etc a b"] {
            assert!(!o(c, cwd, root).is_empty(), "{c}");
        }
        for c in ["echo hi > out.txt", "cp a b", "mv a b", "rm -rf build", "echo x > /tmp/x", "echo x > /dev/null 2>&1", "cat a | tee log.txt", "cd sub && echo x > y", "echo $HOME > a.txt", "rm $DIR/x", "git -C sub status", "ls ..", "cp ../a b", "echo x > /p/z", "sed -i s/a/b/ x.md"] {
            assert!(o(c, cwd, root).is_empty(), "{c}: {:?}", o(c, cwd, root));
        }
    }

    #[test]
    fn windows_path_forms() {
        use super::{path_block_with as pb, rel_path_with as rp};
        let root = r"C:\Users\Me\proj";
        for t in [r"C:\Users\Me\proj\AGENTS.md", "C:/Users/Me/proj/AGENTS.md", "/c/Users/Me/proj/AGENTS.md", r"\\?\C:\Users\Me\proj\AGENTS.md", "c:/users/me/PROJ/agents.md"] {
            assert!(pb(&rp(root, t, true), false, true).is_some(), "{t}");
        }
        for t in [r"C:\Users\Me\proj\.harness\workflows\x.md", "/c/Users/Me/proj/.Harness/x.md", r"C:\Users\Me\proj\.CLAUDE\settings.json", "C:/Users/Me/proj/.git/config", "C:/Users/Me/proj/app/.ENV"] {
            assert!(pb(&rp(root, t, true), false, true).is_some(), "{t}");
        }
        assert!(pb(&rp(root, "C:/Users/Me/proj/.harness/x.md", true), true, true).is_none()); // unlock
        assert!(pb(&rp(root, r"C:\Users\Me\proj\src\A.kt", true), false, true).is_none());
        assert!(pb(&rp(root, "C:/Users/Me/proj/.harness/state/current.md", true), false, true).is_none());
        // POSIX 에서는 대소문자를 구분한다
        assert!(pb("Agents.md", false, false).is_none());
    }
}

/// 수정 대상 경로: Claude Code(file_path, notebook_path), Codex apply_patch(command/input 안의 *** … File: 줄).
pub fn edit_targets(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(input) else { return out };
    let ti = &v["tool_input"];
    for k in ["file_path", "notebook_path"] {
        if let Some(s) = ti[k].as_str() {
            out.push(s.to_string());
        }
    }
    let re = Regex::new(r"^\*\*\* (Add|Update|Delete) File: (.+)$").unwrap();
    for k in ["command", "input", "patch"] {
        if let Some(s) = ti[k].as_str() {
            for l in s.lines() {
                if let Some(c) = re.captures(l.trim_end()) {
                    out.push(c[2].to_string());
                }
            }
        }
    }
    out
}

/// root 기준 상대 경로 (구분자는 항상 `/`). root 밖이면 정리한 경로 그대로.
pub fn rel_path(root: &str, p: &str) -> String {
    rel_path_with(root, p, cfg!(windows))
}

pub fn rel_path_with(root: &str, p: &str, win: bool) -> String {
    match rel_to_root(root, p, win) {
        Some(r) => r,
        None => norm_path(p, win),
    }
}

pub fn paths() -> i32 {
    let input = stdin_all();
    let targets = edit_targets(&input);
    if targets.is_empty() {
        return 0;
    }
    let root = hook_root();
    let unlock = env_nonempty("HARNESS_UNLOCK").is_some();
    let (workspace_only, keep_backup) = safety_flags(&root);
    let mut rels = Vec::new();
    for t in &targets {
        let rel = rel_path(&root, t);
        if let Some(why) = path_block(&rel, unlock) {
            eprintln!("BLOCKED by harness guard: {why} ({rel})");
            return 2;
        }
        if workspace_only && !crate::safety::inside_workspace(&root, t) {
            eprintln!("BLOCKED by harness guard: 작업 폴더 밖의 파일은 수정하지 않습니다. 필요하면 사용자에게 경로와 이유를 말하고 직접 하도록 요청하세요 ({t})");
            return 2;
        }
        rels.push(rel);
    }
    if keep_backup {
        for rel in rels {
            crate::safety::backup(std::path::Path::new(&root), &rel);
        }
    }
    0
}

/// .harness/harness.toml [safety] — workspace_only(기본 true), backup(기본 true).
pub fn safety_flags(root: &str) -> (bool, bool) {
    let t = read_lossy(format!("{root}/.harness/harness.toml")).and_then(|s| s.parse::<toml::Table>().ok());
    let get = |k: &str| t.as_ref().and_then(|t| t.get("safety")).and_then(|s| s.get(k)).and_then(|v| v.as_bool()).unwrap_or(true);
    (get("workspace_only"), get("backup"))
}

/// 차단 사유. None이면 허용.
pub fn path_block(rel: &str, unlock: bool) -> Option<&'static str> {
    path_block_with(rel, unlock, cfg!(windows))
}

/// win이면 대소문자를 구분하지 않는다 (`agents.MD`, `.Harness/x` 도 같은 파일이다).
pub fn path_block_with(rel: &str, unlock: bool, win: bool) -> Option<&'static str> {
    let lower;
    let rel = if win {
        lower = rel.to_lowercase();
        lower.as_str()
    } else {
        rel
    };
    let g = |pats: &[&str]| pats.iter().any(|p| if win { glob(&p.to_lowercase(), rel) } else { glob(p, rel) });
    if g(&[".env", ".env.*", "*/.env", "*/.env.*"]) && !g(&["*.example", "*.sample"]) {
        return Some("비밀 파일은 수정하지 않습니다. 필요한 변수 이름만 사용자에게 안내하세요");
    }
    if g(&["*.pem", "*.key", "*id_rsa*", "*id_ed25519*", "*.p12", "*.jks"]) {
        return Some("키 파일은 수정하지 않습니다");
    }
    if g(&[".git/*", "*/.git/*"]) {
        return Some(".git 내부는 수정하지 않습니다");
    }
    if unlock || g(&[".harness/state/*", ".harness/project/*"]) {
        return None;
    }
    if g(&[".harness/*", "AGENTS.md", "CLAUDE.md", ".claude/*", ".codex/*", ".agents/*", ".gemini/*", ".geminiignore"]) {
        return Some("하네스 파일은 사용자 승인 후에만 수정합니다. docs/improvements.md에 제안을 기록하고 사용자에게 확인하세요 (승인 시 HARNESS_UNLOCK=1)");
    }
    None
}
