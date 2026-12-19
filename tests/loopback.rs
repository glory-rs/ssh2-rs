extern crate ssh2;

use std::io::{ErrorKind, Seek, SeekFrom};
use std::net::TcpStream;
use std::task::Poll;
use std::time::{Duration, Instant};

#[test]
#[ignore = "run python tests/loopback.py"]
fn session_cleanup_and_nonblocking_directory() {
    let port = std::env::var("SFTP_FIXTURE_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let mut session = ssh2::Session::new().unwrap();
    let transport = TcpStream::connect(("127.0.0.1", port)).unwrap();
    session.set_tcp_stream(transport.try_clone().unwrap());
    session.set_timeout(5000);
    session
        .method_pref(ssh2::MethodType::Kex, "diffie-hellman-group14-sha256")
        .unwrap();
    session.handshake().unwrap();
    let _ = session.auth_methods("fixture");
    assert!(session.authenticated());
    let sftp = session.sftp().unwrap();
    let mut file = sftp.open("sample").unwrap();
    assert_eq!(
        file.seek(SeekFrom::End(-9)).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(file.seek(SeekFrom::Start(u64::MAX)).unwrap(), u64::MAX);
    assert_eq!(
        file.seek(SeekFrom::Current(1)).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(file.stream_position().unwrap(), u64::MAX);
    let files = sftp.readdir(".").unwrap();
    assert_eq!(files.len(), 3);
    let mut dir = sftp.opendir(".").unwrap();
    session.set_blocking(false);
    assert!(sftp.readdir(".").is_err());
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut names = Vec::new();
    loop {
        assert!(Instant::now() < deadline);
        match dir.poll_readdir().unwrap() {
            Poll::Pending => std::thread::sleep(Duration::from_millis(1)),
            Poll::Ready(Some((name, _))) => names.push(name.to_string_lossy().len()),
            Poll::Ready(None) => break,
        }
    }
    assert_eq!(names, [1, 250, 1]);
    // File and subsystem Drop must not acquire the session lock, even
    // if another thread is holding it for an unrelated operation.
    let guard = session.raw();
    let (done, completion) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        drop(file);
        drop(sftp);
        drop(dir);
        done.send(()).unwrap();
    });
    completion.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(guard);
    worker.join().unwrap();
    let mut retries = 0;
    loop {
        assert!(Instant::now() < deadline);
        match session.drain_sftp() {
            Ok(()) => break,
            Err(e)
                if e.code()
                    == ssh2::ErrorCode::Session(ssh2::libssh2_sys::LIBSSH2_ERROR_EAGAIN) =>
            {
                retries += 1;
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => panic!("{}", e),
        }
    }
    assert!(retries > 1);
    assert!(!session.is_blocking());
    session.set_blocking(true);
    session.sftp().unwrap().shutdown().unwrap();
    let sftp = session.sftp().unwrap();
    let file = sftp.open("interrupted").unwrap();
    transport.shutdown(std::net::Shutdown::Both).unwrap();
    drop(file);
    assert!(session.drain_sftp().is_err());
    drop(sftp);
    // Terminal errors must consume the failed operation, even on disconnect.
    let _ = session.drain_sftp();
    assert!(session.drain_sftp().is_ok());
}
