#!/bin/sh
# 0.3.0: 실제 동작은 harness 바이너리에 있다 (tools/harness). 답을 끝내기 전 이번에 바뀐 결과물을 코드로 점검한다 (합계·날짜·분량 등).
HARNESS_ROOT=$(cd "$(dirname "$0")/../.." && pwd) || exit 2
. "$HARNESS_ROOT/.harness/lib/bin.sh"
harness_exec 0 hook check-stop "$@"
