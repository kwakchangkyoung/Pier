//! OpenDAL 기반 백엔드가 공유하는 목록 변환과 파일 스트리밍 업로드 도구.
//! 서비스 종류(S3/범용)에는 관여하지 않고 Operator만 사용한다.

use std::collections::HashSet;
use std::time::SystemTime;

use opendal::options::WriteOptions;
use opendal::{EntryMode, Metadata, Operator, Writer};

use crate::error::Error;
use crate::item::Item;
use crate::transfer::{CancelToken, ProgressSink};

/// opendal 목록 엔트리를 Item으로 변환한다.
/// 목록 prefix 자기 자신(폴더 마커 객체)과 빈 키는 제외하고,
/// 같은 키가 중복으로 와도 첫 번째 것만 취한 뒤 키 순으로 정렬한다.
pub(crate) fn entries_to_items(entries: Vec<opendal::Entry>, prefix: &str) -> Vec<Item> {
    let mut seen = HashSet::with_capacity(entries.len());
    let mut items = Vec::with_capacity(entries.len());
    for entry in entries {
        let key = entry.path().trim_start_matches('/');
        // 목록 prefix 자기 자신(폴더 마커 객체)은 제외한다.
        if key.is_empty() || key == prefix {
            continue;
        }
        // 폴더 마커 객체와 CommonPrefix가 같은 키로 둘 다 올 수 있다.
        // 둘 다 같은 폴더이므로 첫 번째 것만 취한다(SPEC 3.2).
        if !seen.insert(key.to_string()) {
            continue;
        }
        items.push(item_from_metadata(key, entry.metadata()));
    }

    // CommonPrefixes와 Contents를 따로 반환하는 서비스가 있어 스트림 순서가
    // 키 순서와 다를 수 있다. 반드시 정렬한다.
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items
}

/// opendal 엔트리의 경로·메타데이터를 Item으로 변환한다.
pub(crate) fn item_from_metadata(key: &str, meta: &Metadata) -> Item {
    if meta.mode() == EntryMode::DIR {
        Item::folder(key)
    } else {
        Item::file(
            key,
            meta.content_length(),
            meta.etag().map(str::to_string),
            last_modified_ms(meta),
        )
    }
}

/// opendal Timestamp를 Unix epoch 밀리초로 변환한다.
fn last_modified_ms(meta: &Metadata) -> Option<i64> {
    meta.last_modified().map(|ts| {
        SystemTime::from(ts)
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or_default()
    })
}

pub(crate) fn cancelled_error() -> Error {
    Error::Cancelled("업로드가 취소됐다".to_string())
}

/// 취소·실패 시 원격에 객체를 남기지 않기 위해 부분 객체를 지운다.
pub(crate) async fn delete_quietly(operator: &Operator, key: &str) {
    let _ = operator.delete(key).await;
}

/// 단일 PUT 업로드. 파일 전체를 메모리에 읽는다.
/// WebDAV처럼 multi-write가 없는 서비스에서만 쓰며, 큰 파일은 그만큼 메모리를 쓴다.
pub(crate) async fn put_single(
    operator: &Operator,
    key: &str,
    file: &mut tokio::fs::File,
    size: u64,
    mut wopts: WriteOptions,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), Error> {
    use tokio::io::AsyncReadExt;
    // 이 함수는 단일 PUT 전용이다. chunk를 남겨 두면 OpenDAL이
    // 입력을 다시 여러 write로 나눠 OneShotWriter 서비스에서 실패한다.
    wopts.chunk = None;
    wopts.concurrent = 1;
    let mut data = Vec::with_capacity(size as usize);
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(cancelled_error());
        }
        let n = file.read(&mut buf).await.map_err(Error::from)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        progress.on_progress(data.len() as u64, size);
    }
    // 요청이 서버에 도달한 뒤 취소될 수 있으므로, 쓰기 future를
    // 취소와 select로 묶고 취소가 이기면 부분 객체를 지운다.
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            delete_quietly(operator, key).await;
            return Err(cancelled_error());
        }
        r = operator.write_options(key, data, wopts) => r,
    };
    match result {
        Ok(_) => {
            if cancel.is_cancelled() {
                // complete 응답 수신과 취소가 경주했을 수 있다.
                delete_quietly(operator, key).await;
                return Err(cancelled_error());
            }
            progress.on_progress(size, size);
            Ok(())
        }
        Err(e) => Err(Error::from_opendal(e, "write", key)),
    }
}

