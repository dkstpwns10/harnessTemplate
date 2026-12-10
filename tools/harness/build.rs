// 템플릿 파일을 바이너리에 넣는다 (harness install / upgrade 가 이것을 쓴다).
// 분류: seed = 프로젝트 소유 (없을 때만 만든다, 업그레이드하지 않는다)
//       template = 템플릿 소유 (template.lock 으로 지문을 남기고 업그레이드한다)
use std::fs;
use std::path::{Path, PathBuf};

fn walk(base: &Path, d: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(base, &p, out);
        } else {
            out.push(p.strip_prefix(base).unwrap().to_path_buf());
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let mut files = Vec::new();
    for d in [".harness", "docs"] {
        walk(&root, &root.join(d), &mut files);
        println!("cargo:rerun-if-changed={}", root.join(d).display());
    }
    files.sort();
    let mut src = String::from("pub static FILES: &[(&str, bool, &[u8])] = &[\n");
    for rel in files {
        let r = rel.to_string_lossy().replace('\\', "/");
        let skip = r.starts_with(".harness/state/")
            || r.starts_with(".harness/bin/")
            || r == ".harness/manifest.lock"
            || r == ".harness/generated.list"
            || r.ends_with(".DS_Store");
        if skip {
            continue;
        }
        let seed = r.starts_with(".harness/project/") || r.starts_with("docs/");
        src += &format!("    ({r:?}, {seed}, include_bytes!({:?})),\n", root.join(&rel).to_string_lossy());
    }
    src += "];\n";
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("templates.rs");
    fs::write(out, src).unwrap();
}
