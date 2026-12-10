//! Skill 동기화: 원본(.harness/skills, .harness/project/skills) → .claude/skills, .agents/skills.
//! USER_INVOKED 마커가 있으면 CLI별 "사용자만 호출" 설정을 넣는다 (원본 frontmatter는 표준 필드만).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const TARGETS: [&str; 2] = [".claude/skills", ".agents/skills"];
const SOURCES: [&str; 2] = [".harness/skills", ".harness/project/skills"];

pub type Tree = BTreeMap<String, Vec<u8>>;

pub fn read_tree(dir: &Path) -> Tree {
    fn go(base: &Path, d: &Path, t: &mut Tree) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                go(base, &p, t);
            } else if let (Ok(rel), Ok(b)) = (p.strip_prefix(base), fs::read(&p)) {
                t.insert(rel.to_string_lossy().replace('\\', "/"), b);
            }
        }
    }
    let mut t = Tree::new();
    go(dir, dir, &mut t);
    t
}

pub fn write_tree(dir: &Path, t: &Tree) -> std::io::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    for (rel, b) in t {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(p, b)?;
    }
    Ok(())
}

/// (이름, 원본 폴더). 같은 이름이면 나중 것(프로젝트)이 이긴다.
pub fn sources() -> Vec<(String, PathBuf)> {
    let mut m: BTreeMap<String, PathBuf> = BTreeMap::new();
    for s in SOURCES {
        let Ok(rd) = fs::read_dir(s) else { continue };
        let mut ds: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.join("SKILL.md").is_file()).collect();
        ds.sort();
        for d in ds {
            m.insert(d.file_name().unwrap().to_string_lossy().into_owned(), d);
        }
    }
    m.into_iter().collect()
}

/// 켜진 팩 (harness.toml 이 없으면 None = 전부 켜진 것으로 본다).
fn enabled_packs() -> Option<Vec<String>> {
    match crate::gen::load() {
        Some(Ok(d)) => Some(d.packs),
        _ => None,
    }
}

pub fn build(src: &Path, target: &str) -> Tree {
    let mut t = read_tree(src);
    // 팩 보충: SKILL.<팩>.md 는 그 팩이 켜져 있을 때만 SKILL.md 뒤에 붙인다 (파일 자체는 복사하지 않는다)
    let packs = enabled_packs();
    let addenda: Vec<String> = t.keys().filter(|k| k.starts_with("SKILL.") && k.ends_with(".md") && k.as_str() != "SKILL.md").cloned().collect();
    for k in addenda {
        let add = t.remove(&k).unwrap_or_default();
        let pack = &k["SKILL.".len()..k.len() - ".md".len()];
        if packs.as_ref().map(|ps| ps.iter().any(|p| p == pack)).unwrap_or(true) {
            if let Some(main) = t.get_mut("SKILL.md") {
                if !main.ends_with(b"\n") {
                    main.push(b'\n');
                }
                main.push(b'\n');
                main.extend_from_slice(&add);
            }
        }
    }
    let user_only = t.remove("USER_INVOKED").is_some();
    if !user_only {
        return t;
    }
    if target == ".claude/skills" {
        if let Some(b) = t.get_mut("SKILL.md") {
            let text = String::from_utf8_lossy(b).into_owned();
            let mut out = String::new();
            let (mut fm, mut done) = (false, false);
            for (i, l) in text.lines().enumerate() {
                if i == 0 && l == "---" {
                    fm = true;
                    out.push_str(l);
                    out.push('\n');
                    continue;
                }
                if fm && l == "---" {
                    fm = false;
                }
                out.push_str(l);
                out.push('\n');
                if fm && !done && l.starts_with("description:") {
                    out.push_str("disable-model-invocation: true\n");
                    done = true;
                }
            }
            *b = out.into_bytes();
        }
    } else {
        let y = t.entry("agents/openai.yaml".into()).or_default();
        if !String::from_utf8_lossy(y).contains("allow_implicit_invocation") {
            y.extend_from_slice(b"policy:\n  allow_implicit_invocation: false\n");
        }
    }
    t
}

pub fn run(args: &[String]) -> i32 {
    let arg = args.first().map(String::as_str).unwrap_or("");
    if arg == "--remove" {
        let name = args.get(1).map(String::as_str).unwrap_or("");
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
            eprintln!("usage: .harness/sync --remove <skill-name>");
            return 2;
        }
        let mut found = false;
        for d in [".harness/skills", ".harness/project/skills", ".claude/skills", ".agents/skills"] {
            let p = Path::new(d).join(name);
            if p.is_dir() && fs::remove_dir_all(&p).is_ok() {
                found = true;
            }
        }
        if found {
            println!("HARNESS SYNC: removed skill '{name}'");
            return 0;
        }
        eprintln!("HARNESS SYNC: no such skill '{name}'");
        return 1;
    }
    let check = arg == "--check";
    let mut drift = false;
    for (name, src) in sources().into_iter().filter(|(n, _)| crate::gen::skill_enabled(n)) {
        for t in TARGETS {
            let built = build(&src, t);
            let dest = Path::new(t).join(&name);
            if check {
                if read_tree(&dest) != built {
                    println!("HARNESS SYNC: out of date: {t}/{name} (run .harness/sync)");
                    drift = true;
                }
            } else if let Err(e) = write_tree(&dest, &built) {
                eprintln!("HARNESS SYNC: cannot write {}: {e}", dest.display());
                return 2;
            }
        }
    }
    if check {
        return i32::from(drift);
    }
    println!("HARNESS SYNC: done → {}", TARGETS.join(" "));
    0
}
