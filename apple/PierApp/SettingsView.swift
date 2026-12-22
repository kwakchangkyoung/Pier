import SwiftUI

/// 연결 추가·편집·삭제를 위한 설정 창.
struct SettingsView: View {
    let store: ConnectionStore
    let sessions: PierSessions

    @State private var selection: UUID?
    /// 이미 새 연결 작성 중일 때도 "새 연결" 버튼이 입력을 초기화하도록 하는 뷰 identity.
    @State private var newDraftViewId = UUID()

    var body: some View {
        HStack(spacing: 0) {
            connectionList
                .frame(width: 230)
            Divider()
            ConnectionEditor(
                store: store,
                sessions: sessions,
                connectionId: selection,
                onComplete: { result in
                    switch result {
                    case .saved(let id):
                        selection = id
                    case .deleted:
                        selection = nil
                    }
                }
            )
            .id(newDraftViewId)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(minWidth: 680, minHeight: 440)
        .onAppear { loadSelectionIfNeeded() }
    }

    // MARK: - 왼쪽 목록

    private var connectionList: some View {
        VStack(spacing: 0) {
            List(selection: $selection) {
                ForEach(store.connections) { connection in
                    VStack(alignment: .leading, spacing: 1) {
                        Text(connection.displayName)
                        Text(connection.bucket)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    .tag(connection.id)
                }
            }
            Divider()
            HStack {
                Button {
                    startNewDraft()
                } label: {
                    Label("새 연결", systemImage: "plus")
                }
                Spacer()
            }
            .padding(8)
        }
    }

    private func loadSelectionIfNeeded() {
        if selection == nil {
            selection = store.connections.first?.id
        }
    }

    private func startNewDraft() {
        selection = nil
        newDraftViewId = UUID()
    }
}
