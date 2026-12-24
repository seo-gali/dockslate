# 개발·빌드

현재 실행 경로는 `package.json`·`scripts/`·`src-tauri/`의 코드가 기준입니다. Windows 11 x64에서 Node.js 24와 Corepack·pnpm, Rust MSVC, Microsoft C++ Build Tools와 Windows SDK를 사용합니다. 의존성 버전은 루트 `package.json`·잠금 파일과 `src-tauri/Cargo.toml`·`Cargo.lock`에서 확인합니다.

```powershell
corepack pnpm install --frozen-lockfile --ignore-scripts
.\scripts\desktop.ps1 -Mode dev
```

| 작업 | 명령 |
| --- | --- |
| 문서 링크·제목 검사 | `node scripts/check-docs.mjs` |
| 엔진 비접촉 검사 | `corepack pnpm run check` |
| 주석 추가 방지 검사 | `node scripts/check-comments.mjs` |
| Windows 소스·프로세스 검사 | `corepack pnpm run check:windows -Offline` |
| 앱 빌드 | `.\scripts\desktop.ps1 -Mode build` |
| 잠긴 의존성으로 앱 빌드 | `corepack pnpm run desktop:build --ci -- --locked --offline` |
| CLI 빌드 | `.\scripts\build-cli.ps1` |
| 설치 EXE 생성 | `.\scripts\build-installer.ps1` |
| 포터블 폴더·ZIP 생성 | `corepack pnpm run package:local` |
| Windows 배포 파일 한 번에 만들기 | `.\scripts\build-windows-release.ps1 -AllowDownload` |
| 사이트 미리보기 | `corepack pnpm run build:site` → `site-dist/index.html` |

배포용 앱은 `tauri build`로 화면 파일을 EXE에 내장합니다. Rust 명령을 직접 사용한다면 `--features tauri/custom-protocol`이 필요합니다. 현재 `main.rs`의 컴파일 검사는 이 옵션이 없는 GUI release 빌드를 거부하므로 `cargo build --release`만으로는 GUI 배포물을 만들 수 없습니다. CLI 전용 `--bin docker` 빌드는 별개입니다. 읽기 전용 검증도 내장 `index.html`을 확인합니다. `.\scripts\desktop.ps1 -Mode verify`는 이미 만들어진 EXE를 실행하며 전체 설치·제거 검사를 대신하지 않습니다. WebView2는 앱 화면을 표시하는 런타임이며 Edge 브라우저 설치를 요구하지 않습니다.

