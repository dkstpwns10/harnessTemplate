//! harness install / upgrade — 바이너리에 든 템플릿을 폴더에 설치하고, 사용자 수정을 지키며 올린다.
//! template.lock: 설치한 템플릿 파일의 지문 (경로 → cksum). 업그레이드 판단의 기준(base)이다.
//!   지금 파일 == base           → 사용자가 안 고침 → 새 버전으로 바꾼다
//!   지금 파일 != base, 새 == base → 템플릿이 안 바뀜 → 그대로 둔다
//!   둘 다 바뀜                    → 지금 파일을 두고 새 버전을 .harness/state/upgrade/ 에 남겨 알린다
//!   lock에 있는데 파일이 없음      → 사용자가 지운 것 → 다시 만들지 않는다

use crate::util::cksum;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/templates.rs"));

const LOCK: &str = ".harness/template.lock";
const GITIGNORE_LINES: &[&str] = &[
    "# harness",
    ".harness/state/*",
    "!.harness/state/.gitkeep",
    ".harness/bin/",
    ".harness/text/",
    ".claude/settings.local.json",
    "CLAUDE.local.md",
    "AGENTS.override.md",
    ".env",
    ".env.*",
    "!.env.example",
];

struct Opts {
    dir: PathBuf,
    packs: Option<Vec<String>>,
    targets: Option<Vec<String>>,
}

fn opts(args: &[String]) -> Opts {
    let mut o = Opts { dir: PathBuf::from("."), packs: None, targets: None };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let list = |v: Option<&String>| v.map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect());
        match a.as_str() {
            "--packs" => o.packs = list(it.next()),
            "--targets" => o.targets = list(it.next()),
            d => o.dir = PathBuf::from(d),
        }
    }
    o
}

fn write(p: &Path, b: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(p, b)?;
    #[cfg(unix)]
    if b.starts_with(b"#!") {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn read_lock(dir: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(dir.join(LOCK))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('\t').map(|(s, p)| (p.to_string(), s.to_string())))
        .collect()
}

fn write_lock(dir: &Path, m: &BTreeMap<String, String>) -> std::io::Result<()> {
    let rows: String = m.iter().map(|(p, s)| format!("{s}\t{p}\n")).collect();
    fs::write(
        dir.join(LOCK),
        format!("# 설치한 템플릿 파일의 지문 (harness {}). harness upgrade 가 사용자 수정 여부를 판단하는 기준. 직접 고치지 않는다.\n{rows}", env!("CARGO_PKG_VERSION")),
    )
}

fn set_list(dir: &Path, key: &str, vals: &[String]) {
    let p = dir.join(".harness/harness.toml");
    let Ok(t) = fs::read_to_string(&p) else { return };
    let v = format!("{key} = [{}]", vals.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(", "));
    let out: Vec<String> = t.lines().map(|l| if l.starts_with(&format!("{key} =")) { v.clone() } else { l.to_string() }).collect();
    let _ = fs::write(&p, out.join("\n") + "\n");
}

fn install_binary(dir: &Path) {
    let Ok(me) = std::env::current_exe() else { return };
    let name = if cfg!(windows) { "harness.exe" } else { "harness" };
    let dest = dir.join(".harness/bin").join(name);
    if fs::canonicalize(&me).ok() == fs::canonicalize(&dest).ok() {
        return;
    }
    if let Ok(b) = fs::read(&me) {
        let _ = fs::create_dir_all(dest.parent().unwrap());
        let tmp = dest.with_extension("new");
        if fs::write(&tmp, b).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
            }
            let _ = fs::rename(&tmp, &dest);
        }
    }
}

fn gitignore(dir: &Path) {
    let p = dir.join(".gitignore");
    let cur = fs::read_to_string(&p).unwrap_or_default();
    let missing: Vec<&str> = GITIGNORE_LINES.iter().copied().filter(|l| !cur.lines().any(|c| c.trim() == *l)).collect();
    if missing.iter().any(|l| !l.starts_with('#')) {
        let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
        let _ = fs::write(&p, format!("{cur}{sep}{}\n", missing.join("\n")));
    }
}

