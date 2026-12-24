# DockSlate

Windows용 Docker 컨테이너 관리 앱

**[Windows 다운로드](https://seo-gali.github.io/dockslate/#download)** · [빠른 시작](https://seo-gali.github.io/dockslate/guide.html) · [사용 가이드 영상](https://youtu.be/EbL7LkbNrPY) · [전체 문서](docs/README.md)

현재 배포본은 **0.1.38 미서명 개발판**입니다. [백신 검사 기록 공개](docs/results/virustotal-0.1.38.json) · [파일별 SHA-256](https://github.com/seo-gali/dockslate/releases/download/v0.1.38/SHA256SUMS.txt)

## 설치

Windows 11 x64 · WSL 2.4.10 이상 · WebView2 · 최초 엔진 설치 시 인터넷 연결

| 패키지 | 처음 실행할 때 |
| --- | --- |
| 설치판 EXE | 설치 중 전용 엔진을 확인합니다. 엔진이 없으면 설치 조건을 검사하고 승인 창을 엽니다. |
| 포터블 ZIP | 압축을 모두 풀고 `DockSlate.exe`를 실행합니다. 엔진이 없으면 **Docker Engine 설치…**를 누릅니다. `bin`과 `libexec` 폴더는 그대로 두세요. |

새 엔진을 설치하려면 대상과 영향을 확인하고 승인란에 체크한 뒤 **설치 및 시작 승인**을 누릅니다. 기존 엔진은 재사용합니다.

> **완전 삭제 주의**
>
> 업데이트와 앱 재설치는 데이터를 유지합니다. Windows 앱 제거에서 완전 삭제를 승인하면 전용 WSL 배포판과 디스크, 컨테이너, 이미지, 볼륨, 설정을 복구할 수 없습니다. 이 설치 경로에 속한 현재 사용자의 DockSlate 방화벽 허용 규칙도 정리합니다. [제거 범위](docs/USER_GUIDE.md#업데이트재설치완전-삭제)

## 첫 컨테이너 실행

1. **이미지 → Docker Hub**에서 이미지를 검색하고 결과 행의 **선택**을 누릅니다.
2. 이미지 이름과 태그를 확인한 뒤 **Pull 실행**을 누릅니다.
3. **로컬 이미지**에서 해당 행의 **실행**을 누르고 필요한 포트를 설정한 뒤 **컨테이너 생성 및 실행**을 누릅니다.
4. **컨테이너**에서 이름을 클릭해 상태, 로그, 터미널과 파일을 확인합니다.

## 프로젝트 빌드

**빌드 → 파일에서 빌드**에서 시작합니다. [Node.js 웹 서버 예제](examples/basic-web/README.md)

- **Dockerfile 선택**으로 빌드한 이미지는 **로컬 이미지**에서 실행합니다.
- **Compose 파일 선택**으로 파일을 엽니다. 필요한 프로필과 환경 파일을 선택하고 참조 파일 읽기를 승인한 뒤 **구성 확인**을 누릅니다.
- 빌드할 서비스가 있으면 **빌드 후 시작**을, 빌드 설정이 없으면 **실행 미리보기**를 누릅니다.
- **Compose 서비스 실행** 창에서 포트와 리소스를 확인합니다. 처음에는 **서비스 생성 및 시작**, 기존 서비스가 있으면 **서비스 업데이트 및 시작**을 승인합니다.
- 실행 결과에서 이미지 적용 여부를 확인합니다. 실행 중인 서비스에서 **프로그램 선택 → 버전 확인**으로 컨테이너 안의 버전을 조회합니다.

## 작업별 안내

| 작업 | 문서 |
| --- | --- |
| 컨테이너 일괄 제어, Compose 프로젝트 시작·중지 | [이미지와 컨테이너](docs/USER_GUIDE.md#이미지와-컨테이너) |
| 환경 변수, 재빌드, 지원 범위 | [Dockerfile과 Compose](docs/USER_GUIDE.md#dockerfile과-compose) |
| LAN 접속, 포트 충돌, 방화벽 승인 | [Windows 포트 전달](docs/USER_GUIDE.md#windows-포트-전달) |
| 볼륨, 네트워크, WSL 디스크 | [리소스와 디스크](docs/USER_GUIDE.md#리소스와-디스크) |
| 자동 시작, 엔진 설정 | [설치와 엔진](docs/USER_GUIDE.md#설치와-엔진) |
| 터미널에서 Docker 명령 사용 | [Windows CLI](docs/USER_GUIDE.md#표화면-설정과-cli) |

## 개발

Node.js 24, Corepack, pnpm, Rust MSVC, Microsoft C++ Build Tools와 Windows SDK가 필요합니다.

```powershell
corepack pnpm install --frozen-lockfile --ignore-scripts
.\scripts\desktop.ps1 -Mode dev
```

[개발·빌드](docs/DEVELOPMENT.md) · [사이트 빌드](docs/PAGES.md) · [구현·검증 현황](docs/REQUEST_STATUS.md) · [타사 라이선스](licenses/THIRD_PARTY_NOTICES.md)
