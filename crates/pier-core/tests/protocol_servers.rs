//! SFTP/FTP/WebDAV 로컬 Docker 서버 통합 테스트.
//! 각 서버는 docker/compose.yml을 띄운 뒤 PIER_TEST_SFTP/FTP/WEBDAV=1로 켠다.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use pier_core::config::{ConnectionConfig, Protocol, Provider};
use pier_core::enumerate::Connection;
use pier_core::metadata::MetadataStore;
use pier_core::transfer::{CancelToken, ProgressSink, UploadMode};
use pier_core::{ops, AnyBackend, Backend, Error, ObjectVersion};

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pier-protocol-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct NoopProgress;
impl ProgressSink for NoopProgress {
    fn on_progress(&self, _transferred: u64, _total: u64) {}
}

/// 첫 진행률 통지에서 업로드를 취소하는 싱크.
struct CancelAfterStart {
    token: CancelToken,
    fired: Mutex<bool>,
}
impl ProgressSink for CancelAfterStart {
    fn on_progress(&self, transferred: u64, _total: u64) {
        if transferred > 0 {
            let mut fired = self.fired.lock().unwrap();
            if !*fired {
                *fired = true;
                self.token.cancel();
            }
        }
    }
}

fn enabled(protocol: Protocol) -> bool {
    let key = match protocol {
        Protocol::Sftp => "PIER_TEST_SFTP",
        Protocol::Ftp => "PIER_TEST_FTP",
        Protocol::WebDav => "PIER_TEST_WEBDAV",
        Protocol::S3 => unreachable!(),
    };
    std::env::var(key).as_deref() == Ok("1")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn config(protocol: Protocol) -> ConnectionConfig {
    let (host, port, username, root, use_tls, key_file, known_hosts) = match protocol {
        Protocol::Sftp => (
            "127.0.0.1",
            2222,
            "pier",
            "/upload",
            false,
            Some(
                repo_root()
                    .join("docker/sftp-keys/pier_test_key")
                    .to_string_lossy()
                    .into_owned(),
            ),
            Some("accept".to_string()),
        ),
        Protocol::Ftp => ("127.0.0.1", 2121, "pier", "/home/pier", false, None, None),
        Protocol::WebDav => ("127.0.0.1", 8080, "pier", "/webdav", false, None, None),
        Protocol::S3 => unreachable!(),
    };
    ConnectionConfig {
        id: format!("{protocol:?}"),
        display_name: format!("{protocol:?} 테스트"),
        protocol,
        provider: Provider::Custom,
        endpoint: None,
        region: String::new(),
        bucket: String::new(),
        prefix: None,
        path_style: false,
        access_key_id: String::new(),
        host: Some(host.to_string()),
        port: Some(port),
        username: Some(username.to_string()),
        root_path: Some(root.to_string()),
        use_tls,
        key_file,
        known_hosts_strategy: known_hosts,
        chunk_size_mb: None,
        concurrency: None,
    }
}

fn secret(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Sftp => "",
        Protocol::Ftp | Protocol::WebDav => "pierpass",
        Protocol::S3 => unreachable!(),
    }
}

