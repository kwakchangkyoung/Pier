import AppKit
import SwiftUI

/// 연결 추가·편집 폼. draft/secret 상태는 SettingsView가 소유한다.
/// 서비스 선택은 코어의 presets()를 기준으로 한다.
struct ConnectionFormView: View {
    @Binding var draft: SavedConnection
    @Binding var secret: String
    let isEditing: Bool
    let testState: TestState
    let actionError: String?
    let canSave: Bool
    let onTest: () -> Void
    let onSave: () -> Void
    let onDelete: () -> Void

    /// 필드별 검증 오류. draft/secret이 바뀔 때마다 다시 계산된다.
    private var errors: [ConnectionValidation.Field: String] {
        ConnectionValidation.errors(draft: draft, secret: secret, isEditing: isEditing)
    }

    /// 현재 선택된 프리셋. 알 수 없는 provider id면 nil.
    private var preset: PierPreset? {
        draft.preset
    }

    var body: some View {
        Form {
            Section("연결") {
                VStack(alignment: .leading, spacing: 2) {
                    TextField("표시 이름", text: $draft.displayName)
                    fieldError(.displayName)
                }
                Picker("프로토콜", selection: $draft.protocolId) {
                    ForEach(protocolInfos(), id: \.id) { info in
                        Text(info.displayName).tag(info.id)
                    }
                }
                if draft.isS3 {
                    s3ConnectionFields
                } else {
                    genericConnectionFields
                }
            }
            if draft.isS3 {
                s3CredentialFields
            } else {
                genericCredentialFields
            }
            if draft.isS3 {
                TransferSettingsSection(draft: $draft, preset: preset)
            } else {
                Section("고급") {
                    Stepper(
                        "동시 전송 수: \(Int(draft.concurrency ?? SavedConnection.defaultConcurrency(for: draft.protocolId)))",
                        value: genericConcurrencyBinding,
                        in: 1...SavedConnection.maxConcurrency(for: draft.protocolId)
                    )
                    Text("SFTP/FTP/WebDAV는 서비스 제한을 고려해 낮은 동시성을 기본으로 합니다.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            Section {
                HStack(spacing: 8) {
                    Button("연결 테스트") { onTest() }
                        .disabled(testState == .testing || !errors.isEmpty)
                    if testState == .testing {
                        ProgressView()
                            .controlSize(.small)
                    }
                    testStatusLabel
                    Spacer()
                    if isEditing {
                        Button("삭제", role: .destructive) { onDelete() }
                    }
                    Button("저장") { onSave() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canSave)
                }
                if let actionError {
                    Text(actionError)
                        .font(.callout)
                        .foregroundStyle(.red)
                }
            }
        }
        .formStyle(.grouped)
        .onChange(of: draft.provider) {
            draft.applyPresetDefaults()
        }
        .onChange(of: draft.protocolId) {
            draft.port = nil
            draft.concurrency = nil
            draft.applyProtocolDefaults()
        }
    }

    /// S3 프로토콜의 연결 필드 묶음.
    @ViewBuilder
    private var s3ConnectionFields: some View {
        Picker("서비스", selection: $draft.provider) {
            ForEach(presets(), id: \.id) { preset in
                Text(preset.displayName).tag(preset.id)
            }
            if preset == nil {
                Text(draft.providerLabel).tag(draft.provider)
            }
        }
        serviceFields
        regionField
        VStack(alignment: .leading, spacing: 2) {
            TextField("버킷 이름 (예: my-bucket)", text: $draft.bucket)
            bucketGuide
        }
        TextField("접두사 (선택)", text: prefixBinding)
    }

    /// S3 자격 증명 필드.
    @ViewBuilder
    private var s3CredentialFields: some View {
        Section("자격 증명") {
            VStack(alignment: .leading, spacing: 2) {
                TextField("Access Key ID", text: $draft.accessKeyId)
                fieldError(.accessKeyId)
            }
            VStack(alignment: .leading, spacing: 2) {
                SecureField("Secret Access Key", text: $secret)
                fieldError(.secret)
            }
            if isEditing {
                Text("비워 두면 기존 키체인 값을 유지합니다.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    /// 파일서버형 프로토콜의 공통 연결 필드.
    @ViewBuilder
    private var genericConnectionFields: some View {
        VStack(alignment: .leading, spacing: 2) {
            TextField("호스트 (예: files.example.com)", text: hostBinding)
            fieldError(.host)
        }
        Stepper(
            "포트: \(draft.port ?? SavedConnection.defaultPort(for: draft.protocolId, useTls: draft.useTls))",
            value: portBinding, in: 1...65535)
        VStack(alignment: .leading, spacing: 2) {
            TextField("사용자 이름", text: usernameBinding)
            fieldError(.username)
        }
        TextField("루트 경로 (선택, 예: /share)", text: rootPathBinding)
        if draft.protocolId == "ftp" {
            Toggle("FTPS(TLS) 사용", isOn: $draft.useTls)
        }
        if draft.protocolId == "webdav" {
            Toggle("HTTPS 사용", isOn: $draft.useTls)
                .onChange(of: draft.useTls) {
                    draft.port = SavedConnection.defaultPort(for: draft.protocolId, useTls: draft.useTls)
                }
        }
    }

    /// 파일서버형 프로토콜의 자격 증명 필드.
    @ViewBuilder
    private var genericCredentialFields: some View {
        Section("자격 증명") {
            if draft.protocolId == "sftp" {
                HStack {
                    Text(keyFileLabel)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer()
                    Button("개인키 선택…") { pickKeyFile() }
                }
                fieldError(.keyFile)
                Picker("호스트 키 확인", selection: knownHostsBinding) {
                    Text("새 호스트만 추가(권장)").tag("add")
                    Text("호스트 키 변경도 허용").tag("accept")
                    Text("엄격").tag("strict")
                }
                Text("OpenDAL SFTP는 비밀번호·ssh-agent·키 passphrase를 지원하지 않습니다. passphrase 없는 개인키 파일만 사용할 수 있습니다.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else {
                VStack(alignment: .leading, spacing: 2) {
                    SecureField("비밀번호", text: $secret)
                    fieldError(.secret)
                }
                if isEditing {
                    Text("비워 두면 기존 키체인 값을 유지합니다.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    // MARK: - 프리셋별 필드

    /// 계정 ID(엔드포인트 자동 계산) 또는 직접 엔드포인트 입력 필드.
    @ViewBuilder
    private var serviceFields: some View {
        if let preset, preset.needsAccountId {
            VStack(alignment: .leading, spacing: 2) {
                TextField("계정 ID", text: accountIdBinding)
                fieldError(.accountId)
            }
            LabeledContent("엔드포인트") {
                Text(computedEndpoint ?? "계정 ID를 입력하면 자동으로 정해집니다")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
        }
        if preset?.needsEndpoint ?? true {
            VStack(alignment: .leading, spacing: 2) {
                TextField("엔드포인트 (예: http://127.0.0.1:9000)", text: endpointBinding)
                fieldError(.endpoint)
            }
            Toggle("Path-style 사용", isOn: $draft.pathStyle)
        }
    }

    /// 프리셋의 리전 선택지에 따라 Picker 또는 텍스트 필드를 보여준다.
    /// 리전이 하나뿐이면(예: R2 "auto") 필드를 숨긴다.
    @ViewBuilder
    private var regionField: some View {
        if let preset, !preset.regions.isEmpty {
            if preset.regions.count > 1 {
                Picker("리전", selection: $draft.region) {
                    ForEach(preset.regions, id: \.self) { region in
                        Text(region).tag(region)
                    }
                    if !preset.regions.contains(draft.region) {
                        Text(draft.region).tag(draft.region)
                    }
                }
            }
        } else {
            VStack(alignment: .leading, spacing: 2) {
                TextField("리전", text: $draft.region)
                fieldError(.region)
            }
        }
    }

    /// 계정 ID·리전으로 계산된 엔드포인트(읽기 전용 표시용).
    private var computedEndpoint: String? {
        guard let preset else { return nil }
        return presetEndpoint(
            presetId: preset.id,
            accountId: Self.nonEmpty(draft.accountId),
            region: draft.region
        )
    }

    // MARK: - 공통 부분

    /// 필드 아래에 표시할 짧은 오류 안내.
    @ViewBuilder
    private func fieldError(_ field: ConnectionValidation.Field) -> some View {
        if let message = errors[field] {
            Text(message)
                .font(.caption)
                .foregroundStyle(.red)
        }
    }

    /// 버킷 필드 아래 안내. 오류가 있으면 오류를, 없으면 입력 요령을 보여준다.
    @ViewBuilder
    private var bucketGuide: some View {
        if let message = errors[.bucket] {
            Text(message)
                .font(.caption)
                .foregroundStyle(.red)
        } else {
            Text("버킷 이름 하나만 입력하세요. 하위 경로는 '접두사'에 입력합니다.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    @ViewBuilder
    private var testStatusLabel: some View {
        switch testState {
        case .idle:
            EmptyView()
        case .testing:
            EmptyView()
        case .succeeded(let canWrite):
            Label(
                canWrite ? "테스트 성공" : "테스트 성공 — 읽기 전용 연결",
                systemImage: canWrite ? "checkmark.circle.fill" : "eye.fill"
            )
            .font(.caption)
            .foregroundStyle(canWrite ? .green : .orange)
        case .failed(let message):
            Text(message)
                .font(.caption)
                .foregroundStyle(.red)
                .lineLimit(2)
        }
    }

    /// 빈 문자열과 nil을 오가는 계정 ID 바인딩.
    private var accountIdBinding: Binding<String> {
        Binding(
            get: { draft.accountId ?? "" },
            set: { draft.accountId = $0.isEmpty ? nil : $0 }
        )
    }

    /// 빈 문자열과 nil을 오가는 엔드포인트 바인딩.
    private var endpointBinding: Binding<String> {
        Binding(
            get: { draft.endpoint ?? "" },
            set: { draft.endpoint = $0.isEmpty ? nil : $0 }
        )
    }

    /// 빈 문자열과 nil을 오가는 접두사 바인딩.
    private var prefixBinding: Binding<String> {
        Binding(
            get: { draft.prefix ?? "" },
            set: { draft.prefix = $0.isEmpty ? nil : $0 }
        )
    }

    private var hostBinding: Binding<String> { optionalStringBinding($draft.host) }
    private var usernameBinding: Binding<String> { optionalStringBinding($draft.username) }
    private var rootPathBinding: Binding<String> { optionalStringBinding($draft.rootPath) }

    private var knownHostsBinding: Binding<String> {
        Binding(
            get: { draft.knownHostsStrategy ?? "add" },
            set: { draft.knownHostsStrategy = $0 }
        )
    }

    private var portBinding: Binding<Int> {
        Binding(
            get: { draft.port ?? SavedConnection.defaultPort(for: draft.protocolId, useTls: draft.useTls) },
            set: { draft.port = $0 }
        )
    }

    private var genericConcurrencyBinding: Binding<Int> {
        Binding(
            get: { Int(draft.concurrency ?? SavedConnection.defaultConcurrency(for: draft.protocolId)) },
            set: { draft.concurrency = UInt32(clamping: $0) }
        )
    }

    private var keyFileLabel: String {
        draft.keyFile?.isEmpty == false ? draft.keyFile ?? "" : "개인키 파일을 선택하세요"
    }

    private func optionalStringBinding(_ binding: Binding<String?>) -> Binding<String> {
        Binding(
            get: { binding.wrappedValue ?? "" },
            set: { binding.wrappedValue = $0.isEmpty ? nil : $0 }
        )
    }

    /// 개인키 내용은 읽지 않고 경로만 저장한다.
    private func pickKeyFile() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK {
            draft.keyFile = panel.url?.path
        }
    }

    private static func nonEmpty(_ value: String?) -> String? {
        guard let value else { return nil }
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }
}
