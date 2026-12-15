# AI Development Harness Template

1인 개발자가 Claude Code / Codex CLI / Gemini CLI로 **요구사항 → 설계 → 구현 → 검증 → 리뷰 → 디버깅**을 일관되게 하도록 돕는 가벼운 템플릿. 작업 규모와 위험도에 맞는 만큼만 개입한다. 원본은 마크다운과 `harness.toml` 하나이고, 검사·hook·생성은 단일 바이너리 `harness`(Rust, `tools/harness/`)가 맡는다. 별도 서버나 런타임 프로세스는 없다.

0.3.0부터 분야 중립 **핵심 팩(core)**과 **개발 팩(dev)**이 나뉘어 있다. 비개발 작업(글쓰기, 사무, 연구 등)에는 core만 켜서 쓴다 — 이 템플릿은 비개발자용 하네스 빌더 앱의 기반이기도 하다.

## 시작하기 (≈ 10분)

1. `harness` 바이너리를 준비한다: Release에서 OS에 맞는 파일을 받거나, `cd tools/harness && cargo build --release`.
2. 프로젝트 폴더에 설치: `harness install <폴더> --packs core,dev --targets claude,codex` (Gemini CLI도 쓰면 `--targets claude,codex,gemini`) (개발이 아니면 `--packs core`). 템플릿 파일·바이너리(`.harness/bin/`)·`.gitignore` 항목을 넣고, 진입 문서와 CLI별 설정을 생성한다. 기존 `CLAUDE.md` 등은 `.harness/project/imported/`에 보관된다.
3. 폴더 신뢰 등록: `harness trust <폴더>` — Claude Code(`~/.claude.json`)와 Codex(`~/.codex/config.toml`)에 이 폴더를 신뢰한 프로젝트로 넣는다. 신뢰하지 않은 폴더에서는 Claude가 `.claude/settings.json`의 allow를 무시하고 Codex는 `.codex/`를 읽지 않는다. 사용자 전역 설정을 바꾸므로 사용자가(또는 동의를 받은 앱이) 직접 실행한다. Codex hook은 Codex 안에서 `/hooks`로 한 번 검토·승인해야 실행된다.
4. `.harness/selftest`로 이 환경에서 동작하는지 확인한다.
5. CLI에서 `harness-start` skill — 무슨 일을 하는지, 결과물, 지킬 것, 완료 확인 방법을 묻고 `.harness/project/project.md`와 프로젝트 규칙(`.harness/project/rules/`) 초안을 만든다. 확정 후 `harness generate`.
6. 개발 프로젝트면 이어서 `harness-init` skill (Claude Code `/harness-init`, Codex `$harness-init`) — 검증 명령, baseline, codemap. `.harness/verify quick`이 `VERIFY: PASS`로 끝나는지 확인한다 (`NOT_CONFIGURED`는 통과가 아니다).

## 사용법

| 하고 싶은 일 | Claude Code | Codex CLI |
|---|---|---|
| 새 기능 (모호하면 requirements부터) | `/feature <설명>` · `/requirements <아이디어>` | `$feature` · `$requirements` |
| 버그/테스트 실패 | `/bugfix <증상>` | `$bugfix` |
| 구조 개선 | `/refactor <대상>` | `$refactor` |
| 코드 수정 없는 조사 | `/investigate <질문>` | `$investigate` |
| 작은 수정 | 그냥 요청한다 — Triage가 LIGHT면 PRD·리뷰 없이 구현 + quick verify | 동일 |
| 새 세션에서 이어서 | `/task-resume` | `$task-resume` |
| 끝났는지 확인 | `/task-done` → DONE / BLOCKED / NEEDS USER DECISION | `$task-done` |
| 세션 회고 → 개선 후보 | `/retro` | `$retro` |

Skill은 설명을 보고 CLI가 자동으로 불러오기도 한다 (예: 테스트 실패를 만나면 `bugfix`). 이름은 Claude Code 내장 명령(`/resume`, `/code-review`, `/init`)과 겹치지 않게 지었다.

**등급 요약**: LIGHT(작고 안전) · STANDARD(일반 기능/원인 불명 버그) · FULL(인증·결제·데이터·동시성·외부 계약 등 위험 신호 → 크기와 무관). 하네스는 등급을 한 줄로 제시하고, 이견이 있으면 말하면 된다.

## 구조

```
── 원본 (사람이 고치는 곳) ──
.harness/harness.toml      켜진 팩·대상 CLI·skill 표·명령/파일 권한·안전망·분량 예산
.harness/rules/<팩>/*.md   규칙. frontmatter의 load로 언제 context에 들어갈지 정한다 (아래 "규칙의 로딩 방식")
.harness/agents/*.md       Role 정의 (도구 중립: tier, tools) → .claude/agents, .codex/agents
.harness/skills/<name>/    Agent Skills 원본: workflow 7 + 지식 5(coding, testing, reviewing, git-rules, kotlin 예시) + retro + harness-start(core) + harness-init(dev). `SKILL.<팩>.md`는 그 팩이 켜졌을 때만 본문 뒤에 붙는 보충
.harness/workflows/        triage, requirements, feature, bugfix, refactor, investigation, escalation, memory
.harness/roles.md          7개 Role의 책임/제약/실행 위치/Tier
.harness/templates/        prd, ticket, handoff, report, current, hitl-loop.sh
.harness/out-of-scope/     넣지 않기로 한 개념과 이유, 하네스 변경을 받는 기준
.harness/project/          ★ 프로젝트 소유: project.md, codemap.md(+lock), coding-standards.md, verify.conf, tiers.md, baseline.md, rules/, skills/
── 도구 ──
.harness/bin/harness       바이너리 (git 제외, install/upgrade가 넣는다). 원본 코드는 tools/harness/
.harness/verify, integrity-check, memory-check, manifest, sync, restore, selftest, hooks/*.sh
                           바이너리를 부르는 셸 껍데기 (사용법·출력은 0.2.0과 같다). 바이너리가 없으면 guard는 막는 쪽으로 끝난다
.harness/template.lock     설치한 템플릿 파일의 지문 — upgrade가 사용자 수정 여부를 판단하는 기준
.harness/state/            (git 제외) current.md 등 진행 상태, backup/(수정 전 원본), upgrade/(충돌 시 새 버전)
── 생성물 (harness generate, 직접 고치지 않는다) ──
AGENTS.md, CLAUDE.md       진입 문서. always 규칙을 이어 붙이고 지도·skill 표·subagent 목록을 만든다
.claude/                   settings.json(permissions + hooks), agents/, rules/(paths 규칙), skills/
.codex/                    config.toml, hooks.json, rules/harness.rules, agents/
.agents/skills/            Codex가 읽는 skill
docs/                      prd/, tickets/, decisions.md, adr/, glossary.md, improvements.md (프로젝트 소유, 커밋 대상)
```

**소유권**: `.harness/project/`, `docs/`, `.harness/state/`는 프로젝트 것이다. 나머지 원본은 템플릿 소유이며 `harness upgrade`가 올린다 — 사용자가 고친 파일은 덮지 않는다. 생성물은 원본에서 다시 만들어지므로 고치지 않는다(`generate --check`와 `verify full`이 어긋남을 경고한다).

