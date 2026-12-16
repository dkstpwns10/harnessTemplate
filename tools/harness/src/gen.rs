//! harness generate: 원본(.harness/harness.toml, rules/, agents/, skills/) → CLI별 파일.
//! 규칙의 로딩 방식: always(진입 문서) · paths(Claude .claude/rules, Codex는 진입 문서의 목록) ·
//! when(session-start hook이 조건일 때 주입) · on-demand(진입 문서에 링크만).

use crate::sync;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const DEF: &str = ".harness/harness.toml";
const LIST: &str = ".harness/generated.list";
const GEN_MD: &str = "<!-- 생성됨: harness generate (원본 .harness/harness.toml, .harness/rules/). 직접 고치지 않는다. -->";

pub struct Def {
    pub packs: Vec<String>,
    pub targets: Vec<String>,
    pub budget: usize,
    t: toml::Table,
}

impl Def {
    fn arr(&self, k: &str) -> Vec<toml::Table> {
        self.t.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_table().cloned()).collect()).unwrap_or_default()
    }
    fn on(&self, pack: &str) -> bool {
        pack == "project" || self.packs.iter().any(|p| p == pack)
    }
    fn target(&self, t: &str) -> bool {
        self.targets.iter().any(|x| x == t)
    }
}

fn s(t: &toml::Table, k: &str) -> String {
    t.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
}
fn sl(t: &toml::Table, k: &str) -> Vec<String> {
    t.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

pub fn load() -> Option<Result<Def, String>> {
    let text = read_lossy(DEF)?;
    Some(text.parse::<toml::Table>().map_err(|e| format!("{DEF}: {e}")).map(|t| Def {
        packs: sl(&t, "packs"),
        targets: sl(&t, "targets"),
        budget: t.get("budget").and_then(|b| b.get("always_lines")).and_then(|v| v.as_integer()).unwrap_or(0) as usize,
        t,
    }))
}

/// skill 이름이 켜진 팩에 속하는가. 표에 없는 skill(프로젝트 skill 등)은 켜진 것으로 본다.
pub fn skill_enabled(name: &str) -> bool {
    let Some(Ok(def)) = load() else { return true };
    let mut listed = false;
    for row in def.arr("skills") {
        if sl(&row, "names").iter().any(|n| n == name) {
            listed = true;
            if def.on(&s(&row, "pack")) {
                return true;
            }
        }
    }
    !listed
}

// ---------------------------------------------------------------- rules

pub struct Rule {
    pub src: String,
    pub file: String,
    pub fm: BTreeMap<String, String>,
    pub body: String,
}

impl Rule {
    pub fn get(&self, k: &str) -> &str {
        self.fm.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn list(&self, k: &str) -> Vec<String> {
        parse_list(self.get(k))
    }
    fn for_target(&self, t: &str) -> bool {
        let ts = self.list("targets");
        ts.is_empty() || ts.iter().any(|x| x == t)
    }
}

pub fn parse_list(v: &str) -> Vec<String> {
    let v = v.trim().trim_start_matches('[').trim_end_matches(']');
    v.split(',').map(|x| x.trim().trim_matches('"').trim_matches('\'').to_string()).filter(|x| !x.is_empty()).collect()
}

pub fn frontmatter(text: &str) -> (BTreeMap<String, String>, String) {
    let mut fm = BTreeMap::new();
    // Windows에서 만든 규칙(CRLF)도 같은 규칙으로 읽는다 — 생성물은 LF로 통일
    let norm = text.replace("\r\n", "\n");
    let text = norm.as_str();
    let Some(rest) = text.strip_prefix("---\n") else { return (fm, text.to_string()) };
    let Some(end) = rest.find("\n---\n") else { return (fm, text.to_string()) };
    for l in rest[..end].lines() {
        if let Some((k, v)) = l.split_once(':') {
            if !k.starts_with('#') {
                fm.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    (fm, rest[end + 5..].to_string())
}

pub fn rules(def: &Def) -> Vec<Rule> {
    let mut dirs: Vec<String> = def.packs.iter().map(|p| format!(".harness/rules/{p}")).collect();
    dirs.push(".harness/project/rules".into());
    let mut v = Vec::new();
    for d in dirs {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("md") {
                continue;
            }
            let Some(text) = read_lossy(&p) else { continue };
            let (fm, body) = frontmatter(&text);
            v.push(Rule {
                src: format!("{d}/{}", p.file_name().unwrap().to_string_lossy()),
                file: p.file_stem().unwrap().to_string_lossy().into_owned(),
                fm,
                body: body.trim_end().to_string(),
            });
        }
    }
    v.sort_by(|a, b| a.file.cmp(&b.file).then(a.src.cmp(&b.src)));
    v
}

/// when 조건: `tier=FULL`(current.md의 Triage 줄) · `source=compact` · `context=heavy|full`(메인 세션 context 사용량, prompt-submit hook).
pub fn when_holds(cond: &str, source: &str) -> bool {
    match cond.split_once('=') {
        Some(("tier", want)) => read_lossy(".harness/state/current.md")
            .map(|c| c.lines().any(|l| l.starts_with("- Triage") && l.contains(want)))
            .unwrap_or(false),
        Some(("source", want)) => source == want,
        Some(("context", want)) => crate::session::CONTEXT.get().map(|c| c.level == want).unwrap_or(false),
        _ => false,
    }
}

// ---------------------------------------------------------------- entry docs

fn indent_list_body(body: &str) -> String {
    body.to_string()
}

pub fn agents_md(def: &Def, rs: &[Rule]) -> String {
    let always: Vec<&Rule> = rs.iter().filter(|r| r.get("load") == "always" && r.for_target("codex") && r.list("targets").is_empty()).collect();
    let by = |kind: &str, place: &str| -> Vec<&Rule> {
        always.iter().copied().filter(|r| r.get("kind") == kind && (place.is_empty() || r.get("place") == place)).collect()
    };
    let mut o = format!("{GEN_MD}\n");
    for r in by("section", "top") {
        o += &format!("{}\n\n", r.body);
    }
    let (mine, rule_list): (Vec<&Rule>, Vec<&Rule>) = by("rule", "").into_iter().partition(|r| r.src.starts_with(".harness/project/"));
    // 사용자가 정한 이 일의 규칙을 맨 앞에 따로 묶는다 (기본 규칙 사이에 섞이면 찾기도 지키기도 어렵다)
    if !mine.is_empty() {
        o += "## 이 일의 규칙\n\n";
        for (i, r) in mine.iter().enumerate() {
            o += &format!("{}. {}\n", i + 1, indent_list_body(&r.body));
        }
        o += "\n";
    }
    if !rule_list.is_empty() {
        o += if mine.is_empty() { "## 행동 규칙\n\n" } else { "## 기본 규칙\n\n" };
        for (i, r) in rule_list.iter().enumerate() {
            o += &format!("{}. {}\n", i + 1, indent_list_body(&r.body));
        }
        o += "\n";
    }
    for r in by("section", "after-rules") {
        o += &format!("{}\n\n", r.body);
    }
    let map = by("map", "");
    if !map.is_empty() {
        o += "## 지도: 언제 무엇을 읽는가\n\n| 상황 | 읽을 것 |\n|---|---|\n";
        for r in map {
            o += &format!("{}\n", r.body);
        }
        o += "\n";
    }
    let rows: Vec<toml::Table> = def.arr("skills").into_iter().filter(|r| def.on(&s(r, "pack"))).collect();
    if !rows.is_empty() {
        o += "## Skill (해당 작업일 때만 읽는다)\n\nSkill은 [Agent Skills](https://agentskills.io) 형식이다. CLI가 설명을 보고 필요할 때 자동으로 불러오며, 이름으로 직접 호출할 수도 있다 (Claude Code `/name`, Codex `$name`). 자동으로 불러와지지 않으면 `.harness/skills/<name>/SKILL.md`를 직접 읽는다.\n\n| 종류 | Skill | 쓰는 때 |\n|---|---|---|\n";
        for r in rows {
            let names: Vec<String> = sl(&r, "names").iter().map(|n| format!("`{n}`")).collect();
            o += &format!("| {} | {} | {} |\n", s(&r, "kind"), names.join(" "), s(&r, "when"));
        }
        o += "\n원본은 `.harness/skills/`(템플릿)와 `.harness/project/skills/`(프로젝트 전용)이다. `.claude/skills/`와 `.agents/skills/`는 `harness generate`가 만든 복사본이므로 직접 고치지 않는다.\n\n";
    }
    let ags = agents(def);
    if !ags.is_empty() {
        let writes = |a: &&Rule| a.list("tools").iter().any(|t| t == "edit");
        let workers: Vec<String> = ags.iter().filter(writes).map(|a| format!("`{}`", a.get("name"))).collect();
        let readers: Vec<String> = ags.iter().filter(|a| !writes(a)).map(|a| format!("`{}`", a.get("name"))).collect();
        let mut line = String::new();
        if !workers.is_empty() {
            line += &format!("{} — 작업 지시서를 받아 결과물을 만든다 (쓰기 가능). ", workers.join(" "));
        }
        if !readers.is_empty() {
            line += &format!("{} — 독립 관점이 필요한 Role, 읽기 전용. ", readers.join(" "));
        }
        let gem = if def.target("gemini") { ", `.gemini/agents/`" } else { "" };
        o += &format!(
            "## Subagent\n\n{line}책임은 [roles](.harness/roles.md), 정의 원본은 `.harness/agents/`. CLI별 파일(`.claude/agents/`, `.codex/agents/`{gem})은 생성물이다."
        );
        for r in by("section", "agents") {
            o += &format!(" {}", r.body);
        }
        o += "\n\n";
    }
    for r in always.iter().filter(|r| r.get("kind") == "section" && r.get("place").is_empty()) {
        // 앞 절의 목록을 잇는 조각(다른 팩이 같은 절에 항목을 더함)은 빈 줄 없이 붙인다
        if r.body.starts_with("- ") && o.ends_with("\n\n") {
            o.pop();
        }
        o += &format!("{}\n\n", r.body);
    }
    let paths: Vec<&Rule> = rs.iter().filter(|r| r.get("load") == "paths").collect();
    if !paths.is_empty() {
        o += "## 경로별 규칙 (해당 파일을 다룰 때 읽는다)\n\n";
        for r in paths {
            o += &format!("- {} → [{}]({})\n", r.list("paths").iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(" "), r.file, r.src);
        }
        o += "\n";
    }
    let od: Vec<&Rule> = rs.iter().filter(|r| r.get("load") == "on-demand").collect();
    if !od.is_empty() {
        o += "## 필요할 때 읽는 규칙\n\n";
        for r in od {
            let t = if r.get("title").is_empty() { r.file.clone() } else { r.get("title").to_string() };
            o += &format!("- [{t}]({}) — {}\n", r.src, r.get("when_to_read"));
        }
        o += "\n";
    }
    o.trim_end().to_string() + "\n"
}

pub fn claude_md(rs: &[Rule]) -> String {
    let mut o = format!("{GEN_MD}\n@AGENTS.md\n");
    let own: Vec<&Rule> = rs.iter().filter(|r| r.get("load") == "always" && r.list("targets") == ["claude"]).collect();
    if !own.is_empty() {
        o += "\n## Claude Code 전용\n\n";
        for r in own {
            o += &format!("{}\n", r.body);
        }
    }
    o
}

// ---------------------------------------------------------------- agents

fn agents(def: &Def) -> Vec<Rule> {
    let mut v = Vec::new();
    let Ok(rd) = fs::read_dir(".harness/agents") else { return v };
    let mut ps: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md")).collect();
    ps.sort();
    for p in ps {
        let Some(text) = read_lossy(&p) else { continue };
        let (fm, body) = frontmatter(&text);
        // 생성물에 적는 경로는 OS와 상관없이 / (Windows에서 \\가 섞이면 생성물이 달라진다)
        let r = Rule { src: format!(".harness/agents/{}", p.file_name().unwrap().to_string_lossy()), file: p.file_stem().unwrap().to_string_lossy().into_owned(), fm, body };
        if def.on(r.get("pack")) {
            v.push(r);
        }
    }
    // 원본 순서: researcher, architect, prd-reviewer, reviewer, debugger 처럼 order가 있으면 그것을 따른다
    v.sort_by_key(|a| (a.get("order").parse::<i32>().unwrap_or(100), a.file.clone()));
    v
}

fn claude_agent(a: &Rule) -> String {
    let mut tools = Vec::new();
    for c in a.list("tools") {
        match c.as_str() {
            "read" => tools.push("Read"),
            "search" => tools.extend(["Grep", "Glob"]),
            "shell" => tools.push("Bash"),
            "web" => tools.extend(["WebFetch", "WebSearch"]),
            "edit" => tools.extend(["Edit", "Write"]),
            _ => {}
        }
    }
    let (model, effort) = match a.get("tier") {
        "FAST" => ("haiku", ""),
        "STRONG" => ("opus", "high"),
        _ => ("sonnet", ""),
    };
    let mut o = format!(
        "---\n# 생성됨: {} 에서 harness generate. 직접 고치지 않는다.\nname: {}\ndescription: {}\ntools: {}\nmodel: {model}\n",
        a.src,
        a.get("name"),
        a.get("description"),
        tools.join(", ")
    );
    if !effort.is_empty() {
        o += &format!("effort: {effort}\n");
    }
    o + "---\n" + &a.body
}

fn tq(v: &str) -> String {
    toml::Value::String(v.to_string()).to_string()
}

fn codex_agent(a: &Rule) -> String {
    let effort = match a.get("tier") {
        "FAST" => "low",
        "STRONG" => "high",
        _ => "medium",
    };
    let sandbox = if a.list("tools").iter().any(|t| t == "edit") { "workspace-write" } else { "read-only" };
    format!(
        "# 생성됨: {} 에서 harness generate. 직접 고치지 않는다.\nname = {}\ndescription = {}\nmodel_reasoning_effort = \"{effort}\"\nsandbox_mode = \"{sandbox}\"\ndeveloper_instructions = '''\n{}\n'''\n",
        a.src,
        tq(a.get("name")),
        tq(a.get("description")),
        a.body.trim()
    )
}

// ---------------------------------------------------------------- permissions & hooks

/// "git {a|b} x" → 토큰 목록 (대안은 여러 개).
fn tokens(cmd: &str) -> Vec<Vec<String>> {
    cmd.split_whitespace()
        .map(|t| match t.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
            Some(alts) => alts.split('|').map(str::to_string).collect(),
            None => vec![t.to_string()],
        })
        .collect()
}

fn expand(tok: &[Vec<String>]) -> Vec<String> {
    let mut out = vec![String::new()];
    for alts in tok {
        out = out.iter().flat_map(|p| alts.iter().map(move |a| if p.is_empty() { a.clone() } else { format!("{p} {a}") })).collect();
    }
    out
}

fn claude_settings(def: &Def, rs: &[Rule]) -> String {
    let (mut allow, mut ask, mut deny) = (Vec::<String>::new(), Vec::<String>::new(), Vec::<String>::new());
    for p in def.arr("permissions").into_iter().filter(|p| def.on(&s(p, "pack"))) {
        let dec = s(&p, "decision");
        let args = match s(&p, "args").as_str() {
            "" => "any".to_string(),
            a => a.to_string(),
        };
        for c in expand(&tokens(&s(&p, "command"))) {
            let pats: Vec<String> = if dec == "deny" {
                vec![format!("Bash({c}*)")]
            } else {
                match args.as_str() {
                    "none" => vec![format!("Bash({c})")],
                    "optional" => vec![format!("Bash({c})"), format!("Bash({c} *)")],
                    _ => vec![format!("Bash({c} *)")],
                }
            };
            match dec.as_str() {
                "allow" => allow.extend(pats),
                "ask" => ask.extend(pats),
                _ => deny.extend(pats),
            }
        }
        if dec == "deny" {
            deny.extend(sl(&p, "claude_extra"));
        }
    }
    for f in def.arr("files").into_iter().filter(|f| def.on(&s(f, "pack"))) {
        // Claude Code 권한 규칙은 `!` 예외를 지원하지 않는다 — 넣으면 엉뚱한 규칙이 되므로 뺀다
        deny.extend(sl(&f, "deny_read").iter().filter(|x| !x.starts_with('!')).map(|x| format!("Read({x})")));
        deny.extend(sl(&f, "deny_edit").iter().filter(|x| !x.starts_with('!')).map(|x| format!("Edit({x})")));
    }
    let hook = |script: &str| json!([{"type": "command", "command": format!("sh \"$CLAUDE_PROJECT_DIR/.harness/hooks/{script}\""), "timeout": 10}]);
    let mut hooks = serde_json::Map::new();
    hooks.insert(
        "PreToolUse".into(),
        json!([
            {"matcher": "Bash", "hooks": hook("guard-bash.sh")},
            {"matcher": "Edit|Write|MultiEdit|NotebookEdit", "hooks": hook("guard-paths.sh")},
            // 원본 문서 대신 코드로 바꾼 텍스트를 읽게 한다 (처음 바꾸는 PDF는 시간이 걸려 넉넉히)
            {"matcher": "Read", "hooks": [{"type": "command", "command": "sh \"$CLAUDE_PROJECT_DIR/.harness/hooks/guard-read.sh\"", "timeout": 30}]}
        ]),
    );
    hooks.insert("SessionStart".into(), json!([{"hooks": hook("session-start.sh")}]));
    hooks.insert("UserPromptSubmit".into(), json!([{"hooks": hook("prompt-submit.sh")}]));
    // 답을 끝내기 전 결과물 점검 (합계·날짜 등, 코드로). 걸리면 한 번만 돌려보낸다
    hooks.insert("Stop".into(), json!([{"hooks": [{"type": "command", "command": "sh \"$CLAUDE_PROJECT_DIR/.harness/hooks/check-stop.sh\"", "timeout": 30}]}]));
    let _ = rs;
    let v = json!({"permissions": {"allow": allow, "ask": ask, "deny": deny}, "hooks": Value::Object(hooks)});
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

fn codex_hooks() -> String {
    let hook = |script: &str| {
        json!([{"type": "command", "command": format!("sh \"$(git rev-parse --show-toplevel)/.harness/hooks/{script}\""), "timeout": 10}])
    };
    let v = json!({"hooks": {
        "PreToolUse": [
            {"matcher": "Bash", "hooks": hook("guard-bash.sh")},
            {"matcher": "apply_patch|Edit|Write", "hooks": hook("guard-paths.sh")}
        ],
        "SessionStart": [{"hooks": hook("session-start.sh")}],
        "UserPromptSubmit": [{"hooks": hook("prompt-submit.sh")}]
    }});
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

fn jq(v: &str) -> String {
    Value::String(v.to_string()).to_string()
}

fn codex_rules(def: &Def) -> String {
    let mut o = String::from(
        "# 생성됨: .harness/harness.toml [[permissions]] 에서 harness generate. 직접 고치지 않는다.\n# Codex 명령 규칙 (샌드박스 밖 실행에 적용). 가장 제한적인 결정이 이긴다.\n# 확인: codex execpolicy check --pretty --rules .codex/rules/harness.rules -- git reset --hard HEAD\n# 인자 순서가 다른 변형(git push origin main --force 등)은 .harness/hooks/guard-bash.sh 가 잡는다.\n",
    );
    for p in def.arr("permissions").into_iter().filter(|p| def.on(&s(p, "pack"))) {
        let decision = match s(&p, "decision").as_str() {
            "deny" => "forbidden",
            "ask" => "prompt",
            _ => continue, // Codex는 sandbox가 있어 allow 규칙을 만들지 않는다
        };
        if p.get("codex").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        let pat: Vec<String> = tokens(&s(&p, "command"))
            .iter()
            .map(|alts| if alts.len() == 1 { jq(&alts[0]) } else { format!("[{}]", alts.iter().map(|a| jq(a)).collect::<Vec<_>>().join(", ")) })
            .collect();
        o += &format!("\nprefix_rule(\n    pattern = [{}],\n    decision = \"{decision}\",\n", pat.join(", "));
        let reason = s(&p, "reason");
        if !reason.is_empty() {
            o += &format!("    justification = {},\n", jq(&reason));
        }
        for k in ["match", "not_match"] {
            let ex = sl(&p, k);
            if !ex.is_empty() {
                o += &format!("    {k} = [{}],\n", ex.iter().map(|e| jq(e)).collect::<Vec<_>>().join(", "));
            }
        }
        o += ")\n";
    }
    o
}

fn codex_config(def: &Def) -> String {
    let c = def.t.get("codex").and_then(|v| v.as_table()).cloned().unwrap_or_default();
    let get = |k: &str, d: &str| c.get(k).and_then(|v| v.as_str()).unwrap_or(d).to_string();
    format!(
        "# 생성됨: .harness/harness.toml [codex] 에서 harness generate. 직접 고치지 않는다.\n# Codex CLI 프로젝트 설정 (프로젝트를 trusted로 표시해야 로드된다).\n# 모델은 지정하지 않는다 — Tier 매핑은 .harness/project/tiers.md 를 보고 사용자가 고른다.\nsandbox_mode = {}\napproval_policy = {}\n",
        tq(&get("sandbox_mode", "workspace-write")),
        tq(&get("approval_policy", "on-request"))
    )
}

fn claude_path_rule(r: &Rule) -> String {
    let ps: String = r.list("paths").iter().map(|p| format!("  - {}\n", jq(p))).collect();
    format!("---\n# 생성됨: {} 에서 harness generate. 직접 고치지 않는다.\npaths:\n{ps}---\n{}\n", r.src, r.body)
}

// ---------------------------------------------------------------- gemini

/// Gemini CLI 프로젝트 설정 (.gemini/settings.json).
/// context.fileName: AGENTS.md를 진입 문서로 읽는다 (GEMINI.md도 남겨 사용자 파일이 있으면 읽힌다).
/// tools.allowed / tools.exclude: harness.toml [[permissions]]의 allow·deny (ask는 Gemini 기본 동작이 확인이므로 만들지 않는다).
/// hooks: BeforeTool(guard-bash·guard-paths) · SessionStart · BeforeAgent(prompt-submit). 입력은 --gemini 로 받는다.
fn gemini_settings(def: &Def) -> String {
    let (mut allow, mut deny, mut ask) = (Vec::<(String, String)>::new(), Vec::<String>::new(), Vec::<String>::new());
    for p in def.arr("permissions").into_iter().filter(|p| def.on(&s(p, "pack"))) {
        let dec = s(&p, "decision");
        let args = s(&p, "args");
        for c in expand(&tokens(&s(&p, "command"))) {
            match dec.as_str() {
                "allow" if args != "none" => allow.push((c.clone(), format!("run_shell_command({c})"))),
                "allow" => {}
                "deny" => deny.push(format!("run_shell_command({c})")),
                _ => ask.push(c),
            }
        }
    }
    // Gemini는 접두어 일치라서, ask·deny 명령의 앞부분인 allow는 그 명령까지 풀어 버린다 → 뺀다
    let mut allowed: Vec<String> = allow
        .into_iter()
        .filter(|(c, _)| !ask.iter().chain(deny.iter().map(|d| d)).any(|o| o.trim_start_matches("run_shell_command(").trim_end_matches(')').starts_with(&format!("{c} "))))
        .map(|(_, v)| v)
        .collect();
    allowed.dedup();
    let hook = |name: &str, script: &str| json!([{"name": name, "type": "command", "command": format!("sh \"${{GEMINI_PROJECT_DIR}}/.harness/hooks/{script}\" --gemini"), "timeout": 10000}]);
    let v = json!({
        "context": {"fileName": ["AGENTS.md", "GEMINI.md"]},
        "tools": {"allowed": allowed, "exclude": deny},
        "hooks": {
            "BeforeTool": [
                {"matcher": "run_shell_command", "hooks": hook("harness-guard-bash", "guard-bash.sh")},
                {"matcher": "write_file|replace", "hooks": hook("harness-guard-paths", "guard-paths.sh")}
            ],
            "SessionStart": [{"hooks": hook("harness-session-start", "session-start.sh")}],
            "BeforeAgent": [{"hooks": hook("harness-prompt-submit", "prompt-submit.sh")}]
        }
    });
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

/// .gemini/agents/<name>.md — frontmatter(name, description, kind, tools) + 본문 = 시스템 프롬프트.
fn gemini_agent(a: &Rule) -> String {
    let mut tools: Vec<&str> = Vec::new();
    for c in a.list("tools") {
        match c.as_str() {
            "read" => tools.extend(["read_file", "read_many_files", "list_directory"]),
            "search" => tools.extend(["grep_search", "glob"]),
            "shell" => tools.push("run_shell_command"),
            "web" => tools.extend(["web_fetch", "google_web_search"]),
            "edit" => tools.extend(["write_file", "replace"]),
            _ => {}
        }
    }
    let list: String = tools.iter().map(|t| format!("  - {t}\n")).collect();
    format!(
        "---\n# 생성됨: {} 에서 harness generate. 직접 고치지 않는다.\nname: {}\ndescription: {}\nkind: local\ntools:\n{list}---\n{}",
        a.src,
        a.get("name"),
        jq(a.get("description")),
        a.body
    )
}

/// .geminiignore — files.deny_read 를 gitignore 문법으로 (Gemini의 파일 도구가 건너뛴다).
fn gemini_ignore(def: &Def) -> String {
    let mut o = String::from("# 생성됨: .harness/harness.toml [[files]] deny_read 에서 harness generate. 직접 고치지 않는다.\n");
    for f in def.arr("files").into_iter().filter(|f| def.on(&s(f, "pack"))) {
        for p in sl(&f, "deny_read") {
            o += &format!("{p}\n");
        }
    }
    o
}

// ---------------------------------------------------------------- assemble

pub fn outputs(def: &Def) -> BTreeMap<String, Vec<u8>> {
    let rs = rules(def);
    let mut o: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    o.insert("AGENTS.md".into(), agents_md(def, &rs).into_bytes());
    let ags = agents(def);
    let skills: Vec<(String, std::path::PathBuf)> = sync::sources().into_iter().filter(|(n, _)| skill_enabled(n)).collect();
    if def.target("claude") {
        o.insert("CLAUDE.md".into(), claude_md(&rs).into_bytes());
        o.insert(".claude/settings.json".into(), claude_settings(def, &rs).into_bytes());
        for a in &ags {
            o.insert(format!(".claude/agents/{}.md", a.get("name")), claude_agent(a).into_bytes());
        }
        for r in rs.iter().filter(|r| r.get("load") == "paths") {
            o.insert(format!(".claude/rules/{}.md", r.file), claude_path_rule(r).into_bytes());
        }
        for (n, src) in &skills {
            for (rel, b) in sync::build(src, ".claude/skills") {
                o.insert(format!(".claude/skills/{n}/{rel}"), b);
            }
        }
    }
    if def.target("gemini") {
        o.insert(".gemini/settings.json".into(), gemini_settings(def).into_bytes());
        o.insert(".geminiignore".into(), gemini_ignore(def).into_bytes());
        for a in &ags {
            o.insert(format!(".gemini/agents/{}.md", a.get("name")), gemini_agent(a).into_bytes());
        }
    }
    // Codex와 Gemini CLI가 모두 .agents/skills/ 를 읽는다 (Gemini는 .gemini/skills/ 의 별칭으로 취급)
    if def.target("codex") || def.target("gemini") {
        for (n, src) in &skills {
            for (rel, b) in sync::build(src, ".agents/skills") {
                o.insert(format!(".agents/skills/{n}/{rel}"), b);
            }
        }
    }
    if def.target("codex") {
        o.insert(".codex/config.toml".into(), codex_config(def).into_bytes());
        o.insert(".codex/hooks.json".into(), codex_hooks().into_bytes());
        o.insert(".codex/rules/harness.rules".into(), codex_rules(def).into_bytes());
        for a in &ags {
            o.insert(format!(".codex/agents/{}.toml", a.get("name")), codex_agent(a).into_bytes());
        }
    }
    o
}

/// 항상 로드되는 줄 수: AGENTS.md + CLAUDE.md의 Claude 전용 부분.
pub fn always_lines(o: &BTreeMap<String, Vec<u8>>) -> usize {
    let n = |k: &str| o.get(k).map(|b| String::from_utf8_lossy(b).lines().count()).unwrap_or(0);
    n("AGENTS.md") + n("CLAUDE.md").saturating_sub(2)
}

/// 진입 문서 중 사용자 프로젝트 규칙("## 이 일의 규칙" 절) 줄 수 — 예산은 템플릿 쪽 문서를 지키는 것이라 이 줄은 세지 않는다
/// (첫 규칙 만들기가 규칙 6개를 넣었다고 반영이 실패하면 안 된다)
pub fn project_lines(o: &BTreeMap<String, Vec<u8>>) -> usize {
    let Some(b) = o.get("AGENTS.md") else { return 0 };
    let t = String::from_utf8_lossy(b);
    let mut inside = false;
    let mut n = 0;
    for l in t.lines() {
        if l.starts_with("## ") {
            inside = l.trim() == "## 이 일의 규칙";
        }
        if inside {
            n += 1;
        }
    }
    n
}

pub fn run(args: &[String]) -> i32 {
    let check = args.first().map(String::as_str) == Some("--check");
    let def = match load() {
        Some(Ok(d)) => d,
        Some(Err(e)) => {
            eprintln!("HARNESS GEN: {e}");
            return 2;
        }
        None => {
            eprintln!("HARNESS GEN: {DEF} 가 없습니다 (0.2.0 구조면 .harness/sync 를 쓰세요)");
            return 2;
        }
    };
    let out = outputs(&def);
    let old: Vec<String> = read_lossy(LIST).map(|t| lines(&t)).unwrap_or_default().into_iter().filter(|l| !l.starts_with('#')).collect();
    let stale: Vec<&String> = old.iter().filter(|p| !out.contains_key(*p) && Path::new(p).exists()).collect();
    let mut bad = false;
    if check {
        for (p, b) in &out {
            // 줄 끝만 다른 것(Windows 체크아웃의 CRLF)은 같은 것으로 본다
            let lf = |v: &[u8]| String::from_utf8_lossy(v).replace("\r\n", "\n");
            if fs::read(p).ok().map(|cur| lf(&cur)) != Some(lf(b)) {
                println!("HARNESS GEN: out of date: {p} (run harness generate)");
                bad = true;
            }
        }
        for p in &stale {
            println!("HARNESS GEN: no longer generated, should be removed: {p} (run harness generate)");
            bad = true;
        }
    } else {
        for (p, b) in &out {
            if let Some(parent) = Path::new(p).parent() {
                let _ = fs::create_dir_all(parent);
            }
            // 줄 끝만 다른 것(Windows 체크아웃의 CRLF)은 같은 것으로 본다
            let lf = |v: &[u8]| String::from_utf8_lossy(v).replace("\r\n", "\n");
            if fs::read(p).ok().map(|cur| lf(&cur)) != Some(lf(b)) {
                if let Err(e) = fs::write(p, b) {
                    eprintln!("HARNESS GEN: cannot write {p}: {e}");
                    return 2;
                }
            }
        }
        for p in &stale {
            let _ = fs::remove_file(p);
            // 비게 된 상위 폴더도 지운다 (remove_dir은 빈 폴더만 지운다)
            let mut d = Path::new(p.as_str()).parent();
            while let Some(dir) = d {
                if dir.as_os_str().is_empty() || fs::remove_dir(dir).is_err() {
                    break;
                }
                d = dir.parent();
            }
        }
        let written: Vec<String> = out.keys().cloned().collect();
        let removed: Vec<String> = stale.iter().map(|p| p.to_string()).collect();
        crate::checks::restamp(&written, &removed);
        let list: String = out.keys().map(|k| format!("{k}\n")).collect();
        let _ = fs::write(LIST, format!("# harness generate 가 만든 파일 목록. 직접 고치지 않는다.\n{list}"));
        crate::checks::restamp(&[LIST.to_string()], &[]);
        println!(
            "HARNESS GEN: done → {} file(s){}, always-loaded {} / {} lines{}",
            out.len(),
            if stale.is_empty() { String::new() } else { format!(", removed {}", stale.len()) },
            always_lines(&out),
            def.budget,
            match project_lines(&out) {
                0 => String::new(),
                p => format!(" (이 일의 규칙 {p}줄은 예산에서 뺌)"),
            }
        );
    }
    let n = always_lines(&out).saturating_sub(project_lines(&out));
    if def.budget > 0 && n > def.budget {
        println!(
            "HARNESS GEN: always-loaded entry docs are {n} lines (excluding project rules), over budget {} ([budget] always_lines in {DEF}) — move rules to paths/when/on-demand or delete unused ones",
            def.budget
        );
        bad = true;
    }
    i32::from(bad)
}
