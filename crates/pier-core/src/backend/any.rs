//! FFI가 사용하는 구체 백엔드 enum.
//! 프로토콜별 백엔드를 하나의 타입으로 묶어 코어의 제네릭 코드는 유지하면서
//! Swift는 Connection<AnyBackend> 하나만 다루게 한다.

use std::path::Path;
use std::time::Duration;

use crate::backend::opendal_generic::OpendalGeneric;
use crate::backend::opendal_s3::OpendalS3;
use crate::backend::{Backend, Capabilities, PutOptions};
use crate::error::Error;
use crate::item::Item;
use crate::transfer::{CancelToken, ProgressSink};

/// 지원하는 모든 백엔드 구현의 합성 타입.
/// Phase 8에서는 S3만 생성하지만, Phase 9에서 Generic 변형을 만든다.
#[derive(Clone)]
pub enum AnyBackend {
    S3(OpendalS3),
    Generic(OpendalGeneric),
}

impl Backend for AnyBackend {
    fn capabilities(&self) -> Capabilities {
        match self {
            Self::S3(backend) => backend.capabilities(),
            Self::Generic(backend) => backend.capabilities(),
        }
    }

    async fn list_folder(&self, prefix: &str) -> Result<Vec<Item>, Error> {
        match self {
            Self::S3(backend) => backend.list_folder(prefix).await,
            Self::Generic(backend) => backend.list_folder(prefix).await,
        }
    }

    async fn list_recursive(&self, prefix: &str) -> Result<Vec<Item>, Error> {
        match self {
            Self::S3(backend) => backend.list_recursive(prefix).await,
            Self::Generic(backend) => backend.list_recursive(prefix).await,
        }
    }

    async fn stat(&self, key: &str) -> Result<Item, Error> {
        match self {
            Self::S3(backend) => backend.stat(key).await,
            Self::Generic(backend) => backend.stat(key).await,
        }
    }

    async fn read_range(&self, key: &str, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        match self {
            Self::S3(backend) => backend.read_range(key, offset, len).await,
            Self::Generic(backend) => backend.read_range(key, offset, len).await,
        }
    }

    async fn create_dir(&self, key: &str) -> Result<(), Error> {
        match self {
            Self::S3(backend) => backend.create_dir(key).await,
            Self::Generic(backend) => backend.create_dir(key).await,
        }
    }

    async fn copy(&self, from: &str, to: &str) -> Result<(), Error> {
        match self {
            Self::S3(backend) => backend.copy(from, to).await,
            Self::Generic(backend) => backend.copy(from, to).await,
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        match self {
            Self::S3(backend) => backend.rename(from, to).await,
            Self::Generic(backend) => backend.rename(from, to).await,
        }
    }

    async fn delete_keys(&self, keys: &[String]) -> Result<(), Error> {
        match self {
            Self::S3(backend) => backend.delete_keys(keys).await,
            Self::Generic(backend) => backend.delete_keys(keys).await,
        }
    }

    async fn write_bytes(&self, key: &str, data: Vec<u8>) -> Result<(), Error> {
        match self {
            Self::S3(backend) => backend.write_bytes(key, data).await,
            Self::Generic(backend) => backend.write_bytes(key, data).await,
        }
    }

    async fn put_file(
        &self,
        key: &str,
        src: &Path,
        opts: PutOptions,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), Error> {
        match self {
            Self::S3(backend) => backend.put_file(key, src, opts, progress, cancel).await,
            Self::Generic(backend) => backend.put_file(key, src, opts, progress, cancel).await,
        }
    }

    async fn presign_read(&self, key: &str, expires: Duration) -> Result<String, Error> {
        match self {
            Self::S3(backend) => backend.presign_read(key, expires).await,
            Self::Generic(backend) => backend.presign_read(key, expires).await,
        }
    }
}