화면 내장 검사의 재현 경로는 [화면 내장 오류 검증](results/embedded-frontend-20261127.json), 공개 파일의 제작·검사 결과는 [구현과 검증 상태](REQUEST_STATUS.md#현재-공개-파일)에 있습니다.

사이트의 공개 버전은 `site/release.json`으로 관리합니다. 버전·파일·해시 대조와 이전 고지 보존은 [GitHub Pages](PAGES.md)에 설명합니다.

포터블 생성은 현재 버전의 `downloads/DockSlate-<version>-windows-x64/`와 ZIP을 갱신합니다. 앱·CLI 빌드와 `docs/results/installer-engine-integration.json`의 검증 해시가 일치해야 합니다. EXE 하나만 복사하면 동봉 CLI·플러그인이 빠질 수 있습니다. 설치 파일 생성과 내부 파일 검증은 [배포 기록](results/installer-engine-integration.json)을 따릅니다. 앱·CLI·문서가 바뀌면 제작 영수증도 실제 새 파일에 맞춰야 하며, 명령 실행만으로 검증 영수증을 통과 처리하지 않습니다.

설치 스크립트는 기본적으로 로컬 NSIS 캐시를 사용합니다. `-CheckToolsOnly`는 필수 파일과 `nsis_tauri_utils.dll`의 고정 SHA-1을 검사합니다. 도구 다운로드가 필요하면 사전 승인 후 `-AllowToolDownload`를 지정합니다. `-SkipBuild`는 앱·CLI 재컴파일을 생략하고 파일 존재를 확인해 포장합니다. 포터블 스크립트에서 앱·CLI와 제작 영수증의 해시를 추가로 대조할 수 있습니다.

### 배포 파일 자동 빌드

`build-windows-release.ps1`은 `package.json` 버전으로 소스·Windows 검사, 앱·CLI 빌드, 설치 EXE·포터블 ZIP·고지 ZIP 생성과 SHA-256 대조를 실행합니다. 결과와 새 `build-receipt.json`은 `.analysis/pkg-<버전>-<ID>/`에 저장합니다. `-AllowDownload`로 잠금 파일에 맞는 pnpm·Rust 의존성과 고정 해시가 있는 Docker·NSIS 도구를 받습니다. 설치된 의존성과 검증한 캐시가 있으면 이 옵션 없이 실행할 수 있습니다.

일반 PowerShell의 `cargo +stable check`는 통과하는데 저장소의 `.tools` Rust에서 파일 접근 오류가 나면, 로컬 릴리스 빌드에 `-UseSystemRust`를 지정합니다.

```powershell
.\scripts\build-windows-release.ps1 -UseSystemRust
```

이 옵션은 설치된 시스템 Rust MSVC stable과 시스템 Cargo 캐시를 Windows 검사부터 CLI·앱·설치기 빌드까지 사용합니다. `check-windows.ps1`, `build-cli.ps1`, `build-installer.ps1`, `desktop.ps1`을 개별 실행할 때도 같은 옵션을 쓸 수 있습니다. 러스트업으로 관리하는 시스템에서는 stable MSVC 툴체인이 이미 설치되어 있어야 합니다. 옵션을 생략하면 `.tools` 툴체인이 있는 경우 우선 사용합니다.

이미 만든 파일의 해시를 검증할 때는 `.\scripts\build-windows-release.ps1 -VerifyOnly -OutputDirectory <결과폴더>`를 실행합니다. 공개 기록의 체크섬 파일 해시가 있으면 `-ExpectedChecksumSha256`으로 함께 대조합니다.

원격에서는 릴리스 요청 커밋으로 [Build Windows packages workflow](../.github/workflows/windows-packages.yml)가 시작됩니다. GitHub Actions에서 수동으로 실행해 특정 커밋의 파일을 포장할 수도 있습니다. 홈페이지 빌드는 `corepack pnpm run build:site`로 공개 파일과 고지 해시를 확인합니다.

작업 브랜치는 `main`입니다. 로컬 빌드와 사이트 생성은 외부 게시가 아니며, 푸시·배포·의존성 변경은 별도 승인 범위에서 수행합니다.

### GitHub 릴리스 자동화

Node.js 24, Git, ZIP을 읽을 수 있는 `tar`가 필요합니다. 배포할 코드와 workflow를 `main`에 커밋하고 직전 공개 버전의 태그를 로컬에 확보합니다. 아래 자리표시자를 이번 버전과 빌드의 검증값으로 바꿉니다.

```powershell
$releaseVersion = '<버전>'
node scripts/release-windows.mjs prepare $releaseVersion
node scripts/release-windows.mjs build $releaseVersion
node scripts/release-windows.mjs publish $releaseVersion --approve '<approvalSha256>' --scans '<검사기록.json>'
```

- `prepare`는 앱·Tauri·Cargo·잠금 파일·고지의 버전을 맞추고 고지 인벤토리 해시를 갱신합니다. 직전 태그 이후 커밋 제목으로 `docs/releases/v<버전>.md` 초안을 작성합니다. 검토한 본문은 `--notes <파일>`로 넣을 수 있습니다.
- `build`는 준비 파일만 커밋·푸시하고 같은 SHA의 소스 검사와 Windows Actions 성공을 기다립니다. 아티팩트 자체의 SHA-256과 내부 제작 영수증·체크섬을 대조합니다. 출력에 EXE·ZIP·내부 앱·CLI의 검사 대상 해시와 `approvalSha256`이 있습니다.
- `publish`는 빌드 결과의 `approvalSha256`과 검사 기록을 확인한 뒤 빌드 커밋에 태그를 생성합니다. Release에 노트와 설치 EXE·포터블 ZIP·고지 ZIP·`SHA256SUMS.txt`를 첨부하고 공개 URL에서 다시 받아 크기와 SHA-256을 검증합니다. 사이트 버전·링크를 전환하고 이전 고지 ZIP을 보존합니다. 해당 커밋의 Pages 게시와 실제 다운로드 링크·체크섬·이전 고지 주소를 대조한 뒤 `docs/results/release-<버전>.json`에 결과를 기록합니다.

`build`와 `publish`는 기존 Git 인증으로 푸시합니다. Actions 읽기·Contents 쓰기 권한의 `GH_TOKEN`이 있으면 아티팩트 다운로드와 Release 게시를 직접 처리합니다. 개인 토큰이 없으면 `build` 출력의 GitHub 주소에서 원본 아티팩트 ZIP을 받은 뒤 같은 명령에 `--artifact <ZIP>`을 추가합니다. 공식 Actions 메타데이터에 기록된 크기·SHA-256을 대조합니다. 이 경우 `publish`는 승인 파일을 커밋해 [게시 workflow](../.github/workflows/publish-windows.yml)를 실행합니다. 게시 workflow는 해당 작업의 단기 토큰으로 원본 아티팩트를 다시 검증하고 Release를 게시합니다. 사이트 전환 커밋에서 빌드 요청과 게시 승인 파일을 정리합니다.

검사 JSON의 `version`과 `files` 네 항목은 `build` 출력에 대응해야 합니다. 각 항목에 `file`, `bytes`, `sha256`, `completed: true`, `detections`, `totalEngines`를 넣습니다. 탐지 결과가 있으면 공개 규칙이 요구하는 해당 SHA-256의 별도 승인 내역을 함께 제공해야 합니다. 백신 검사가 미완료라면 해당 파일의 개발판 공개 승인을 받은 뒤 `--scans` 대신 `--unverified`를 지정합니다. 두 방식 모두 미서명 개발판을 게시합니다.

버전별 릴리스 요청 파일로 고정 workflow를 시작하며, 사이트 전환 커밋에서 요청 파일을 제거합니다. 다운로드나 업로드가 중단되면 같은 명령을 다시 실행합니다. Actions 실행 환경의 일시적 오류는 해당 실행을 다시 시작한 뒤 `build`를 재실행합니다. 후보를 확정하기 전에 코드 수정이 필요하면 수정 사항을 커밋한 뒤 같은 버전의 `build`를 실행합니다. 이미 올라간 일치 파일은 재사용합니다.

격리된 로컬 Git 원격과 GitHub 응답으로 흐름을 확인하려면 `node scripts/verify-release-automation.mjs`를 실행합니다. 결과는 `.analysis/release-automation-e2e.json`에 저장합니다.
