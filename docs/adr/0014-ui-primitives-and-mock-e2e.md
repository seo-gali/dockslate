# 공용 UI 부품, 모듈 경계, 모의 백엔드 E2E

화면마다 따로 짠 팝업·탭·메뉴가 포커스, Escape, 닫힘 처리를 다르게 했고 화면 동작을 자동으로 확인할 방법이 없었다.

- 팝업은 [Modal](../../src/ui/Modal.tsx)의 네이티브 `<dialog>`, 메뉴는 [Menu](../../src/ui/Menu.tsx)의 popover, 탭은 [Tabs](../../src/ui/Tabs.tsx)를 쓴다. 최상위 계층, 바깥 입력 차단, 바깥 누름 닫기는 브라우저에 맡긴다.
- React는 팝업을 즉시 제거하므로 닫힘 움직임은 입력을 받지 않는 복제본에서 재생한다.
- Escape의 `keydown`을 막는다. 막지 않으면 Chromium이 작업 중인 팝업을 두 번째 Escape에 강제로 닫는다.
- 누름 반응은 지연 없이, 해제만 전환한다. `prefers-reduced-motion`에서는 움직임을 끈다.
- 표의 작업 열은 오른쪽에 고정한다. 언어와 글자 크기에 따라 열 최소 너비 합이 창보다 커져도 작업 버튼이 가려지지 않게 한다.
- Docker와 Compose 백엔드는 [docker](../../src-tauri/src/docker/mod.rs)·[compose](../../src-tauri/src/compose/mod.rs) 모듈 아래 책임별 파일로 나누고 호출 경로를 유지한다.
- [E2E](../../scripts/e2e-ui.mjs)(`corepack pnpm run build` 후 `corepack pnpm run e2e`)는 Chrome과 모의 IPC로 화면 동작을 확인한다. 실제 엔진과 WebView2는 확인하지 않으며 `verify-*` 검증을 대신하지 않는다.
