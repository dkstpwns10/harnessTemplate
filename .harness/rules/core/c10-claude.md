---
load: always
kind: section
targets: [claude]
---
- 권한 규칙과 Hook은 `.claude/settings.json`에 있다 (`.harness/harness.toml`에서 생성). 개인 설정은 `.claude/settings.local.json`, 개인 지침은 `CLAUDE.local.md`에 둔다 (둘 다 git 제외). Claude Code 권한 규칙은 `!` 예외를 못 써서 `.env.example`도 `.env.*`에 걸려 읽을 수 없다 — 필요하면 사용자에게 내용을 붙여 달라고 한다.
