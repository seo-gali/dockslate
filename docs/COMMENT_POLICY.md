# 코드 주석 정리

직접 관리하는 앱·스크립트·설정의 설명 주석을 추가하지 않는다. 이름과 구조로 동작을 표현하고, 코드만으로 알 수 없는 중요한 결정은 [ADR](adr/README.md)에 남긴다. 라이선스 원문·타사 자료·생성물·문서 속 예제 문자열은 이 정책의 삭제 대상이 아니다.

## 분류와 처리

| 분류 | 판단 | 처리 |
| --- | --- | --- |
| Tautology | 바로 옆 코드가 이미 표현하는 내용 | 삭제 |
| Stale | 현재 구현과 맞지 않는 내용 | 삭제 |
| Excuse | 취약한 구현을 유지하게 만드는 변명 | 삭제하고 구체적인 개선 이슈 작성 |
| Decision Record | 코드만으로 이해하기 어려운 중요한 선택 | ADR로 이동 |

단순히 `shortcut`이라는 단어가 있다고 Excuse로 분류하지 않는다. 실제 제한과 호출 관계를 확인한다. 예를 들어 느린 창 때문에 설치를 무한정 기다리지 않는 시간 예산은 보존할 결정이고, 검사 도구가 라이브러리의 비공개 메시지 번호에 묶인 것은 개선할 대상이다.

## 검사와 ratchet

검사 범위와 언어별 처리 방식은 [주석 검사기](../scripts/comment-policy.mjs)에 있다. 새 코드 언어를 도입하면 검사 범위와 해당 언어 검사를 함께 확장한다.

기존 예외는 `scripts/comment-baseline.json`에 파일·내용·뒤따르는 코드의 지문과 개수로 고정한다. 같은 개수의 다른 주석으로 바꿔도 실패한다. 삭제는 허용하고 `node scripts/check-comments.mjs --ratchet`으로 기준선을 줄인다. 이 명령으로 새 주석을 기준선에 추가할 수 없다. `corepack pnpm run check`와 소스 CI에서 같은 검사를 실행한다.

실행·컴파일 지시문은 [기준선](../scripts/comment-baseline.json)에서 찾는다. 설명을 ADR에 옮길 때도 실행 방식과 음성 타입 검사를 보존한다. 새 지시문에는 기능적 필요와 기준선 변경 근거를 기록한다.

`node scripts/check-comments.mjs --inventory`로 현재 목록을 JSON으로 얻는다. 정리 전 전체 분류·원문·이동 위치·줄 수는 [검토 기록](results/comment-review.json), 남은 구현 과제는 [트레이 검사 이슈](issues/tray-probe-private-messages.md)에 기록한다.
