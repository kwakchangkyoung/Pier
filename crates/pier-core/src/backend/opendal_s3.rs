use std::path::Path;
use std::time::Duration;

use opendal::options::WriteOptions;
use opendal::services::S3;
use opendal::{EntryMode, Operator};

use crate::backend::opendal_util::{
    cancelled_error, entries_to_items, item_from_metadata, put_single, put_streaming,
};
use crate::backend::{Backend, Capabilities, PutOptions, WriteCondition};
use crate::config::ConnectionConfig;
use crate::error::Error;
use crate::item::Item;
use crate::transfer::{CancelToken, ProgressSink};

/// OpenDAL 기반 S3 백엔드.
/// Operator는 내부가 Arc라 clone이 저렴하며, 병렬 다운로드가 청크별
/// 태스크에 복제해 쓴다.
#[derive(Clone)]
pub struct OpendalS3 {
    operator: Operator,
}

impl OpendalS3 {
    /// ConnectionConfig와 시크릿 키로 S3 Operator를 생성한다.
    /// 설정 값 검증을 먼저 해서 잘못된 입력이 전송 오류로 번지지 않게 한다.
    pub fn new(config: &ConnectionConfig, secret_access_key: &str) -> Result<Self, Error> {
        config.validate()?;
        let mut builder = S3::default()
            .bucket(&config.bucket)
            .region(&config.region)
            .access_key_id(&config.access_key_id)
            .secret_access_key(secret_access_key)
            // 환경 변수·AWS 설정 파일·EC2 메타데이터를 읽지 않도록 명시한다.
            .disable_config_load()
            .disable_ec2_metadata()
            .root(config.prefix.as_deref().unwrap_or("/"));

        if let Some(endpoint) = config.endpoint.as_deref() {
            builder = builder.endpoint(endpoint);
        }
        // OpenDAL 기본값이 path-style이다. 가상 호스트 스타일이 필요하면 켠다.
        if use_virtual_host_style(config) {
            builder = builder.enable_virtual_host_style();
        }

        // staticlib에서는 ctor가 실행되지 않을 수 있어 HTTP transport를 명시적으로 설치한다.
        // 이미 설치되어 있으면 무시된다(first-installed-wins).
        opendal::install_default();

        let operator = Operator::new(builder)?;
        Ok(Self { operator })
    }

    /// WriteCondition을 OpenDAL WriteOptions로 변환한다.
    /// 조건부 쓰기면 capability와 무관하게 쓰기 직전 stat(HEAD)으로 조건을
    /// 확인한다 — 조건부 헤더를 조용히 무시하는 S3 호환 서비스에서 다른
    /// 클라이언트의 변경을 덮어쓰지 않기 위해서다(SPEC 3.4).
    /// 헤더도 함께 보내 지원하는 백엔드에서는 stat~쓰기 사이의 경쟁까지
    /// 서버가 막게 한다.
    async fn condition_options(
        &self,
        key: &str,
        condition: &WriteCondition,
    ) -> Result<WriteOptions, Error> {
        let existing = match self.operator.stat(key).await {
            Ok(meta) => Some(item_from_metadata(key, &meta)),
            Err(e) if e.kind() == opendal::ErrorKind::NotFound => None,
            Err(e) => return Err(Error::from_opendal(e, "stat", key)),
        };
        condition.validate_existing(existing.as_ref(), key, self.capabilities().etag)?;

        let cap = self.operator.info().capability();
        let mut opts = WriteOptions::default();
        if self.capabilities().conditional_write {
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
        Ok(opts)
    }
}

/// 가상 호스트 스타일을 쓸지 결정한다.
///
/// path_style이 아니어도 버킷 이름에 '.'이 있으면 path-style을 유지한다.
/// OpenDAL은 가상 호스트 방식에서 점 포함 버킷을 ConfigInvalid로 거부한다.
/// HTTPS 인증서 와일드카드가 점 하나 수준의 서브도메인만 커버하기 때문이며,
/// AWS도 점 포함 버킷에는 path-style을 권장한다.
fn use_virtual_host_style(config: &ConnectionConfig) -> bool {
    !config.path_style && !config.bucket.contains('.')
}

impl Backend for OpendalS3 {
    fn capabilities(&self) -> Capabilities {
        // S3는 현재 앱이 쓰는 모든 기능을 지원한다.
        Capabilities {
            presign: true,
            multipart_resume: true,
            server_copy: true,
            native_rename: false,
            etag: true,
            storage_class: true,
            conditional_write: true,
        }
    }

