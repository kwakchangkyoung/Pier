import Foundation

/// `~/Library/Application Support/com.gajago.pier/connections.json`에 저장되는 연결 정보.
/// 시크릿 Access Key는 이 구조체에 넣지 않고 키체인에 별도로 저장한다(SPEC 6.1).
struct SavedConnection: Codable, Identifiable, Hashable {
    var id: UUID
    var displayName: String
    /// 연결 프로토콜. 기존 connections.json에는 없으므로 디코딩 기본값은 "s3"다.
    var protocolId: String
    /// 서비스 프리셋 id ("aws", "r2", "wasabi", "minio", "custom").
    /// 이전 버전의 provider 문자열과 같은 값이라 그대로 읽힌다. S3에서만 의미가 있다.
    var provider: String
    /// SFTP/FTP/WebDAV 호스트(스킴 없음).
    var host: String?
    var port: Int?
    var username: String?
    /// 원격 루트 절대 경로.
    var rootPath: String?
    /// FTP는 FTPS, WebDAV는 HTTPS.
    var useTls: Bool
    /// SFTP 개인키 파일 경로(내용은 저장하지 않는다).
    var keyFile: String?
    /// strict/accept/add.
    var knownHostsStrategy: String?
    /// R2처럼 엔드포인트 계산에 필요한 계정 식별자.
    var accountId: String?
    var endpoint: String?
    var region: String
    var bucket: String
    var prefix: String?
    var pathStyle: Bool
    var accessKeyId: String
    /// 연결 테스트에서 확인한 쓰기 권한. nil은 미확인(이전 버전 연결 등)으로 쓰기 허용으로 본다.
    var canWrite: Bool?
    /// 전송 청크 크기(MB)·동시성. nil이면 프리셋 기본값을 쓴다.
    var chunkSizeMb: UInt32?
    var concurrency: UInt32?

    private enum CodingKeys: String, CodingKey {
        case id, displayName, provider, accountId, endpoint, region, bucket, prefix
        case pathStyle, accessKeyId, canWrite, chunkSizeMb, concurrency
        case host, port, username, rootPath, useTls, keyFile, knownHostsStrategy
        case protocolId = "protocol"
    }

    /// 커스텀 디코딩 init을 추가하면서 사라진 memberwise init을 유지한다.
    init(
        id: UUID,
        displayName: String,
        protocolId: String,
        provider: String,
        host: String?,
        port: Int?,
        username: String?,
        rootPath: String?,
        useTls: Bool,
        keyFile: String?,
        knownHostsStrategy: String?,
        accountId: String?,
        endpoint: String?,
        region: String,
        bucket: String,
        prefix: String?,
        pathStyle: Bool,
        accessKeyId: String,
        canWrite: Bool?,
        chunkSizeMb: UInt32?,
        concurrency: UInt32?
    ) {
        self.id = id
        self.displayName = displayName
        self.protocolId = protocolId
        self.provider = provider
        self.host = host
        self.port = port
        self.username = username
        self.rootPath = rootPath
        self.useTls = useTls
        self.keyFile = keyFile
        self.knownHostsStrategy = knownHostsStrategy
        self.accountId = accountId
        self.endpoint = endpoint
        self.region = region
        self.bucket = bucket
        self.prefix = prefix
        self.pathStyle = pathStyle
        self.accessKeyId = accessKeyId
        self.canWrite = canWrite
        self.chunkSizeMb = chunkSizeMb
        self.concurrency = concurrency
    }

