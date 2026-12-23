//! FTP 전용 이름 변경.
//! opendal-service-ftp 0.59.5는 rename을 노출하지 않아 RNFR/RNTO만 직접 사용한다.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use suppaftp::tokio::{AsyncRustlsConnector, ImplAsyncFtpStream};
use suppaftp::tokio_rustls::rustls::{ClientConfig, RootCertStore};
use suppaftp::tokio_rustls::TlsConnector;
use suppaftp::{FtpError, Status};

use crate::config::ConnectionConfig;
use crate::error::Error;

const FTP_RENAME_TIMEOUT: Duration = Duration::from_secs(30);

/// FTP rename에 필요한 연결 정보. 비밀번호는 Debug에 출력하지 않는다.
#[derive(Clone)]
pub struct FtpRename {
    host: String,
    port: u16,
    use_tls: bool,
    user: String,
    password: String,
    root: String,
}

impl fmt::Debug for FtpRename {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpRename")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("use_tls", &self.use_tls)
            .field("user", &self.user)
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl FtpRename {
    /// 이미 검증된 FTP 연결 설정과 secret으로 만든다.
    pub fn new(config: &ConnectionConfig, secret: &str) -> Self {
        Self {
            host: config
                .host
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_string(),
            port: config.port.unwrap_or(21),
            use_tls: config.use_tls,
            user: config.username.clone().unwrap_or_default(),
            password: secret.to_string(),
            root: config.root_path.clone().unwrap_or_default(),
        }
    }

    /// OpenDAL 루트 기준 키 두 개를 FTP RNFR/RNTO로 옮긴다.
    /// 호출마다 짧은 제어 연결을 새로 열고 종료한다.
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        let from = ftp_path(from);
        let to = ftp_path(to);
        let result = tokio::time::timeout(FTP_RENAME_TIMEOUT, self.rename_inner(from, to)).await;
        match result {
            Ok(result) => result,
            Err(_) => Err(Error::Network(format!(
                "rename {from}: ftp 제어 연결 시간 초과"
            ))),
        }
    }

    async fn rename_inner(&self, from: &str, to: &str) -> Result<(), Error> {
        let endpoint = format!("{}:{}", self.host, self.port);
        let stream = ImplAsyncFtpStream::connect(&endpoint)
            .await
            .map_err(|e| ftp_error(e, "connect", &endpoint))?;
        let mut stream = if self.use_tls {
            // opendal-service-ftp와 같은 rustls + 플랫폼 루트 인증서 조합을 쓴다.
            let mut root_store = RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = root_store.add(cert);
            }
            let config = ClientConfig::builder()
                .with_root_certificates(root_store)
                .with_no_client_auth();
            stream
                .into_secure(
                    AsyncRustlsConnector::from(TlsConnector::from(Arc::new(config))),
                    &self.host,
                )
                .await
                .map_err(|e| ftp_error(e, "tls", &self.host))?
        } else {
            stream
        };
        if !self.user.is_empty() {
            stream
                .login(&self.user, &self.password)
                .await
                .map_err(|e| ftp_error(e, "login", &self.host))?;
        }
        if !self.root.is_empty() {
            stream
                .cwd(&self.root)
                .await
                .map_err(|e| ftp_error(e, "cwd", &self.root))?;
        }
        let result = stream.rename(from, to).await;
        // QUIT 실패는 rename 결과를 바꾸지 않으므로 최선 노력만 한다.
        let _ = stream.quit().await;
        result.map_err(|e| ftp_error(e, "rename", from))
    }
}

/// RNFR/RNTO는 디렉터리에도 쓸 수 있지만 끝 '/'는 서버가 경로로 받지 않는
/// 경우가 있어 제거한다. OpenDAL 키는 연결 루트 기준 상대 경로다.
fn ftp_path(key: &str) -> &str {
    key.trim_end_matches('/')
}

/// suppaftp 오류를 코어 범주로 매핑한다. 서버 응답 본문은 경로를 포함할 수
/// 있지만 비밀번호는 포함하지 않으며, 길이를 제한한다.
fn ftp_error(err: FtpError, op: &str, target: &str) -> Error {
    let place = if target.is_empty() {
        op.to_string()
    } else {
        format!("{op} {target}")
    };
    match err {
        FtpError::ConnectionError(e) => Error::Network(format!("{place}: {e}")),
        FtpError::SecureError(e) => Error::Network(format!("{place}: {e}")),
        FtpError::BadResponse => Error::Network(format!("{place}: 잘못된 FTP 응답")),
        FtpError::InvalidAddress(e) => Error::Other(format!("{place}: {e}")),
        FtpError::DataConnectionAlreadyOpen => {
            Error::Other(format!("{place}: 데이터 연결이 이미 열려 있다"))
        }
        FtpError::UnexpectedResponse(response) => {
            let detail = short_response(&response.body);
            let message = if detail.is_empty() {
                format!("{place}: FTP {:?}", response.status)
            } else {
                format!("{place}: FTP {:?} ({detail})", response.status)
            };
            let lower = detail.to_ascii_lowercase();
            let denied = lower.contains("permission") || lower.contains("denied");
            let exists = lower.contains("exist") || lower.contains("already");
            match response.status {
                Status::NotLoggedIn | Status::LoginNeedAccount => Error::Authentication(message),
                _ if denied => Error::Authentication(message),
                _ if exists => Error::Conflict(message),
                Status::FileUnavailable => Error::NotFound(message),
                _ => Error::Other(message),
            }
        }
    }
}

fn short_response(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(160).collect()
}
