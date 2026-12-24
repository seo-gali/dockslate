# 설계 결정

현재 코드의 중요한 결정과 이유를 기록한다. 주석 정리로 옮긴 과거 결정과 새 기능의 결정을 함께 관리하며, 각 기록이 배포 완료나 실제 실행 검증을 뜻하지는 않는다.

| 기록 | 내용 |
| --- | --- |
| [0001](0001-process-and-pipe-lifetimes.md) | 프로세스·파이프·소유권과 제한 시간 |
| [0002](0002-desktop-migration-boundaries.md) | 폐기: Desktop 원본 조회·정상 중지·볼륨 helper |
| [0003](0003-installer-and-runtime-readiness.md) | 업그레이드·PATH·systemd 준비·셸 지시문 |
| [0004](0004-query-ui-and-verification-contracts.md) | 조회 데이터·선택적 설정·음성 타입 검사 |
| [0005](0005-packaging-and-workflow-pins.md) | 동봉 문서·고지 주소·CI의 정확한 실행 SHA |
| [0006](0006-migration-progress-and-image-references.md) | 가져오기 분할 처리·완료 기록·다중 태그 삭제 |
| [0007](0007-install-update-and-removal.md) | 설치·업데이트의 데이터 유지와 승인된 완전 삭제 |
| [0008](0008-runtime-reinstallation.md) | 손상된 전용 엔진의 승인된 초기화와 재설치 |
| [0009](0009-resource-selection-and-table-layout.md) | 볼륨·네트워크 선택 삭제와 표 갱신 비용 감소 |
| [0010](0010-compose-project-import.md) | Compose 이름 보존·환경 파일 선택·구성 읽기 승인 |
| [0011](0011-windows-host-port-publishing.md) | WSL NAT 포트 전달과 Windows 방화벽 승인 |
| [0012](0012-registry-transfer-and-session-lifetimes.md) | 레지스트리 로그인·전송·프로젝트 삭제·터미널 종료 |
| [0013](0013-window-placement.md) | 창 위치와 크기 저장·복원 |
| [0014](0014-ui-primitives-and-mock-e2e.md) | 공용 팝업·메뉴·탭, docker·compose 모듈 분리, 모의 E2E |

[원문별 분류](../results/comment-review.json) · [열린 구현 이슈](../issues/tray-probe-private-messages.md)