    /// 이전 버전 JSON에는 protocol 필드가 없으므로 "s3"로 읽는다.
    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(UUID.self, forKey: .id)
        displayName = try container.decode(String.self, forKey: .displayName)
        protocolId = try container.decodeIfPresent(String.self, forKey: .protocolId) ?? "s3"
        provider = try container.decode(String.self, forKey: .provider)
        host = try container.decodeIfPresent(String.self, forKey: .host)
        port = try container.decodeIfPresent(Int.self, forKey: .port)
        username = try container.decodeIfPresent(String.self, forKey: .username)
        rootPath = try container.decodeIfPresent(String.self, forKey: .rootPath)
        useTls = try container.decodeIfPresent(Bool.self, forKey: .useTls) ?? false
        keyFile = try container.decodeIfPresent(String.self, forKey: .keyFile)
        knownHostsStrategy = try container.decodeIfPresent(String.self, forKey: .knownHostsStrategy)
        accountId = try container.decodeIfPresent(String.self, forKey: .accountId)
        endpoint = try container.decodeIfPresent(String.self, forKey: .endpoint)
        region = try container.decode(String.self, forKey: .region)
        bucket = try container.decode(String.self, forKey: .bucket)
        prefix = try container.decodeIfPresent(String.self, forKey: .prefix)
        pathStyle = try container.decode(Bool.self, forKey: .pathStyle)
        accessKeyId = try container.decode(String.self, forKey: .accessKeyId)
        canWrite = try container.decodeIfPresent(Bool.self, forKey: .canWrite)
        chunkSizeMb = try container.decodeIfPresent(UInt32.self, forKey: .chunkSizeMb)
        concurrency = try container.decodeIfPresent(UInt32.self, forKey: .concurrency)
    }

    /// provider id에 대응하는 코어 프리셋. 알 수 없는 id면 nil(사용자 지정처럼 취급).
    var preset: PierPreset? {
        presets().first { $0.id == provider }
    }

    /// 목록·사이드바에 보여줄 서비스 이름.
    var providerLabel: String {
        preset?.displayName ?? provider
    }

    /// 아직 저장되지 않은 새 연결의 초깃값.
    static func emptyDraft() -> SavedConnection {
        SavedConnection(
            id: UUID(),
            displayName: "",
            protocolId: "s3",
            provider: "aws",
            host: nil,
            port: nil,
            username: nil,
            rootPath: nil,
            useTls: false,
            keyFile: nil,
            knownHostsStrategy: nil,
            accountId: nil,
            endpoint: nil,
            region: "us-east-1",
            bucket: "",
            prefix: nil,
            pathStyle: false,
            accessKeyId: "",
            canWrite: nil,
            chunkSizeMb: nil,
            concurrency: nil
        )
    }

    /// 프리셋에 맞는 필드 기본값을 채운다. 서비스가 바뀔 때 호출한다.
    mutating func applyPresetDefaults() {
        guard let preset else { return }
        region = preset.defaultRegion
        pathStyle = preset.pathStyle
        if preset.needsAccountId {
            // 엔드포인트는 계정 ID로 계산하므로 직접 입력값은 지운다.
            endpoint = nil
        } else if !preset.needsEndpoint {
            endpoint = nil
        } else if preset.id == "minio",
            endpoint?.trimmingCharacters(in: .whitespaces).isEmpty ?? true
        {
            // MinIO 로컬 개발용 기본값.
            endpoint = "http://127.0.0.1:9000"
        }
    }

    var isS3: Bool { protocolId == "s3" }

    var protocolDisplayName: String {
        switch protocolId {
        case "sftp": return "SFTP"
        case "ftp": return "FTP"
        case "webdav": return "WebDAV"
        default: return "S3 호환"
        }
    }

    /// 코어가 제공하는 프로토콜 힌트.
    static func protocolInfo(for protocolId: String) -> PierProtocolInfo? {
        protocolInfos().first { $0.id == protocolId }
    }

    static func defaultPort(for protocolId: String, useTls: Bool = false) -> Int {
        guard let info = protocolInfo(for: protocolId) else { return 443 }
        return Int(useTls ? info.tlsDefaultPort : info.defaultPort)
    }

    static func defaultConcurrency(for protocolId: String) -> UInt32 {
        protocolInfo(for: protocolId)?.defaultConcurrency ?? 2
    }

    static func maxConcurrency(for protocolId: String) -> Int {
        Int(protocolInfo(for: protocolId)?.maxConcurrency ?? 4)
    }

    /// 프로토콜을 바꿨을 때 볼 수 없는 값과 포트 기본값을 정리한다.
    mutating func applyProtocolDefaults() {
        if port == nil {
            port = Self.defaultPort(for: protocolId, useTls: useTls)
        }
        if protocolId == "sftp", knownHostsStrategy == nil {
            // 첫 연결은 허용하되 이후 호스트 키가 바뀌면 거부하는 accept-new가 안전한 기본값이다.
            knownHostsStrategy = "add"
        }
    }

    /// FFI `PierConfig`로 변환한다. 필수값이 비어 있으면 nil.
    /// 엔드포인트는 프리셋 규칙으로 정한다: 계정 ID로 계산 / 직접 입력 / 없음.
    var pierConfig: PierConfig? {
        let portValue = port ?? Self.defaultPort(for: protocolId, useTls: useTls)
        guard (1...65535).contains(portValue) else { return nil }

        var endpointValue: String?
        var regionName = ""
        var bucketName = ""
        var accessKey = ""
        if isS3 {
            guard let bucket = Self.nonEmpty(bucket),
                let region = Self.nonEmpty(region),
                let key = Self.nonEmpty(accessKeyId)
            else { return nil }
            bucketName = bucket
            regionName = region
            accessKey = key
            if let preset, preset.needsAccountId {
                endpointValue = presetEndpoint(
                    presetId: preset.id,
                    accountId: Self.nonEmpty(accountId),
                    region: regionName
                )
                guard endpointValue != nil else { return nil }
            } else if let preset, !preset.needsEndpoint {
                endpointValue = nil
            } else {
                endpointValue = Self.nonEmpty(endpoint)
                guard endpointValue != nil else { return nil }
            }
        } else {
            guard Self.nonEmpty(host) != nil, Self.nonEmpty(username) != nil else { return nil }
            if protocolId == "sftp", Self.nonEmpty(keyFile) == nil { return nil }
        }

        return PierConfig(
            protocol: protocolId,
            provider: provider,
            endpoint: endpointValue,
            region: regionName,
            bucket: bucketName,
            prefix: Self.nonEmpty(prefix),
            pathStyle: pathStyle,
            accessKeyId: accessKey,
            host: Self.nonEmpty(host),
            port: UInt16(portValue),
            username: Self.nonEmpty(username),
            rootPath: Self.nonEmpty(rootPath),
            useTls: useTls,
            keyFile: Self.nonEmpty(keyFile),
            knownHostsStrategy: Self.nonEmpty(knownHostsStrategy),
            chunkSizeMb: chunkSizeMb,
            concurrency: concurrency
        )
    }

    private static func nonEmpty(_ value: String?) -> String? {
        guard let value else { return nil }
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
