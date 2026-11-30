# GitHub 개인키 저장 점검

2026-11-30 · `seo-gali/dockslate`와 로컬에 있는 Git refs만 확인했다. 다른 저장소·서버·개인 SSH 폴더의 전체 감사가 아니다. [기계 판독 기록](github-key-storage-audit-20261130.json).

- `node scripts/check-secrets.mjs --history`: 종료 0. 직접 관리하는 텍스트 545개와 과거 추가 행 134,667개에서 등록된 비밀·개인키 패턴 0건. 바이너리·타사 원본·Git 제외 파일은 범위 밖이다.
- 현재 workflow에는 저장된 SSH·개인키 시크릿 참조가 없다. workflow 이력에서 확인한 명시적 자격 참조는 `github.token`이며 SSH 개인키 참조가 아니다. 과거 관리 파일 이름 중 `id_rsa`·`id_ed25519`·PEM·KEY·PFX·P12 등 키 형태 이름은 0개다.
- 저장소 Secrets, `github-pages` 환경 Secrets, 배포키 목록은 인증 없는 조회가 각각 HTTP 401로 거절됐다. **설정에 저장된 키가 0개라는 뜻이 아니다.** 공개 환경 목록에서는 `github-pages`만 확인했다.
- 도구 브라우저에서도 설정 페이지를 조회했으나 HTTP 404와 `Sign in` 링크가 표시됐다. 로그인된 설정 목록을 읽은 결과가 아니며 저장된 시크릿 유무는 계속 미확인이다.
- 개인키 값·로컬 자격 증명을 추출하거나 출력하지 않았고 GitHub 시크릿·키를 만들거나 삭제하지 않았다. GitHub 연결 제안은 설치·인증 완료로 취급하지 않는다.

남은 확인은 인증된 권한으로 저장소·환경 Secrets의 이름과 개수를 확인하는 것이다. [GitHub 공식 문서](https://docs.github.com/en/rest/actions/secrets#list-repository-secrets)에 따르면 이 API는 Secrets 읽기 권한이 필요하며 비밀값을 반환하지 않는다. 목록이 있더라도 이름만으로 내용·유출 여부를 확정하지 않는다. 실제 키가 확인되면 사용처와 영향을 먼저 확인하고 별도로 폐기·교체한다.
