---
load: always
kind: rule
---
**비밀 정보**: `.env`, key, token은 읽어서 출력·기록·커밋하지 않는다. 필요한 값은 존재 여부와 이름만 다룬다. (Claude Code 권한 규칙은 `!` 예외를 못 써서 `.env.example`도 `.env.*`에 걸려 읽을 수 없다 — 필요하면 사용자에게 내용을 붙여 달라고 한다.)
