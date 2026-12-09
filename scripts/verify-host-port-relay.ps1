param([string]$Report = '.analysis/host-port-relay-e2e.json')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path (Join-Path $root '.analysis') ('relay-verification-' + [Guid]::NewGuid().ToString('N'))
$work = [IO.Path]::GetFullPath($work)
$fixture = Join-Path $work 'relay_e2e.rs'
$exe = Join-Path $work 'relay_e2e.exe'
New-Item -Path $work -ItemType Directory | Out-Null
try {
    $relay = (Join-Path $root 'src-tauri/src/host_port_relay.rs').Replace('\', '/')
    $source = @'
#[path = RELAY_PATH]
mod relay;

use relay::Relay;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpListener, TcpStream};
use std::os::windows::io::{FromRawSocket, OwnedSocket};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
use std::thread;
use std::time::Duration;

#[repr(C)]
struct Address { family: u16, port: u16, bytes: [u8; 4], padding: [u8; 8] }

impl From<SocketAddrV4> for Address {
    fn from(address: SocketAddrV4) -> Self {
        Self { family: 2, port: address.port().to_be(), bytes: address.ip().octets(), padding: [0; 8] }
    }
}

#[link(name = "Ws2_32")]
extern "system" {
    fn socket(family: i32, kind: i32, protocol: i32) -> usize;
    fn bind(socket: usize, address: *const Address, length: i32) -> i32;
    fn connect(socket: usize, address: *const Address, length: i32) -> i32;
}

fn client_at(source: Ipv4Addr, target: SocketAddrV4) -> TcpStream {
    let raw = unsafe { socket(2, 1, 0) };
    assert_ne!(raw, usize::MAX);
    let owned = unsafe { OwnedSocket::from_raw_socket(raw as _) };
    assert_eq!(unsafe { bind(raw, &SocketAddrV4::new(source, 0).into(), 16) }, 0);
    assert_eq!(unsafe { connect(raw, &target.into(), 16) }, 0);
    TcpStream::from(owned)
}

fn main() {
    let original = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = original.local_addr().unwrap().port();
    let front = SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 2), port);
    let back = SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 3), port);
    let upstream = TcpListener::bind(back).unwrap();
    let relay = Relay::bind(front, back).expect("the original localhost listener must coexist");
    assert!(Relay::bind(front, back).is_err(), "duplicate listener acquired the same address");
    let wildcard = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).ok();

    let worker_done = Arc::new(AtomicBool::new(false));
    let worker_stop = worker_done.clone();
    let accept = thread::spawn(move || {
        while !worker_stop.load(Ordering::Acquire) {
            relay.poll().unwrap();
            thread::sleep(Duration::from_millis(5));
        }
    });
    let (connected, peer) = mpsc::channel();
    let backend = thread::spawn(move || {
        let (mut socket, address) = upstream.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = [0; 5];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"hello");
        socket.write_all(b"world").unwrap();
        connected.send(address.ip()).unwrap();
        let terminal = socket.read(&mut request);
        assert!(matches!(terminal, Ok(0)) || terminal.is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionReset));
    });
    let mut client = client_at(Ipv4Addr::new(127, 0, 0, 4), front);
    let source = client.local_addr().unwrap().ip();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    client.write_all(b"hello").unwrap();
    let mut response = [0; 5];
    client.read_exact(&mut response).unwrap();
    assert_eq!(&response, b"world");
    drop(wildcard);
    let backend_peer = peer.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_ne!(source, backend_peer, "the upstream peer is the relay, not the client");
    worker_done.store(true, Ordering::Release);
    accept.join().unwrap();
    let terminal = client.read(&mut response);
    assert!(matches!(terminal, Ok(0)) || terminal.is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionReset));
    client.shutdown(Shutdown::Both).ok();
    backend.join().unwrap();
    assert!(TcpStream::connect_timeout(&front.into(), Duration::from_secs(1)).is_err(), "relay still accepts after cleanup");
    let direct = TcpStream::connect(original.local_addr().unwrap()).unwrap();
    assert_eq!(original.accept().unwrap().1, direct.local_addr().unwrap());
    println!("{{\"actualWindowsTcp\":true,\"loopbackCoexistence\":true,\"exclusiveBinding\":true,\"twoWayTransfer\":true,\"activeConnectionClosed\":true,\"listenerReleased\":true,\"clientIpPreserved\":false,\"localClient\":\"{source}\",\"upstreamPeer\":\"{backend_peer}\"}}");
}
'@
    [IO.File]::WriteAllText($fixture, $source.Replace('RELAY_PATH', ('"' + $relay + '"')), [Text.UTF8Encoding]::new($false))
    & rustc.exe +stable --edition=2021 $fixture -o $exe
    if ($LASTEXITCODE -ne 0) { throw "Rust fixture compilation failed (exit $LASTEXITCODE)." }
    $result = & $exe
    if ($LASTEXITCODE -ne 0) { throw "Windows relay E2E failed (exit $LASTEXITCODE)." }
    $result | ConvertFrom-Json | Out-Null
    [IO.File]::WriteAllText([IO.Path]::GetFullPath((Join-Path $root $Report)), "$result", [Text.UTF8Encoding]::new($false))
    $result
} finally {
    foreach ($file in @($fixture, $exe, [IO.Path]::ChangeExtension($exe, '.pdb'))) {
        if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
    }
    if ((Test-Path -LiteralPath $work -PathType Container) -and !(Get-ChildItem -LiteralPath $work -Force)) {
        Remove-Item -LiteralPath $work
    }
}
