# Node.js Dockerfile·Compose 예제

Node.js 24 Alpine 기반 웹 앱입니다. 별도 npm 패키지 없이 실행하며, 일반 사용자 실행·환경 변수·상태 검사·로그 크기 제한을 포함합니다. 컨테이너 생성과 실행은 사용자가 진행합니다.

`Dockerfile`, `compose.yaml`, `server.mjs`, `.dockerignore`를 같은 폴더에 두세요. `.dockerignore`는 설치 EXE·ZIP 등 불필요한 파일이 빌드 컨텍스트에 들어가지 않게 합니다. 최초 빌드에는 공식 Node.js 이미지 다운로드가 필요합니다.

## DockSlate에서 실행

**빌드 → 파일에서 빌드**에서 두 방법 중 하나를 선택하세요.

- **Compose 파일 선택**으로 `compose.yaml`을 열고 참조 파일 읽기를 승인합니다. **구성 확인 → 빌드 후 시작**을 누릅니다. 빌드가 성공하면 열리는 **Compose 서비스 실행** 창에서 `web` 서비스와 포트를 확인하고 **서비스 생성 및 시작**을 승인합니다.
- **Dockerfile 선택**으로 `Dockerfile`을 열면 빌드가 시작됩니다. **이미지 → 로컬 이미지 → 실행**에서 컨테이너 포트 `8080`과 내 PC 포트 `18080`을 연결하고 **컨테이너 생성 및 실행**을 누릅니다.

[웹 서버](http://127.0.0.1:18080/)에서 앱 이름과 Node.js 버전을, [상태 확인](http://127.0.0.1:18080/health)에서 `{"status":"ok"}`를 확인하세요. 내 PC 포트를 바꿨다면 주소의 `18080`도 바꿔야 합니다.

Compose는 파일에 지정한 프로젝트 이름 `dockslate-node-example`과 이미지 `dockslate-node-example:local`을 사용합니다. 같은 프로젝트를 다시 빌드할 때는 [서비스 업데이트 절차](../../docs/USER_GUIDE.md#dockerfile과-compose)를 따르세요.

## CLI에서 실행

예제 폴더에서 실행합니다.

```powershell
docker compose up -d --build
docker compose ps
docker compose logs --tail 50
```

잠시 중지할 때는 `docker compose stop`을 사용합니다. `docker compose down`은 이 프로젝트의 컨테이너와 기본 네트워크를 제거합니다. 이 예제는 볼륨을 만들지 않으며, 이전 예제의 볼륨을 삭제하지 않습니다. `unless-stopped`는 사용자가 중지하기 전까지 컨테이너 오류나 엔진 재시작 시 다시 시작하도록 설정합니다.

구성 참고: [Docker의 Node.js 가이드](https://docs.docker.com/guides/nodejs/), [공식 Node.js 이미지 권장 사항](https://github.com/nodejs/docker-node/blob/main/docs/BestPractices.md).
