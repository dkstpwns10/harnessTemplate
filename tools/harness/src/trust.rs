//! harness trust [<폴더>] — 사용자가 승인한 폴더를 Claude Code·Codex의 "신뢰한 프로젝트"로 등록한다.
//! 신뢰하지 않은 폴더에서는 Claude가 .claude/settings.json 의 allow 를 무시하고, Codex는 .codex/ 를 읽지 않는다.
//! 사용자 전역 설정을 바꾸므로 앱·사용자가 명시적으로 부를 때만 쓴다 (AI가 스스로 부르지 않는다).
//!   Claude: ~/.claude.json  projects["<절대경로>"].hasTrustDialogAccepted = true   (바꾸기 전 ~/.claude.json.harness-bak)
//!   Gemini: $GEMINI_CLI_TRUSTED_FOLDERS_PATH 또는 ~/.gemini/trustedFolders.json  {"<절대경로>": "TRUST_FOLDER"}
//!           (0.73 기준 폴더 신뢰가 기본 켜짐 — 신뢰하지 않은 폴더는 프로젝트 settings·hook·skill·agent를 읽지 않는다)
//!   Codex:  $CODEX_HOME 또는 ~/.codex/config.toml  [projects."<절대경로>"] trust_level = "trusted"

use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn home() -> Option<PathBuf> {
    crate::util::env_nonempty("HOME").or_else(|| crate::util::env_nonempty("USERPROFILE")).map(PathBuf::from)
}

fn atomic_write(p: &Path, s: &str) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension("harness-tmp");
    fs::write(&tmp, s)?;
    fs::rename(&tmp, p)
}

/// 같은 폴더인지 글자로 견준다. Windows는 `\\?\` 접두사를 떼고 구분자를 `/`로, 대소문자를 무시한다
/// (Claude Code는 `C:/Users/x`, 우리 경로는 `C:\Users\x`처럼 같은 폴더를 다르게 적는다).
pub fn same_folder(a: &str, b: &str) -> bool {
    norm_folder(a) == norm_folder(b)
}

fn norm_folder(s: &str) -> String {
    let s = s.trim_start_matches(r"\\?\");
    if cfg!(windows) || s.contains('\\') || s.as_bytes().get(1) == Some(&b':') {
        s.replace('\\', "/").trim_end_matches('/').to_lowercase()
    } else {
        s.trim_end_matches('/').to_string()
    }
}

/// Claude Code가 ~/.claude.json 에 적는 모양: Windows는 `C:/Users/x`(앞으로 빗금), 그 밖은 그대로.
fn claude_key(abs: &str) -> String {
    if cfg!(windows) { abs.replace('\\', "/") } else { abs.to_string() }
}

fn trust_claude(home: &Path, abs: &str) -> Result<(), String> {
    let p = home.join(".claude.json");
    let mut v: Value = match fs::read_to_string(&p) {
        Ok(t) => {
            let _ = fs::write(home.join(".claude.json.harness-bak"), &t);
            serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))?
        }
        Err(_) => Value::Object(Map::new()),
    };
    let root = v.as_object_mut().ok_or("~/.claude.json 이 객체가 아닙니다")?;
    let projects = root.entry("projects").or_insert_with(|| Value::Object(Map::new()));
    let projects = projects.as_object_mut().ok_or("projects 가 객체가 아닙니다")?;
    // 같은 폴더를 다른 글자로 적은 항목이 이미 있으면 모두 신뢰로 (Windows에서 대소문자·빗금이 다른 항목이 생긴다)
    let mut keys: Vec<String> = projects.keys().filter(|k| same_folder(k, abs)).cloned().collect();
    let main = claude_key(abs);
    if !keys.contains(&main) {
        keys.push(main);
    }
    for k in keys {
        let proj = projects.entry(k).or_insert_with(|| Value::Object(Map::new()));
        proj.as_object_mut().ok_or("프로젝트 항목이 객체가 아닙니다")?.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
    }
    atomic_write(&p, &(serde_json::to_string_pretty(&v).unwrap() + "\n")).map_err(|e| e.to_string())
}