    async fn list_folder(&self, prefix: &str) -> Result<Vec<Item>, Error> {
        // 원격에서는 폴더 바로 아래 목록을 한 번에 전부 받는다.
        // S3 응답 경계를 넘는 부분 읽기는 OpenDAL 목록 순서(CommonPrefixes
        // 먼저, Contents 나중) 때문에 항목이 누락될 수 있어 쓰지 않는다(SPEC 4.3).
        // 페이지 분할은 enumerate::Connection이 캐시에서 로컬로 한다.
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
        // reader()는 lazy라 생성 자체는 네트워크를 타지 않고,
        // read(range)가 Range GET 한 번을 보낸다.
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
        // S3는 네이티브 create_dir이 없지만 Operator::new에 기본 적용된
        // SimulateLayer가 0바이트 `key/` 객체 쓰기로 흉내낸다.
        self.operator
            .create_dir(key)
            .await
            .map_err(|e| Error::from_opendal(e, "mkdir", key))
    }

    async fn copy(&self, from: &str, to: &str) -> Result<(), Error> {
        // OpenDAL copy는 크기에 따라 서버 측 단일/멀티파트 복사를 자동 선택한다.
        self.operator
            .copy(from, to)
            .await
            .map_err(|e| Error::from_opendal(e, "copy", from))?;
        Ok(())
    }

    async fn delete_keys(&self, keys: &[String]) -> Result<(), Error> {
        // Deleter가 S3 DeleteObjects 기준 요청당 최대 1,000개로 배치한다.
        self.operator
            .delete_iter(keys.to_vec())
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

        let mut wopts = self.condition_options(key, &opts.condition).await?;
        if size <= opts.part_size {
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
        } else {
            wopts.chunk = Some(opts.part_size as usize);
            wopts.concurrent = opts.concurrency.max(1);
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
        }
    }

    async fn presign_read(&self, key: &str, expires: Duration) -> Result<String, Error> {
        // S3 presigned URL의 최대 만료는 7일(604,800초)이다.
        const MAX_EXPIRE: Duration = Duration::from_secs(604_800);
        if expires.is_zero() || expires > MAX_EXPIRE {
            return Err(Error::Other(format!(
                "presign 만료는 1~604800초여야 한다: {}초",
                expires.as_secs()
            )));
        }
        let req = self
            .operator
            .presign_read(key, expires)
            .await
            .map_err(|e| Error::from_opendal(e, "presign", key))?;
        // URL 전체(서명 포함)는 로그에 남기지 않는다(SPEC 4.6).
        log::info!("presigned URL을 만들었다 (만료 {}초)", expires.as_secs());
        Ok(req.uri().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Provider;

    fn config_with(path_style: bool, bucket: &str) -> ConnectionConfig {
        ConnectionConfig {
            id: "test".to_string(),
            display_name: "테스트".to_string(),
            protocol: crate::config::Protocol::S3,
            provider: Provider::Aws,
            endpoint: None,
            region: "ap-northeast-2".to_string(),
            bucket: bucket.to_string(),
            prefix: None,
            path_style,
            access_key_id: "AKIAEXAMPLE".to_string(),
            host: None,
            port: None,
            username: None,
            root_path: None,
            use_tls: false,
            key_file: None,
            known_hosts_strategy: None,
            chunk_size_mb: None,
            concurrency: None,
        }
    }

    #[test]
    fn virtual_host_style_needs_path_style_off_and_no_dot() {
        // 점 없는 AWS 버킷 → 가상 호스트 스타일.
        assert!(use_virtual_host_style(&config_with(false, "my-bucket")));
        // 점 포함 버킷 → OpenDAL이 가상 호스트에서 거부하므로 path-style.
        assert!(!use_virtual_host_style(&config_with(
            false,
            "assets.example.com"
        )));
        // path_style=true(MinIO 등) → 버킷과 무관하게 path-style.
        assert!(!use_virtual_host_style(&config_with(true, "my-bucket")));
        assert!(!use_virtual_host_style(&config_with(true, "a.b")));
    }
}
