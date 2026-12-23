pub mod any;
pub(crate) mod ftp_rename;
pub mod opendal_generic;
pub mod opendal_s3;
pub(crate) mod opendal_util;
pub(crate) mod services;

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use crate::error::Error;
use crate::item::Item;
use crate::transfer::{CancelToken, ProgressSink};

/// 백엔드가 제공하는 기능 목록 (SPEC Phase 8).
/// false라고 해서 해당 연결을 열 수 없다는 뜻은 아니며, 각 분기가
/// 대체 경로를 쓰거나 명확한 Unsupported 오류를 돌려준다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    /// presigned GET URL 지원. false면 FFI presign이 Unsupported를 반환하고
    /// Swift는 "Presigned URL 복사" 메뉴를 숨긴다.
    pub presign: bool,
    /// S3 멀티파트 업로드 ID를 저장해 이어올리기/abort를 할 수 있는지.
    /// false면 대기열이 S3Raw 대신 Backend::put_file만 쓴다.
    pub multipart_resume: bool,
    /// 서버/서비스 측 복사 지원. false이고 native_rename도 false면
    /// ops::rename은 copy+delete 경로를 시도하지 않고 Unsupported를 반환한다.
    pub server_copy: bool,
    /// 원자적 이름 변경 지원. true면 ops::rename이 파일·폴더 모두
    /// Backend::rename 한 번으로 처리하고 pending_ops 저널을 쓰지 않는다.
    pub native_rename: bool,
    /// 안정적인 콘텐츠 ETag 제공. false면 WriteCondition::IfMatch 비교가
    /// 크기 + 최종 수정 시각을 쓰고, Swift는 ETag 줄을 숨긴다.
    pub etag: bool,
    /// 스토리지 클래스 조회 지원. false면 FFI object info의 값이 None이고
    /// Swift는 스토리지 클래스 줄을 숨긴다.
    pub storage_class: bool,
    /// 조건부 쓰기 헤더(If-Match/If-None-Match 계열) 지원.
    /// false여도 쓰기 직전 stat 비교는 항상 하고, true일 때만 헤더를 붙인다.
    pub conditional_write: bool,
}

impl Default for Capabilities {
    /// 새 백엔드가 실수로 기능을 광고하지 않게 모두 false가 기본값이다.
    fn default() -> Self {
        Self {
            presign: false,
            multipart_resume: false,
            server_copy: false,
            native_rename: false,
            etag: false,
            storage_class: false,
            conditional_write: false,
        }
    }
}

/// 사용자가 목록에서 본 객체의 버전. 덮어쓰기 전 이 값과 같은지 비교한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectVersion {
    /// ETag가 있으면 우선 사용하는 불투명 콘텐츠 버전.
    pub etag: Option<String>,
    /// ETag가 없는 백엔드의 대체 비교에 쓰는 크기.
    pub size: Option<u64>,
    /// ETag가 없는 백엔드의 대체 비교에 쓰는 최종 수정 시각(ms).
    pub last_modified_ms: Option<i64>,
}

impl ObjectVersion {
    /// ETag만 아는 경우의 테스트·S3 경로용 버전을 만든다.
    pub fn from_etag(etag: impl Into<String>) -> Self {
        Self {
            etag: Some(etag.into()),
            size: None,
            last_modified_ms: None,
        }
    }

    /// Item의 현재 메타데이터로 버전을 만든다.
    pub fn from_item(item: &Item) -> Self {
        Self {
            etag: item.etag.clone(),
            size: Some(item.size),
            last_modified_ms: item.last_modified_ms,
        }
    }

    /// 원격 item이 이 버전과 같은지 비교한다.
    /// use_etag이고 양쪽에 ETag가 있으면 ETag만 비교한다. 그 외에는
    /// 크기 + 최종 수정 시각을 함께 비교한다(SPEC Phase 8).
    pub fn matches(&self, item: &Item, use_etag: bool) -> bool {
        if use_etag {
            if let (Some(expected), Some(actual)) = (&self.etag, &item.etag) {
                return expected == actual;
            }
        }
        self.size == Some(item.size)
            && self.last_modified_ms.is_some()
            && self.last_modified_ms == item.last_modified_ms
    }
}

