//! SessionStart hook: 진행 중 작업과 기억 경고를 새 세션의 context에 넣는다 (stdout).
//! 평소에는 요약만, context 압축(compact) 직후에는 current.md 전체와 변경·검증 상태를 넣는다.

use crate::util::*;
use std::io::{IsTerminal, Read};
use std::path::Path;

const CUR: &str = ".harness/state/current.md";
const CM: &str = ".harness/project/codemap.md";

pub fn start() -> i32 {
    let mut input = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    let source = serde_json::from_str::<serde_json::Value>(&input)
        .ok()
        .and_then(|v| v["source"].as_str().map(str::to_string))
        .unwrap_or_default();
    if std::env::set_current_dir(hook_root()).is_err() {
        return 0;
    }
    checkpoint_if_on();
    crate::text::reset_opened(std::path::Path::new("."));
    // 새 대화 = 새 작업: 고친 문서의 중간 글 버전은 지우고 처음과 지금만 남긴다 (이어 하기·압축은 같은 작업)
    if source != "resume" && source != "compact" {
        crate::text::tidy_versions(std::path::Path::new("."));
    }
    let cur = read_lossy(CUR);

    if source == "compact" {
        if let Some(cur) = &cur {
            compact(cur);
            when_rules(&source);
            return 0;
        }
    }
    if let Some(cur) = &cur {
        println!("HARNESS: 진행 중인 작업이 있다 ({CUR}). 이어서 하려면 task-resume skill을 쓴다. 새 작업이면 사용자에게 기존 작업을 어떻게 할지 먼저 묻는다.");
        let re = regex::Regex::new(r"^- (Task|Triage|PRD|Stage|Updated)").unwrap();
        for l in cur.lines().filter(|l| re.is_match(l)).take(6) {
            println!("{l}");
        }
        if let Some(next) = next_line(cur) {
            println!("- Next: {}", next.strip_prefix("- ").unwrap_or(&next));
        }
    }
    if let Some(cm) = read_lossy(CM) {
        if let Some(lv) = cm.lines().find(|l| l.starts_with("Last verified: ")) {
            if lv["Last verified: ".len()..].starts_with(|c: char| c.is_ascii_digit()) {
                println!("HARNESS: 코드 구조 기억이 있다 ({CM}, {lv}). 코드를 탐색·수정하기 전에 먼저 읽는다. 기록은 힌트이므로 해당 파일을 실제로 확인한다.");
            }
        }
    }
    crate::checks::memory(&["-q".into()]);
    crate::checks::manifest(&["-q".into()]);
    when_rules(&source);
    0
}

/// load: when 규칙 중 지금 조건에 맞는 것을 context에 넣는다 (B 수준: 모델이 찾아 읽기를 기대하지 않는다).
fn when_rules(source: &str) {
    when_rules_where(source, |c| !c.starts_with("context="));
}

fn when_rules_where(source: &str, pick: impl Fn(&str) -> bool) {
    let Some(Ok(def)) = crate::gen::load() else { return };
    for r in crate::gen::rules(&def).iter().filter(|r| r.get("load") == "when") {
        let cond = r.get("when");
        if pick(cond) && crate::gen::when_holds(cond, source) {
            println!("HARNESS: 지금 적용되는 조건 규칙 ({cond}, 원본 {}):", r.src);
            println!("{}", r.body);
        }
    }
}

fn next_line(cur: &str) -> Option<String> {
    let mut on = false;
    for l in cur.lines() {
        if l.starts_with("## Next") {
            on = true;
            continue;
        }
        if l.starts_with("## ") {
            on = false;
        }
        if on && !l.trim().is_empty() {
            return Some(l.to_string());
        }
    }
    None
}

fn compact(cur: &str) {
    println!("HARNESS: context가 압축됐다. 압축 전 대화의 세부는 믿지 말고 아래 기록과 실제 상태를 기준으로 이어 간다.");
    println!("---- {CUR} ----");
    for l in cur.lines().take(60) {
        println!("{l}");
    }
    if git_ok(&["rev-parse", "--git-dir"]) {
        let known = known_paths(cur);
        let missing: Vec<String> = changed_files().into_iter().filter(|f| !covered(f, &known)).collect();
        if missing.is_empty() {
            println!("---- 바뀐 파일은 모두 current.md에 기록돼 있다. Next부터 진행한다 ----");
        } else {
            println!("---- 바뀌었지만 current.md에 없는 파일 — 아래 줄을 backtick 그대로 'Changed so far'에 추가하고(계획 밖이면 이유도), 그다음 Next를 진행한다 (backtick이 없으면 경로로 인식되지 않아 범위 경고가 남는다) ----");
            for f in missing {
                println!("- `{f}`");
            }
        }
    }
    if Path::new(".harness").is_dir() {
        crate::verify::run(&["status".into()]);
    }
    crate::checks::memory(&["-q".into()]);
    crate::checks::manifest(&["-q".into()]);
}

