use std::{
    collections::HashMap,
    io,
    net::{Shutdown, SocketAddrV4, TcpListener, TcpStream},
    sync::{atomic::{AtomicUsize, Ordering}, Arc, Mutex},
    thread,
    time::Duration,
};

static REFUSED: Mutex<Option<std::time::Instant>> = Mutex::new(None);

pub(super) fn limit_reached() -> bool {
    REFUSED.lock().unwrap().is_some_and(|time| time.elapsed() < Duration::from_secs(60))
}

#[cfg(windows)]
fn monitor_peer(stream: &TcpStream) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAIoctl(socket: usize, code: u32, input: *const u32, size: u32, output: *mut u8,
            capacity: u32, returned: *mut u32, overlapped: *mut u8, completion: *mut u8) -> i32;
        fn WSAGetLastError() -> i32;
    }
    const SIO_KEEPALIVE_VALS: u32 = 0x98000004;
    let settings = [1u32, 120_000, 10_000];
    let mut returned = 0;
    let result = unsafe {
        WSAIoctl(stream.as_raw_socket() as usize, SIO_KEEPALIVE_VALS,
            settings.as_ptr(), std::mem::size_of_val(&settings) as u32, std::ptr::null_mut(), 0,
            &mut returned, std::ptr::null_mut(), std::ptr::null_mut())
    };
    if result != 0 { return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() })); }
    Ok(())
}

static CONNECTIONS: AtomicUsize = AtomicUsize::new(0);
static NEXT_CONNECTION: AtomicUsize = AtomicUsize::new(0);

type Sessions = Arc<Mutex<Option<HashMap<usize, Vec<TcpStream>>>>>;

pub(super) struct Relay {
    listener: TcpListener,
    target: SocketAddrV4,
    sessions: Sessions,
}

struct Session {
    id: usize,
    sessions: Sessions,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(sessions) = self.sessions.lock().unwrap().as_mut() {
            sessions.remove(&self.id);
        }
        CONNECTIONS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Relay {
    pub(super) fn bind(address: SocketAddrV4, target: SocketAddrV4) -> io::Result<Self> {
        let listener = exclusive_listener(address)?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener, target, sessions: Arc::new(Mutex::new(Some(HashMap::new()))) })
    }

    pub(super) fn poll(&self) -> io::Result<()> {
        for _ in 0..8 {
            match self.listener.accept() {
                Ok((client, _)) => {
                    if client.set_nonblocking(false).is_ok() {
                        self.forward(client);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn forward(&self, mut client: TcpStream) {
        #[cfg(windows)]
        if monitor_peer(&client).is_err() { return; }
        let Ok(cancel_client) = client.try_clone() else { return };
        if CONNECTIONS.fetch_add(1, Ordering::Relaxed) >= 128 {
            *REFUSED.lock().unwrap() = Some(std::time::Instant::now());
            CONNECTIONS.fetch_sub(1, Ordering::Relaxed);
            return;
        }
        let id = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
        let session = Session { id, sessions: self.sessions.clone() };
        self.sessions.lock().unwrap().as_mut().unwrap().insert(id, vec![cancel_client]);
        let address = self.target;
        let _ = thread::Builder::new().spawn(move || {
            let Ok(mut target) = TcpStream::connect_timeout(&address.into(), Duration::from_secs(3)) else { return };
            {
                #[cfg(windows)]
                if monitor_peer(&target).is_err() { return; }
                let mut sessions = session.sessions.lock().unwrap();
                let Some(streams) = sessions.as_mut().and_then(|items| items.get_mut(&id)) else { return };
                let Ok(cancel_target) = target.try_clone() else { return };
                streams.push(cancel_target);
            }
            let (Ok(mut client_reader), Ok(mut target_reader)) = (client.try_clone(), target.try_clone()) else { return };
            thread::scope(|scope| {
                let upload = thread::Builder::new().spawn_scoped(scope, || copy(&mut client_reader, &mut target));
                if upload.is_ok() {
                    copy(&mut target_reader, &mut client);
                }
            });
            drop(session);
        });
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(sessions) = self.sessions.lock().unwrap().take() {
            for socket in sessions.into_values().flatten() {
                let _ = socket.shutdown(Shutdown::Both);
            }
        }
    }
}

fn copy(source: &mut TcpStream, destination: &mut TcpStream) {
    if io::copy(source, destination).is_ok() {
        let _ = destination.shutdown(Shutdown::Write);
    } else {
        let _ = source.shutdown(Shutdown::Both);
        let _ = destination.shutdown(Shutdown::Both);
    }
}

#[cfg(not(windows))]
fn exclusive_listener(address: SocketAddrV4) -> io::Result<TcpListener> {
    TcpListener::bind(address)
}

#[cfg(windows)]
fn exclusive_listener(address: SocketAddrV4) -> io::Result<TcpListener> {
    use std::{ffi::{c_char, c_void}, os::windows::io::{FromRawSocket, OwnedSocket}, sync::OnceLock};

    #[repr(C)]
    struct Address {
        family: u16,
        port: u16,
        ipv4: [u8; 4],
        zero: [u8; 8],
    }

    #[link(name = "Ws2_32")]
    extern "system" {
        fn WSAStartup(version: u16, data: *mut c_void) -> i32;
        fn WSAGetLastError() -> i32;
        fn WSASocketW(family: i32, kind: i32, protocol: i32, info: *mut c_void, group: u32, flags: u32) -> usize;
        fn setsockopt(socket: usize, level: i32, name: i32, value: *const c_char, length: i32) -> i32;
        fn bind(socket: usize, address: *const Address, length: i32) -> i32;
        fn listen(socket: usize, backlog: i32) -> i32;
    }

    const AF_INET: i32 = 2;
    const SOCK_STREAM: i32 = 1;
    const SOL_SOCKET: i32 = 0xffff;
    const SO_EXCLUSIVEADDRUSE: i32 = !4;
    static STARTUP: OnceLock<i32> = OnceLock::new();

    let startup = *STARTUP.get_or_init(|| unsafe { WSAStartup(0x0202, [0u64; 64].as_mut_ptr().cast()) });
    if startup != 0 {
        return Err(io::Error::from_raw_os_error(startup));
    }
    const OVERLAPPED_NON_INHERITABLE: u32 = 0x81;
    let raw = unsafe { WSASocketW(AF_INET, SOCK_STREAM, 0, std::ptr::null_mut(), 0, OVERLAPPED_NON_INHERITABLE) };
    if raw == usize::MAX {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    let owned = unsafe { OwnedSocket::from_raw_socket(raw as _) };
    let enabled = 1i32;
    let address = Address { family: AF_INET as u16, port: address.port().to_be(), ipv4: address.ip().octets(), zero: [0; 8] };
    let status = unsafe { setsockopt(raw, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&enabled as *const i32).cast(), 4) };
    if status != 0 || unsafe { bind(raw, &address, 16) } != 0 || unsafe { listen(raw, 128) } != 0 {
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    Ok(TcpListener::from(owned))
}