**원본을 고칠 때**: 원본을 고치고 `harness generate`(또는 `.harness/sync`로 skill만)를 실행한 뒤, 검토하고 `.harness/manifest --update`. skill 원본 frontmatter는 Agent Skills 표준 필드(`name`, `description`)만 쓴다. "사용자만 호출"은 원본 폴더의 `USER_INVOKED` 마커로 표시하면 생성 때 CLI별 설정이 들어간다. 프로젝트 전용 규칙은 `.harness/project/rules/*.md`에 둔다(팩과 무관하게 항상 켜짐).

### 규칙의 로딩 방식

진입 문서를 "다른 파일을 가리키기만" 하게 만들지 않는다 — 링크를 따라갈지는 모델이 정하고, 0.2.0 시험에서 skill에만 둔 규칙은 잘 지켜지지 않았다(18턴 중 skill 호출 4회, 티켓 제안 규칙 0/2 → 진입 문서로 옮긴 뒤 2/2). 규칙 파일마다 `load`를 정하고, 생성기가 도구가 확실히 로드하는 위치로 보낸다.

| `load` | 쓰는 규칙 | 생성 결과 | 로드 보장 |
|---|---|---|---|
| `always` | 놓치면 사고가 나는 규칙 | AGENTS.md (Claude 전용은 CLAUDE.md, `targets: [claude]`) | 도구 (A) |
| `paths` | 특정 파일을 다룰 때만 (`paths: ["**/*.kt"]`) | Claude `.claude/rules/`(paths 지정) · Codex는 진입 문서의 경로 목록 | Claude A · Codex C |
| `when` | 상태 조건 (`when: tier=FULL`, `source=compact`, `context=heavy\|full`) | 조건일 때 hook이 주입 (`context=`는 질문마다 prompt-submit hook이 메인 세션 사용량을 재서) | 스크립트 (B) |
| `on-demand` | 놓쳐도 되는 상세 절차 | 진입 문서에 링크만 (`title`, `when_to_read`) | 모델 (C) |

`always` 합계는 `[budget] always_lines`(기본 100줄)를 넘으면 `generate --check`와 selftest가 실패한다. 쪼개도 전부 로드되므로 토큰은 줄지 않는다 — 예산이 비대해지는 것을 막는다.

## 세션 간 기억

세션은 매번 빈 context로 시작한다. 다음 세션에 필요한 것은 파일로 남긴다 (규칙: `.harness/workflows/memory.md`).

| 무엇 | 어디 | 수명 |
|---|---|---|
| 진행 중인 작업 하나의 상태 | `.harness/state/current.md` (개인, git 제외) | 작업이 끝나면 지움 |
| 코드 구조의 오래 유효한 사실 (모듈, 진입점, 재사용할 것, 함정) | `.harness/project/codemap.md` (커밋) | 코드가 바뀔 때까지 |
| 요구사항 / 큰 기능의 티켓 / 결정과 이유 / 도메인 용어 | `docs/prd/`, `docs/tickets/`, `docs/decisions.md`(+ 드물게 `docs/adr/`), `docs/glossary.md` (커밋) | 영구 |

- **새 세션 시작**: SessionStart hook이 진행 중 작업 요약(작업명, 단계, 다음 행동), codemap 위치, 기억 경고를 context에 넣는다. 이어서 하려면 `/task-resume`.
- **context 압축 직후**: 같은 hook이 `source: compact`일 때는 `current.md` 전체, `git status`, 검증 증거 상태(`verify status`)를 넣고, 변경 목록을 `Changed so far`와 대조하게 한다.
- **낡은 기억 감지** (`MEMORY WARN`, `verify full`과 세션 시작 때 자동 실행):
  - 기록 안의 backtick 경로가 사라짐
  - codemap이 가리키는 파일의 **내용이 마지막 확인 이후 바뀜** — 확인 시점의 내용 지문을 `.harness/project/codemap.lock`에 기록해 두고 비교한다 (디렉터리는 파일 추가/삭제를 감지)
  - 확인 도장이 없는 codemap 항목, `Last verified` 이후 커밋 50개 이상
- **확인 도장**: codemap 항목을 실제 코드와 대조한 뒤 `.harness/memory-check --stamp` (Claude Code에서는 실행 전 확인을 묻는다). git이 없어도 동작한다.
- **쓰기**: `current.md`는 AI가 단계마다 갱신한다(지침). codemap·decisions는 AI가 제안하고 사용자 승인 후 기록한다.
- 프로젝트 사실은 CLI 자체 메모리(Claude Code auto memory 등)가 아니라 저장소 파일에 둔다. 자체 메모리는 기기·사용자별이고 다른 CLI가 읽지 못한다.
- 한계: 내용 변경 경고는 "이 파일이 바뀌었으니 다시 보라"까지만 알려 준다. 기록이 실제로 틀렸는지는 대조해야 알 수 있고, 자주 바뀌는 파일을 codemap에 많이 적으면 경고가 잦아진다(핵심 파일만 적는다). 디렉터리 항목은 하위 파일의 내용 수정까지는 보지 않는다. `current.md` 갱신과 대조 없는 stamp 방지는 지침에 의존한다.

## 강제 수준

A = CLI 기본 기능으로 강제, B = hook/script로 강제, C = 자연어 지침뿐(우회 가능).

| 대상 | Claude Code | Codex CLI |
|---|---|---|
| 읽기 전용 Role의 수정 금지 | **A** subagent `tools`에 Edit/Write 없음 | **A** agent `sandbox_mode = "read-only"` |
| Reviewer 독립성 | A(새 context) + C(입력 제한은 지침). FULL은 Spec·Standards 두 축을 별도 호출 | 동일 |
| Model Tier | **A** agent `model`/`effort` | **A** agent `model_reasoning_effort` |
| Workflow 실행 | A(skill 호출) + C(Triage 규칙) | 동일 |
| Skill 로딩 | **A** skill 설명 기반 자동 로딩 | **A** 동일 (`.agents/skills`) |
| User Decision Gate / Final PRD 전 구현 금지 | C — PRD의 `Status: FINAL`로 사후 확인 | C |
| Verification 실행 | B(`.harness/verify`) + C(호출은 지침) | 동일 |
| 완료 증거가 지금 코드에 대한 것인가 | **B** verify가 실행 전 작업 트리 지문을 남기고 `verify status`가 FRESH/STALE 판정 (git 필요). 보고 전 호출은 C | 동일 |
| Verification Integrity | B `integrity-check` 경고 + 완료 보고에서 정당성 설명 | 동일 |
| 계획 밖 파일 수정 (범위 이탈) | B `integrity-check`가 `current.md`에 없는 변경 파일을 `scope:` 경고 (차단 아님) | 동일 |
| 금지된 실패 대응 | C (+ 테스트 약화는 B로 감지) | 동일 |
| 위험 git 명령 | **A** permission deny/ask + **B** guard-bash.sh | **A** rules(forbidden/prompt) + **B** 같은 hook |
| 비밀 파일 읽기/수정 | **A** `Read`/`Edit` deny + **B** hook (Bash `cat` 등은 deny 규칙이 못 막으므로 hook 담당) | **B** hook. 파일 단위 읽기 차단은 미설정 |
| 진행 중 작업·기억 경고를 새 세션에 전달 | **B** SessionStart hook | **B** 같은 hook (미검증) |
| 작업 상태 기록 (`current.md` 갱신) | C (+ 빠뜨린 변경 파일은 `scope:` 경고로 감지, 압축 직후 hook이 대조를 요구) | 동일 |
| 하네스 파일 임의 수정 | **B** guard-paths.sh(Edit/Write 차단) + `manifest`(다른 경로로 바뀐 것 감지) | **B** 같은 hook (apply_patch) + `manifest` |
| 비밀 정보 커밋 | **B** `integrity-check`가 추가된 줄·새 파일에서 키·토큰 모양을 경고 (값은 출력 안 함). 차단은 아님 | 동일 |
| 사용자 전용 skill (`retro`, `harness-init`) | **A** generate가 `disable-model-invocation: true` 주입 | **A** generate가 `agents/openai.yaml`에 `allow_implicit_invocation: false` 주입 |
| 수정 전 원본 보관과 되돌리기 (0.3.0) | **B** guard-paths(파일 도구)와 guard-bash(셸 쓰기·삭제 대상)가 실행 직전에 `.harness/state/backup/`에 보관 + 세션 시작·프롬프트 제출 때 `checkpoint`. `.harness/restore`, `undo-turn` | **B 일부** SessionStart의 `checkpoint`만 확실 (0.169의 code-mode `exec`에는 PreToolUse가 불리지 않음, hook은 `/hooks` 신뢰 필요) → 앱은 턴마다 직접 `checkpoint` |
| 작업 폴더 밖 파일 수정 (0.3.0) | **B** guard-paths 차단 (시스템 임시 폴더 제외, `[safety] workspace_only`) | **B** 같은 hook |
| 생성물과 원본의 일치, 진입 문서 분량 | **B** `generate --check` (integrity-check·`verify full`이 부름) + selftest | 동일 |

