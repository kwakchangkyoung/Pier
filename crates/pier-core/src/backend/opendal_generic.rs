//! 서비스 종류를 모르는 범용 OpenDAL 백엔드.
//! SFTP/FTP/WebDAV처럼 S3가 아닌 서비스의 Operator를 감싸며,
//! 서비스별 Operator 생성은 Phase 9의 연결 설정 코드가 담당한다.

use std::path::Path;

use opendal::options::WriteOptions;
use opendal::{EntryMode, Operator};

use crate::backend::ftp_rename::FtpRename;
use crate::backend::opendal_util::{
    cancelled_error, delete_quietly, entries_to_items, item_from_metadata, put_single,
    put_streaming,
};
use crate::backend::{Backend, Capabilities, PutOptions, WriteCondition};
use crate::error::Error;
use crate::item::Item;
use crate::transfer::{CancelToken, ProgressSink};

/// 임의의 OpenDAL Operator를 감싼 범용 백엔드.
/// S3 전용 기능(presign, storage class, 재개 가능한 멀티파트)은 제공하지 않는다.
#[derive(Clone)]
pub struct OpendalGeneric {
    operator: Operator,
    capabilities: Capabilities,
    /// OpenDAL이 노출하지 않는 FTP RNFR/RNTO 경로.
    ftp_rename: Option<FtpRename>,
}

impl OpendalGeneric {
    /// 이미 root가 연결 루트로 설정된 Operator를 감싼다.
    /// 기능 목록은 OpenDAL이 보고하는 effective capability에서 계산한다.
    /// (현재 사용 중인 opendal 0.59.5는 full_capability 대신 capability()를 노출한다.)
    pub fn new(operator: Operator) -> Self {
        let cap = operator.info().capability();
        Self {
            operator,
            ftp_rename: None,
            capabilities: Capabilities {
                presign: false,
                multipart_resume: false,
                server_copy: cap.copy,
                native_rename: cap.rename,
                // OpenDAL capability에는 ETag 제공 여부를 알려주는 필드가 없다.
                // 범용 서비스에서는 안정적 ETag를 보장할 수 없으므로 크기+수정 시각 경로를 쓴다.
                etag: false,
                storage_class: false,
                conditional_write: cap.write_with_if_match || cap.write_with_if_not_exists,
            },
        }
    }

    /// FTP 전용 rename 구현을 붙인다. OpenDAL capability에는 rename이
    /// false로 보고되므로 여기서만 native_rename을 true로 바꾼다.
    pub fn with_ftp_rename(mut self, rename: FtpRename) -> Self {
        self.ftp_rename = Some(rename);
        self.capabilities.native_rename = true;
        self
    }

    /// 조건부 쓰기 사전 검사와 OpenDAL 헤더 옵션을 만든다.
    async fn condition_options(
        &self,
        key: &str,
        condition: &WriteCondition,
    ) -> Result<(WriteOptions, bool), Error> {
        let existing = match self.stat(key).await {
            Ok(item) => Some(item),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(e),
        };
        let existed = existing.is_some();
        condition.validate_existing(existing.as_ref(), key, self.capabilities.etag)?;

        let cap = self.operator.info().capability();
        let mut opts = WriteOptions::default();
        if self.capabilities.conditional_write {
            match condition {
                WriteCondition::Any => {}
                WriteCondition::NotExists => {
                    if cap.write_with_if_not_exists {
                        opts.if_not_exists = true;
                    }
                }
                WriteCondition::IfMatch(version) => {
                    if cap.write_with_if_match {
                        opts.if_match = version.etag.clone();
                    }
                }
            }
        }
        Ok((opts, existed))
    }
}

impl Backend for OpendalGeneric {
    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    async fn list_folder(&self, prefix: &str) -> Result<Vec<Item>, Error> {
        let entries = self
            .operator
            .list_with(prefix)
            .recursive(false)
            .await
            .map_err(|e| Error::from_opendal(e, "list", prefix))?;
        Ok(entries_to_items(entries, prefix))
    }

    async fn list_recursive(&self, prefix: &str) -> Result<Vec<Item>, Error> {
        let entries = self
            .operator
            .list_with(prefix)
            .recursive(true)
            .await
            .map_err(|e| Error::from_opendal(e, "list", prefix))?;
        Ok(entries_to_items(entries, prefix))
    }

