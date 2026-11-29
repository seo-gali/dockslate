# 제거된 Docker Desktop 가져오기

사용자 요청으로 현재 소스에서 Docker Desktop 데이터 복사와 컨테이너 실행 설정의 Compose 변환을 제거했다. 설정 탭·화면·IPC 명령·백엔드·원본 CLI 예외와 전용 검사는 더 이상 제공하지 않는다.

일반 Dockerfile·Compose 파일 빌드·실행은 유지한다. 이 변경은 기존 Docker Desktop·DockSlate의 컨테이너·이미지·볼륨·VHDX와 이전 기록을 삭제하지 않는다.

공개 0.1.19와 그 이전 파일에는 가져오기 기능이 남아 있다. 이 문서 경로와 과거 ADR·검사 기록은 이전 배포의 사실을 확인할 수 있도록 보존한다. 현재 사용법은 [사용 안내](USER_GUIDE.md), 공개 파일은 [문서 안내](README.md)에서 확인한다.
