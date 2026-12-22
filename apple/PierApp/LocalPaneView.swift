import AppKit
import SwiftUI

/// 메인 창 왼쪽의 로컬 파일 패널.
/// 테이블·정렬·아이콘은 원격 패널과 같은 FileTableView를 재사용한다.
struct LocalPaneView: View {
    @Bindable var model: LocalBrowserModel
    /// 활성 원격 연결에 업로드할 수 있으면 true.
    let canUpload: Bool
    /// 활성 원격 연결의 행 드래그를 받을 수 있으면 true.
    let acceptsRemoteDrop: Bool
    /// 선택한 로컬 URL을 원격 현재 폴더로 올긴다.
    let onUpload: @MainActor ([URL]) -> Void
    /// 원격 항목 키들을 대상 로컬 폴더로 내려받는다. 처리 가능하면 true.
    let onDropRemoteKeys: @MainActor ([String], URL) -> Bool

    /// 이름 변경/새 폴더 시트와 파일 작업 오류 상태.
    @State var nameAction: LocalNameAction?
    @State var nameDraft = ""
    @State var nameError: String?
    @State var actionError: String?

    var body: some View {
        VStack(spacing: 0) {
            topBar
            Divider()
            if let errorMessage = model.errorMessage {
                errorBanner(errorMessage)
                Divider()
            }
            content
        }
        .sheet(item: $nameAction) { action in
            NamePromptSheet(
                title: nameSheetTitle(for: action),
                name: $nameDraft,
                error: nameError,
                onSubmit: { submitName(action) },
                onCancel: { nameAction = nil }
            )
        }
        .alert(
            "로컬 파일 작업을 완료하지 못했습니다",
            isPresented: Binding(
                get: { actionError != nil },
                set: { if !$0 { actionError = nil } }
            )
        ) {
            Button("확인") { actionError = nil }
        } message: {
            Text(actionError ?? "")
        }
    }

    // MARK: - 상단 바

    private var topBar: some View {
        HStack(spacing: 6) {
            Button {
                model.goBack()
            } label: {
                Label("뒤로", systemImage: "chevron.left")
            }
            .labelStyle(.iconOnly)
            .disabled(!model.canGoBack)
            .help("뒤로")
            Button {
                model.goForward()
            } label: {
                Label("앞으로", systemImage: "chevron.right")
            }
            .labelStyle(.iconOnly)
            .disabled(!model.canGoForward)
            .help("앞으로")
            Button {
                model.goUp()
            } label: {
                Label("상위 폴더", systemImage: "arrow.up")
            }
            .labelStyle(.iconOnly)
            .disabled(!model.canGoUp)
            .help("상위 폴더")
            Button {
                model.reload()
            } label: {
                Label("새로고침", systemImage: "arrow.clockwise")
            }
            .labelStyle(.iconOnly)
            .help("새로고침")
            Button {
                beginCreateFolder()
            } label: {
                Label("새 폴더", systemImage: "folder.badge.plus")
            }
            .labelStyle(.iconOnly)
            .help("새 폴더")
            breadcrumb
            locationMenu
        }
        .buttonStyle(.borderless)
        .controlSize(.small)
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }

    private var breadcrumb: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 2) {
                ForEach(model.breadcrumbs) { crumb in
                    if crumb.id != model.breadcrumbs.first?.id {
                        Image(systemName: "chevron.right")
                            .font(.caption2)
                            .foregroundStyle(.tertiary)
                    }
                    Button {
                        model.navigate(to: crumb.url)
                    } label: {
                        Text(crumb.name)
                            .lineLimit(1)
                    }
                    .buttonStyle(.plain)
                    .font(crumb.id == model.breadcrumbs.last?.id ? .body.weight(.medium) : .body)
                    .foregroundStyle(crumb.id == model.breadcrumbs.last?.id ? .primary : .secondary)
                }
            }
            .padding(.vertical, 1)
        }
        .frame(maxWidth: .infinity)
    }

    private var locationMenu: some View {
        Menu {
            Button("홈") {
                model.navigate(to: URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true))
            }
            locationButton("데스크탑", directory: .desktopDirectory)
            locationButton("문서", directory: .documentDirectory)
            locationButton("다운로드", directory: .downloadsDirectory)
            if let iCloudDriveURL {
                Button("iCloud Drive") {
                    model.navigate(to: iCloudDriveURL)
                }
            }
            Divider()
            Button("다른 폴더…") {
                chooseFolder()
            }
        } label: {
            Label("위치", systemImage: "folder")
        }
        .fixedSize()
    }

    @ViewBuilder
    private func locationButton(
        _ title: String,
        directory: FileManager.SearchPathDirectory
    ) -> some View {
        if let url = FileManager.default.urls(for: directory, in: .userDomainMask).first {
            Button(title) {
                model.navigate(to: url)
            }
        }
    }

    private var iCloudDriveURL: URL? {
        let url = URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true)
            .appendingPathComponent("Library/Mobile Documents/com~apple~CloudDocs", isDirectory: true)
        var isDirectory = ObjCBool(false)
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory),
            isDirectory.boolValue
        else { return nil }
        return url
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "선택"
        panel.message = "로컬 패널에 표시할 폴더를 선택하세요."
        panel.directoryURL = model.currentFolder
        guard panel.runModal() == .OK, let url = panel.url else { return }
        model.navigate(to: url)
    }

    // MARK: - 본문

    @ViewBuilder
    private var content: some View {
        if model.entries.isEmpty, model.isLoading {
            ProgressView("폴더를 읽는 중…")
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if model.entries.isEmpty, let errorMessage = model.errorMessage {
            ContentUnavailableView {
                Label("폴더를 읽지 못했습니다", systemImage: "exclamationmark.triangle")
            } description: {
                Text(errorMessage)
            } actions: {
                Button("다시 시도") { model.reload() }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            // 빈 폴더에도 테이블을 유지해 원격 항목을 현재 폴더로 드롭할 수 있게 한다.
            table
        }
    }

    private var table: some View {
        FileTableView(
            entries: model.displayedEntries,
            sort: model.sort,
            onSortChange: { sort in
                model.applySort(sort)
            },
            selection: $model.selection,
            currentParent: model.currentFolder.path,
            canWrite: canUpload,
            acceptsDrop: acceptsRemoteDrop,
            kind: .local,
            onOpenFolder: { entry in
                model.navigate(to: url(for: entry))
            },
            onOpenFile: { entry in
                NSWorkspace.shared.open(url(for: entry))
            },
            onUploadItems: { entries in
                onUpload(entries.map { url(for: $0) })
            },
            onRevealInFinder: { entries in
                NSWorkspace.shared.activateFileViewerSelecting(entries.map { url(for: $0) })
            },
            onCreateFolder: {
                beginCreateFolder()
            },
            onRename: { entry in
                beginRename(entry)
            },
            onDelete: { entries in
                trashEntries(entries)
            },
            onDownloadKeys: { keys, parentPath in
                onDropRemoteKeys(keys, URL(fileURLWithPath: parentPath, isDirectory: true))
            }
        )
    }

    private func url(for entry: PierEntry) -> URL {
        URL(fileURLWithPath: entry.identifier, isDirectory: entry.isDir)
    }

    private func errorBanner(_ message: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text(message)
                .font(.caption)
                .lineLimit(2)
            Spacer()
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(.bar)
    }
}
