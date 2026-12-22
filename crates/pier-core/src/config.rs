use crate::error::Error;
use crate::transfer::TransferOptions;

/// 연결 프로토콜.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    S3,
    Sftp,
    Ftp,
    WebDav,
}

impl Protocol {
    /// 저장·FFI에서 쓰는 안정적인 문자열.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::S3 => "s3",
            Self::Sftp => "sftp",
            Self::Ftp => "ftp",
            Self::WebDav => "webdav",
        }
    }

    /// 저장된 문자열을 프로토콜로 해석한다. 알 수 없으면 None.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "s3" => Some(Self::S3),
            "sftp" => Some(Self::Sftp),
            "ftp" => Some(Self::Ftp),
            "webdav" => Some(Self::WebDav),
            _ => None,
        }
    }
}

/// 프로토콜 입력 폼 힌트. 실제 기능 여부는 연결 후 Capabilities로 판단하고,
/// 여기 값은 어떤 입력란을 보여줄지와 기본 포트만 뜻한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolInfo {
    pub id: &'static str,
    pub display_name: &'static str,
    pub default_port: u16,
    /// TLS를 켰을 때 기본 포트. TLS 옵션이 없으면 default_port와 같다.
    pub tls_default_port: u16,
    pub supports_tls: bool,
    /// 비밀번호를 키체인에 저장해 인증에 쓰는지. SFTP는 false다.
    pub uses_password: bool,
    pub uses_key_file: bool,
    pub uses_known_hosts: bool,
    /// 이 프로토콜의 기본 동시 전송 수.
    pub default_concurrency: u32,
    /// 이 프로토콜이 허용하는 최대 동시 전송 수.
    pub max_concurrency: u32,
}

/// UI에 보여줄 프로토콜 목록. S3가 첫 번째다.
pub fn protocol_infos() -> &'static [ProtocolInfo] {
    &[
        ProtocolInfo {
            id: "s3",
            display_name: "S3 호환",
            default_port: 443,
            tls_default_port: 443,
            supports_tls: false,
            uses_password: true,
            uses_key_file: false,
            uses_known_hosts: false,
            default_concurrency: 8,
            max_concurrency: 32,
        },
        ProtocolInfo {
            id: "sftp",
            display_name: "SFTP",
            default_port: 22,
            tls_default_port: 22,
            supports_tls: false,
            uses_password: false,
            uses_key_file: true,
            uses_known_hosts: true,
            default_concurrency: 2,
            max_concurrency: 4,
        },
        ProtocolInfo {
            id: "ftp",
            display_name: "FTP",
            default_port: 21,
            tls_default_port: 21,
            supports_tls: true,
            uses_password: true,
            uses_key_file: false,
            uses_known_hosts: false,
            default_concurrency: 1,
            max_concurrency: 2,
        },
        ProtocolInfo {
            id: "webdav",
            display_name: "WebDAV",
            default_port: 80,
            tls_default_port: 443,
            supports_tls: true,
            uses_password: true,
            uses_key_file: false,
            uses_known_hosts: false,
            default_concurrency: 2,
            max_concurrency: 8,
        },
    ]
}

/// 서비스 종류. 프리셋과 1:1로 대응한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Aws,
    R2,
    Wasabi,
    MinIO,
    Custom,
}

/// 서비스 프리셋 (SPEC 4.1). FFI의 PierPreset에 대응한다.
///
/// `needs_endpoint`/`needs_account_id`는 연결 설정 창이 어떤 입력을
/// 보여줄지 결정하는 힌트이고, `chunk_size_mb`/`concurrency`는
/// `transfer_options`의 기본값이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub display_name: &'static str,
    /// 이 프리셋이 기본값을 제공하는 Provider. 둘은 1:1로 대응한다.
    pub provider: Provider,
    /// true면 사용자가 엔드포인트를 직접 입력해야 한다.
    pub needs_endpoint: bool,
    /// true면 엔드포인트 생성에 계정 ID가 필요하다(R2).
    pub needs_account_id: bool,
    pub default_region: &'static str,
    /// 선택지로 보여줄 리전 목록. 비어 있으면 자유 입력이다.
    pub regions: &'static [&'static str],
    pub path_style: bool,
    /// 전송 청크 크기 기본값(MB).
    pub chunk_size_mb: u32,
    /// 동시 전송 수 기본값.
    pub concurrency: u32,
}