/// 생성물이 될 경로에 이미 사용자 파일(CLAUDE.md 등)이 있으면 .harness/project/imported/ 로 옮겨 둔다.
fn import_existing(dir: &Path) -> Vec<String> {
    let mut moved = Vec::new();
    for f in ["AGENTS.md", "CLAUDE.md", ".claude/settings.json", ".codex/config.toml", ".codex/hooks.json", ".gemini/settings.json"] {
        let p = dir.join(f);
        if p.is_file() {
            let dest = dir.join(".harness/project/imported").join(f);
            if write(&dest, &fs::read(&p).unwrap_or_default()).is_ok() {
                moved.push(f.to_string());
            }
        }
    }
    moved
}

fn generate_in(dir: &Path) -> i32 {
    let back = std::env::current_dir().ok();
    if std::env::set_current_dir(dir).is_err() {
        return 2;
    }
    let rc = crate::gen::run(&[]);
    crate::checks::manifest(&["--update".into()]);
    if let Some(b) = back {
        let _ = std::env::set_current_dir(b);
    }
    rc
}

pub fn install(args: &[String]) -> i32 {
    let o = opts(args);
    let dir = &o.dir;
    if dir.join(LOCK).is_file() {
        eprintln!("HARNESS INSTALL: 이미 설치돼 있습니다 ({}). 새 버전으로 올리려면 harness upgrade", dir.join(LOCK).display());
        return 1;
    }
    if dir.join(".harness").is_dir() {
        eprintln!("HARNESS INSTALL: {} 에 template.lock 없는 .harness/ 가 있습니다 (0.2.0 이하). 먼저 harness upgrade --adopt 로 기준을 잡으세요", dir.display());
        return 1;
    }
    let _ = fs::create_dir_all(dir);
    let imported = import_existing(dir);
    let mut lock = BTreeMap::new();
    // 개발 팩 없이 설치하면 개발용 자리(PRD 폴더)는 만들지 않는다
    let dev = o.packs.as_ref().map_or(true, |p| p.iter().any(|x| x == "dev"));
    for (rel, seed, b) in FILES {
        let p = dir.join(rel);
        if *seed && (p.exists() || (!dev && rel.starts_with("docs/prd/"))) {
            continue;
        }
        if let Err(e) = write(&p, b) {
            eprintln!("HARNESS INSTALL: {rel} 을(를) 쓸 수 없습니다: {e}");
            return 2;
        }
        if !*seed {
            lock.insert(rel.to_string(), cksum(b).to_string());
        }
    }
    if let Some(p) = &o.packs {
        set_list(dir, "packs", p);
    }
    if let Some(t) = &o.targets {
        set_list(dir, "targets", t);
    }
    // packs/targets 를 바꿨으면 harness.toml 의 base는 템플릿 원본 그대로 둔다 (사용자 선택 = 사용자 수정)
    let _ = write_lock(dir, &lock);
    let _ = fs::create_dir_all(dir.join(".harness/state"));
    gitignore(dir);
    install_binary(dir);
    let rc = generate_in(dir);
    println!("HARNESS INSTALL: harness {} 를 {} 에 설치했습니다.", env!("CARGO_PKG_VERSION"), dir.display());
    if !imported.is_empty() {
        println!("HARNESS INSTALL: 기존 파일을 .harness/project/imported/ 에 보관하고 생성물로 바꿨습니다: {} — 필요한 규칙은 .harness/project/rules/ 로 옮기세요", imported.join(", "));
    }
    println!("다음: Codex를 쓰면 이 폴더를 trusted로 표시하고 /hooks 에서 hook을 검토·신뢰하세요. Gemini CLI는 신뢰하지 않은 폴더의 .gemini/ 를 읽지 않으므로 harness trust --gemini 로 등록하거나 Gemini의 신뢰 대화상자에서 승인하세요. 개발 프로젝트면 harness-init skill로 검증 명령을 채웁니다.");
    rc
}

/// harness upgrade --resolve <경로>: 충돌을 사람이 합친 뒤 부른다 — 기준을 새 템플릿으로 바꾸고 충돌 사본을 지운다.
fn resolve(dir: &Path, rel: &str) -> i32 {
    let Some((_, _, b)) = FILES.iter().find(|(r, seed, _)| *r == rel && !*seed) else {
        eprintln!("HARNESS UPGRADE: 템플릿 파일이 아닙니다: {rel}");
        return 1;
    };
    let mut lock = read_lock(dir);
    lock.insert(rel.to_string(), cksum(b).to_string());
    let _ = write_lock(dir, &lock);
    let _ = fs::remove_file(dir.join(".harness/state/upgrade").join(rel));
    // 합친 내용(예: harness.toml)을 생성물에 반영하고, 바뀐 하네스 파일을 승인된 상태로 기록한다
    let rc = generate_in(dir);
    println!("HARNESS UPGRADE: {rel} 충돌을 해결한 것으로 기록했습니다 (지금 파일은 사용자 수정으로 유지됩니다)");
    rc
}

