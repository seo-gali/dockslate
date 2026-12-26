# Codex 인수인계

작성일 2026-12-26 · 기준 커밋 `d528dad` · 버전 0.1.38

저장소 규칙은 [AGENTS.md](../AGENTS.md)가 우선합니다. 이 문서는 넘기는 시점의 상태만 담습니다.

## 현재 상태

- 진행 중인 작업은 없습니다. 작성 직전 작업 트리는 깨끗했고 `main`은 로컬에 있는 `origin/main`과 같았습니다. 이 문서는 커밋하지 않았습니다.
- 0.1.38을 미서명 개발판으로 공개했습니다. [릴리스 노트](releases/v0.1.38.md), [제작·게시 기록](results/release-0.1.38.json)
- 0.1.38의 주 변경은 화면 재설계, 백엔드 모듈 분리, 모의 백엔드 E2E 추가입니다(`d3ab876`). 구조 결정은 [ADR 0014](adr/0014-ui-primitives-and-mock-e2e.md)에 있습니다.
- 다음 작업은 정해진 것이 없습니다. 사용자 요청을 받아 진행합니다.

## 이번 인수인계에서 확인한 결과

| 명령 | 결과 |
| --- | --- |
| `corepack pnpm run check` | 통과, 테스트 65개 |
| `corepack pnpm run build` | 통과 |
| `corepack pnpm run e2e` | 14/14 통과 |

Rust 검사(`check:windows`)와 실제 엔진 검증은 이번에 실행하지 않았습니다.

## 남은 일과 위험

1. **백신 탐지.** `DockSlate.exe`는 Microsoft `Trojan:Win32/Wacatac.B!ml`, 포터블 ZIP과 `bin/docker.exe`는 Bkav Pro 탐지 1건이 있습니다. 오탐으로 확정하지 않았고, 0.1.38의 해당 SHA-256에만 공개 승인을 받았습니다. 새 빌드는 다시 검사하고 다시 승인받아야 합니다. [검사 기록](results/virustotal-0.1.38.json)
2. **재설계 뒤 실제 엔진 미검증.** 읽기 전용 검증과 화면 탐색만 했고 시작·중지·삭제·빌드 흐름은 확인하지 않았습니다. [배포 점검](results/production-readiness.md)
3. **`scripts/verify-*.mjs` 미실행.** 재설계에서 글자 버튼이 아이콘 버튼으로 바뀌어 화면 선택자가 맞지 않을 수 있습니다(실행해 확인하지 않음). 데이터를 바꾸는 스크립트는 격리 데이터와 승인이 필요합니다.
4. **실제 환경 미확인 항목.** [남은 실제 확인](REQUEST_STATUS.md#남은-실제-확인)
5. **열린 부채.** [트레이 검사의 비공개 메시지 의존](issues/tray-probe-private-messages.md) (GitHub #2, 원격 상태는 확인하지 않음)
6. **코드 서명·롤백.** 서명은 없고 롤백 실연은 하지 않았습니다.

## 작업 환경

- Windows 11, PowerShell. 명령 목록은 [개발·빌드](DEVELOPMENT.md)에 있습니다.
- E2E는 `build` 다음에 `e2e` 순서로 실행합니다. Chrome과 모의 IPC를 쓰며 WebView2와 실제 엔진은 확인하지 않습니다.
- `.tools` Rust에서 파일 접근 오류가 나면 `-UseSystemRust`를 씁니다.
- `gh` CLI는 설치되어 있지 않습니다. 릴리스 절차는 [GitHub 릴리스 자동화](DEVELOPMENT.md#github-릴리스-자동화)를 따릅니다.
- `git worktree list`에 옛 경로 `D:/01_Programming/08_AI/REA/...`의 워크트리가 `prunable`로 남아 있습니다. 로컬 브랜치 `docs/agent-instructions`, `build/installer`와 함께 요청 없이 정리하지 않습니다.
- `.analysis/`, `downloads/`, `media/`, `.tools/`는 대부분 Git 추적 대상이 아닙니다. 조사 원본과 이전 패키지가 있으므로 지우지 않습니다.

## 사용자 작업 방식

Codex가 읽지 않는 Claude 전역 지침 중 이 저장소 작업에 필요한 것입니다.

- 응답은 한국어로 합니다.
- 요청받으면 구현부터 검증까지 마칩니다. 요청에 없는 기능·리팩터링·설정 변경은 하지 않습니다.
- 유닛 테스트를 새로 작성하지 않고 E2E로 검증합니다. 기존 검사는 그대로 실행합니다.
- 패키지 관리는 `pnpm`만 씁니다.
- 같은 검증은 최대 3번까지 돌립니다. 실행하지 않은 검사를 통과로 보고하지 않습니다.
- 커밋·푸시·배포는 요청받았을 때만 합니다.
- 완료 보고에는 변경 파일, 실행한 명령과 결과, 실패와 재실행, 미확인 항목을 적습니다.