    async fn stat(&self, key: &str) -> Result<Item, Error> {
        let meta = self
            .operator
            .stat(key)
            .await
            .map_err(|e| Error::from_opendal(e, "stat", key))?;
        if key.ends_with('/') && meta.mode() != EntryMode::DIR {
            Ok(Item::folder(key))
        } else {
            Ok(item_from_metadata(key, &meta))
        }
    }

    async fn read_range(&self, key: &str, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let reader = self
            .operator
            .reader(key)
            .await
            .map_err(|e| Error::from_opendal(e, "read", key))?;
        let buf = reader
            .read(offset..offset + len)
            .await
            .map_err(|e| Error::from_opendal(e, "read", key))?;
        Ok(buf.to_vec())
    }

    async fn create_dir(&self, key: &str) -> Result<(), Error> {
        self.operator
            .create_dir(key)
            .await
            .map_err(|e| Error::from_opendal(e, "mkdir", key))
    }

    async fn copy(&self, from: &str, to: &str) -> Result<(), Error> {
        if !self.capabilities.server_copy {
            return Err(Error::Unsupported(
                "이 백엔드는 서버 측 복사를 지원하지 않습니다".to_string(),
            ));
        }
        self.operator
            .copy(from, to)
            .await
            .map_err(|e| Error::from_opendal(e, "copy", from))?;
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        if !self.capabilities.native_rename {
            return Err(Error::Unsupported(
                "이 백엔드는 원자적 이름 변경을 지원하지 않습니다".to_string(),
            ));
        }
        if let Some(ftp_rename) = &self.ftp_rename {
            return ftp_rename.rename(from, to).await;
        }
        self.operator
            .rename(from, to)
            .await
            .map_err(|e| Error::from_opendal(e, "rename", from))
    }

    async fn delete_keys(&self, keys: &[String]) -> Result<(), Error> {
        // 파일시스템형 서비스는 비어 있지 않은 디렉터리를 지울 수 없다.
        // 부모 폴더 키는 그 하위 키의 접두사이므로 키 내림차순 정렬이면
        // 항상 자식이 부모보다 먼저 지워진다. S3처럼 순서가 무관한
        // 백엔드에는 이 정렬을 적용하지 않는다.
        let mut ordered = keys.to_vec();
        ordered.sort_by(|a, b| b.cmp(a));
        self.operator
            .delete_iter(ordered)
            .await
            .map_err(|e| Error::from_opendal(e, "delete", ""))
    }

    async fn write_bytes(&self, key: &str, data: Vec<u8>) -> Result<(), Error> {
        self.operator
            .write(key, data)
            .await
            .map_err(|e| Error::from_opendal(e, "write", key))?;
        Ok(())
    }

    async fn put_file(
        &self,
        key: &str,
        src: &Path,
        opts: PutOptions,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<(), Error> {
        let mut file = tokio::fs::File::open(src).await?;
        let size = file.metadata().await?.len();
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        progress.on_progress(0, size);

        let (mut wopts, existed) = self.condition_options(key, &opts.condition).await?;
        wopts.chunk = Some(opts.part_size as usize);
        wopts.concurrent = opts.concurrency.max(1);
        let result = if self.operator.info().capability().write_can_multi {
            put_streaming(
                &self.operator,
                key,
                &mut file,
                size,
                wopts,
                progress,
                cancel,
            )
            .await
        } else {
            // WebDAV처럼 한 번의 write만 받는 서비스는 OpenDAL writer로
            // 청크 스트리밍을 할 수 없다. 서비스 제약상 파일을 메모리에 모아 한 번 쓴다.
            put_single(
                &self.operator,
                key,
                &mut file,
                size,
                wopts,
                progress,
                cancel,
            )
            .await
        };
        // 새 객체를 만들다 실패한 경우에만 부분 파일 정리를 시도한다.
        // 기존 객체를 덮어쓰는 중이었다면 원본까지 지우지 않게 건드리지 않는다.
        if result.is_err() && !existed {
            delete_quietly(&self.operator, key).await;
        }
        result
    }
}