const AWS_REGIONS: &[&str] = &[
    "us-east-1",
    "us-east-2",
    "us-west-1",
    "us-west-2",
    "ca-central-1",
    "eu-west-1",
    "eu-west-2",
    "eu-west-3",
    "eu-central-1",
    "eu-north-1",
    "eu-south-1",
    "ap-northeast-1",
    "ap-northeast-2",
    "ap-northeast-3",
    "ap-southeast-1",
    "ap-southeast-2",
    "ap-south-1",
    "sa-east-1",
    "af-south-1",
    "me-south-1",
    "me-central-1",
];

const WASABI_REGIONS: &[&str] = &[
    "us-east-1",
    "us-east-2",
    "us-central-1",
    "us-west-1",
    "us-west-2",
    "ca-central-1",
    "eu-central-1",
    "eu-central-2",
    "eu-west-1",
    "eu-west-2",
    "eu-west-3",
    "eu-north-1",
    "ap-northeast-1",
    "ap-northeast-2",
    "ap-southeast-1",
    "ap-southeast-2",
];

/// 서비스별 프리셋. 배열 순서가 UI에 보이는 순서다.
const PRESETS: &[Preset] = &[
    Preset {
        id: "aws",
        display_name: "Amazon S3",
        provider: Provider::Aws,
        needs_endpoint: false,
        needs_account_id: false,
        default_region: "us-east-1",
        regions: AWS_REGIONS,
        path_style: false,
        chunk_size_mb: 8,
        concurrency: 8,
    },
    Preset {
        id: "r2",
        display_name: "Cloudflare R2",
        provider: Provider::R2,
        needs_endpoint: false,
        needs_account_id: true,
        default_region: "auto",
        regions: &["auto"],
        // R2는 가상 호스트 방식을 지원하고 path-style은 지원하지 않는다.
        path_style: false,
        chunk_size_mb: 8,
        concurrency: 8,
    },
    Preset {
        id: "wasabi",
        display_name: "Wasabi",
        provider: Provider::Wasabi,
        needs_endpoint: false,
        needs_account_id: false,
        default_region: "us-east-1",
        regions: WASABI_REGIONS,
        path_style: false,
        chunk_size_mb: 8,
        concurrency: 8,
    },
    Preset {
        id: "minio",
        display_name: "MinIO",
        provider: Provider::MinIO,
        needs_endpoint: true,
        needs_account_id: false,
        default_region: "us-east-1",
        regions: &["us-east-1"],
        path_style: true,
        chunk_size_mb: 8,
        concurrency: 8,
    },
    Preset {
        id: "custom",
        display_name: "S3 호환 (커스텀)",
        provider: Provider::Custom,
        needs_endpoint: true,
        needs_account_id: false,
        default_region: "us-east-1",
        regions: &[],
        // 자체 호스팅을 포함한 임의 엔드포인트에는 path-style이
        // 안전한 기본값이다. 필요하면 연결 설정에서 바꿀 수 있다.
        path_style: true,
        chunk_size_mb: 8,
        concurrency: 8,
    },
];

/// 모든 프리셋을 표시 순서대로 반환한다.
pub fn presets() -> &'static [Preset] {
    PRESETS
}

/// Provider에 해당하는 프리셋을 반환한다. 둘은 1:1로 대응한다.
pub fn preset_for(provider: Provider) -> &'static Preset {
    PRESETS
        .iter()
        .find(|p| p.provider == provider)
        .expect("모든 Provider에는 프리셋이 있다")
}

/// 프리셋과 입력으로 엔드포인트를 만든다.
///
/// 엔드포인트가 없거나(AWS) 사용자가 직접 입력하는 경우(MinIO·커스텀)에는
/// None을 반환한다. R2는 계정 ID, Wasabi는 리전이 필요하며 입력 형식이
/// 맞지 않아도 None이다.
pub fn preset_endpoint(preset_id: &str, account_id: Option<&str>, region: &str) -> Option<String> {
    let preset = PRESETS.iter().find(|p| p.id == preset_id)?;
    match preset.provider {
        Provider::R2 => {
            let account_id = account_id?;
            valid_r2_account_id(account_id)
                .then(|| format!("https://{account_id}.r2.cloudflarestorage.com"))
        }
        Provider::Wasabi => {
            let valid = region
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            (!region.is_empty() && valid).then(|| format!("https://s3.{region}.wasabisys.com"))
        }
        _ => None,
    }
}

