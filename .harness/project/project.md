# Project Info (프로젝트 소유 — `harness-start`로 채운다. 개발 프로젝트는 이어서 `harness-init`)

## 식별
- Name: <TODO>
- 한 줄 설명: <TODO>
- 분야: <예: 웹소설 집필 | 논문 정리 | 쇼핑몰 고객 응대 | 회계 정리 | 소프트웨어 개발>

## 결과물
- 형태: <예: 회차별 원고(.md) | 월별 정산 표(.xlsx) | 앱 코드>
- 위치: <예: `원고/` — backtick 경로>

## 완료 확인 방법 (task-done이 실행·점검한다)
- <예: 분량 4,000~5,500자 | 표 합계가 원본 합계와 같다 | 맞춤법 검사 통과>

## 위험 신호 (하나라도 있으면 FULL — 계획을 보여 주고 기다린다)
- <예: 독자에게 공개되는 글 게시 | 고객에게 보내는 메일 | 원본 데이터 삭제>

## 프로젝트 고유 규칙 (보기만 해서는 알 수 없는 것만. 반드시 지킬 것은 `.harness/project/rules/*.md`로)
- <예: 등장인물 이름은 설정집(`설정/인물.md`)을 따른다>

---
## 개발 팩 (소프트웨어 개발일 때만)
### 기술
- 언어/프레임워크: <예: Kotlin, Spring Boot>
- 모듈 구조: <단일 | 멀티 모듈 | monorepo — 경로 나열>

### 검증
- 진입점: `.harness/verify quick|full [scope]` (설정: [verify.conf](verify.conf))
- 알려진 baseline 실패: [baseline.md](baseline.md)

### 활성 Skill
- 사용: coding, testing, reviewing, git-rules
- 미사용(삭제 후보): kotlin — 쓰지 않는 skill은 `.harness/sync --remove <name>`으로 지운다
- 프로젝트 전용 Skill: (없음) — 추가하면 `.harness/project/skills/<name>/SKILL.md`(frontmatter: `name`, `description`)를 만들고 `.harness/sync`를 실행한다.

### 보호 대상 (운영 환경)
- <예: prod DB 호스트명, 운영 클라우드 프로필. guard-bash.sh의 PROD_PATTERN에도 추가>
