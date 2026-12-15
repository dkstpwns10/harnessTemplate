#!/bin/sh
# 0.3.0: 실제 동작은 harness 바이너리에 있다 (tools/harness). 원본 문서(PDF·엑셀·워드·한글) 대신 .harness/text/ 의 텍스트를 읽게 한다.
HARNESS_ROOT=$(cd "$(dirname "$0")/../.." && pwd) || exit 2
. "$HARNESS_ROOT/.harness/lib/bin.sh"
harness_exec 0 hook guard-read "$@"
