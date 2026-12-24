# GitHub Pages

[공개 다운로드 페이지](https://seo-gali.github.io/dockslate/)

## 원본과 게시 설정

| 원본 | 역할 |
| --- | --- |
| `site/index.html` · `site/styles.css` · `site/main.js` | 다운로드 페이지와 정적 자산 |
| `site/guide.html` | 웹사이트와 앱·배포 패키지에 동봉하는 사용 안내 |
| `site/404.html` · `site/google474f5421d7424578.html` | 오류 화면과 Google 소유권 확인 파일 |
| `site/release.json` · `docs/results/public-distribution-<version>.json` | 공개 버전, 자산 크기와 SHA-256, 검사 기록 |
| `docs/downloads/` | 예전 패키지가 사용하는 고지 ZIP과 고지 스냅샷 |
| `scripts/build-site.mjs` | 공개 자산 검증, HTML·Sitemap·robots와 `site-dist/` 생성 |

저장소의 **Settings → Pages → Build and deployment → Source**는 **GitHub Actions**를 사용합니다. [Pages workflow](../.github/workflows/pages.yml)는 `main`의 사이트 원본·빌드 스크립트·공개 영수증·다운로드·고지 관련 경로가 바뀌거나 수동 실행할 때 시작합니다. 적용 경로는 workflow의 `paths`에서 확인하세요. 설치 파일 제작과 Release 게시는 [릴리스 자동화](DEVELOPMENT.md#github-릴리스-자동화)에서 진행합니다.

## 빌드와 미리보기

```powershell
corepack pnpm run build:site
```

`site/release.json`의 공개 버전과 공개 영수증을 대조합니다. 로컬 파일, 영수증의 고정 Git 객체 또는 해당 GitHub Release에서 확보한 EXE·포터블 ZIP·고지 ZIP을 크기와 SHA-256으로 확인하고 `SHA256SUMS.txt`와 비교합니다. 불일치하면 기존 출력을 교체하기 전에 중단합니다. 생성된 `site-dist/index.html`을 열어 미리 볼 수 있습니다.

현재 다운로드 버튼은 [GitHub Release](https://github.com/seo-gali/dockslate/releases/tag/v0.1.38)의 첨부 파일로 연결합니다. 호환성을 위해 사이트의 `downloads/`에도 현재 파일과 체크섬을 제공합니다. `docs/downloads/`의 기존 고지 ZIP은 원본을 다시 압축하지 않고 `downloads/`와 `docs/downloads/` 두 경로에 복사합니다.

## 공개 파일과 검사 상태

게시 여부, 파일 이름·크기·SHA-256과 검사 결과는 버전별 영수증을 기준으로 확인합니다. 설치 EXE의 완료된 검사는 탐지 0건이어야 합니다. 내부 앱이나 포터블 ZIP의 탐지가 있을 때는 정확한 파일 해시·업체·탐지 건수별 승인과 개발판 표시가 필요합니다. 검사 미완료 공개도 별도 승인을 기록하며, EXE·ZIP·내부 앱·CLI 네 파일의 이름·크기·해시가 승인 기록과 일치해야 합니다. [검사 조건 구현](../scripts/release-assets.mjs)

현재 공개판 0.1.38는 미서명 개발판입니다. 다운로드 카드에는 백신 검사 기록 공개 상태와 진행 기록을 표시합니다. 서명과 검사 현황은 [서명 상태](results/code-signing.md)와 [공개 파일 검증](results/public-distribution-0.1.38.json)에서 확인할 수 있습니다.

## 검색 색인

- [Sitemap](https://seo-gali.github.io/dockslate/sitemap.xml)에는 공개 홈페이지와 안내서의 대표 URL을 넣습니다. 빌드는 공개 페이지의 `noindex`와 자동 이동을 검사합니다.
- 호스트 검색 정책은 `https://seo-gali.github.io/robots.txt`를 기준으로 적용됩니다. 빌드하는 `/dockslate/robots.txt`는 프로젝트 경로에 있습니다.
- Search Console에서 Sitemap을 제출하려면 `https://seo-gali.github.io/dockslate/` 속성을 사용합니다.

## 검증 기록

현재 공개판의 파일·링크·이전 고지 주소 검증은 [구현과 검증 상태](REQUEST_STATUS.md#현재-공개-파일)에서 확인할 수 있습니다. [로컬 사이트 검사](results/pages-e2e.json)와 [안내서 검사](results/guide-delivery-e2e.json)는 각 기록의 실행 날짜와 대상 파일에 해당합니다.