/// R2 계정 ID는 32자 영숫자다.
fn valid_r2_account_id(account_id: &str) -> bool {
    account_id.len() == 32 && account_id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// SPEC 4.1의 연결 설정.
/// secret_access_key는 이 구조체에 넣지 않고 연결을 열 때 별도 인자로만 받는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionConfig {
    pub id: String,
    pub display_name: String,
    /// 연결 프로토콜.
    pub protocol: Protocol,
    pub provider: Provider,
    pub endpoint: Option<String>,
    pub region: String,
    pub bucket: String,
    pub prefix: Option<String>,
    pub path_style: bool,
    pub access_key_id: String,
    /// SFTP/FTP/WebDAV 호스트(스킴 없이). S3에서는 쓰지 않는다.
    pub host: Option<String>,
    /// SFTP/FTP/WebDAV 포트. None이면 프로토콜 기본값을 쓴다.
    pub port: Option<u16>,
    /// SFTP/FTP/WebDAV 사용자 이름.
    pub username: Option<String>,
    /// SFTP/FTP/WebDAV 연결 루트 절대 경로. None/빈 문자열이면 서버 기본 루트.
    pub root_path: Option<String>,
    /// FTP는 명시적 FTPS, WebDAV는 https를 쓸지 여부.
    pub use_tls: bool,
    /// SFTP 개인키 파일 경로. 키 내용은 저장하지 않고 경로만 저장한다.
    pub key_file: Option<String>,
    /// SFTP known_hosts 정책(strict/accept/add). 기본은 strict.
    pub known_hosts_strategy: Option<String>,
    /// 전송 청크 크기(MB). None이면 프리셋 기본값을 쓴다.
    pub chunk_size_mb: Option<u32>,
    /// 동시 전송 수. None이면 프리셋 기본값을 쓴다.
    pub concurrency: Option<u32>,
}

impl ConnectionConfig {
    /// 연결을 열기 전에 설정 값을 검사한다.
    ///
    /// 네트워크 없이 즉시 실패시켜 '/' 같은 잘못된 버킷 이름이
    /// 알아보기 힘든 전송 오류로 나타나는 것을 막는다. 에러 메시지에는
    /// 버킷·엔드포인트·리전처럼 비밀이 아닌 값만 넣고
    /// access key·secret은 절대 넣지 않는다.
    pub fn validate(&self) -> Result<(), Error> {
        match self.protocol {
            Protocol::S3 => self.validate_s3(),
            Protocol::Sftp | Protocol::Ftp | Protocol::WebDav => self.validate_host_protocol(),
        }
    }

    /// SFTP/FTP/WebDAV의 공통 호스트·루트·SFTP 옵션을 검사한다.
    fn validate_host_protocol(&self) -> Result<(), Error> {
        let host = self.host.as_deref().unwrap_or_default().trim();
        if host.is_empty() {
            return Err(Error::Other("호스트가 비어 있습니다".to_string()));
        }
        if host.contains("://") || host.contains('/') || host.contains('@') {
            return Err(Error::Other(
                "호스트에는 스킴·경로·사용자 정보를 넣을 수 없습니다".to_string(),
            ));
        }
        if host.chars().any(char::is_whitespace) || host.contains([':', '?', '#', '\\']) {
            return Err(Error::Other(
                "호스트에 공백·포트·쿼리 문자를 넣을 수 없습니다".to_string(),
            ));
        }
        if self.port == Some(0) {
            return Err(Error::Other("포트는 1~65535여야 합니다".to_string()));
        }
        if let Some(root) = self.root_path.as_deref() {
            if !root.is_empty() && !root.starts_with('/') {
                return Err(Error::Other(
                    "루트 경로는 '/'로 시작하는 절대 경로여야 합니다".to_string(),
                ));
            }
        }
        if self.username.as_deref().is_some_and(str::is_empty) {
            return Err(Error::Other("사용자 이름이 비어 있습니다".to_string()));
        }
        if self.protocol == Protocol::Sftp {
            if self.key_file.as_deref().is_none_or(str::is_empty) {
                return Err(Error::Other(
                    "SFTP 개인키 파일 경로가 비어 있습니다".to_string(),
                ));
            }
            match self.known_hosts_strategy.as_deref().unwrap_or("strict") {
                "strict" | "accept" | "add" => {}
                other => {
                    return Err(Error::Other(format!(
                        "알 수 없는 known_hosts 정책입니다: {other}"
                    )))
                }
            }
        }
        Ok(())
    }

