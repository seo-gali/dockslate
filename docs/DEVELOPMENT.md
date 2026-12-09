# 개발·빌드와 저장소 구성

현재 실행 경로는 `package.json`·`scripts/`·`src-tauri/`의 코드가 기준입니다. Windows 11 x64에서 Node.js 24와 Corepack·pnpm, Rust MSVC, Microsoft C++ Build Tools와 Windows SDK를 사용합니다. 의존성 버전은 루트 `package.json`·잠금 파일과 `src-tauri/Cargo.toml`·`Cargo.lock`에서 확인합니다.

```powershell
corepack pnpm install --frozen-lockfile --ignore-scripts
.\scripts\desktop.ps1 -Mode dev
```

| 작업 | 명령 |
| --- | --- |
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

0.1.15 공개 파일에서 개발 서버 연결 거부를 재현했으며, 수정 소스의 실제 설치 화면과 내장 자산 검사는 [화면 내장 오류 검증](results/embedded-frontend-20261127.json)에 기록했습니다. 수정은 0.1.16부터 반영했습니다. 현재 [0.1.32 공개 파일](results/public-distribution-0.1.32.json)은 미서명·백신 검사 미완료 개발판입니다.

사이트 생성은 앱 개발 버전과 독립적입니다. `site/release.json`과 버전별 공개 영수증의 버전·파일·해시·백신 결과를 먼저 대조합니다. 없는 공개 파일은 고정 소스 커밋 또는 공식 Release에서 읽어 임시 검증하며, 지운 구버전 앱 파일을 `downloads/`에 복원하지 않습니다. 공개 버전 전환 전에는 이전 버전의 고지 ZIP을 원래 배포 해시와 대조해 `docs/downloads/`에 보존합니다. 현재 공개 버전은 `site/release.json`이 기준입니다.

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

Node.js 24, Git, ZIP을 읽을 수 있는 `tar`가 필요합니다. `main`에 배포할 코드와 자동화 workflow를 먼저 커밋하고 직전 공개 버전의 Git 태그를 로컬에 확보합니다. 아래 버전은 예시입니다.

```powershell
node scripts/release-windows.mjs prepare 0.1.30
node scripts/release-windows.mjs build 0.1.30
node scripts/release-windows.mjs publish 0.1.30 --approve <approvalSha256> --scans <검사기록.json>
```

- `prepare`는 앱·Tauri·Cargo·잠금 파일·고지의 버전을 맞추고 고지 인벤토리 해시를 갱신합니다. 직전 태그 이후 커밋 제목으로 `docs/releases/v<버전>.md` 초안을 작성합니다. 검토한 본문은 `--notes <파일>`로 넣을 수 있습니다.
- `build`는 준비 파일만 커밋·푸시하고 같은 SHA의 소스 검사와 Windows Actions 성공을 기다립니다. 아티팩트 자체의 SHA-256과 내부 제작 영수증·체크섬을 대조합니다. 출력에 EXE·ZIP·내부 앱·CLI의 검사 대상 해시와 `approvalSha256`이 있습니다.
- `publish`는 빌드 결과의 `approvalSha256`과 검사 기록을 확인한 뒤 빌드 커밋에 태그를 생성합니다. Release에 노트와 설치 EXE·포터블 ZIP·고지 ZIP·`SHA256SUMS.txt`를 첨부하고 공개 URL에서 다시 받아 크기와 SHA-256을 검증합니다. 사이트 버전·링크를 전환하고 이전 고지 ZIP을 보존합니다. 해당 커밋의 Pages 게시와 실제 다운로드 링크·체크섬·이전 고지 주소를 대조한 뒤 `docs/results/release-<버전>.json`에 결과를 기록합니다.

`build`와 `publish`는 기존 Git 인증으로 푸시합니다. Actions 읽기·Contents 쓰기 권한의 `GH_TOKEN`이 있으면 아티팩트 다운로드와 Release 게시를 직접 처리합니다. 개인 토큰이 없으면 `build` 출력의 GitHub 주소에서 원본 아티팩트 ZIP을 받은 뒤 같은 명령에 `--artifact <ZIP>`을 추가합니다. 공식 Actions 메타데이터에 기록된 크기·SHA-256을 대조합니다. 이 경우 `publish`는 승인 파일을 커밋해 [게시 workflow](../.github/workflows/publish-windows.yml)를 실행합니다. 게시 workflow는 해당 작업의 단기 토큰으로 원본 아티팩트를 다시 검증하고 Release를 게시합니다. 사이트 전환 커밋에서 빌드 요청과 게시 승인 파일을 정리합니다.