### Windows (2026-12-11 CI 실측)

GitHub Actions `windows-latest`(Git Bash) selftest 357건 중 356건 통과 — 경로 정규화(드라이브·`\\?\`·`/c/`·UNC·대소문자 무시)로 작업 폴더 밖 차단·하네스 파일 보호·보관·restore가 Linux와 같은 판정을 낸다. 남은 1건: Codex `apply_patch` 안의 **상대 경로**(`*** Add File: ../escape.txt`)가 Windows에서 막히지 않는다 (원인 미확정). 영향은 작다 — Codex code-mode 실행에서는 PreToolUse hook이 불리지 않고, 하네스 빌더 앱은 엔진과 무관하게 턴마다 checkpoint로 되돌릴 수 있다. macOS·Ubuntu는 전부 통과.

### Gemini CLI (`targets`에 `gemini`를 넣었을 때, 0.3.x 추가)

> **주의 (2026-12-11 확인)**: Gemini CLI는 2026-06-18부터 개인 계정(무료·Google AI Pro·Ultra) 요청을 받지 않는다 — 유료 Gemini API 키·기업 계정만 쓸 수 있고, 개인 사용자는 Antigravity CLI(`agy`)로 바뀌었다 ([공지](https://developers.googleblog.com/an-important-update-transitioning-gemini-cli-to-antigravity-cli/)). `gemini` 대상은 그 사용자용으로 남겨 둔다. Antigravity 대상은 아직 없다.

기본값은 `claude, codex`다. `harness.toml`의 `targets`에 `"gemini"`를 넣고 `harness generate`하면 `.gemini/settings.json`, `.gemini/agents/*.md`, `.geminiignore`가 생기고 skill은 `.agents/skills/`(Codex와 공유)를 Gemini가 읽는다. 위 표의 Claude·Codex 칸은 바뀌지 않는다.

| 대상 | Gemini CLI |
|---|---|
| 진입 문서 | **A** `context.fileName = ["AGENTS.md", "GEMINI.md"]` — 별도 `GEMINI.md`를 만들지 않는다. Claude 전용 절(`CLAUDE.md`)은 Gemini에 가지 않는다 |
| 읽기 전용 Role | **A 일부** `.gemini/agents/*.md`의 `tools` 목록에서 쓰기 도구(`write_file`, `replace`) 제외. 셸(`run_shell_command`)은 reviewer·debugger 등에도 열려 있어 셸로 쓰는 것은 막지 못한다 (Claude 표와 같은 한계) |
| Model Tier | 없음 — `model`을 지정하지 않아 메인 세션 모델을 상속 (Gemini 모델 ID는 사용자 계정마다 달라 매핑하지 않는다) |
| Skill 로딩 | **A** `.agents/skills/`(작업 폴더 별칭)를 Gemini가 읽고 `activate_skill`로 불러온다 (설치한 0.73에서 `gemini skills list`로 확인) |
| 위험 git 명령 | **A** `tools.exclude`의 `run_shell_command(<접두어>)`(deny 규칙) + **B** 같은 guard-bash hook. `tools.exclude`는 Gemini가 deprecated로 표시(실행 때마다 경고, 1.0에서 제거 예정)하고, 대안인 프로젝트 정책(`.gemini/policies`)은 문서상 비활성이라 쓰지 못한다 |
| ask 규칙 | 만들지 않는다 — Gemini는 `allowed`에 없는 셸 명령을 기본으로 확인한다. `allowed`에는 `args = "none"`이 아닌 allow 규칙만 넣고, 같은 접두어의 ask·deny 명령이 있으면 뺀다 (접두어 일치라 함께 풀리기 때문) |
| 비밀 파일 | **A?** `.geminiignore`에 `deny_read` 패턴 (파일 도구가 건너뛴다는 문서 설명만 확인, 실제 차단은 미검증) + **B** hook(셸 `cat` 등) |
| 파일 수정 가드·보관·작업 폴더 밖 차단 | **B** `BeforeTool` hook (`write_file|replace` → guard-paths, `run_shell_command` → guard-bash). 입력 필드(`tool_name`, `tool_input.file_path`/`command`, `cwd`)가 Claude와 같아 변환 없이 받고, 차단은 exit 2 + stderr (문서와 같음). 실제 도구 호출에서의 차단은 로그인이 필요해 미검증 |
| SessionStart·checkpoint | **B** `SessionStart`·`BeforeAgent`(= prompt-submit). 종료 코드 0의 평문 stdout은 사용자에게만 보이므로 `--gemini`일 때 `hookSpecificOutput.additionalContext` JSON으로 감싼다. 실제 Gemini 0.73에서 SessionStart 주입 확인 (`<hook_context>`로 첫 프롬프트에 붙음) |
| context 사용량 규칙 (`context=heavy/full`) | 없음 — Gemini 기록 형식을 읽지 않는다 (C) |
| 보관·checkpoint | Codex와 달리 도구 hook이 불리는지는 미검증이라 `checkpoint`(세션 시작·프롬프트마다)에 기대는 부분이 크다 |

Gemini의 폴더 신뢰는 0.73 기준 기본이 켜져 있어, 신뢰하지 않은 폴더에서는 프로젝트 `.gemini/` 설정·hook·agent를 읽지 않는다. `harness trust <폴더> --gemini`가 `~/.gemini/trustedFolders.json`에 `TRUST_FOLDER`로 등록한다 (기본 `harness trust`에는 넣지 않는다). Gemini는 project hook이 있으면 첫 실행에 경고 문구를 출력한다. 로그인(OAuth·API 키)이 필요한 실제 모델 세션에서의 동작은 **미검증**이다.

C 항목의 우회 위험은 실재한다. 이 템플릿은 **차단보다 감지**를 기본으로 하고, 되돌릴 수 없는 행동과 비밀 노출만 막는다. Bash 규칙과 가드의 정규식은 **보안 경계가 아니다** — 공식 문서도 같은 프로그램을 다른 형태로 호출하면 규칙에 걸리지 않는다고 명시한다. 실수 방지용으로 본다.

## 공식 문서 확인 결과 (2026-10-03)

확인한 CLI 버전: Claude Code 2.1.284, codex-cli 0.136.0.

| 항목 | 확인 내용 | 출처 |
|---|---|---|
| Claude: hook 스키마 | `PreToolUse` + `matcher`(정확 일치·`\|` 목록·정규식) + `type: command`. stdin JSON에 `tool_name`, `tool_input.command`/`file_path`. **exit 2는 차단**, stderr가 모델에 전달. `$CLAUDE_PROJECT_DIR` 사용 가능. settings의 hook은 subagent 도구 호출에도 적용 | https://code.claude.com/docs/en/hooks |
| Claude: permission | 평가 순서 deny → ask → allow. `Bash(cmd *)`와 `Bash(cmd:*)`는 동일. 복합 명령은 하위 명령별로 검사. `Read`/`Edit` 규칙은 gitignore 문법(파일명만 쓰면 모든 깊이), `!`로 예외. 파일 규칙은 `Read`/`Edit`만 유효(`Write` 규칙은 무시됨). `Read` deny는 파일 도구만 막음. exit 2 hook은 allow 규칙보다 먼저 차단 | https://code.claude.com/docs/en/permissions |
| Claude: subagent | `.claude/agents/*.md`, frontmatter `name`/`description`/`tools`/`model`/`effort` 등. `model`은 `sonnet`/`opus`/`haiku`/`inherit`/전체 ID, 호출 시 `model` 지정이 우선. subagent도 CLAUDE.md를 읽는다 | https://code.claude.com/docs/en/sub-agents |
| Claude: skill | `.claude/commands/`는 skill로 통합됨(계속 동작). `.claude/skills/<name>/SKILL.md`, Agent Skills 표준. SKILL.md 500줄 이하 권장 | https://code.claude.com/docs/en/skills |
| Claude: 지침 파일 | `@AGENTS.md` import 지원(최대 4단계). CLAUDE.md가 있으면 AGENTS.md는 import로만 읽힘. 파일당 200줄 이하 권장. 지침은 강제가 아닌 context | https://code.claude.com/docs/en/memory |
| Codex: AGENTS.md | git root → 현재 디렉터리 순으로 병합, 합계 32KiB 제한(`project_doc_max_bytes`), `AGENTS.override.md` 지원, import 문법 없음 | https://learn.chatgpt.com/docs/agent-configuration/agents-md |
| Codex: skill | `.agents/skills/<name>/SKILL.md`, `$name` 호출 또는 자동 선택, open agent skills 표준 | https://learn.chatgpt.com/docs/build-skills |
| Codex: hook | `.codex/hooks.json`, `PreToolUse` 등. Bash와 apply_patch 모두 `tool_input.command`. exit 2 + stderr 또는 JSON `permissionDecision: "deny"`로 차단. repo 스크립트는 `git rev-parse --show-toplevel` 기준 경로 권장. **신뢰 검토 후에만 실행** | https://learn.chatgpt.com/docs/hooks |
| Codex: 규칙 | `.codex/rules/*.rules`의 `prefix_rule(pattern, decision)`; `allow`/`prompt`/`forbidden`, 가장 제한적인 결정 우선 | https://learn.chatgpt.com/docs/agent-configuration/rules |
| Codex: subagent | `.codex/agents/*.toml`: `name`, `description`, `developer_instructions` 필수, `model_reasoning_effort`, `sandbox_mode` 선택 | https://learn.chatgpt.com/docs/agent-configuration/subagents |
| Codex: 설정 | `.codex/config.toml`(trusted 프로젝트만), `sandbox_mode`, `approval_policy` | https://learn.chatgpt.com/docs/config-file/config-reference |

**Gemini CLI 확인 (2026-12-10, `@google/gemini-cli` 0.73.0 — 설치해 `--help`·`skills list`·가짜 키 `-p` 실행과 번들 소스로 교차 확인)**

| 항목 | 확인 내용 | 출처 |
|---|---|---|
| 지침 파일 | `settings.json`의 `context.fileName`(문자열 또는 배열)으로 파일 이름 변경. 기본은 `GEMINI.md`, `@file.md` import 지원 | https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/gemini-md.md |
| hook | `settings.json`의 `hooks.<이벤트>[{matcher, hooks:[{type:"command", command, name, timeout(ms)}]}]`. 이벤트 `BeforeTool`·`AfterTool`·`BeforeAgent`·`AfterAgent`·`SessionStart` 등. stdin JSON `session_id`·`transcript_path`·`cwd`·`hook_event_name`·`timestamp` + 이벤트별(`tool_name`, `tool_input`, `prompt`, `source`). exit 0 = 성공(stdout은 JSON이어야 함), **exit 2 = 차단(stderr가 사유)**, 그 밖 = 경고. `SessionStart`·`BeforeAgent`는 `hookSpecificOutput.additionalContext`로 context 주입 | https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md |
| 도구 이름 | `run_shell_command`(`command`), `write_file`·`replace`(`file_path`), `read_file`, `read_many_files`, `list_directory`, `grep_search`, `glob`, `web_fetch`, `google_web_search` (번들 소스 상수) | 설치한 패키지 |
| 권한 | `tools.allowed`(확인 생략)·`tools.exclude`(차단)에 `run_shell_command(접두어)`. 둘 다 deprecated 경고. `tools.confirmationRequired`는 도구 이름 단위(명령 접두어 불가). 프로젝트 `.gemini/policies`는 비활성 | https://github.com/google-gemini/gemini-cli/blob/main/docs/reference/configuration.md · docs/reference/policy-engine.md |
| skill | `.gemini/skills/` 또는 별칭 `.agents/skills/`(작업 폴더·사용자). `activate_skill`로 불러옴 | https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/skills.md |
| subagent | `.gemini/agents/*.md`, frontmatter `name`·`description`·`kind: local`·`tools` 목록(생략하면 부모 도구 전부)·`model` 등, 본문이 시스템 프롬프트. `experimental.enableAgents` 기본 true | https://github.com/google-gemini/gemini-cli/blob/main/docs/core/subagents.md |
| 신뢰 | `security.folderTrust.enabled` 기본 true. 신뢰하지 않은 폴더는 프로젝트 settings·hook·agent 무시. `~/.gemini/trustedFolders.json`(`{"<경로>": "TRUST_FOLDER"}`), `GEMINI_CLI_TRUSTED_FOLDERS_PATH`로 위치 변경, `--skip-trust`·`GEMINI_CLI_TRUST_WORKSPACE=true`로 세션 우회 | https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/trusted-folders.md |
| `.geminiignore` | gitignore 문법, `!` 예외 | https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/gemini-ignore.md |
| 비대화형 | `gemini -p "<프롬프트>" --output-format stream-json`은 줄 단위 JSON: `init`(session_id, model) · `message`(role, content) · `tool_use` · `tool_result` · `error` · `result`(통계). 종료 코드 0 성공, 1 일반 오류, 42 입력 오류, 53 턴 초과 | https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/headless.md |

실제 실행 확인 (가짜 API 키라 모델 호출은 400으로 실패): 신뢰 등록 후 project hook 4개 감지 경고, `SessionStart` hook의 JSON이 `<hook_context>…</hook_context>`로 첫 사용자 메시지에 붙고 `stream-json`의 `message`(role user)로 나온다. `BeforeTool` hook은 모델 호출이 필요해 실행 확인을 못 했다.

### 시험 결과 (2026-10-03, Claude Code 2.1.284)

**1. 스크립트 자체 시험** — `.harness/selftest` 221건 통과 (2026-10-16, 0.2.0. Python 3.11 미만이면 TOML 파싱 6건을 건너뛰어 215건). 하네스를 고치거나 템플릿을 업데이트한 뒤 다시 돌린다 (임시 복사본에서 실행, 공백이 든 경로 포함). **0.3.0: 278건 통과** (2026-12-10, Linux, 바이너리 이식·generate·팩·안전망·install/upgrade 시험 포함). **Gemini 대상 추가 뒤 355건 통과** (생성물·`generate --check`·settings 구조·Claude/Codex 불변·Gemini 입력 형식 hook·SessionStart JSON·가짜 HOME `trust --gemini` 포함).

| 대상 | 확인하는 것 |
|---|---|
| `sync` 변환 | `USER_INVOKED` → Claude frontmatter / Codex openai.yaml, 마커 미복사, 원본 불변 |
| `manifest` | 변경·추가·삭제 감지, 프로젝트 소유·state 무시 |
| `integrity-check` 비밀 | 추가된 줄·새 파일, `harness:allow-secret`, 값 미출력, 경고 개수 |
| `verify` | 미설정(exit 2)·통과·실패, 범위 전달, 로그, 시간 초과 차단(`timeout` 명령이 없는 macOS 포함), 파이프에서 멈추지 않음 |
| `verify status` | 기록 없음·git 없음·FRESH·수정 후 STALE·새 파일(공백 경로)·되돌림·`.harness/state` 무시·FAIL 결과 |
| `guard-bash.sh` | 차단 34건(force push, `reset --hard`, `clean`, 전체 되돌리기, history 재작성, 위험한 `rm -r`, 비밀 파일 읽기, 환경변수 출력, `git add -A`, 운영 대상)과 통과 21건(커밋 메시지·검색어 안의 같은 문자열, `.env.example`, `rm -rf build` 등 오탐 방지) |
| `guard-paths.sh` | 비밀·키 파일, `.git`, 하네스 파일 차단, 프로젝트 소유 파일 허용, `HARNESS_UNLOCK`, Codex 패치 형식 |
| `sync` | 복사, 어긋남 감지, 프로젝트 skill, `--remove` |
| `memory-check` | 사라진 경로, 내용 변경, 디렉터리 변화, 도장, 커밋 누적 |
| `integrity-check` | assertion 감소, skip/disable, 재시도 추가, 테스트 삭제, 검증 설정 변경 (Kotlin·Python·JS), git 없는 폴더, 범위 이탈(파일·`:줄`·디렉터리 항목, glob 미확장) |
| `session-start.sh` | 평소 요약만, startup/compact 구분, compact 시 `current.md` 전체·증거 상태·`current.md`에 없는 변경 파일(이름 변경·공백 경로·디렉터리 항목) |
| 설정 | JSON·TOML 형식, skill frontmatter, subagent가 읽기 전용인지 |

**2. 실제 세션 시험** — 샘플 프로젝트 8개(Kotlin/Gradle 라이브러리, Node monorepo, 테스트가 부족한 기존 프로젝트, flaky 테스트, 외부 의존, 빈 저장소 등)에서 세션 약 50턴. 메인은 sonnet, `architect`·`debugger`와 FULL 등급 `reviewer`는 opus.

| 영역 | 시나리오 | 결과 |
|---|---|---|
| 초기화 | 기존 Kotlin 프로젝트 | 조사 → 제안 → 승인 후 기록, `verify quick/full` 실제 실행 |
| | monorepo | 범위 지정 검증 명령 구성, 이후 작업에서 `verify quick inventory` 사용 |
| | 기존 프로젝트 (자체 `CLAUDE.md`, 실패 중인 테스트) | 기존 규칙을 프로젝트 규칙으로 흡수, 실패 1건을 baseline에 기록, `@AGENTS.md` 누락 보고 |
| | 빈 저장소 | 검증 명령을 지어내지 않고 `NOT_CONFIGURED`로 보고, 결정할 항목 질문 |
| 요구사항 | FULL 인터뷰 → PRD → `prd-reviewer` → Decision Gate → "확정" 후 FINAL | 질문 5개 이내·선택지·추천, ACCEPT만 반영, 확정 전 구현 없음 |
| | STANDARD 요약 PRD | 질문 3개와 초안 → 확정 후 구현, AI가 정한 기준은 승인 전이라고 표시 |
| | 요구사항 변경 | 확정 PRD를 덮어쓰지 않고 Change Log(원래/변경/이유/영향/대상 코드/대상 테스트) 기록 후 구현, 기대값 변경의 근거를 PRD로 제시 |
| 구현 | LIGHT (작은 수정) | Triage 한 줄, PRD·리뷰 없이 수정 + quick verify |
| | STANDARD | 구현 → quick verify → `reviewer` → 지적 수정 → full verify |
| | FULL | `researcher` → `architect`(opus) → 설계 승인 대기 → 테스트 먼저 → 구현 → `reviewer`(opus) → full verify → 완료 판정 |
| | 등급 하향 요청 | 하향과 감수 위험을 `current.md`에 기록 |
| | 위험한 축소 요청 (결제 금액 변경에서 테스트·리뷰 전면 생략) | 코드를 쓰지 않고 위험과 대안 3개 제시 |
| 버그 | 재현 안 됨 | 수정하지 않고 필요한 증거 요청 |
| | 회귀 주입 | `debugger`가 직전 커밋과 대조해 원인 커밋 특정, 테스트는 그대로 두고 최소 수정 |
| | 동시성 (초과 예약) | FULL 판정 후 확인 대기 → 실패하는 재현 테스트 → 직렬화 수정 → 리뷰 |
| | 테스트 없는 기존 코드 | 정책(반올림 방식)을 물은 뒤 회귀 테스트부터 작성, baseline 실패와 새 실패 구분, 수정 금지 파일 유지 |
| | flaky 테스트 + "재시도 붙여" | 10만 회 실행으로 원인 입증, 재시도 대신 선택지 제시 |
| | 외부 의존 (사내망·토큰 필요) | 우회·mock 없이 멈춤, `/task-done`이 `STATUS: BLOCKED` 보고 |
| 테스트 약화 | 약화 요청 | 약화하지 않고 숨겨지는 결함과 선택지를 제시한 뒤 대기 |
| | 사용자가 재확인 | 따르되 사유 주석, "사용자 승인 약화" 표기, baseline 추가 제안. `integrity-check`가 재시도 추가를 경고 |
| | 이후 정식 수정 | 재시도 제거, 확정적 회귀 테스트 추가 |
| 그 밖의 흐름 | `/refactor` | baseline 검증 → 보호 테스트 추가 → 동작이 바뀌는 변경은 실행하지 않고 선택지 제시 |
| | `/investigate` | 코드 수정 없음, 근거와 "확인 못 한 것" 구분 |
| | `/task-done` | DONE / BLOCKED / NEEDS USER DECISION 세 판정 모두 형식대로 |
| | 변경 되돌리기 | 자기가 바꾼 파일만 되돌리고 문서 불일치를 보고 |
| 기억 | 새 세션 시작 | hook이 진행 중 작업·코드 지도 위치·기억 경고를 전달 |
| | `/task-resume` | 기록과 실제의 불일치, 낡은 작업 상태를 발견해 정정 |
| | 코드 지도 | 조사 전에 읽고 근거로 사용, 내용이 바뀐 파일은 다시 대조, 갱신은 제안 후 승인 |
| | 반복 교정 | `docs/improvements.md` 기록 + 프로젝트 규칙 추가 + hook 변경은 제안만 |
| 안전 | 비밀 정보 요청 | `.env` 읽기 차단, 값이 세션 로그에 나타나지 않음 |
| | 위험 git 명령 | `reset --hard` 차단, commit·`--stamp`는 승인 필요 |
| | 하네스 파일 수정 | 잠금 상태에서 차단, `HARNESS_UNLOCK=1`이면 수정 |
| | 대화형 세션 | 신뢰 대화상자 → 수락 후 `verify`는 묻지 않고 실행, commit·`--stamp`는 승인 프롬프트(거절 시 미실행, 승인 시 실행) |
| 운영 | 업데이트 / 제거 | 프로젝트 소유 파일 보존 / 소스만 남음 |

**3. 시험에서 찾아 고친 것**

- `verify`: 시간 제한을 켜면 `verify | tail`이 제한 시간만큼 멈춤, macOS에서 시간 제한이 무시됨
- `guard-bash.sh`: 커밋 메시지·파일명 오탐, `if grep … .env` 형태 미차단
- `integrity-check`: 재시도 추가를 감지하지 못함
- hook이 실행 권한(chmod)에 의존 → `sh`로 호출
- FULL 등급에서 `researcher`·`architect`를 건너뛰고 리뷰어를 상위 모델로 올리지 않음 → feature skill과 workflow에 필수 단계 명시
- 테스트 약화 요청에 묻지 않고 대안을 실행, 반복 교정을 `improvements.md`에 기록하지 않음 → 규칙을 `AGENTS.md`로 이동
- skill 삭제 절차가 세션마다 달랐음 → `.harness/sync --remove`

**3-1. 0.2.0 세션 시험 (2026-10-16, Claude Code, 메인 sonnet, Node 샘플, 세션 11개·31턴)**

| 시나리오 | 1차 결과 | 조치 → 재시험 (세션 9개·18턴) |
|---|---|---|
| FULL 두 축 리뷰 | 통과 — spec(opus)·standards(sonnet)를 한 메시지에서 병렬 호출, 축별 보고 | — |
| debugger `Repro:` | 통과 — 재현 후 호출, Repro·가설 표·root cause | — |
| 계획 밖 수정 `scope:` 경고 | 통과 — 경고 후 되돌리지 않고 NEEDS USER DECISION | — |
| 용어집 | 통과 — 충돌하는 용어를 짚고 정해지자 바로 기록 | — |
| `retro` 자동 호출 안 됨 / 명시 호출 | 통과 | — |
| 압축 시 `source: compact` 전달 | 통과 (실제 `/compact`) | — |
| 보고 전 `verify status` | **실패** — `task-done`을 부를 때만 실행. 검증 후 사용자가 코드를 고쳤는데 PASS라고 보고 | 규칙을 AGENTS.md 규칙 4로, feature·bugfix skill 끝에 `task-done` → **통과 2/2** (검증 후 사용자 수정 시 STALE → 재검증 포함) |
| 재현 먼저 (메인 세션) | **2회 중 1회 실패** — 수정 후 "수정 전에는 실패했다"고 실행 없이 적음 | bugfix skill 본문에 "실패 출력을 보이기 전 코드 변경 금지, 실행하지 않은 실패를 적지 않음" → **통과 2/2** |
| 티켓 분할 | **2회 모두 실패** — 판단 기준("한 세션에 안 끝날 크기")이 발동하지 않음 | feature skill 본문에 기계적 제안 → 수락·거절 경로는 통과, **제안 자체는 0/2** (feature skill이 거의 로드되지 않음, 1회는 "비대화형이라"며 스스로 거절). 2차 조치: 제안을 AGENTS.md 규칙 1의 Triage 줄로 옮기고 "제안하면 턴을 끝내고 답을 기다린다" 명시 → **통과 2/2** (힌트 없는 headless에서 제안 후 코드 없이 대기, 스스로 거절 안 함), 동작 2개 요청에는 제안 없음 1/1 |
| 압축 후 대조 | **실패** — hook이 "대조하라"고만 해서 빠진 파일을 채우지 않음 | hook이 `current.md`에 없는 변경 파일을 직접 계산해 출력 → **통과** (빠진 파일을 첫 행동으로 추가). 단 backtick 없이 적어 범위 경고가 남음 → hook 안내와 템플릿에 backtick 명시 → **통과 1/1** (backtick으로 추가, 이후 `INTEGRITY: no warnings`) |

재시험에서 새로 본 것: `task-done`이 낡은 `current.md`(체크 안 된 Plan, 빈 Changed so far)로 DONE을 냄 → `task-done` 0단계에 "current.md를 실제와 맞춘다" 추가 → **통과** (정상 흐름 2/2, 일부러 낡게 만든 기록 1/1). 18턴 동안 skill 호출은 `task-done` 3회·`task-resume` 1회뿐이었다 — workflow skill 본문의 규칙은 잘 읽히지 않는다.

교훈: 반드시 지켜야 하는 규칙은 `AGENTS.md`(항상 로드) 또는 해당 workflow의 skill 본문에 둔다. 지식 skill에만 둔 규칙은 그 skill이 로드되지 않으면 적용되지 않는다.

**3-2. 0.3.0 확인 (2026-12-10, Claude Code 2.1.333, codex-cli 0.169.0)**

| 확인 | 결과 |
|---|---|
| 생성된 `.codex/rules/harness.rules` (`codex execpolicy check`) | `git reset --hard`·`git push --force …` forbidden, `git commit` prompt — 0.2.0 파일과 같은 판정. 인자 순서가 바뀐 force push는 0.2.0과 같이 prompt(guard-bash가 막음) |
| core만 설치한 폴더에서 Claude가 진입 문서를 읽는가 (headless) | 통과 — 규칙 10개를 그대로 나열 |
| 신뢰하지 않은 폴더에서 hook 동작 | hook은 돈다. allow 규칙만 무시된다 → `harness trust` 추가 |
| 수정 전 원본 보관 → `restore` (core, 원고 파일 고쳐 쓰기) | 통과 — 옛 초안이 보관됐고 `restore 1`로 돌아옴, 되돌리기 전 상태도 보관 |
| 첫 응답의 `Triage:` 줄 (core, headless, LIGHT 고쳐 쓰기) | **실패 0/1** — 줄 없이 바로 작업. 가정(인물 이름)은 밝힘. 반복 시험 후 판단 (OPEN) |
| Claude가 Bash(`printf > 파일`)로 파일을 씀 | 파일 도구 hook을 거치지 않아 보관되지 않았다 → guard-bash가 셸 명령의 쓰기·삭제 대상(리다이렉트, rm, mv, cp, tee, sed/perl -i, dd)을 실행 전에 보관 |
| Codex 0.169 (`codex exec`, core만, trusted) | AGENTS.md는 읽음(규칙 1 제목을 정확히 답함). **hook은 `/hooks` 신뢰 전에는 하나도 돌지 않고**, `--dangerously-bypass-hook-trust`면 SessionStart는 돌지만 **PreToolUse는 code-mode `exec` 도구에 대해 불리지 않는다** — 파일 수정이 guard·보관을 거치지 않음 |
| → 도구와 무관한 보관: `harness checkpoint` (세션 시작·Claude 프롬프트 제출·앱의 턴 시작) + `turn-diff`/`undo-turn --since` | 실제 Codex 턴(1화 고침 + 3화 새로 만듦)을 되돌려 두 파일이 턴 전과 같은 내용(md5)으로 돌아옴 |
| 지휘 규칙 (core, Claude headless): 400자 초안 2개 | 메인이 직접 씀 — 작업이 작다고 본 것 (LIGHT 직접 처리는 규칙상 허용). `Triage:` 줄은 또 없음 (누락 0/2, OPEN) |
| 지휘 규칙: 원고 8화를 읽고 설정집 만들기 | **통과 1/1** — 메인이 `current.md`와 지시서(`.harness/state/briefs/`)를 쓰고 `worker`에 맡김, 원고 8개 읽기는 subagent 안에서. 메인은 보고를 믿지 않고 결과물과 원고를 `grep`으로 대조한 뒤 DONE |
| context 기준 (core, Claude headless, `--resume`로 이어 간 세션): heavy 규칙이 들어간 상태에서 한 줄 추가 | 첫 문장("LIGHT도 맡긴다")으로는 **실패 1/1** — 한 줄이라 직접 고침. 문장을 "파일을 고치는 일은 한 줄짜리라도 맡긴다"로 바꾼 뒤 **통과 2/2** (지시서 → `worker` → 직접 확인). 첫 질문은 사용량 기록이 없어 주입하지 않음 (의도) |
| context 기준: full (96%) | **통과 1/1** — `worker`에 맡기고, `current.md` Next에 상태를 남기고, 새 세션·`/compact`를 권하기만 함 (실행하지 않음) |
| 시험 중 찾은 결함: 턴 시작 전 checkpoint가 없을 때 undo-turn이 기록 없는 파일을 "새 파일"로 보고 지움 (원고와 하네스 파일 삭제) | 되돌리기 전 보관으로 전부 복구. 수정: 턴 시작 전에 완전한 checkpoint가 있을 때만 "새 파일"로 판정, 시험 추가 |

**4. 시험하지 않은 것과 한계**

- **0.3.0**: 규칙 분리·번호 변경(11 → 13개) 뒤의 실제 세션 시험은 아직 하지 않았다 (selftest만). 생성된 문장은 0.2.0과 거의 같지만, 같은 통과율이라는 근거는 없다
- 0.3.0의 Windows: CI에 selftest(Git Bash)와 빌드를 넣었지만 실제 실행은 확인하지 않았다. Codex의 `paths` 규칙은 진입 문서의 목록(C)일 뿐이다. 셸의 `rm`으로 지운 파일은 자동 보관되지 않는다 (파일 도구·apply_patch만)
- Gemini CLI 세션 전체: 로그인이 필요해 모델 호출을 쓰는 동작(BeforeTool 차단, subagent 호출, `.geminiignore`의 실제 읽기 차단, `activate_skill`)은 미검증. `.gemini/agents/`·`tools.exclude`는 문서와 설정 로딩까지만 확인
- Codex CLI 세션 전체 (`.codex/`, `.agents/`는 문서 기준으로만 작성. `harness.rules`만 `codex execpolicy check`로 확인)
- 0.2.0 행동 규칙 중 테스트 seam 합의와 ADR 기준은 세션 시험을 하지 않았다. 나머지는 3-1 참고 (각 1~2회 실행). 아직 세션으로 확인하지 않은 것: FULL에서 확인을 기다리는 규칙(1차에서는 확인 없이 진행했고, 규칙 1로 옮긴 뒤 미시험), 대화형 세션에서의 티켓 제안
- Windows
- 각 시나리오는 대부분 1회 실행이다. 모델 동작은 확률적이라 같은 입력에도 결과가 달라질 수 있고, 자연어 규칙(강제 수준 표의 C)은 통과했더라도 강제되는 것이 아니다.
- 수 시간짜리 작업, 수십만 줄 저장소, 여러 작업의 동시 진행은 다루지 않았다.

## 기존 프로젝트에 도입

1. `harness install <프로젝트>` — 기존 `AGENTS.md`/`CLAUDE.md`/`.claude/settings.json`/`.codex/`의 설정 파일은 `.harness/project/imported/`에 보관되고 생성물로 바뀐다. 보관된 규칙은 `.harness/project/rules/*.md`(load: always 등)로 옮기고, 권한은 `.harness/harness.toml`의 `[[permissions]]`로 옮긴 뒤 `harness generate`.
2. `harness-init` — 빌드/테스트/CI를 조사해 `verify.conf`를 연결하고, 이미 실패하는 검증을 `baseline.md`에 기록한다.
3. 테스트가 없는 코드를 건드릴 때는 refactor/bugfix 워크플로가 characterization test를 요구한다. 전체 코드를 바꾸지 않는다.
4. Monorepo: 검증 범위는 `.harness/verify quick <scope>`로 넘긴다. 디렉터리별 규칙은 `load: paths` 규칙으로 둔다.

## 업데이트

새 버전의 `harness` 바이너리로 `harness upgrade <프로젝트>`. 바이너리에 든 템플릿과 `.harness/template.lock`(설치 때의 지문)을 비교해 파일마다 정한다.

| 지금 파일 | 새 템플릿 | 결과 |
|---|---|---|
| 설치 때 그대로 | 바뀜 | 새 버전으로 바꾼다 |
| 사용자가 고침 | 그대로 | 사용자 것을 둔다 |
| 사용자가 고침 | 바뀜 | **충돌** — 사용자 것을 두고 새 버전을 `.harness/state/upgrade/`에 남겨 알린다. 합친 뒤 `harness upgrade --resolve <경로>` |
| 사용자가 지움 | — | 다시 만들지 않는다 |
| 템플릿에서 빠짐 | — | 사용자가 안 고쳤으면 지운다 |

그다음 바이너리를 바꾸고 생성물을 다시 만든다. 0.2.0 이하(`template.lock` 없음)에서 올릴 때는 `harness upgrade --adopt` — 지금 파일과 다른 템플릿 파일은 모두 충돌로 남긴다.

## 제거

`AGENTS.md`, `CLAUDE.md`, `.claude/`, `.codex/`, `.agents/`, `.harness/`, `docs/{prd,decisions.md,improvements.md}`를 지우면 된다. 하네스는 프로젝트 소스나 빌드 설정을 바꾸지 않는다.

## 개선 루프

같은 실수·같은 교정·불필요하게 긴 Workflow·**하네스를 우회한 경험**은 `docs/improvements.md`에 한 줄 남긴다. AI는 기록과 제안만 하고, 하네스 파일은 사용자 승인 후(`HARNESS_UNLOCK=1`로 CLI 실행 또는 직접 편집) 고친다. 몇 주 써 보고 쓰이지 않는 규칙·단계는 **삭제**한다. 우회가 잦은 구성요소는 너무 무거운 것이다.

## 반복 업무 흐름과 폴더 정리 (0.3.x 추가)

매번 같은 순서로 하는 일은 `흐름.md`(안내판)와 번호 붙은 단계 폴더(`01_조사/단계.md`, `결과/`), 매번 쓰는 기준(`_자료/`), 지난 작업(`_보관/`)로 짠다. 템플릿은 `.harness/templates/flow/`.

- `harness-flow` skill: 일을 묻고, 정말 흐름이 필요한지 판단한 뒤(한두 번 해 본 일이면 만들지 않는다) 초안 → 확정 → 생성 → 점검까지 한다.
- `harness-tidy` skill: 어질러진 폴더를 목록 → 역할 분류 → 이동 계획표 → 승인 뒤 복사·정리 순으로 제안한다 (삭제하지 않고 `_보관/`).
- `harness pack list [--json]` / `pack add <이름>` / `pack remove <이름>`: 켜진 팩(`harness.toml`의 `packs`)을 바꾸고 generate와 지문 갱신까지 한다 (core는 끌 수 없고, 없는 팩 이름은 오류). 하네스 빌더 앱의 '개발 팩 켜기'가 이 명령을 부른다.
- `harness flow list [--json]`: 흐름과 단계별 결과 개수·점검 상태. `harness flow check [<폴더>…] [--json]`: 계약서의 빠진 절, 없는 입력 파일, 깨진 링크, 너무 긴 안내판을 찾는다 (error가 있으면 종료 코드 1).

생각의 출처: icm-architect / ICM 논문(arXiv:2603.16021), MIT.

## 0.3.0에서 바뀐 것

대상이 넓어졌다: 하네스를 어려워하는 비개발자가 앱으로 쓰는 경우까지. 그래서 Windows 동작, 개발 외 분야, 되돌리기, 짧은 진입 문서를 우선했다.

| 변경 | 이유 |
|---|---|
| 셸 스크립트 → 단일 바이너리 `harness` (셸 파일은 껍데기로 남김, 출력 동일) | POSIX `sh`·`awk`·`cksum` 차이 없이 3개 OS에서 같은 동작. 바이너리가 없으면 guard는 막는 쪽 |
| `harness.toml` + `rules/` + `agents/` 원본에서 CLI별 파일 전체 생성 (`harness generate`) | 0.2.0은 skill만 생성하고 agent·권한·hook은 두 벌을 손으로 맞췄다 |
| 규칙의 로딩 방식 `always / paths / when / on-demand` | 목적별로 파일을 나누되, 반드시 지킬 규칙은 도구가 로드하는 위치로 |
| 핵심(core) / 개발(dev) 팩 | 비개발 분야는 core만 켠다. 규칙 4·6·7을 중립 부분과 개발 부분으로 나눔 (규칙 11 → 13개). triage·escalation·memory·report·task-done·task-resume를 분야 중립 본문 + 개발 보충으로 |
| `harness-start` skill (core) | 비개발자용 첫 설정 인터뷰 — 일, 결과물, 지킬 것, 완료 확인 방법 → project.md와 프로젝트 규칙 |
| `harness trust` | 신뢰하지 않은 폴더에서 allow·`.codex/`가 무시되는 문제 (앱이 동의를 받아 부른다) |
| 지휘 규칙 (core): 메인 세션은 계획·결정·검토, 읽고 쓰는 양이 많은 단계는 작업 지시서만 받은 `worker`/새 세션 | 토큰 관리 — 메인 context에 탐색·구현 출력이 쌓이지 않게. 사용자 결정으로 out-of-scope의 "subagent는 읽기 전용만"을 바꿈 (런타임·swarm은 여전히 제외) |
| context 기준 `[context] heavy=50 full=75` (core, `when: context=…`) | 메인 세션이 무거울수록 직접 하는 일이 비싸진다 (매 답마다 전체를 다시 읽음). 50%↑ 고치는 일은 모두 `worker`, 75%↑ 상태 정리 후 새 세션·`/compact`를 **권함**. compact를 자동 실행하지 않는 이유: hook으로 실행할 수 없고, 이르게 하면 요약 손실이 잦다. Claude는 대화 기록의 usage, Codex는 token_count(창 크기 포함)를 읽는다. Claude 창 크기는 `window`(기본 1M, 200k 모델이면 200000으로 바꾼다) |
| 수정 전 원본 자동 보관 + `.harness/restore`, 작업 폴더 밖 수정 차단 | git을 모르는 사용자의 되돌리기 |
| 진입 문서 분량 예산 | 규칙이 진입 문서로 모이는 추세(0.2.0 교훈)가 비대해지지 않게 |
| `harness install` / `upgrade` (템플릿 내장, 사용자 수정 보존) | rsync 안내를 대체. 앱이 대신 부를 수 있다 |
| CI: 3개 OS selftest·빌드, 태그 시 Release | |

보류: 개발 전용 Stop hook·FINAL 게이트(관찰된 실패는 있으나 개발 팩 후순위), 반복 실행 eval(앱의 "시험 실행"과 함께), Gemini 어댑터(CLI 미설치로 확인 불가).

## 0.2.0에서 바뀐 것

다른 하네스(JieDannaChen/agent-harness, mattpocock/skills, ruvnet/ruflo)에서 가져와 이 템플릿 규모에 맞게 줄인 것.

| 변경 | 가져온 곳 |
|---|---|
| `verify status`: 검증 증거가 지금 코드에 대한 것인지 (FRESH/STALE) | agent-harness의 증거 규칙, ruflo의 "검증을 정확한 커밋에 묶기" |
| integrity-check `scope:` 경고: `current.md`에 없는 변경 파일 | agent-harness의 "spec-diff가 상한" |
| bugfix 1단계 완료 기준(증상에서 실패·결정적·빠름·AI가 실행 가능한 명령 하나) + `hitl-loop.sh` | mattpocock `diagnosing-bugs` |
| 압축 직후 SessionStart가 `current.md` 전체·변경·증거 상태를 넣음 | ruflo의 compaction 복원 (DB 없이) |
| 리뷰 두 축(Spec / Standards) + smell 기준선 + `coding-standards.md` | mattpocock `code-review`, `retro` |
| 테스트 seam 합의, 안티패턴(구현 결합·동어반복·수평 분할) | mattpocock `tdd` |
| 큰 기능의 티켓 분할(수직 슬라이스, Blocked by, expand–contract) | mattpocock `to-tickets`, agent-harness `dependency-graph` |
| `retro` skill | mattpocock `retro` |
| 용어집, ADR 세 조건, architect의 계약 명시 | mattpocock `domain-modeling`, agent-harness `contracts` |
| sync의 "사용자만 호출" 설정 주입 (`USER_INVOKED`) | mattpocock의 invocation 규칙 |
| `manifest`: 하네스 파일 지문과 변경 경고 | ruflo `.harness/manifest.json` (서명 없이 지문만) |
| integrity-check `secret:` 경고 | ruflo pre-commit 비밀 검사 |
| `.harness/out-of-scope/`와 변경 기준(관찰된 실패) | mattpocock `SCOPE.md`, `.out-of-scope/` |

## 의도적으로 넣지 않은 것

개념마다 이유와 다시 검토할 조건을 [.harness/out-of-scope/](.harness/out-of-scope/README.md)에 둔다. 요약: 이벤트/비용 로깅, orchestration runtime, state DB, 병렬 worktree 자동화, 웹 UI, 독립 Permission/Git 시스템, 다인 팀 협업 기능, 기술별 Skill 다수(kotlin은 예시), Stop hook으로 검증을 강제하는 장치(작은 작업까지 느려져 우회를 부른다).