/// [safety] backup·checkpoint 가 켜져 있으면 작업 폴더의 바뀐 파일을 보관한다 (조용히).
fn checkpoint_if_on() {
    let root = std::env::current_dir().unwrap_or_default();
    let t = read_lossy(".harness/harness.toml").and_then(|s| s.parse::<toml::Table>().ok());
    let on = |k: &str| t.as_ref().and_then(|t| t.get("safety")).and_then(|s| s.get(k)).and_then(|v| v.as_bool()).unwrap_or(true);
    if on("backup") && on("checkpoint") {
        crate::safety::checkpoint(&root, true);
    }
}

/// UserPromptSubmit hook: 사용자가 새 일을 맡길 때마다 그 직전 상태를 보관한다.
/// 평소에는 출력이 없다 (context에 아무것도 넣지 않는다). 메인 세션 context가 [context] 기준을 넘었을 때만
/// `when: context=heavy|full` 규칙을 넣는다.
pub fn prompt_submit() -> i32 {
    let mut input = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    if std::env::set_current_dir(hook_root()).is_err() {
        return 0;
    }
    checkpoint_if_on();
    crate::check::mark_turn_start(Path::new("."));
    let transcript = serde_json::from_str::<serde_json::Value>(&input).ok().and_then(|v| v["transcript_path"].as_str().map(str::to_string));
    if let Some(c) = transcript.and_then(|t| context_usage(Path::new(&t))) {
        if !c.level.is_empty() {
            let (pct, used, window, level) = (c.pct, c.used, c.window, c.level.clone());
            let _ = CONTEXT.set(c);
            println!("HARNESS: 메인 세션 context 약 {pct}% ({}k / {}k 토큰) — 기준 '{level}'", used / 1000, window / 1000);
            when_rules_where("prompt", |cond| cond.starts_with("context="));
        }
    }
    0
}

/// 메인 세션의 context 사용량. level: "" (기준 아래) · "heavy" · "full".
pub struct Context {
    pub pct: u64,
    pub used: u64,
    pub window: u64,
    pub level: String,
}

pub static CONTEXT: std::sync::OnceLock<Context> = std::sync::OnceLock::new();

/// [context] heavy·full(%)·window(토큰, Claude용 — Codex는 기록에 창 크기가 있다). heavy = 0 이면 끈다.
fn context_conf() -> (u64, u64, u64) {
    let t = read_lossy(".harness/harness.toml").and_then(|s| s.parse::<toml::Table>().ok());
    let get = |k: &str, d: u64| {
        t.as_ref().and_then(|t| t.get("context")).and_then(|s| s.get(k)).and_then(|v| v.as_integer()).map(|v| v.max(0) as u64).unwrap_or(d)
    };
    (get("heavy", 50), get("full", 75), get("window", 1_000_000))
}

/// 대화 기록(transcript)의 마지막 응답에서 context 크기를 읽는다.
/// Claude: assistant 메시지 usage (input + cache_read + cache_creation, subagent 줄은 건너뜀).
/// Codex: token_count 이벤트의 last_token_usage.input_tokens / model_context_window.
pub fn context_usage(transcript: &Path) -> Option<Context> {
    let (heavy, full, claude_window) = context_conf();
    if heavy == 0 {
        return None;
    }
    let bytes = std::fs::read(transcript).ok()?;
    let tail = &bytes[bytes.len().saturating_sub(4 << 20)..];
    let text = String::from_utf8_lossy(tail);
    let n = |v: &serde_json::Value| v.as_u64().unwrap_or(0);
    let (used, window) = text.lines().rev().find_map(|l| {
        let v: serde_json::Value = serde_json::from_str(l).ok()?;
        if v["type"] == "assistant" && v["isSidechain"] != true {
            let u = &v["message"]["usage"];
            u.is_object().then(|| (n(&u["input_tokens"]) + n(&u["cache_read_input_tokens"]) + n(&u["cache_creation_input_tokens"]), claude_window))
        } else if v["type"] == "event_msg" && v["payload"]["type"] == "token_count" && v["payload"]["info"].is_object() {
            let i = &v["payload"]["info"];
            let w = n(&i["model_context_window"]);
            Some((n(&i["last_token_usage"]["input_tokens"]), if w > 0 { w } else { claude_window }))
        } else {
            None
        }
    })?;
    if window == 0 || used == 0 {
        return None;
    }
    let pct = used * 100 / window;
    let level = if pct >= full.max(heavy) { "full" } else if pct >= heavy { "heavy" } else { "" };
    Some(Context { pct, used, window, level: level.into() })
}