/// `[projects."C:\\x"]` 또는 `[projects.'C:\x']` 줄에서 폴더 값을 꺼낸다.
pub fn codex_header_folder(line: &str) -> Option<String> {
    let inner = line.trim().strip_prefix("[projects.")?.strip_suffix(']')?.trim();
    if let Some(q) = inner.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')) {
        return Some(q.to_string());
    }
    let q = inner.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut it = q.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(o) => { out.push('\\'); out.push(o); }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn trust_codex(home: &Path, abs: &str) -> Result<PathBuf, String> {
    let dir = crate::util::env_nonempty("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));
    let p = dir.join("config.toml");
    let text = fs::read_to_string(&p).unwrap_or_default();
    let key = abs.replace('\\', "\\\\").replace('"', "\\\"");
    let header = format!("[projects.\"{key}\"]");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    // Codex가 직접 적은 항목('…' 글자 그대로 문자열, 다른 대소문자·빗금)도 같은 폴더면 그 칸을 고친다 — 같은 표를 두 번 만들면 TOML이 깨진다
    match lines.iter().position(|l| codex_header_folder(l).is_some_and(|f| same_folder(&f, abs))) {
        Some(h) => {
            let end = lines.iter().skip(h + 1).position(|l| l.trim_start().starts_with('[')).map(|i| h + 1 + i).unwrap_or(lines.len());
            match (h + 1..end).find(|&i| lines[i].trim_start().starts_with("trust_level")) {
                Some(i) => lines[i] = "trust_level = \"trusted\"".into(),
                None => lines.insert(h + 1, "trust_level = \"trusted\"".into()),
            }
        }
        None => {
            if !lines.is_empty() && !lines.last().unwrap().is_empty() {
                lines.push(String::new());
            }
            lines.push(header);
            lines.push("trust_level = \"trusted\"".into());
        }
    }
    atomic_write(&p, &(lines.join("\n") + "\n")).map_err(|e| e.to_string())?;
    Ok(p)
}

fn trust_gemini(home: &Path, abs: &str) -> Result<PathBuf, String> {
    let p = crate::util::env_nonempty("GEMINI_CLI_TRUSTED_FOLDERS_PATH").map(PathBuf::from).unwrap_or_else(|| home.join(".gemini").join("trustedFolders.json"));
    let mut v: Value = match fs::read_to_string(&p) {
        Ok(t) if !t.trim().is_empty() => {
            let _ = fs::write(p.with_extension("json.harness-bak"), &t);
            serde_json::from_str(&t).map_err(|e| format!("{}: {e}", p.display()))?
        }
        _ => Value::Object(Map::new()),
    };
    v.as_object_mut().ok_or("trustedFolders.json 이 객체가 아닙니다")?.insert(abs.to_string(), Value::String("TRUST_FOLDER".into()));
    atomic_write(&p, &(serde_json::to_string_pretty(&v).unwrap() + "\n")).map_err(|e| e.to_string())?;
    Ok(p)
}

pub fn run(args: &[String]) -> i32 {
    let dir = args.iter().find(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| ".".into());
    let Ok(abs) = fs::canonicalize(&dir) else {
        eprintln!("HARNESS TRUST: 폴더가 없습니다: {dir}");
        return 1;
    };
    let abs = abs.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let Some(home) = home() else {
        eprintln!("HARNESS TRUST: 홈 폴더를 찾을 수 없습니다 (HOME / USERPROFILE)");
        return 1;
    };
    // 대상: 인자로 고르거나, 그 폴더 harness.toml 의 targets
    let mut targets: Vec<String> = args.iter().filter_map(|a| a.strip_prefix("--").map(str::to_string)).collect();
    if targets.is_empty() {
        let def = fs::read_to_string(Path::new(&abs).join(".harness/harness.toml")).ok().and_then(|t| t.parse::<toml::Table>().ok());
        targets = def
            .and_then(|t| t.get("targets").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()))
            .unwrap_or_else(|| vec!["claude".into(), "codex".into()]);
        // Gemini 신뢰 파일(~/.gemini/trustedFolders.json)은 사용자가 따로 고르게 한다 — 기본 대상에서 빼고 --gemini 로만
        targets.retain(|t| t != "gemini");
    }
    let mut rc = 0;
    for t in targets {
        match t.as_str() {
            "claude" => match trust_claude(&home, &abs) {
                Ok(()) => println!("HARNESS TRUST: Claude Code — {abs} 를 신뢰한 프로젝트로 등록했습니다 (~/.claude.json, 이전 내용은 ~/.claude.json.harness-bak)."),
                Err(e) => {
                    eprintln!("HARNESS TRUST: Claude Code 등록 실패: {e}");
                    rc = 1;
                }
            },
            "codex" => match trust_codex(&home, &abs) {
                Ok(p) => println!("HARNESS TRUST: Codex — {abs} 를 trusted 로 등록했습니다 ({}). hook은 Codex 안에서 /hooks 로 한 번 검토·승인해야 실행됩니다.", p.display()),
                Err(e) => {
                    eprintln!("HARNESS TRUST: Codex 등록 실패: {e}");
                    rc = 1;
                }
            },
            "gemini" => match trust_gemini(&home, &abs) {
                Ok(p) => println!("HARNESS TRUST: Gemini CLI — {abs} 를 TRUST_FOLDER 로 등록했습니다 ({}). 신뢰하지 않은 폴더에서는 Gemini가 .gemini/ 의 설정·hook·agent를 읽지 않습니다 (--skip-trust·GEMINI_CLI_TRUST_WORKSPACE=true 로 세션마다 우회도 가능).", p.display()),
                Err(e) => {
                    eprintln!("HARNESS TRUST: Gemini CLI 등록 실패: {e}");
                    rc = 1;
                }
            },
            other => eprintln!("HARNESS TRUST: 모르는 대상 '{other}' (claude, codex, gemini)"),
        }
    }
    rc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_folder_across_spellings() {
        assert!(same_folder(r"C:\Users\Me\work", "C:/Users/Me/work"));
        assert!(same_folder(r"\\?\C:\Users\Me\work", "c:/users/me/work/"));
        assert!(!same_folder(r"C:\Users\Me\work", "C:/Users/Me/work2"));
        assert!(same_folder("/home/me/work", "/home/me/work/"));
        if !cfg!(windows) {
            assert!(!same_folder("/home/me/Work", "/home/me/work"));
        }
    }

    #[test]
    fn codex_header_both_quotes() {
        assert_eq!(codex_header_folder(r#"[projects."C:\\Users\\x"]"#).as_deref(), Some(r"C:\Users\x"));
        assert_eq!(codex_header_folder(r"[projects.'C:\Users\x']").as_deref(), Some(r"C:\Users\x"));
        assert_eq!(codex_header_folder("[projects]"), None);
    }

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("harness-trust-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn claude_marks_existing_spelling_too() {
        let h = tmp("claude");
        fs::write(h.join(".claude.json"), r#"{"projects":{"c:/users/me/work":{"hasTrustDialogAccepted":false,"x":1}}}"#).unwrap();
        trust_claude(&h, r"C:\Users\Me\work").unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(h.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(v["projects"]["c:/users/me/work"]["hasTrustDialogAccepted"], true);
        assert_eq!(v["projects"]["c:/users/me/work"]["x"], 1);
    }

    #[test]
    fn codex_updates_existing_literal_table_without_duplicate() {
        let h = tmp("codex");
        fs::create_dir_all(h.join(".codex")).unwrap();
        fs::write(h.join(".codex/config.toml"), "model = \"x\"\n\n[projects.'C:\\Users\\Me\\work']\ntrust_level = \"untrusted\"\n").unwrap();
        std::env::remove_var("CODEX_HOME");
        trust_codex(&h, r"C:\Users\Me\work").unwrap();
        let t = fs::read_to_string(h.join(".codex/config.toml")).unwrap();
        assert_eq!(t.matches("[projects.").count(), 1, "{t}");
        assert!(t.contains("trust_level = \"trusted\""), "{t}");
        assert!(t.parse::<toml::Table>().is_ok(), "{t}");
    }
}
