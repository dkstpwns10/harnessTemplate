//! harness pack add|remove|list — 켜진 팩(harness.toml `packs`)을 바꾸고 generate 로 생성물을 다시 만든다.
//! 사용자가 승인한 행동으로 본다: harness.toml 의 지문(manifest.lock)도 이 명령 안에서 다시 적는다. 앱이 이 명령을 부른다.

use crate::util::*;
use serde_json::json;
use std::collections::BTreeSet;
use std::fs;

const DEF: &str = ".harness/harness.toml";

fn describe(name: &str) -> &'static str {
    match name {
        "core" => "분야 중립: 작업 등급, 결정 구분, 완료 판정, 기억, 안전 (항상 켜짐)",
        "dev" => "소프트웨어 개발: 검증·코드 규칙·리뷰·git 규칙, 보조 AI(reviewer·architect 등)",
        _ => "",
    }
}

/// 이 폴더에 있는 팩 이름: rules/<팩>/ 폴더, harness.toml 표의 pack, agents 의 pack.
fn available(def: &toml::Table) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    set.insert("core".into());
    if let Ok(rd) = fs::read_dir(".harness/rules") {
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            set.insert(e.file_name().to_string_lossy().into_owned());
        }
    }
    for k in ["skills", "permissions", "files"] {
        for row in def.get(k).and_then(|v| v.as_array()).into_iter().flatten() {
            if let Some(p) = row.get("pack").and_then(|v| v.as_str()) {
                set.insert(p.to_string());
            }
        }
    }
    if let Ok(rd) = fs::read_dir(".harness/agents") {
        for e in rd.flatten() {
            if let Some(text) = read_lossy(e.path()) {
                if let Some(p) = crate::gen::frontmatter(&text).0.get("pack") {
                    set.insert(p.clone());
                }
            }
        }
    }
    set.remove("project");
    set
}

fn write_packs(on: &[String]) -> Result<(), String> {
    let text = read_lossy(DEF).ok_or_else(|| format!("{DEF} 를 읽을 수 없습니다"))?;
    let v = format!("packs = [{}]", on.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(", "));
    let mut found = false;
    let out: Vec<String> = text
        .replace("\r\n", "\n")
        .lines()
        .map(|l| {
            if !found && l.trim_start().starts_with("packs") && l.contains('=') && l.split('=').next().map(str::trim) == Some("packs") {
                found = true;
                v.clone()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        return Err(format!("{DEF} 에 `packs = [...]` 줄이 없습니다"));
    }
    fs::write(DEF, out.join("\n") + "\n").map_err(|e| format!("{DEF} 를 쓸 수 없습니다: {e}"))
}

pub fn run(args: &[String]) -> i32 {
    let json_out = args.iter().any(|a| a == "--json");
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let sub = pos.first().map(|s| s.as_str()).unwrap_or("list");
    let def = match crate::gen::load() {
        Some(Ok(d)) => d,
        Some(Err(e)) => {
            eprintln!("HARNESS PACK: {e}");
            return 2;
        }
        None => {
            eprintln!("HARNESS PACK: {DEF} 가 없습니다");
            return 2;
        }
    };
    let table = read_lossy(DEF).and_then(|t| t.parse::<toml::Table>().ok()).unwrap_or_default();
    let avail = available(&table);
    let on = def.packs.clone();
    match sub {
        "list" => {
            if json_out {
                let v: Vec<_> = avail.iter().map(|n| json!({"name": n, "enabled": on.contains(n), "description": describe(n)})).collect();
                println!("{}", json!({"packs": v, "enabled": on}));
            } else {
                for n in &avail {
                    println!("{:<6} {:<3} {}", n, if on.contains(n) { "on" } else { "off" }, describe(n));
                }
            }
            0
        }
        "add" | "remove" => {
            let Some(name) = pos.get(1).map(|s| s.to_string()) else {
                eprintln!("usage: harness pack {sub} <이름>");
                return 2;
            };
            if !avail.contains(&name) {
                eprintln!("HARNESS PACK: 없는 팩입니다: {name} (있는 팩: {})", avail.iter().cloned().collect::<Vec<_>>().join(", "));
                return 2;
            }
            let mut next = on.clone();
            if sub == "add" {
                if on.contains(&name) {
                    println!("HARNESS PACK: {name} 은(는) 이미 켜져 있습니다 (packs = {})", on.join(", "));
                    return 0;
                }
                next.push(name.clone());
            } else {
                if name == "core" {
                    eprintln!("HARNESS PACK: core 팩은 끌 수 없습니다");
                    return 2;
                }
                if !on.contains(&name) {
                    println!("HARNESS PACK: {name} 은(는) 이미 꺼져 있습니다 (packs = {})", on.join(", "));
                    return 0;
                }
                next.retain(|p| *p != name);
            }
            if let Err(e) = write_packs(&next) {
                eprintln!("HARNESS PACK: {e}");
                return 2;
            }
            let rc = crate::gen::run(&[]);
            // 승인된 변경이므로 harness.toml 과 목록의 지문도 다시 적는다
            crate::checks::restamp(&[DEF.to_string(), ".harness/generated.list".to_string()], &[]);
            println!("HARNESS PACK: {name} {} (packs = {})", if sub == "add" { "켰습니다" } else { "껐습니다" }, next.join(", "));
            rc
        }
        _ => {
            eprintln!("usage: harness pack <list [--json]|add <이름>|remove <이름>>");
            2
        }
    }
}