/// put_file의 조건부 쓰기 조건 (SPEC 3.4).
#[derive(Debug, Clone)]
pub enum WriteCondition {
    /// 조건 없음 — 대상이 있으면 덮어쓴다.
    Any,
    /// 대상이 없어야 한다(If-None-Match: *). 이미 있으면 Error::Conflict.
    NotExists,
    /// 사용자가 본 객체 버전과 같아야 한다. 다르거나 없으면 Error::Conflict.
    /// 조건부 헤더 지원 여부와 무관하게 쓰기 직전 stat으로 항상 비교한다.
    IfMatch(ObjectVersion),
}

impl WriteCondition {
    /// 쓰기 직전 stat 결과가 이 조건을 만족하는지 검사한다.
    /// existing=None은 대상 객체가 없다는 뜻이다.
    pub fn validate_existing(
        &self,
        existing: Option<&Item>,
        key: &str,
        use_etag: bool,
    ) -> Result<(), Error> {
        match self {
            Self::Any => Ok(()),
            Self::NotExists => {
                if existing.is_some() {
                    Err(Error::Conflict(format!("{key}가 이미 존재한다")))
                } else {
                    Ok(())
                }
            }
            Self::IfMatch(version) => {
                let Some(item) = existing else {
                    return Err(Error::Conflict(format!("{key}가 없다")));
                };
                if version.matches(item, use_etag) {
                    Ok(())
                } else {
                    Err(Error::Conflict(format!("{key}의 내용이 변경됐다")))
                }
            }
        }
    }
}

/// put_file 옵션.
#[derive(Debug, Clone)]
pub struct PutOptions {
    /// 조건부 쓰기 조건.
    pub condition: WriteCondition,
    /// 멀티파트 파트 크기(바이트). 파일이 이 크기 이하면 단일 PUT,
    /// 초과하면 이 크기의 파트로 나눠 업로드한다. 최소 16MB 이상이어야 한다.
    pub part_size: u64,
    /// 멀티파트 동시 파트 업로드 수 상한.
    pub concurrency: usize,
}

