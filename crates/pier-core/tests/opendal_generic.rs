//! 범용 OpenDAL 백엔드를 로컬 파일시스템 서비스로 검증한다.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use opendal::services::Fs;
use opendal::Operator;
use pier_core::backend::{PutOptions, WriteCondition};
use pier_core::metadata::MetadataStore;
use pier_core::{ops, Backend, CancelToken, Error, OpendalGeneric, ProgressSink};

struct NoopProgress;
impl ProgressSink for NoopProgress {
    fn on_progress(&self, _transferred: u64, _total: u64) {}
}

struct TempRoot(PathBuf);
impl TempRoot {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pier-generic-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn backend(root: &Path) -> OpendalGeneric {
    let op =
        Operator::new(Fs::default().root(&root.to_string_lossy())).expect("fs Operator 생성 실패");
    OpendalGeneric::new(op)
}

/// 중첩 폴더 fixture를 만든다.
async fn seed_nested(backend: &OpendalGeneric) {
    backend.create_dir("d/").await.unwrap();
    backend.create_dir("d/sub/").await.unwrap();
    backend
        .write_bytes("d/sub/x.txt", b"x".to_vec())
        .await
        .unwrap();
    backend.write_bytes("d/a.txt", b"a".to_vec()).await.unwrap();
}

fn put_opts() -> PutOptions {
    PutOptions {
        condition: WriteCondition::Any,
        part_size: 16 * 1024 * 1024,
        concurrency: 2,
    }
}

#[tokio::test]
async fn generic_fs_crud_list_range_rename_and_capabilities() {
    let temp = TempRoot::new();
    let backend = backend(&temp.0);

    let caps = backend.capabilities();
    assert!(caps.server_copy);
    assert!(caps.native_rename);
    assert!(!caps.presign);
    assert!(!caps.multipart_resume);
    assert!(!caps.etag);
    assert!(!caps.storage_class);

    backend.create_dir("docs/").await.unwrap();
    backend
        .write_bytes("docs/hello.txt", b"abcdef".to_vec())
        .await
        .unwrap();

    let folder = backend.list_folder("").await.unwrap();
    assert!(folder.iter().any(|item| item.key == "docs/" && item.is_dir));
    let entries = backend.list_folder("docs/").await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].key, "docs/hello.txt");
    assert_eq!(entries[0].size, 6);

    let stat = backend.stat("docs/hello.txt").await.unwrap();
    assert_eq!(stat.size, 6);
    assert!(stat.last_modified_ms.is_some());
    assert_eq!(
        backend.read_range("docs/hello.txt", 2, 3).await.unwrap(),
        b"cde"
    );

    backend
        .rename("docs/hello.txt", "docs/renamed.txt")
        .await
        .unwrap();
    assert!(matches!(
        backend.stat("docs/hello.txt").await,
        Err(Error::NotFound(_))
    ));
    assert_eq!(backend.stat("docs/renamed.txt").await.unwrap().size, 6);

    backend
        .delete_keys(&["docs/renamed.txt".to_string(), "docs/".to_string()])
        .await
        .unwrap();
    assert!(backend.list_folder("").await.unwrap().is_empty());
}

#[tokio::test]
async fn generic_fs_put_file_and_cancel() {
    let temp = TempRoot::new();
    let backend = backend(&temp.0);
    let src = temp.0.join("src.bin");
    std::fs::write(&src, b"streaming-data").unwrap();

    backend
        .put_file(
            "out.bin",
            &src,
            put_opts(),
            &NoopProgress,
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(temp.0.join("out.bin")).unwrap(),
        b"streaming-data"
    );

    // 이미 취소된 토큰으로 시작하면 업로드하지 않고 새 객체를 남기지도 않는다.
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = backend
        .put_file("cancelled.bin", &src, put_opts(), &NoopProgress, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Cancelled(_)));
    assert!(!temp.0.join("cancelled.bin").exists());
}

#[tokio::test]
async fn generic_fs_conditional_write_uses_size_and_mtime_without_etag() {
    let temp = TempRoot::new();
    let backend = backend(&temp.0);
    let src = temp.0.join("src.txt");
    std::fs::write(&src, b"new").unwrap();
    backend.write_bytes("obj", b"old".to_vec()).await.unwrap();
    let seen = backend.stat("obj").await.unwrap();
    let mut version = pier_core::ObjectVersion::from_item(&seen);
    version.etag = None;

    let mut opts = put_opts();
    opts.condition = WriteCondition::IfMatch(version.clone());
    backend
        .put_file("obj", &src, opts, &NoopProgress, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(std::fs::read(temp.0.join("obj")).unwrap(), b"new");

    // 크기는 같게 맞춰도 수정 시각이 다르면 충돌이다.
    std::fs::write(&src, b"zzz").unwrap();
    let mut opts = put_opts();
    opts.condition = WriteCondition::IfMatch(version);
    let err = backend
        .put_file("obj", &src, opts, &NoopProgress, &CancelToken::new())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)));
}

#[tokio::test]
async fn generic_fs_ops_delete_removes_nested_folder() {
    let temp = TempRoot::new();
    let backend = backend(&temp.0);
    seed_nested(&backend).await;
    let store = Mutex::new(MetadataStore::open_in_memory().expect("메타데이터 열기 실패"));

    // 실제 공개 경로는 부모 키를 먼저 delete_keys에 넣는다. 백엔드가
    // 자식→부모 순서로 바꿔 지우므로 중첩 폴더가 모두 지워져야 한다.
    ops::delete(&backend, &store, "d/").await.unwrap();

    assert!(backend.list_recursive("").await.unwrap().is_empty());
    assert!(!temp.0.join("d").exists());
}

#[tokio::test]
async fn generic_fs_delete_keys_sorts_mixed_input_child_first() {
    let temp = TempRoot::new();
    let backend = backend(&temp.0);
    seed_nested(&backend).await;

    // 부모가 자식보다 앞에 있는 섞인 순서로 직접 호출해도
    // delete_keys 내부 정렬이 삭제 순서를 바로잡아야 한다.
    backend
        .delete_keys(&[
            "d/".to_string(),
            "d/sub/x.txt".to_string(),
            "d/a.txt".to_string(),
            "d/sub/".to_string(),
        ])
        .await
        .unwrap();

    assert!(backend.list_recursive("").await.unwrap().is_empty());
    assert!(!temp.0.join("d").exists());
}