async fn open(protocol: Protocol, cache: &Path) -> Connection<AnyBackend> {
    // openssh가 만드는 control socket은 Unix socket 경로 길이 제한이 있으므로
    // 테스트에서는 짧은 상태 경로를 사용한다. opendal이 UserKnownHostsFile을
    // 노출하지 않으므로 PATH 앞쪽의 ssh wrapper로 테스트 전용 known_hosts를
    // 강제해 사용자 ~/.ssh/known_hosts를 읽거나 쓰지 않게 한다.
    let test_home = Path::new("/tmp").join(format!("pier-test-home-{}", std::process::id()));
    let test_bin = test_home.join("bin");
    let known_hosts = test_home.join("known_hosts");
    std::fs::create_dir_all(&test_bin).unwrap();
    std::fs::write(&known_hosts, b"").unwrap();
    std::fs::write(
        test_bin.join("ssh"),
        format!(
            "#!/bin/sh\nexec /usr/bin/ssh -o UserKnownHostsFile={} \"$@\"\n",
            known_hosts.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(test_bin.join("ssh"), std::fs::Permissions::from_mode(0o700))
            .unwrap();
    }
    let original_path = std::env::var("PATH").unwrap_or_default();
    unsafe {
        std::env::set_var("XDG_STATE_HOME", "/tmp/pier-xdg-state");
        std::env::set_var("PATH", format!("{}:{}", test_bin.display(), original_path));
    }
    let mut config = config(protocol);
    if protocol == Protocol::Sftp {
        // git은 0600 권한을 보존하지 않으므로 저장소의 테스트 키를 그대로 쓰면
        // 체크아웃 환경에 따라 ssh가 "unprotected private key"로 거부할 수 있다.
        // 테스트 전용 위치에 복사해 권한을 맞춘 뒤 그 경로를 넘긴다.
        let source = repo_root().join("docker/sftp-keys/pier_test_key");
        let key_copy = test_home.join("pier_test_key");
        std::fs::copy(source, &key_copy).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key_copy, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        config.key_file = Some(key_copy.to_string_lossy().into_owned());
    }
    Connection::<AnyBackend>::open_any(&config, secret(protocol), cache).expect("연결 열기 실패")
}

fn opts() -> pier_core::TransferOptions {
    pier_core::TransferOptions {
        chunk_size: 8 * 1024 * 1024,
        concurrency: 1,
    }
}

fn store() -> Mutex<MetadataStore> {
    Mutex::new(MetadataStore::open_in_memory().expect("메타데이터 열기 실패"))
}

/// 공통 탐색·전송·삭제·이름 변경 경로.
async fn exercise_protocol(protocol: Protocol) {
    if !enabled(protocol) {
        eprintln!("{protocol:?} 테스트 건너뜀");
        return;
    }
    let temp = TempDir::new();
    let conn = open(protocol, &temp.0).await;
    assert!(conn.test_connection().await.expect("연결 테스트 실패"));

    let unique = format!("pier-it-{}-{}", std::process::id(), now_ms());
    conn.create_folder("", &unique)
        .await
        .expect("폴더 생성 실패");
    let parent = format!("{unique}/");
    conn.create_folder(&parent, "sub")
        .await
        .expect("중첩 폴더 생성 실패");

    // 소용량 업로드 + 한글 이름 목록/stat.
    let small = temp.0.join("small.txt");
    std::fs::write(&small, b"hello protocol").unwrap();
    let item = conn
        .upload(
            &small,
            &format!("{parent}sub/"),
            "한글 파일.txt",
            &UploadMode::Fail,
            &opts(),
            &NoopProgress,
            &CancelToken::new(),
        )
        .await
        .expect("소용량 업로드 실패");
    assert_eq!(item.size, 14);
    let list = conn
        .list_folder(&format!("{parent}sub/"), None)
        .await
        .expect("목록 실패");
    assert!(list.items.iter().any(|i| i.name == "한글 파일.txt"));

    // 수십 MB 업로드 후 다운로드 크기 검증.
    let big = temp.0.join("big.bin");
    let big_size = 24 * 1024 * 1024usize;
    std::fs::write(&big, vec![7u8; big_size]).unwrap();
    conn.upload(
        &big,
        &parent,
        "big.bin",
        &UploadMode::Fail,
        &opts(),
        &NoopProgress,
        &CancelToken::new(),
    )
    .await
    .expect("대용량 업로드 실패");
    let downloaded = temp.0.join("downloaded.bin");
    let written = conn
        .download(
            &format!("{parent}big.bin"),
            &downloaded,
            &opts(),
            &NoopProgress,
            &CancelToken::new(),
        )
        .await
        .expect("다운로드 실패");
    assert_eq!(written, big_size as u64);
    assert_eq!(
        std::fs::metadata(&downloaded).unwrap().len(),
        big_size as u64
    );

    // 범위 읽기.
    let backend = conn.backend().clone();
    let range = backend
        .read_range(&format!("{parent}big.bin"), 1024, 128)
        .await
        .expect("범위 읽기 실패");
    assert_eq!(range.len(), 128);
    assert!(range.iter().all(|b| *b == 7));

    // 업로드 취소 시 새 객체의 부분 파일은 남지 않아야 한다.
    let cancel = CancelToken::new();
    let sink = CancelAfterStart {
        token: cancel.clone(),
        fired: Mutex::new(false),
    };
    let err = conn
        .upload(
            &big,
            &parent,
            "cancelled.bin",
            &UploadMode::Fail,
            &opts(),
            &sink,
            &cancel,
        )
        .await
        .expect_err("취소돼야 한다");
    assert!(matches!(err, Error::Cancelled(_)));
    assert!(matches!(
        backend.stat(&format!("{parent}cancelled.bin")).await,
        Err(Error::NotFound(_))
    ));
    // FTP의 OpenDAL writer는 대상 이름에 8자리 임의 접미사를 붙인
    // 임시 파일을 먼저 쓴다. 취소 후 그 조각도 루트에 남지 않아야 한다.
    let root_after_cancel = backend
        .list_folder("")
        .await
        .expect("취소 후 루트 목록 실패");
    let temp_leftovers: Vec<_> = root_after_cancel
        .iter()
        .filter(|item| {
            item.name
                .strip_prefix("cancelled.bin.")
                .is_some_and(|suffix| {
                    suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
                })
        })
        .collect();
    assert!(
        temp_leftovers.is_empty(),
        "임시 파일 남음: {temp_leftovers:?}"
    );

    // ETag가 없는 범용 백엔드는 크기+수정 시각으로 버전을 비교한다.
    let seen = conn
        .stat(&format!("{parent}sub/한글 파일.txt"))
        .await
        .expect("stat 실패");
    let version = ObjectVersion::from_item(&seen);
    conn.upload(
        &small,
        &format!("{parent}sub/"),
        "한글 파일.txt",
        &UploadMode::Replace {
            if_match: Some(version.clone()),
        },
        &opts(),
        &NoopProgress,
        &CancelToken::new(),
    )
    .await
    .expect("같은 버전 대치 실패");
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    // pure-ftpd의 목록 시각은 분 단위라 같은 분의 같은 크기 변경은 구분할 수
    // 없다. FTP는 크기 변화로 충돌을 검증하고, SFTP/WebDAV는 같은 크기의
    // 시각 변화까지 검증한다.
    let changed = if protocol == Protocol::Ftp {
        b"hello protocol-CHANGED".to_vec()
    } else {
        b"hello protocoY".to_vec()
    };
    backend
        .write_bytes(&format!("{parent}sub/한글 파일.txt"), changed)
        .await
        .expect("원격 변경 실패");
    let err = conn
        .upload(
            &small,
            &format!("{parent}sub/"),
            "한글 파일.txt",
            &UploadMode::Replace {
                if_match: Some(version),
            },
            &opts(),
            &NoopProgress,
            &CancelToken::new(),
        )
        .await
        .expect_err("원격 변경은 Conflict여야 한다");
    assert!(matches!(err, Error::Conflict(_)), "{err:?}");

    // 파일 이름 변경. 기존 대상과의 충돌은 ops::rename이 먼저 Conflict로 거부한다.
    backend
        .write_bytes(&format!("{parent}sub/existing.txt"), b"existing".to_vec())
        .await
        .expect("충돌 대상 생성 실패");
    let err = conn
        .rename(
            &format!("{parent}sub/한글 파일.txt"),
            &format!("{parent}sub/"),
            "existing.txt",
        )
        .await
        .expect_err("기존 대상으로의 이름 변경은 Conflict여야 한다");
    assert!(matches!(err, Error::Conflict(_)), "{err:?}");
    conn.rename(
        &format!("{parent}sub/한글 파일.txt"),
        &format!("{parent}sub/"),
        "renamed.txt",
    )
    .await
    .expect("파일 이름 변경 실패");
    conn.rename(&format!("{parent}sub/"), &parent, "sub-renamed")
        .await
        .expect("폴더 이름 변경 실패");
    // FTP RNFR/RNTO는 디렉터리 트리를 한 번에 옮기므로 하위 파일도 따라와야 한다.
    conn.stat(&format!("{parent}sub-renamed/renamed.txt"))
        .await
        .expect("폴더 이름 변경 후 하위 파일 확인 실패");

    // 공개 ops::delete 경로로 중첩 폴더 삭제.
    let store = store();
    ops::delete(&backend, &store, &parent)
        .await
        .expect("폴더 삭제 실패");
    assert!(matches!(
        backend.stat(&parent).await,
        Err(Error::NotFound(_))
    ));
    // 일부 파일서버형 백엔드는 끝 '/'가 붙은 디렉터리 stat을 실제 존재와
    // 무관하게 NotFound로 돌릴 수 있다. 루트 목록에 폴더가 없는지까지 확인한다.
    let root_items = backend.list_folder("").await.expect("루트 목록 실패");
    assert!(
        !root_items.iter().any(|item| item.key == parent),
        "삭제한 폴더가 루트 목록에 남아 있다"
    );
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[tokio::test]
async fn sftp_server_roundtrip() {
    exercise_protocol(Protocol::Sftp).await;
}

#[tokio::test]
async fn ftp_server_roundtrip_and_rename() {
    exercise_protocol(Protocol::Ftp).await;
}

#[tokio::test]
async fn webdav_server_roundtrip() {
    exercise_protocol(Protocol::WebDav).await;
}