pub fn upgrade(args: &[String]) -> i32 {
    if let Some(i) = args.iter().position(|a| a == "--resolve") {
        let Some(rel) = args.get(i + 1) else {
            eprintln!("usage: harness upgrade [<폴더>] --resolve <경로>");
            return 2;
        };
        let dir = args.iter().take(i).find(|a| !a.starts_with("--")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        return resolve(&dir, rel);
    }
    let o = opts(args);
    let adopt = args.iter().any(|a| a == "--adopt");
    let dir = &o.dir;
    let mut lock = read_lock(dir);
    if lock.is_empty() && !adopt {
        eprintln!("HARNESS UPGRADE: {} 가 없습니다. 처음 설치면 harness install, 0.2.0 이하에서 올리면 harness upgrade --adopt", LOCK);
        return 1;
    }
    let (mut updated, mut added, mut kept, mut conflicts, mut gone) = (0, 0, 0, Vec::new(), 0);
    for (rel, seed, b) in FILES {
        let p = dir.join(rel);
        let new_sum = cksum(b).to_string();
        if *seed {
            if !p.exists() {
                let _ = write(&p, b);
                added += 1;
            }
            continue;
        }
        let local = fs::read(&p).ok();
        let local_sum = local.as_ref().map(|l| cksum(l).to_string());
        match (lock.get(*rel), local_sum) {
            (None, None) => {
                let _ = write(&p, b);
                added += 1;
            }
            // 기준이 없는 파일(--adopt): 같으면 기준으로 삼고, 다르면 사용자 수정으로 본다
            (None, Some(ls)) => {
                if ls != new_sum {
                    let _ = write(&dir.join(".harness/state/upgrade").join(rel), b);
                    conflicts.push(rel.to_string());
                }
            }
            (Some(_), None) => {
                gone += 1; // 사용자가 지운 파일은 다시 만들지 않는다
                continue;
            }
            (Some(base), Some(ls)) => {
                if ls == new_sum {
                } else if &ls == base {
                    let _ = write(&p, b);
                    updated += 1;
                } else if &new_sum == base {
                    kept += 1;
                    continue; // 사용자 수정 유지, 기준도 그대로
                } else {
                    let _ = write(&dir.join(".harness/state/upgrade").join(rel), b);
                    conflicts.push(rel.to_string());
                    continue; // 기준은 옛것으로 둬서 다음에도 충돌로 보이게 한다
                }
            }
        }
        lock.insert(rel.to_string(), new_sum);
    }
    // 새 템플릿에서 빠진 파일: 사용자가 안 고쳤으면 지운다
    let current: Vec<&str> = FILES.iter().map(|(r, _, _)| *r).collect();
    let mut removed = 0;
    for (rel, base) in lock.clone() {
        if current.contains(&rel.as_str()) {
            continue;
        }
        let p = dir.join(&rel);
        if fs::read(&p).map(|b| cksum(&b).to_string() == base).unwrap_or(true) {
            let _ = fs::remove_file(&p);
            removed += 1;
        }
        lock.remove(&rel);
    }
    let _ = write_lock(dir, &lock);
    gitignore(dir);
    install_binary(dir);
    let rc = generate_in(dir);
    println!(
        "HARNESS UPGRADE: harness {} — 바뀜 {updated}, 추가 {added}, 사용자 수정 유지 {kept}, 사용자가 지운 파일 {gone}, 템플릿에서 빠져 지움 {removed}, 충돌 {}",
        env!("CARGO_PKG_VERSION"),
        conflicts.len()
    );
    for c in &conflicts {
        println!("HARNESS UPGRADE: 충돌 — {c}: 지금 파일을 그대로 두고 새 버전을 .harness/state/upgrade/{c} 에 남겼습니다. 비교해서 합친 뒤 harness upgrade --resolve {c}");
    }
    rc
}
