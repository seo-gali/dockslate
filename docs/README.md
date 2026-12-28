# 문서 안내

## 사용하기

| 찾는 내용 | 문서 |
| --- | --- |
| 다운로드·설치·프로젝트 소개 | [README](../README.md) · [공식 다운로드](https://seo-gali.github.io/dockslate/) |
| 업데이트·제거·Compose 재빌드·Windows 포트·CLI | [사용 안내](USER_GUIDE.md) |
| 이미지 빌드부터 컨테이너 실행까지 직접 해보기 | [Node.js 예제](../examples/basic-web/README.md) |
| 지원 범위와 실제로 확인한 동작 | [구현과 검증 상태](REQUEST_STATUS.md) |
| Docker Desktop 가져오기 기능의 제거 이력 | [이전 기능 안내](MIGRATION.md) |

## 개발과 배포

| 찾는 내용 | 문서 |
| --- | --- |
| 검사·로컬 패키징·GitHub 릴리스 자동화 | [개발·빌드](DEVELOPMENT.md) |
| 사이트 생성·다운로드 링크·이전 고지 주소 | [GitHub Pages](PAGES.md) |
| 구현의 결정 이유 | [ADR](adr/README.md) |
| 배포 파일의 서명·백신 검사와 타사 고지 | [서명 상태](results/code-signing.md) · [라이선스 자료](../licenses/README.md) |

## 현재 배포와 검증 상태

현재 공개 배포본은 **0.1.39 미서명 개발판 · 백신 검사 기록 공개**입니다. [공개 버전 설정](../site/release.json)이 홈페이지의 버전과 다운로드 정보를 결정합니다.

| 기록 | 확인 범위 |
| --- | --- |
| [0.1.39 공개·파일 대조](results/public-distribution-0.1.39.json) · [제작·검사](results/release-0.1.39.json) | Windows 배포 파일 |
| [0.1.38 공개·파일 대조](results/public-distribution-0.1.38.json) · [제작·검사](results/release-0.1.38.json) | Windows 배포 파일 |
| [0.1.37 공개·파일 대조](results/public-distribution-0.1.37.json) · [제작·검사](results/release-0.1.37.json) | Windows 배포 파일 |
| [0.1.36 공개·파일 대조](results/public-distribution-0.1.36.json) · [제작·검사](results/release-0.1.36.json) | Windows 배포 파일 |
| [0.1.35 공개·파일 대조](results/public-distribution-0.1.35.json) · [제작·검사](results/release-0.1.35.json) | Windows 배포 파일 |
| [0.1.34 공개·파일 대조](results/public-distribution-0.1.34.json) · [제작·검사](results/release-0.1.34.json) | Windows 배포 파일 |
| [0.1.33 공개·파일 대조](results/public-distribution-0.1.33.json) · [제작·검사](results/release-0.1.33.json) | Windows 배포 파일 |
| [0.1.32 공개·파일 대조](results/public-distribution-0.1.32.json) · [제작·검사](results/release-0.1.32.json) | Windows 배포 파일, Actions와 Pages 검증 |

## 과거 조사·검증 기록

- [릴리스 노트](releases/)와 [공개 배포 이력](https://github.com/seo-gali/dockslate/releases)에서 버전별 변경과 배포 파일을 확인합니다.
- [검증 결과](results/)의 `release-*`는 제작·검사, `public-distribution-*`는 공개 파일 대조, `virustotal-*`는 파일별 검사 상태를 기록합니다. 공용 제작 영수증은 새 빌드 때 갱신되므로 과거 검증을 확인할 때는 버전과 SHA-256이 고정된 기록을 사용하세요.
- [보안 검토](results/security-review-20261119.md) · [설치·업데이트·제거 검증](results/install-update-removal.json) · [엔진 복구·리소스 검사](results/runtime-recovery-and-resource-ui.json)에서 해당 시점의 조사와 범위를 확인합니다.
- [외부 제품 조사](research/)는 기준 날짜와 버전을 함께 읽습니다. [이전 고지 파일](downloads/)은 예전 패키지의 공개 주소를 유지하기 위해 보존합니다.