    /// S3 연결의 버킷·리전·엔드포인트·자격증명 입력을 검사한다.
    fn validate_s3(&self) -> Result<(), Error> {
        validate_bucket(&self.bucket)?;
        if self.region.trim().is_empty() {
            return Err(Error::Other("리전이 비어 있습니다".to_string()));
        }
        if let Some(endpoint) = self.endpoint.as_deref() {
            validate_endpoint(endpoint)?;
        }
        if self.access_key_id.trim().is_empty() {
            return Err(Error::Other("Access Key ID가 비어 있습니다".to_string()));
        }
        Ok(())
    }

    /// 이 연결의 전송 옵션 (SPEC 4.4).
    ///
    /// 설정이 없으면 프리셋 기본값을 쓰고, 청크 5~512MB·동시성 1~32
    /// 범위로 클램프한다.
    pub fn transfer_options(&self) -> TransferOptions {
        let (default_chunk, default_concurrency, max_concurrency) = match self.protocol {
            Protocol::S3 => {
                let preset = preset_for(self.provider);
                (preset.chunk_size_mb, preset.concurrency, 32)
            }
            // 범용 백엔드는 순차 writer에 chunk 단위로 넣으므로 동시성은
            // 프로토콜 연결 수를 과도하게 열지 않는 정도로 낮게 둔다.
            Protocol::Sftp => (8, 2, 4),
            Protocol::Ftp => (4, 1, 2),
            Protocol::WebDav => (8, 2, 8),
        };
        // 5MB 하한은 S3 멀티파트 파트 최소 크기에서 온 것이다.
        // 파일서버형 프로토콜은 OpenDAL writer의 버퍼 크기일 뿐이라 더 작아도 된다.
        let min_chunk = if self.protocol == Protocol::S3 { 5 } else { 1 };
        let chunk_mb = self
            .chunk_size_mb
            .unwrap_or(default_chunk)
            .clamp(min_chunk, 512);
        let concurrency = self
            .concurrency
            .unwrap_or(default_concurrency)
            .clamp(1, max_concurrency);
        TransferOptions {
            chunk_size: u64::from(chunk_mb) * 1024 * 1024,
            concurrency: concurrency as usize,
        }
    }
}

/// S3 버킷 이름 규칙을 검사한다.
/// 3~63자, 소문자·숫자·'.'·'-'만, 첫/끝은 영숫자,
/// '..' 금지, IPv4 주소 형태 금지.
fn validate_bucket(bucket: &str) -> Result<(), Error> {
    let invalid = |reason: &str| {
        Error::Other(format!(
            "버킷 이름이 올바르지 않습니다: '{bucket}' — {reason}"
        ))
    };
    if !bucket
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
    {
        return Err(invalid("소문자·숫자·'.'·'-'만 쓸 수 있습니다"));
    }
    if !(3..=63).contains(&bucket.chars().count()) {
        return Err(invalid("3~63자여야 합니다"));
    }
    // 길이를 통과했으므로 첫/끝 문자가 항상 존재한다.
    let first = bucket.chars().next().unwrap_or_default();
    let last = bucket.chars().next_back().unwrap_or_default();
    if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() {
        return Err(invalid(
            "첫 글자와 마지막 글자는 영문자 또는 숫자여야 합니다",
        ));
    }
    if bucket.contains("..") {
        return Err(invalid("'.'이 연속으로 올 수 없습니다"));
    }
    if bucket.parse::<std::net::Ipv4Addr>().is_ok() {
        return Err(invalid("IP 주소 형태는 쓸 수 없습니다"));
    }
    Ok(())
}

