---
load: always
kind: section
---
## 상태와 문서 위치

- 진행 중 작업 상태: `.harness/state/current.md` (개인용, git 제외). 세션 시작 시 있으면 먼저 읽고, 단계가 바뀌거나 멈출 때 갱신한다.
- 프로젝트 사실은 CLI 자체 메모리가 아니라 작업 폴더의 파일에 남긴다.