/// S3 호환 백엔드 공통 인터페이스.
/// 경로·키는 모두 연결 루트 기준 상대 키이며, 폴더는 끝에 '/'가 붙는다.
#[allow(async_fn_in_trait)]
pub trait Backend {
    /// 이 백엔드의 기능 목록. 목록·전송·FFI/UI 분기가 이 값을 본다.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    /// prefix(폴더 키, 루트는 "") 바로 아래 전체 항목을 키의 UTF-8 바이트
    /// 오름차순으로 반환한다(비재귀). 자기 자신 마커는 제외하고, 같은 키가
    /// 중복으로 와도 하나로 병합한다(SPEC 3.2).
    ///
    /// 반환 future는 Send여야 한다 — enumerate::prefetch가 여러 폴더의
    /// 목록 요청을 동시 태스크로 돌린다.
    fn list_folder<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Future<Output = Result<Vec<Item>, Error>> + Send + 'a;
    /// prefix 아래 모든 항목을 재귀적으로 반환한다(폴더 다운로드용).
    /// 폴더 마커(끝 '/')도 is_dir 항목으로 포함하고, 결과는 키 정렬이다.
    fn list_recursive<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Future<Output = Result<Vec<Item>, Error>> + Send + 'a;
    /// 단일 아이템 메타데이터. 없으면 Error::NotFound.
    fn stat<'a>(&'a self, key: &'a str) -> impl Future<Output = Result<Item, Error>> + Send + 'a;
    /// key의 [offset, offset+len) 범위를 읽어 Vec<u8>로 반환한다.
    /// 병렬 다운로드(transfer.rs)가 청크별로 호출한다.
    ///
    /// impl은 `async fn`으로 써도 된다. 다만 transfer가 여러 청크를
    /// 동시에 돌리려면 반환 future가 Send여야 하므로 시그니처에
    /// `+ Send`를 명시한다.
    fn read_range<'a>(
        &'a self,
        key: &'a str,
        offset: u64,
        len: u64,
    ) -> impl Future<Output = Result<Vec<u8>, Error>> + Send + 'a {
        let _ = (key, offset, len);
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 범위 읽기를 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// 빈 폴더 마커 객체(`key`는 '/'로 끝남) 생성. OpenDAL SimulateLayer의
    /// create_dir 사용. 이미 있으면 성공으로 본다.
    fn create_dir<'a>(
        &'a self,
        key: &'a str,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'a {
        let _ = key;
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 폴더 생성을 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// 서버 측 복사. `to`는 덮어쓴다. 5GB 초과는 백엔드가 멀티파트
    /// 복사로 처리한다. `from`이 없으면 Error::NotFound.
    fn copy<'a>(
        &'a self,
        from: &'a str,
        to: &'a str,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'a {
        let _ = (from, to);
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 서버 측 복사를 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// 원자적 이름 변경·이동. 폴더를 지원하는 서비스는 하위 내용까지 함께
    /// 옮겨야 한다. 기본은 미지원이며, 이 경우 ops::rename이 copy+delete로
    /// 대체할지 결정한다.
    fn rename<'a>(
        &'a self,
        from: &'a str,
        to: &'a str,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'a {
        let _ = (from, to);
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 원자적 이름 변경을 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// 여러 키 삭제. 요청당 최대 1,000개씩 배치한다. 없는 키는 성공으로
    /// 간주한다(S3 DeleteObjects 의미와 같다).
    fn delete_keys<'a>(
        &'a self,
        keys: &'a [String],
    ) -> impl Future<Output = Result<(), Error>> + Send + 'a {
        let _ = keys;
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 삭제를 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// 작은 바이트 객체 쓰기(쓰기 권한 확인 등). `key`는 파일 키여야 한다.
    fn write_bytes<'a>(
        &'a self,
        key: &'a str,
        data: Vec<u8>,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'a {
        let _ = (key, data);
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 쓰기를 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// 로컬 파일 src를 key로 업로드한다.
    ///
    /// - 크기가 `opts.part_size` 이하면 단일 PUT, 초과하면
    ///   `opts.part_size` 파트의 멀티파트 업로드를 한다.
    /// - `opts.condition` 불일치는 Error::Conflict다.
    /// - 진행률은 업로드가 수락된 바이트 누적으로 호출한다(파트 단위).
    /// - 실패·취소 시 미완료 멀티파트를 abort해 원격에 객체를 남기지
    ///   않는다. 호출 측 future가 drop돼도 abort가 보장된다.
    fn put_file<'a>(
        &'a self,
        key: &'a str,
        src: &'a Path,
        opts: PutOptions,
        progress: &'a dyn ProgressSink,
        cancel: &'a CancelToken,
    ) -> impl Future<Output = Result<(), Error>> + Send + 'a {
        let _ = (key, src, opts, progress, cancel);
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 업로드를 지원하지 않습니다".to_string(),
            ))
        }
    }

    /// key를 GET할 수 있는 presigned URL을 반환한다.
    /// 만료는 1초~7일(604,800초)이어야 한다.
    /// 반환된 URL 전체(서명 포함)는 로그에 남기지 않는다(SPEC 4.6).
    fn presign_read<'a>(
        &'a self,
        key: &'a str,
        expires: Duration,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'a {
        let _ = (key, expires);
        async move {
            Err(Error::Unsupported(
                "이 백엔드는 presign을 지원하지 않습니다".to_string(),
            ))
        }
    }
}
