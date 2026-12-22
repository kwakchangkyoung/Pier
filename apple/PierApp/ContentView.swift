import SwiftUI

/// 메인 창: 연결 사이드바 + 파일 브라우저.
struct ContentView: View {
    let store: ConnectionStore
    @Bindable var sessions: PierSessions
    let transfers: TransferManager
    let uploads: UploadController
    let localBrowser: LocalBrowserModel

    @State private var editorSheet: ConnectionEditorSheet?
    @State private var deleteTarget: SavedConnection?
    @State private var confirmDelete = false
    @State private var actionError: String?

    var body: some View {
        NavigationSplitView {
            sidebar
        } detail: {
            detailContent
        }
        .onChange(of: sessions.selectedId) { _, id in
            sessions.activate(store.connection(withId: id))
        }
        .task {
            if sessions.selectedId == nil, let first = store.connections.first {
                sessions.selectedId = first.id
            }
            sessions.activate(store.connection(withId: sessions.selectedId))
        }
        .sheet(item: $editorSheet) { target in
            NavigationStack {
                ConnectionEditor(
                    store: store,
                    sessions: sessions,
                    connectionId: target.connectionId,
                    onComplete: { result in
                        switch result {
                        case .saved(let id):
                            if target.connectionId == nil {
                                sessions.selectedId = id
                            }
                            editorSheet = nil
                        case .deleted:
                            editorSheet = nil
                        }
                    }
                )
                .id(target.id)
                .navigationTitle(target.connectionId == nil ? "연결 추가" : "연결 편집")
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("취소") { editorSheet = nil }
                    }
                }
            }
            .frame(minWidth: 540, minHeight: 500)
        }
        .confirmationDialog(
            "연결을 삭제할까요?",
            isPresented: $confirmDelete,
            titleVisibility: .visible
        ) {
            if let deleteTarget {
                Button("삭제", role: .destructive) { deleteConnection(deleteTarget) }
            }
            Button("취소", role: .cancel) { deleteTarget = nil }
        } message: {
            Text("키체인에 저장된 시크릿과 캐시도 함께 삭제됩니다.")
        }
        .alert("연결 관리 오류", isPresented: errorPresented) {
            Button("확인") {}
        } message: {
            Text(actionError ?? "")
        }
    }

    private var sidebar: some View {
        List(selection: $sessions.selectedId) {
            ForEach(store.connections) { connection in
                Label {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(connection.displayName)
                        Text(sidebarSubtitle(connection))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                } icon: {
                    Image(systemName: iconName(for: connection))
                }
                .tag(connection.id)
                .contextMenu {
                    Button("편집…") {
                        editorSheet = ConnectionEditorSheet(connectionId: connection.id)
                    }
                    Button("복제") {
                        duplicateConnection(connection)
                    }
                    Divider()
                    Button("삭제…", role: .destructive) {
                        requestDelete(connection)
                    }
                }
            }
        }
        .navigationTitle("연결")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                SettingsLink {
                    Label("설정", systemImage: "gearshape")
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 0) {
                Divider()
                HStack(spacing: 4) {
                    Button {
                        presentNewConnection()
                    } label: {
                        Image(systemName: "plus")
                    }
                    .buttonStyle(.borderless)
                    .help("연결 추가")
                    Button {
                        if let selectedConnection {
                            requestDelete(selectedConnection)
                        }
                    } label: {
                        Image(systemName: "minus")
                    }
                    .buttonStyle(.borderless)
                    .disabled(selectedConnection == nil)
                    .help("연결 삭제")
                    Spacer()
                }
                .controlSize(.small)
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
            }
        }
    }

    /// 본문은 항상 로컬/원격 분할 패널이다. 전송 대기열은 두 패널 아래 전체 폭에 둔다.
    private var detailContent: some View {
        VStack(spacing: 0) {
            HSplitView {
                LocalPaneView(
                    model: localBrowser,
                    canUpload: canUploadToActiveRemote,
                    acceptsRemoteDrop: sessions.activeBrowser?.connection != nil,
                    onUpload: { urls in
                        uploadLocalURLs(urls)
                    },
                    onDropRemoteKeys: { keys, directory in
                        downloadRemoteEntries(keys, into: directory)
                    }
                )
                .frame(minWidth: 280, maxWidth: .infinity, maxHeight: .infinity)
                remoteContent
                    .frame(minWidth: 280, maxWidth: .infinity, maxHeight: .infinity)
            }
            if !transfers.items.isEmpty {
                QueuePanel(manager: transfers)
            }
        }
        .alert("iCloud 항목 내려받기", isPresented: iCloudNoticePresented) {
            Button("확인") { uploads.iCloudNotice = nil }
        } message: {
            Text(uploads.iCloudNotice ?? "")
        }
        // 툴바 검색 필드는 연결 전환으로 교체되는 BrowserView가 아니라
        // 이 고정된 detailContent에 둔다. ⌘F 포커스는 searchable이 처리한다.
        .searchable(
            text: Binding(
                get: { sessions.activeBrowser?.searchQuery ?? "" },
                set: { newValue in
                    sessions.activeBrowser?.searchQuery = newValue
                }),
            placement: .toolbar,
            prompt: "현재 폴더에서 이름 검색"
        )
    }

    @ViewBuilder
    private var remoteContent: some View {
        if let browser = sessions.activeBrowser {
            BrowserView(
                model: browser,
                transfers: transfers,
                uploads: uploads,
                localBrowser: localBrowser
            )
            // 연결 재생성(설정 변경) 시 뷰 상태를 초기화하기 위해 인스턴스 기준 id를 쓴다.
            .id(ObjectIdentifier(browser))
        } else {
            ContentUnavailableView {
                Label(emptyTitle, systemImage: "externaldrive")
            } description: {
                if store.connections.isEmpty {
                    Text("왼쪽 아래 + 버튼으로 연결을 추가하세요.")
                }
            } actions: {
                if store.connections.isEmpty {
                    Button("연결 추가") { presentNewConnection() }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var emptyTitle: String {
        store.connections.isEmpty ? "연결이 없습니다" : "연결을 선택하세요"
    }

    private var selectedConnection: SavedConnection? {
        store.connection(withId: sessions.selectedId)
    }

    private var errorPresented: Binding<Bool> {
        Binding(
            get: { actionError != nil },
            set: { isPresented in
                if !isPresented {
                    actionError = nil
                }
            }
        )
    }

    private func presentNewConnection() {
        editorSheet = ConnectionEditorSheet(connectionId: nil)
    }

    private func requestDelete(_ connection: SavedConnection) {
        deleteTarget = connection
        confirmDelete = true
    }

    private func duplicateConnection(_ connection: SavedConnection) {
        do {
            let copy = try store.duplicate(connection)
            sessions.selectedId = copy.id
        } catch {
            actionError = PierErrorPresenter.message(for: error) ?? "연결을 복제하지 못했습니다."
        }
    }

    private func deleteConnection(_ connection: SavedConnection) {
        do {
            try store.delete(connection)
            sessions.connectionDidDelete(connection.id)
        } catch {
            actionError = PierErrorPresenter.message(for: error) ?? "연결을 삭제하지 못했습니다."
        }
        deleteTarget = nil
    }

    private func iconName(for connection: SavedConnection) -> String {
        switch connection.protocolId {
        case "sftp": return "lock.shield"
        case "ftp": return "folder.badge.gearshape"
        case "webdav": return "globe.badge.chevron.backward"
        default:
            switch connection.provider {
            case "minio": return "shippingbox"
            case "custom": return "globe"
            default: return "cloud"
            }
        }
    }

    private func sidebarSubtitle(_ connection: SavedConnection) -> String {
        guard connection.isS3 else {
            let user = connection.username ?? ""
            let host = connection.host ?? ""
            let root = connection.rootPath ?? "/"
            return "\(user)@\(host):\(root)"
        }
        if let prefix = connection.prefix, !prefix.isEmpty {
            return "\(connection.bucket)/\(prefix)"
        }
        return connection.bucket
    }
}

/// 사이드바에서 여는 연결 편집 시트의 대상.
/// connectionId가 nil이면 새 연결이고, id는 시트 자체를 구분하기 위한 값이다.
private struct ConnectionEditorSheet: Identifiable {
    let id: UUID
    let connectionId: UUID?

    init(connectionId: UUID?) {
        id = UUID()
        self.connectionId = connectionId
    }
}