/// 파일을 part_size 크기로 나눠 OpenDAL writer에 스트리밍한다.
/// S3에서는 이 writer가 멀티파트가 되고, 범용 서비스에서는 OpenDAL이
/// 서비스에 맞는 쓰기 방식을 고른다. 어떤 경로로 끝나든 미완료 쓰기가
/// 남지 않게 WriterGuard가 abort를 보장한다.
pub(crate) async fn put_streaming(
    operator: &Operator,
    key: &str,
    file: &mut tokio::fs::File,
    size: u64,
    wopts: WriteOptions,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), Error> {
    let part_size = wopts.chunk.unwrap_or(16 * 1024 * 1024) as u64;
    let mut writer = match operator.writer_options(key, wopts).await {
        Ok(w) => WriterGuard::new(w),
        Err(e) => return Err(Error::from_opendal(e, "write", key)),
    };

    let mut submitted = 0u64;
    let feed_result: Result<(), Error> = async {
        loop {
            if cancel.is_cancelled() {
                return Err(cancelled_error());
            }
            let mut part = vec![0u8; part_size as usize];
            let n = read_part(file, &mut part).await?;
            if n == 0 {
                break;
            }
            part.truncate(n);
            writer
                .write(part)
                .await
                .map_err(|e| Error::from_opendal(e, "write", key))?;
            submitted += n as u64;
            progress.on_progress(submitted, size);
        }
        Ok(())
    }
    .await;
    if let Err(e) = feed_result {
        let _ = writer.abort().await;
        return Err(e);
    }

    // close도 complete 요청과 경주할 수 있으므로 취소와 select로 묶는다.
    let closed = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            let _ = writer.abort().await;
            delete_quietly(operator, key).await;
            return Err(cancelled_error());
        }
        r = writer.close() => r,
    };
    match closed {
        Ok(_) => {
            if cancel.is_cancelled() {
                delete_quietly(operator, key).await;
                return Err(cancelled_error());
            }
            writer.disarm();
            progress.on_progress(size, size);
            Ok(())
        }
        Err(e) => {
            let _ = writer.abort().await;
            Err(Error::from_opendal(e, "write", key))
        }
    }
}

/// 파일에서 최대 buf.len() 바이트를 읽는다. 파일 끝이면 더 짧게 반환한다.
async fn read_part(file: &mut tokio::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use tokio::io::AsyncReadExt;
    let mut filled = 0;
    while filled < buf.len() {
        let n = file.read(&mut buf[filled..]).await?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

/// Writer를 close/abort 없이 버려질 때(호출 측 future drop, 태스크 abort)
/// 미완료 쓰기를 정리하는 가드. 명시적 abort/disarm 후에는 아무것도 하지 않는다.
struct WriterGuard {
    inner: Option<Writer>,
}

impl WriterGuard {
    fn new(writer: Writer) -> Self {
        Self {
            inner: Some(writer),
        }
    }

    async fn write(&mut self, bs: Vec<u8>) -> opendal::Result<()> {
        self.inner
            .as_mut()
            .expect("writer는 abort 후에 쓸 수 없다")
            .write(bs)
            .await
    }

    async fn close(&mut self) -> opendal::Result<Metadata> {
        self.inner
            .as_mut()
            .expect("writer는 abort 후에 닫을 수 없다")
            .close()
            .await
    }

    async fn abort(&mut self) -> opendal::Result<()> {
        match self.inner.take() {
            Some(mut w) => w.abort().await,
            None => Ok(()),
        }
    }

    /// close 성공 후 호출. 이후 drop돼도 abort하지 않는다.
    fn disarm(&mut self) {
        self.inner = None;
    }
}

impl Drop for WriterGuard {
    fn drop(&mut self) {
        if let Some(mut writer) = self.inner.take() {
            // 런타임이 살아 있으면 abort를 백그라운드로 보낸다.
            // 태스크 abort 등으로 이미 종료 중이면 best-effort로 포기한다.
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = writer.abort().await;
                });
            }
        }
    }
}