/// endpoint가 있으면 http:// 또는 https://로 시작하고 호스트가 있어야 한다.
fn validate_endpoint(endpoint: &str) -> Result<(), Error> {
    let rest = endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"))
        .ok_or_else(|| {
            Error::Other(format!(
                "엔드포인트가 올바르지 않습니다: '{endpoint}' — http:// 또는 https://로 시작해야 합니다"
            ))
        })?;
    // scheme 뒤 authority(호스트[:포트]) 부분이 비어 있으면 호스트가 없는 것이다.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() {
        return Err(Error::Other(format!(
            "엔드포인트에 호스트가 없습니다: '{endpoint}'"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 모든 필드가 올바른 기본 설정. 각 테스트에서 한 필드만 바꿔 검사한다.
    fn valid_config() -> ConnectionConfig {
        ConnectionConfig {
            id: "test".to_string(),
            display_name: "테스트".to_string(),
            protocol: Protocol::S3,
            provider: Provider::Aws,
            endpoint: None,
            region: "ap-northeast-2".to_string(),
            bucket: "my-bucket".to_string(),
            prefix: None,
            path_style: false,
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
    fn validate_accepts_valid_config() {
        assert!(valid_config().validate().is_ok());
        // 커스텀 엔드포인트(MinIO 등)도 허용한다.
        let mut config = valid_config();
        config.provider = Provider::MinIO;
        config.endpoint = Some("http://127.0.0.1:9000".to_string());
        config.path_style = true;
        assert!(config.validate().is_ok());
    }

    #[test]
    fn validate_bucket_length() {
        let cases = [
            ("ab".to_string(), false),
            ("abc".to_string(), true),
            ("a".repeat(63), true),
            ("a".repeat(64), false),
        ];
        for (bucket, ok) in cases {
            let mut config = valid_config();
            config.bucket = bucket.clone();
            assert_eq!(config.validate().is_ok(), ok, "bucket={bucket:?}");
        }
    }

    #[test]
    fn validate_bucket_rejects_invalid_names() {
        // 대문자, '/', 앞뒤 '-', '..', IPv4 형태, 빈 문자열.
        for bucket in ["MyBucket", "/", "-abc", "abc-", "a..b", "192.168.0.1", ""] {
            let mut config = valid_config();
            config.bucket = bucket.to_string();
            let err = config.validate().expect_err("거부돼야 한다");
            assert!(matches!(err, Error::Other(_)), "{err:?}");
            assert!(err.to_string().contains(bucket), "{err}");
        }
    }

    #[test]
    fn validate_rejects_empty_region() {
        let mut config = valid_config();
        config.region = String::new();
        assert!(config.validate().is_err());
    }

    #[test]
    fn validate_rejects_bad_endpoint() {
        // http/https가 아닌 scheme, scheme만 있고 호스트가 없는 경우.
        for endpoint in ["ftp://x", "http://"] {
            let mut config = valid_config();
            config.endpoint = Some(endpoint.to_string());
            assert!(config.validate().is_err(), "endpoint={endpoint:?}");
        }
        let mut config = valid_config();
        config.endpoint = Some("https://s3.example.com".to_string());
        assert!(config.validate().is_ok());
    }

    #[test]
    fn validate_rejects_empty_access_key_id() {
        let mut config = valid_config();
        config.access_key_id = String::new();
        assert!(config.validate().is_err());
    }

    #[test]
    fn presets_cover_every_provider() {
        assert_eq!(presets().len(), 5);
        for provider in [
            Provider::Aws,
            Provider::R2,
            Provider::Wasabi,
            Provider::MinIO,
            Provider::Custom,
        ] {
            let preset = preset_for(provider);
            assert_eq!(preset.provider, provider);
            assert!(presets().iter().any(|p| p.id == preset.id));
        }
    }

    #[test]
    fn preset_flags() {
        let get = |id: &str| presets().iter().find(|p| p.id == id).unwrap();
        assert!(!get("aws").needs_endpoint);
        assert!(!get("aws").needs_account_id);
        assert!(get("r2").needs_account_id);
        assert!(!get("r2").needs_endpoint);
        assert_eq!(get("r2").default_region, "auto");
        assert!(get("minio").needs_endpoint);
        assert!(get("minio").path_style);
        assert!(get("custom").needs_endpoint);
    }

    #[test]
    fn preset_endpoint_cases() {
        // R2: 유효한 32자 영숫자 계정 ID로 만든다.
        let account = "a1".repeat(16);
        assert_eq!(
            preset_endpoint("r2", Some(&account), "auto").as_deref(),
            Some(format!("https://{account}.r2.cloudflarestorage.com").as_str())
        );
        // 계정 ID가 없거나 형식이 틀리면 None.
        assert!(preset_endpoint("r2", None, "auto").is_none());
        assert!(preset_endpoint("r2", Some("short"), "auto").is_none());
        assert!(preset_endpoint("r2", Some(&"!".repeat(32)), "auto").is_none());
        // Wasabi: 리전에서 생성한다.
        assert_eq!(
            preset_endpoint("wasabi", None, "eu-west-1").as_deref(),
            Some("https://s3.eu-west-1.wasabisys.com")
        );
        assert!(preset_endpoint("wasabi", None, "").is_none());
        // AWS·MinIO·커스텀은 자동 생성 엔드포인트가 없다.
        assert!(preset_endpoint("aws", None, "us-east-1").is_none());
        assert!(preset_endpoint("minio", None, "us-east-1").is_none());
        assert!(preset_endpoint("없는id", None, "x").is_none());
    }

    /// 올바른 파일서버형 연결 기본값.
    fn valid_host_config(protocol: Protocol) -> ConnectionConfig {
        ConnectionConfig {
            protocol,
            host: Some("files.example.com".to_string()),
            port: Some(22),
            username: Some("pier".to_string()),
            root_path: Some("/upload".to_string()),
            key_file: (protocol == Protocol::Sftp).then(|| "/tmp/key".to_string()),
            ..valid_config()
        }
    }

    #[test]
    fn validate_host_protocols() {
        for protocol in [Protocol::Sftp, Protocol::Ftp, Protocol::WebDav] {
            assert!(valid_host_config(protocol).validate().is_ok());
        }

        // 호스트가 없거나 URI 구성을 깨는 문자가 있으면 거부한다.
        for host in [
            "",
            "https://example.com",
            "user@example.com",
            "example.com/a",
            "example.com:22",
            "example.com?x",
            "exa mple.com",
        ] {
            let mut config = valid_host_config(Protocol::Ftp);
            config.host = Some(host.to_string());
            assert!(config.validate().is_err(), "host={host:?}");
        }

        // 포트 0, 상대 루트 경로, 빈 사용자 이름은 거부한다.
        let mut config = valid_host_config(Protocol::Ftp);
        config.port = Some(0);
        assert!(config.validate().is_err());
        let mut config = valid_host_config(Protocol::Ftp);
        config.root_path = Some("relative".to_string());
        assert!(config.validate().is_err());
        let mut config = valid_host_config(Protocol::Ftp);
        config.username = Some(String::new());
        assert!(config.validate().is_err());

        // SFTP는 개인키 경로와 알려진 known_hosts 정책이 필요하다.
        let mut config = valid_host_config(Protocol::Sftp);
        config.key_file = None;
        assert!(config.validate().is_err());
        let mut config = valid_host_config(Protocol::Sftp);
        config.known_hosts_strategy = Some("unknown".to_string());
        assert!(config.validate().is_err());
    }

    #[test]
    fn transfer_options_defaults_and_clamps() {
        let mut config = valid_config();
        // 설정이 없으면 AWS 프리셋 기본값(8MB 청크, 동시성 8).
        let opts = config.transfer_options();
        assert_eq!(opts.chunk_size, 8 * 1024 * 1024);
        assert_eq!(opts.concurrency, 8);

        // 범위 밖 값은 클램프된다.
        config.chunk_size_mb = Some(1);
        config.concurrency = Some(0);
        let opts = config.transfer_options();
        assert_eq!(opts.chunk_size, 5 * 1024 * 1024);
        assert_eq!(opts.concurrency, 1);

        config.chunk_size_mb = Some(9999);
        config.concurrency = Some(99);
        let opts = config.transfer_options();
        assert_eq!(opts.chunk_size, 512 * 1024 * 1024);
        assert_eq!(opts.concurrency, 32);

        // 파일서버형 프로토콜은 서버 연결 수를 고려해 더 낮은 기본값과 상한을 쓴다.
        for (protocol, chunk, concurrency, max) in [
            (Protocol::Sftp, 8, 2, 4),
            (Protocol::Ftp, 4, 1, 2),
            (Protocol::WebDav, 8, 2, 8),
        ] {
            let mut config = valid_host_config(protocol);
            let opts = config.transfer_options();
            assert_eq!(opts.chunk_size, chunk * 1024 * 1024);
            assert_eq!(opts.concurrency, concurrency);
            config.concurrency = Some(99);
            assert_eq!(config.transfer_options().concurrency, max);
        }
    }
}
