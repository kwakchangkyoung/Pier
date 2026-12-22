//! 프로토콜별 OpenDAL Operator 생성.
//! 서비스 인증 방법과 제약은 각 opendal-service-* 0.59.5 소스를 기준으로 한다.

use opendal::services::{Ftp, Sftp, Webdav};
use opendal::Operator;

use crate::config::{ConnectionConfig, Protocol};
use crate::error::Error;

/// openssh crate가 만드는 SSH control socket이 Unix socket 경로 길이를
/// 넘지 않도록 짧은 상태 디렉터리를 준비한다. macOS의 사용자별 상태 경로는
/// 매우 길 수 있고, openssh는 control socket 디렉터리를 builder에서 따로
/// 지정할 수 없다. 첫 SFTP 연결 전에만 호출한다.
#[cfg(unix)]
fn prepare_short_state_dir() {
    use std::os::unix::fs::PermissionsExt;

    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    let safe_user: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    // openssh는 상태 디렉터리 아래 `.ssh-connection-XXXXXX/master`를 만든다.
    // Unix socket 경로 상한(보통 104바이트)을 넘을 때만 전용 짧은 경로로 바꾼다.
    // 일반적인 macOS 홈 경로(`~/.local/state`)는 충분히 짧으므로 그대로 둔다.
    let state_dir = std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join(".local/state"))
        });
    let too_long = state_dir
        .as_ref()
        .is_some_and(|path| path.as_os_str().len() + 30 >= 100);
    if !too_long {
        return;
    }
    let dir = format!("/tmp/pier-openssh-{safe_user}");
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        // 연결 생성 시작점에서 같은 값으로만 설정하므로 경합 시에도 결과가 같다.
        // openssh 0.11은 TMPDIR가 아니라 XDG_STATE_HOME 아래에 control socket을 만든다.
        unsafe { std::env::set_var("XDG_STATE_HOME", &dir) };
    }
}

#[cfg(not(unix))]
fn prepare_short_state_dir() {}

/// SFTP/FTP/WebDAV 연결의 Operator를 만든다.
/// 비밀번호는 설정 구조체가 아니라 secret 인자로만 받는다.
/// SFTP는 OpenDAL이 비밀번호 로그인을 지원하지 않으므로 secret을 쓰지 않는다.
pub fn generic_operator(config: &ConnectionConfig, secret: &str) -> Result<Operator, Error> {
    if config.protocol == Protocol::Sftp {
        prepare_short_state_dir();
    }
    // opendal 0.59는 HTTP 서비스가 쓸 process-wide transport를
    // 자동 설치하지 않는다(auto-register-services 비활성). 첫 호출만 설치된다.
    opendal::install_default();
    let host = config.host.as_deref().unwrap_or_default().trim();
    let root = config.root_path.as_deref().unwrap_or_default();
    let operator = match config.protocol {
        Protocol::S3 => {
            return Err(Error::Other(
                "S3는 범용 OpenDAL Operator를 만들지 않습니다".to_string(),
            ))
        }
        Protocol::Sftp => {
            let endpoint = match config.port {
                Some(port) => format!("ssh://{host}:{port}"),
                None => format!("ssh://{host}"),
            };
            let mut builder = Sftp::default()
                .endpoint(&endpoint)
                .root(root)
                .user(config.username.as_deref().unwrap_or_default())
                .known_hosts_strategy(config.known_hosts_strategy.as_deref().unwrap_or("strict"));
            if let Some(key_file) = config.key_file.as_deref() {
                builder = builder.key(key_file);
            }
            Operator::new(builder).map_err(|e| Error::from_opendal(e, "connect", host))?
        }
        Protocol::Ftp => {
            let scheme = if config.use_tls { "ftps" } else { "ftp" };
            let endpoint = match config.port {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            };
            let builder = Ftp::default()
                .endpoint(&endpoint)
                .root(root)
                .user(config.username.as_deref().unwrap_or_default())
                .password(secret);
            Operator::new(builder).map_err(|e| Error::from_opendal(e, "connect", host))?
        }
        Protocol::WebDav => {
            let scheme = if config.use_tls { "https" } else { "http" };
            let endpoint = match config.port {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            };
            let builder = Webdav::default()
                .endpoint(&endpoint)
                .root(root)
                .username(config.username.as_deref().unwrap_or_default())
                .password(secret);
            Operator::new(builder).map_err(|e| Error::from_opendal(e, "connect", host))?
        }
    };
    Ok(operator)
}
