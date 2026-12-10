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
    0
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

pub fn rel_path(root: &str, p: &str) -> String {
    let r = p.strip_prefix(&format!("{root}/")).unwrap_or(p);
    r.strip_prefix("./").unwrap_or(r).to_string()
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
fn safety_flags(root: &str) -> (bool, bool) {
    let t = read_lossy(format!("{root}/.harness/harness.toml")).and_then(|s| s.parse::<toml::Table>().ok());
    let get = |k: &str| t.as_ref().and_then(|t| t.get("safety")).and_then(|s| s.get(k)).and_then(|v| v.as_bool()).unwrap_or(true);
    (get("workspace_only"), get("backup"))
}

/// 차단 사유. None이면 허용.
pub fn path_block(rel: &str, unlock: bool) -> Option<&'static str> {
    if any_glob(&[".env", ".env.*", "*/.env", "*/.env.*"], rel) && !any_glob(&["*.example", "*.sample"], rel) {
        return Some("비밀 파일은 수정하지 않습니다. 필요한 변수 이름만 사용자에게 안내하세요");
    }
    if any_glob(&["*.pem", "*.key", "*id_rsa*", "*id_ed25519*", "*.p12", "*.jks"], rel) {
        return Some("키 파일은 수정하지 않습니다");
    }
    if any_glob(&[".git/*", "*/.git/*"], rel) {
        return Some(".git 내부는 수정하지 않습니다");
    }
    if unlock || any_glob(&[".harness/state/*", ".harness/project/*"], rel) {
        return None;
    }
    if any_glob(&[".harness/*", "AGENTS.md", "CLAUDE.md", ".claude/*", ".codex/*", ".agents/*"], rel) {
        return Some("하네스 파일은 사용자 승인 후에만 수정합니다. docs/improvements.md에 제안을 기록하고 사용자에게 확인하세요 (승인 시 HARNESS_UNLOCK=1)");
    }
    None
}
