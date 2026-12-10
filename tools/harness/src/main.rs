//! harness — harnessTemplate의 검사·hook·생성 도구.
//! 셸 스크립트(.harness/verify 등)는 이 바이너리를 부르는 얇은 껍데기다.
//! 출력 문구와 종료 코드는 0.2.0 셸 버전과 같게 유지한다 (selftest가 그대로 확인한다).

mod checks;
mod gen;
mod guard;
mod install;
mod safety;
mod session;
mod sync;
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
  install [<폴더>] [--packs core,dev] [--targets claude,codex]   바이너리에 든 템플릿 설치
  upgrade [<폴더>] [--adopt]           사용자 수정을 지키며 새 버전으로 (충돌은 .harness/state/upgrade/)
  upgrade [<폴더>] --resolve <경로>    충돌을 합친 뒤 기준을 새 버전으로
  trust [<폴더>] [--claude] [--codex]   사용자가 승인한 폴더를 CLI의 신뢰 목록에 등록
  checkpoint [-q]                      작업 폴더에서 바뀐 파일만 보관 (CLI·도구와 무관)
  turn-diff --since <초> [--json]      그 시점 이후 바뀐 파일
  undo-turn --since <초>               그 시점 이후 바뀐 파일을 모두 그때 상태로
  hook <guard-bash|guard-paths|session-start|prompt-submit>
  version";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let rest: Vec<String> = args.iter().skip(1).cloned().collect();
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
        "hook" => match rest.first().map(String::as_str).unwrap_or("") {
            "guard-bash" => guard::bash(),
            "guard-paths" => guard::paths(),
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

/// 프로젝트 루트로 이동한 뒤 실행한다.
fn in_root(f: impl FnOnce() -> i32) -> i32 {
    let root = util::project_root();
    if std::env::set_current_dir(&root).is_err() {
        eprintln!("harness: cannot enter project root {}", root.display());
        return 2;
    }
    f()
}
