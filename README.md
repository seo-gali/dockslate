# DockSlate

Windows에서 Docker 컨테이너를 관리하는 데스크톱 앱입니다. 전용 WSL 2 엔진을 준비하고, 이미지 다운로드부터 Dockerfile·Compose 빌드와 컨테이너 실행까지 한 화면에서 작업합니다. Docker Desktop을 따로 설치할 필요가 없습니다.

**[공식 웹사이트 · 다운로드](https://seo-gali.github.io/dockslate/)**

## 사용 가이드 영상

[![DockSlate 데모 — YouTube에서 재생](https://i.ytimg.com/vi/EbL7LkbNrPY/hqdefault.jpg)](https://youtu.be/EbL7LkbNrPY)

[▶ YouTube에서 가이드 영상 보기](https://youtu.be/EbL7LkbNrPY)

## 주요 기능

| 작업 | 할 수 있는 일 |
| --- | --- |
| 컨테이너 | 개별·일괄 시작·중지·재시작, 로그·터미널·파일 확인, 이름·포트·연결 수정 |
| 프로젝트 실행 | Compose 프로젝트 전체를 의존 순서로 시작하고 역순으로 중지, 순서를 지켜 재시작 |
| 이미지 | Docker Hub 검색·다운로드, 로컬 이미지 실행·삭제 |
| 빌드 | Dockerfile 이미지 빌드, Compose 프로젝트 빌드·실행 |
| 리소스 | 볼륨·네트워크 관리, Docker 사용량 확인·선택 정리, WSL 디스크 조회 |
| Windows 포트 | 신규 엔진의 WSL NAT IPv4 TCP 게시 포트를 LAN으로 자동 전달. 설정에서 상태, 포트별 예외, 방화벽 승인 및 충돌 확인 |

외부 터미널에서 실행한 Docker·Compose 변경도 연결된 엔진의 이벤트를 받아 목록에 반영합니다. 설정에서 엔진 자동 시작과 Windows 로그인 시 앱 열기를 각각 선택할 수 있습니다.

## 시작하기

**Windows 11 x64 · WSL 2.4.10 이상 · WebView2**가 필요합니다. 최초 엔진 설치에는 인터넷 연결이 필요합니다.

1. 설치 파일을 실행하고 엔진 준비 화면에서 설치 대상과 영향을 확인해 승인합니다. 포터블은 ZIP 전체를 풀고 `DockSlate.exe`를 실행합니다.
2. **이미지 → Docker Hub**에서 이미지를 검색해 내려받습니다.
3. **로컬 이미지 → 실행**에서 이름·포트·연결을 확인하고 컨테이너를 생성합니다. **컨테이너** 목록의 이름을 누르면 로그·터미널·파일을 확인할 수 있습니다.

포터블의 `bin`·`libexec` 폴더는 실행 파일과 함께 유지하세요. 앱 업데이트·같은 버전 앱 재설치는 기존 데이터를 유지합니다. Windows 앱 제거에서 완전 삭제를 승인하면 전용 WSL·컨테이너·이미지·볼륨·`ext4.vhdx`와 설정을 제거하며 복구할 수 없습니다.

### Dockerfile·Compose 실행

**빌드 → 파일에서 빌드**에서 Dockerfile은 선택 후 빌드합니다. Compose는 파일을 선택하고 읽기를 승인한 뒤 구성을 확인합니다. 현재 소스에서는 빠진 필수 변수를 입력하거나 프로젝트의 환경 파일을 선택할 수 있습니다. 빌드 설정이 있는 경우만 빌드하고, 실행 미리보기에서 부족한 이미지를 받을 수 있습니다. Dockerfile로 만든 이미지는 **로컬 이미지 → 실행**에서 실행합니다. 변수 치환과 YAML 앵커는 공식 Compose로 처리하고, 지정한 프로젝트·이미지·네트워크·볼륨 이름을 보존합니다.

바로 실행해 볼 수 있는 [Node.js 웹 서버 예제](examples/basic-web/README.md)를 제공합니다. `Dockerfile`·`compose.yaml`·`server.mjs`·`.dockerignore`를 같은 폴더에 두고 선택하세요.

### 터미널에서도 사용하기

설치 후 새 PowerShell·CMD에서 Docker CLI를 사용할 수 있습니다. 포터블에서는 `bin\docker.exe`를 실행합니다.

```powershell
docker ps
docker compose version
docker buildx version
```

## 개발

Node.js 24/Corepack?pnpm, Rust MSVC, Microsoft C++ Build Tools와 Windows SDK가 필요합니다.

```powershell
corepack pnpm install --frozen-lockfile --ignore-scripts
.\scripts\desktop.ps1 -Mode dev
```

앱 빌드는 `.\scripts\desktop.ps1 -Mode build`, 사이트 빌드는 `corepack pnpm run build:site`입니다. [개발·빌드 안내](docs/DEVELOPMENT.md)에서 디렉터리 구성과 패키징 방법을 확인할 수 있습니다.

## 문서와 배포 상태

[문서 안내](docs/README.md)에 상세 사용법, 지원 범위, 배포·보안 상태와 검증 기록을 모았습니다. 현재 배포본은 **0.1.32 미서명 개발 버전**이며 백신 검사는 미완료입니다.

Moby 기반 Docker Engine은 엔진 사용료가 없습니다. Docker Hub·컨테이너 이미지·외부 서비스에는 각각의 이용 조건이 적용됩니다. 구성 요소별 조건과 소스 제공은 [타사 라이선스 고지](licenses/THIRD_PARTY_NOTICES.md)를 확인하세요.
