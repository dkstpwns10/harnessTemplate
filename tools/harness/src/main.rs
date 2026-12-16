//! harness — harnessTemplate의 검사·hook·생성 도구.
//! 셸 스크립트(.harness/verify 등)는 이 바이너리를 부르는 얇은 껍데기다.
//! 출력 문구와 종료 코드는 0.2.0 셸 버전과 같게 유지한다 (selftest가 그대로 확인한다).

mod check;
mod checks;
mod flow;
mod gen;
mod guard;
mod install;
mod pack;
mod safety;
mod ocr;
mod session;
mod sync;
mod text;
mod trust;
mod util;
mod verify;

use std::process::exit;

const USAGE: &str = "usage: harness <command> [args]
  verify [quick|full|status] [scope]   검증 실행 / 증거 확인
  integrity                            검증 무결성·비밀·범위 경고
  memory [-q|--stamp]                  기억 신선도 검사
  manifest [-q|--update]               하네스 파일 지문
  generate [--check]                   원본(.harness/harness.toml 등) → CLI별 파일 전체
  sync [--check|--remove <name>]       skill 원본 → CLI별 위치 (generate의 skill 부분)
  restore [--list|<번호>|<파일>]          AI가 고치기 전 원본으로 되돌리기
  install [<폴더>] [--packs core,dev] [--targets claude,codex,gemini]   바이너리에 든 템플릿 설치
  upgrade [<폴더>] [--adopt]           사용자 수정을 지키며 새 버전으로 (충돌은 .harness/state/upgrade/)
  upgrade [<폴더>] --resolve <경로>    충돌을 합친 뒤 기준을 새 버전으로
  trust [<폴더>] [--claude] [--codex] [--gemini]   사용자가 승인한 폴더를 CLI의 신뢰 목록에 등록
  checkpoint [-q]                      작업 폴더에서 바뀐 파일만 보관 (CLI·도구와 무관)
  turn-diff --since <초> [--json]      그 시점 이후 바뀐 파일
  undo-turn --since <초>               그 시점 이후 바뀐 파일을 모두 그때 상태로
  pack <list [--json]|add <이름>|remove <이름>>   켜진 팩(core, dev …)을 바꾸고 generate
  flow <list|check> [--json]           반복 업무 흐름 목록 / 점검
  text <sync|peek|todo|fill|keep|unkeep> [--json]  문서·스캔·사진을 텍스트로 (.harness/text/, OCR·고친 버전 포함) / 앞부분 / 흐린 쪽 / AI가 옮긴 글 / 처음 파일 보관·지우기
  check [--since <초>] [--json] [--no-links] [파일...]  결과물 점검: 합계·날짜·분량·꼭 들어갈 말·쓰면 안 되는 말·링크 (코드로)
  hook <guard-bash|guard-paths|guard-read|check-stop|session-start|prompt-submit>
  version";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let rest: Vec<String> = args.iter().skip(1).cloned().collect();
    let gemini = rest.iter().any(|a| a == "--gemini");
    let code = match cmd {
        "verify" => in_root(|| verify::run(&rest)),
        "integrity" => in_root(checks::integrity),
        "memory" => in_root(|| checks::memory(&rest)),
        "manifest" => in_root(|| checks::manifest(&rest)),
        "sync" => in_root(|| sync::run(&rest)),
        "generate" => in_root(|| gen::run(&rest)),
        "restore" => in_root(|| safety::restore(&rest)),
        "checkpoint" => in_root(|| safety::checkpoint(std::path::Path::new("."), rest.iter().any(|a| a == "-q"))),
        "turn-diff" => in_root(|| safety::turn_diff_cmd(&rest)),
        "undo-turn" => in_root(|| safety::undo_turn(&rest)),
        "install" => install::install(&rest),
        "upgrade" => install::upgrade(&rest),
        "trust" => trust::run(&rest),
        "pack" => in_root(|| pack::run(&rest)),
        "flow" => in_root(|| flow::run(&rest)),
        "text" => in_root(|| text::run(&rest)),
        "check" => in_root(|| check::run(&rest)),
        "hook" => match rest.first().map(String::as_str).unwrap_or("") {
            "guard-bash" => guard::bash(),
            "guard-paths" => guard::paths(),
            "guard-read" => text::guard_read(),
            "check-stop" => check::stop_hook(),
            "session-start" if gemini => gemini_context("SessionStart", "session-start"),
            "prompt-submit" if gemini => gemini_context("BeforeAgent", "prompt-submit"),
            "session-start" => session::start(),
            "prompt-submit" => session::prompt_submit(),
            _ => usage(),
        },
        "version" | "--version" => {
            println!("harness {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => usage(),
    };
    exit(code);
}

fn usage() -> i32 {
    eprintln!("{USAGE}");
    2
}

/// Gemini CLI hook: 종료 코드 0일 때 stdout 글자는 사용자에게 보일 뿐 모델에게 가지 않는다.
/// 모델 context에 넣으려면 JSON hookSpecificOutput.additionalContext 로 내야 한다.
/// 같은 바이너리를 --gemini 없이 자식으로 돌려 stdout을 모은 뒤 JSON으로 감싼다 (입력 stdin은 그대로 넘긴다).
fn gemini_context(event: &str, sub: &str) -> i32 {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    let mut input = Vec::new();
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let _ = std::io::stdin().read_to_end(&mut input);
    }
    let Ok(me) = std::env::current_exe() else { return 0 };
    let Ok(mut child) = Command::new(me).args(["hook", sub]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return 0 };
    if let Some(mut si) = child.stdin.take() {
        let _ = si.write_all(&input);
    }
    let Ok(out) = child.wait_with_output() else { return 0 };
    let text = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
    if !text.is_empty() {
        let v = serde_json::json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}});
        println!("{v}");
    }
    0
}

/// 프로젝트 루트로 이동한 뒤 실행한다.
fn in_root(f: impl FnOnce() -> i32) -> i32 {
    let root = util::project_root();
    if std::env::set_current_dir(&root).is_err() {
        eprintln!("harness: cannot enter project root {}", root.display());
        return 2;
    }
    f()
}