검사 JSON의 `version`과 `files` 네 항목은 `build` 출력에 대응해야 합니다. 각 항목에 `file`, `bytes`, `sha256`, `completed: true`, `detections`, `totalEngines`를 넣습니다. 탐지 결과가 있으면 공개 규칙이 요구하는 해당 SHA-256의 별도 승인 내역을 함께 제공해야 합니다. 백신 검사가 미완료라면 해당 파일의 개발판 공개 승인을 받은 뒤 `--scans` 대신 `--unverified`를 지정합니다. 두 방식 모두 미서명 개발판을 게시합니다.

버전별 릴리스 요청 파일로 고정 workflow를 시작하며, 사이트 전환 커밋에서 요청 파일을 제거합니다. 다운로드나 업로드가 중단되면 같은 명령을 다시 실행합니다. Actions 실행 환경의 일시적 오류는 해당 실행을 다시 시작한 뒤 `build`를 재실행합니다. 후보를 확정하기 전에 코드 수정이 필요하면 수정 사항을 커밋한 뒤 같은 버전의 `build`를 실행합니다. 이미 올라간 일치 파일은 재사용합니다.

격리된 로컬 Git 원격과 GitHub 응답으로 흐름을 확인하려면 `node scripts/verify-release-automation.mjs`를 실행합니다. 결과는 `.analysis/release-automation-e2e.json`에 저장합니다.
실제 Compose 재빌드는 전용 엔진에 연결한 격리된 Windows 앱 세션에서 `node scripts/verify-compose-rebuild.mjs <세션.json> --isolated-fixture`로 검증합니다. 세션은 `.analysis/compose-rebuild-webview-*`의 전용 WebView 프로필·로컬 디버깅 포트 파일·앱 경로와 SHA-256·PID를 기록해야 합니다. 스크립트는 기존 WSL 파일로 외부 이미지 다운로드 없이 테스트 이미지를 빌드하고, 환경 파일 적용·볼륨 내용 및 네트워크 ID 유지·다른 프로젝트의 이름 충돌 차단을 검사합니다. 결과는 `.analysis/compose-rebuild-e2e.json`에 저장합니다.

## 디렉터리

| 위치 | 역할 |
| --- | --- |
| `src/` · `src-tauri/` | 데스크톱 UI와 Windows·Docker 백엔드 |
| `scripts/` | 빌드·검증 도구. 수동 실행 도구도 있으므로 import가 없다는 이유만으로 삭제하지 않음 |
| `site/` | 공개 사이트의 HTML 템플릿·스타일·스크립트 |
| `docs/` | 개발·검증·조사 문서와 보존할 고지 ZIP. 사이트 사본은 생성하지 않음 |
| `downloads/` | 배포 파일. 이전 패키지가 참조하는 고지 ZIP은 앱 구버전 삭제와 구분 |
| `licenses/` | 배포에 필요한 고지·소스와 구성 요소 목록 |
| `.analysis/` | 로컬 조사·검증 자료. 원본·진행 중 자료를 확인한 뒤 임시 사본을 정리 |
| `media/` | 로컬 영상·원고·자막. Git 제외 대상이며 README에는 공개 영상 링크만 사용 |
| `dist/` · `site-dist/` | 각각 앱·사이트 빌드 결과. 원본이 아니며 다시 생성 가능 |

`src/`는 앱 화면, `src-tauri/`는 Windows 백엔드, `site/`는 공개 웹사이트이므로 서로 중복이 아니다. `src-tauri/target/`에는 네이티브 빌드 결과와 검증한 도구 캐시가 있으며 소스와 구분한다.

## 루트와 문서 배치

`package.json`·`pnpm-lock.yaml`·`tsconfig.json`·`vite.config.ts`는 현재 도구 설정의 진입점입니다. `AGENTS.md`는 작업 지침 탐색, `README.md`는 저장소 첫 화면에 사용합니다.

루트에는 위 진입점과 `.gitattributes`·`.gitignore`만 둡니다. 사이트 원본은 `site/`, 사용 안내는 `docs/USER_GUIDE.md`, 타사 고지는 `licenses/THIRD_PARTY_NOTICES.md`에 둡니다. `corepack pnpm run build:site`는 `site-dist/`만 갱신하고, GitHub Pages는 Actions에서 이 결과를 게시합니다. [게시 설정](PAGES.md).

