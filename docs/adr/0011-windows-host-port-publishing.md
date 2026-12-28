# Windows 호스트 포트 전달

WSL NAT에서는 Docker가 게시한 포트가 Windows의 localhost에서만 열릴 수 있다. Windows LAN 주소에서는 별도의 수신 소켓이 필요하다. Docker Engine 설정, Compose 파일과 WSL 네트워크 모드는 기존 설정을 사용한다. [Microsoft WSL 네트워킹](https://learn.microsoft.com/windows/wsl/networking), [Docker 포트 게시](https://docs.docker.com/engine/network/port-publishing)

- NAT에서는 DockSlate가 실행 중인 컨테이너의 실제 게시 정보와 설정을 대조한다. IPv4의 모든 주소에 게시하고 사용자가 허용한 TCP 포트만 Windows의 연결된 IPv4 주소에서 수신한다. WSL NAT의 Windows 쪽 가상 인터페이스, localhost, 특정 WSL 주소, UDP, IPv6 전용 게시 및 `EXPOSE`만 있는 포트는 중계 대상에서 제외한다.
- 신규 전용 엔진은 포트 전달을 기본으로 사용한다. 기존 설치는 이전 활성화 기록과 명시적으로 저장한 설정을 유지한다. DockSlate가 시작한 엔진뿐 아니라 CLI와 Compose가 같은 엔진에서 만든 컨테이너도 대상이다. TCP 호스트 포트별 허용과 예외는 컨테이너를 새로 만들어도 유지된다. 전달 설정이 켜져 있어도 허용하지 않은 포트는 중계하지 않는다. `-p 8080:8080`처럼 주소를 생략한 게시가 사용자 모르게 LAN에 열리지 않도록 한 결정이며, 기존 설치에도 적용되어 이전에 전달되던 포트는 다시 허용해야 한다. Mirrored의 직접 경로는 이 허용을 거치지 않는다.
- DockSlate는 Windows의 개별 주소에서 수신하고, 확인한 DockSlate WSL NAT 주소의 같은 게시 포트로 TCP 연결을 연다. TLS를 포함해 바이트를 그대로 전달한다. 컨테이너에서 보는 소스는 Windows 중계 연결의 주소다. IP별 요청 제한이 필요한 포트를 **원본 클라이언트 IP 필요**로 표시하면 DockSlate의 NAT 중계를 건너뛴다. Mirrored에서는 WSL의 직접 경로를 표시하고 원본 IP와 도달성은 실제 접속으로 확인한다.
- Windows 수신 소켓을 비교해 알려진 충돌을 표시하고, 소켓 바인딩 결과로 예약이나 새 충돌을 감지한다. 수신 소켓과 TCP 연결은 앱이 소유한다. Docker 이벤트와 앱 재실행 시 대상을 대조하며, 게시 포트가 있거나 조회에 실패한 경우에만 12초 뒤 다시 확인한다. 대상이나 엔진을 확인할 수 없게 되면 연결을 해제한다. Windows 로그인 시 엔진 자동 시작을 설정한 경우 전달을 켜 둔 앱은 트레이에서도 중계한다.
- 중계는 최대 128개 연결을 허용한다. 정상적인 장기 유휴 연결을 보존하기 위해 양쪽 TCP 소켓에 keepalive를 설정한다. 120초 동안 통신이 없으면 10초 간격으로 응답을 확인한다. 새 접속을 거절하면 60초 동안 포트 상태에 표시한다.
- 방화벽은 Windows 관리자 권한과 주소·포트별 승인을 요구한다. 규칙은 이 Windows 사용자로 생성한 항목, 현재 DockSlate 실행 파일, 로컬 주소 및 TCP 포트로 한정한다. 수신 주소의 활성 프로필과 ActiveStore의 활성 인바운드 규칙을 대조한다. 일반 차단 규칙은 일반 허용 규칙보다 우선하고, 원격 주소 제한과 인증된 연결의 차단 예외는 규칙 상세에 표시한다. 정책 조회는 별도 작업에서 처리하므로 포트 중계와 독립적으로 실패할 수 있다. VPN·공유기·원격 호스트를 포함한 실제 도달성은 별도 기기에서 확인한다. 주소·포트 승인은 재시작 후에도 적용되며 해당 규칙은 설정에서 제거할 수 있다. [Windows 방화벽 규칙](https://learn.microsoft.com/en-us/powershell/module/netsecurity/new-netfirewallrule)
- 네트워크 조회와 방화벽 수집을 별도 작업에서 실행한다. 관리 규칙은 저장소별로 한 번에 읽고 필터의 `InstanceID`를 대조한다. 일반 권한에서 전체 열람이 제한된 필터는 대상 규칙만 파이프라인으로 조회한다. 조회가 실패하면 기존 규칙 목록을 남기고 판정은 미확인으로 표시한다. 규칙 변경 전에는 실제 소유권을 다시 확인한다.
- 완전 삭제 승인에는 현재 사용자 SID·실행 파일·주소·포트가 일치하는 관리 규칙이 포함된다. 규칙 정리를 확인할 수 없으면 엔진 데이터 삭제 전에 중단한다.

## 원본 클라이언트 IP

Traefik의 기본 RateLimit은 요청에서 관측한 원격 주소별로 요청을 집계한다. TCP 중계가 WSL로 새 연결을 열면 여러 LAN 클라이언트의 연결이 같은 Windows 쪽 NAT 주소에서 온 것으로 보일 수 있다. HourBoard처럼 TLS를 Traefik에서 종료하는 프로젝트에는 새 HTTP 헤더를 넣을 수 없으며, PROXY 프로토콜 방식에는 Traefik 진입점과 신뢰 주소 설정이 필요하다. [Traefik RateLimit](https://doc.traefik.io/traefik/middlewares/http/ratelimit/), [Traefik 진입점](https://doc.traefik.io/traefik/routing/entrypoints/)

소스 IP가 필수일 때 검증할 우선 경로는 WSL Mirrored의 직접 LAN 연결이다. WSL 네트워크 설정은 Windows의 여러 배포판에 영향을 줄 수 있다. WSL Hyper-V 방화벽 규칙도 WSL VM 생성자 단위이므로 DockSlate가 자동으로 추가하지 않는다. WinNAT 정적 매핑은 대응하는 Windows NAT 인스턴스가 필요하며, 검증 대상 개발 PC의 `Get-NetNat` 조회에서는 해당 인스턴스를 확인하지 못했다. 현재 DockSlate의 NAT TCP 중계로는 기존 Traefik 설정에서 원본 IP를 보존할 수 없다. [WSL 네트워킹](https://learn.microsoft.com/windows/wsl/networking), [Hyper-V 방화벽](https://learn.microsoft.com/windows/security/operating-system-security/network-security/windows-firewall/hyper-v-firewall), [WinNAT 정적 매핑](https://learn.microsoft.com/powershell/module/netnat/add-netnatstaticmapping)

## 검증

`powershell -NoProfile -File scripts/verify-host-port-relay.ps1`은 실제 Windows TCP 소켓으로 localhost 수신과 중계 수신의 공존, 중복 바인딩 거절, 요청·응답 전달, 중계 종료 후 기존 연결과 새 연결 차단을 확인한다. 결과는 `.analysis/host-port-relay-e2e.json`에 기록한다.

실제 네트워크 검증에서는 DockSlate를 실행하는 Windows PC와 같은 LAN에 있는 별도 기기를 사용한다.

1. Docker에서 TCP 443을 모든 주소에 게시한 서비스를 실행한다. **설정 → Windows 포트**에서 전달을 켜고 TCP 443을 허용한 뒤 해당 LAN 주소의 **Windows에서 수신 중** 상태를 확인한다. 방화벽에 규칙이 필요하면 대상 주소와 TCP 443을 확인하고 승인한다.
2. 별도 기기에서 해당 서비스의 LAN 주소로 요청한다. TLS 인증서가 DNS 이름으로 발급된 경우 `curl --resolve 서비스도메인:443:WindowsLAN주소 https://서비스도메인/`으로 이름을 유지한다. 컨테이너의 접속 로그에서 관측한 주소를 별도 기기의 주소와 비교한다.
3. Windows에서만 접근 가능한 별도의 localhost 게시 포트는 Windows에서 성공하고 별도 기기에서 차단되는지 비교한다. 실행 중인 컨테이너의 포트 게시 없이 선언한 `EXPOSE` 포트도 LAN에서 차단되는지 확인한다.
4. 443 컨테이너를 중지해 별도 기기의 신규 접속과 기존 연결이 끝나는지 확인한다. 같은 설정으로 재생성하고 다시 접속한다. 앱을 다시 열고, Windows 로그인 시 엔진 자동 시작을 설정한 환경에서는 재부팅하고 로그인한 뒤 다시 확인한다.
5. 다른 Windows 프로세스가 동일한 LAN 주소와 포트를 사용하거나 Windows 정책이 인바운드를 차단하는 환경에서 화면의 상태와 별도 기기의 결과를 대조한다. 시험용 규칙을 만들었다면 DockSlate 규칙 목록에서 해당 항목을 제거한다.