앱·포터블 빌드는 `site/guide.html`을 패키지의 `guide.html`로 복사합니다. EXE와 ZIP의 Markdown 동봉 목록은 `scripts/package-docs.json` 하나로 관리합니다. 동봉하지 않은 문서의 상대 링크는 온라인 저장소로 연결합니다. 과거 검증·조사 폴더 전체를 복사하지 않으며 예제와 `licenses/`의 법적 원본은 그대로 포함합니다. 소스를 옮길 때는 이 패키징 경로도 함께 수정합니다. 배포 파일의 실제 검사 범위는 [배포 기록](results/installer-engine-integration.json)에서 확인합니다.

개발·코딩·디자인 문서는 `docs/`, 실제 실행 결과와 과거 버전 기록은 `docs/results/`에 둡니다. 과거 실행 파일 경로나 미검증 표시는 당시 기록이며 현재 상태는 [요청 현황](REQUEST_STATUS.md)과 최신 결과를 확인합니다.

지원 범위는 `README.md`·`docs/USER_GUIDE.md`에서 관리합니다. 중복된 `.project/plan.md`는 제거했으며 과거 검증 JSON에 적힌 파일명은 당시 조사 기록으로 남깁니다. 구조·테스트 점검과 후속 적용은 [설계 검토](ARCHITECTURE_REVIEW.md)에 모았습니다.

`.analysis`를 정리할 때는 사용 중인 프로필·파일 잠금·Git 작업 사본·조사 원본을 먼저 확인합니다. 비활성 테스트 브라우저와 압축 해제 사본은 정리할 수 있지만 라이선스 소스·보안 조사 원본·실제 WSL VHDX·소유권 메타데이터는 임시 캐시로 취급하지 않습니다. `media/`의 완성 영상은 정리 대상과 구분합니다.

공개 EXE·ZIP의 동봉 문서와 `guide.html`은 제작 시점 스냅샷입니다. 온라인 문서를 고쳐도 기존 패키지를 다시 포장하거나 그 SHA-256을 변경하지 않습니다. 조회 후속 수정은 0.1.14, 자동 시작·이전 분할·선택 삭제 후속 수정은 0.1.15에 포함했습니다. 공개 파일·해시는 버전별 배포 기록을 확인합니다.

[작업 지침](../AGENTS.md) · [코딩 기준](CODING_STANDARDS.md) · [UI 기준](DESIGN.md)

## 검사 경계

`corepack pnpm run check`는 주석 ratchet, workflow SHA, IPC 명령 등록, 값 비노출 시크릿 패턴 검사, 문서 링크, 엄격한 TypeScript와 Node 내장 검사를 실행합니다. `corepack pnpm run check:windows -Offline`는 잠긴 Rust check·전체 단위 검사, 격리 레지스트리의 PATH 검사, 실제 Windows 입출력·시간 제한 검사를 실행합니다. 사용자·시스템 PATH나 엔진을 변경하지 않습니다. 소스 CI는 pnpm 검사·Git 이력 패턴 검사·`corepack pnpm audit --audit-level high`·프런트엔드 빌드·Windows 검사를 실행합니다. 추가 Rust·Go 의존성 권고 조회는 주간·수동 job입니다. 소스 CI는 엔진 설치·시작·변경·설치 파일 제작·공개 Release 게시를 수행하지 않으며, Pages 게시 workflow는 별개입니다. 네이티브 GUI 검사는 실제 WebView 포트 파일이 필요하고, 변경을 수행하는 E2E는 지정한 fixture 승인을 별도로 받습니다.

검증한 NSIS 3.11 캐시가 있으면 `node scripts/verify-installer-removal.mjs`로 설치기 자식 실행·독립 제거·무인 거절·취소·실패의 8개 경로를 별도로 검사합니다. 도구 442개 파일의 해시 목록을 하나의 SHA-256으로 대조한 뒤 격리된 실행 파일만 사용하며 실제 WSL 등록·사용자 데이터·PATH는 변경하지 않습니다. 캐시가 다르면 다운로드하거나 해시를 자동 갱신하지 않고 중단합니다. 결과는 `.analysis/installer-removal-verification.json`에 기록합니다.

`src/api.ts`는 호환 진입점이며 명령별 타입은 `src/ipc/`, 공유 조회 수명은 `src/queries.ts`에 있습니다. Rust `runtime.rs`는 소유권과 수명, `transport.rs`는 기존 연결의 전송을 담당합니다. 전송 분리 후에도 소유권 lease·승인 토큰·작업 잠금을 유지합니다.
