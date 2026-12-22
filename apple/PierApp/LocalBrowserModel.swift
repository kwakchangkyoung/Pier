import Darwin
import Foundation

/// 로컬 패널 breadcrumb의 한 구간.
struct LocalBreadcrumb: Identifiable, Hashable {
    let name: String
    let url: URL

    var id: String { url.standardizedFileURL.path }
}

/// enumerator의 errorHandler가 기록한 폴더 자체 오류를 안전하게 넘긴다.
private final class LocalFolderReadErrorBox: @unchecked Sendable {
    private let lock = NSLock()
    private var error: Error?

    func record(_ error: Error) {
        lock.lock()
        self.error = error
        lock.unlock()
    }

    func current() -> Error? {
        lock.lock()
        defer { lock.unlock() }
        return error
    }
}

/// 로컬 폴더 목록을 백그라운드에서 읽은 결과. 오류는 메인으로 넘기기 전에 문구로 바꾼다.
private struct LocalDirectoryResult: Sendable {
    let entries: [PierEntry]
    let error: String?
}

/// 백그라운드 파일 작업에 넘길 최소 정보. PierEntry 전체를 detached task로 보내지 않는다.
private struct LocalFileItem: Sendable {
    let name: String
    let url: URL
}

/// 로컬 파일 패널의 탐색 상태.
/// 목록은 FileManager로 읽는 얇은 macOS 영역이고, 전송 판단·실행은 기존 코어 경로를 쓴다.
@MainActor @Observable
final class LocalBrowserModel {
    /// 로컬 이름 규칙 위반. 시트 검증과 백그라운드 작업 재검증에 같이 쓴다.
    enum FileActionError: LocalizedError, Sendable {
        case invalidName
        case invalidDotName
        case duplicateName

        var errorDescription: String? {
            switch self {
            case .invalidName:
                return "이름은 비워 둘 수 없고 '/'를 포함할 수 없습니다."
            case .invalidDotName:
                return "'.'와 '..'는 이름으로 사용할 수 없습니다."
            case .duplicateName:
                return "같은 이름의 항목이 이미 있습니다."
            }
        }
    }

    /// 현재 폴더. identifier로 쓰는 경로는 항상 표준화된 절대 경로다.
    private(set) var currentFolder: URL
    /// 현재 폴더의 항목. 화면에는 display에 정렬을 적용한 결과를 쓴다.
    private(set) var entries: [PierEntry] = [] {
        didSet {
            display.update(entries)
            pruneSelection()
        }
    }
    private(set) var isLoading = false
    /// 목록 읽기 실패. 목록이 남아 있으면 배너로, 비어 있으면 빈 화면으로 표시한다.
    private(set) var errorMessage: String?
    /// 테이블 선택. 원격 패널의 업로드 버튼이 로컬 선택을 참조하므로 모델이 들고 있는다.
    var selection: Set<String> = []

    /// 정렬 상태와 표시 배열 계산. 원격 브라우저와 같은 정렬 저장값을 쓴다.
    let display = BrowserDisplay()

    private var backStack: [URL] = []
    private var forwardStack: [URL] = []
    private let defaults: UserDefaults
    private var loadGeneration = 0
    private var watcher: DispatchSourceFileSystemObject?

    private static let lastPathDefaultsKey = "localPane.lastPath"

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        let home = Self.standardized(URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true))
        if let storedPath = defaults.string(forKey: Self.lastPathDefaultsKey),
            let restored = Self.existingDirectory(atPath: storedPath)
        {
            currentFolder = restored
        } else {
            currentFolder = home
        }
        startWatching()
        reload()
    }

    isolated deinit {
        watcher?.cancel()
    }

    var canGoBack: Bool { !backStack.isEmpty }
    var canGoForward: Bool { !forwardStack.isEmpty }
    var canGoUp: Bool { currentFolder.path != "/" }

    /// 표시 배열(정렬 적용 결과).
    var displayedEntries: [PierEntry] { display.entries }
    /// 표시 정렬(키·방향).
    var sort: EntrySort { display.sort }
    /// 현재 선택된 로컬 항목. 필터가 없으므로 원본 entries 기준이다.
    var selectedEntries: [PierEntry] {
        entries.filter { selection.contains($0.identifier) }
    }

    func applySort(_ newSort: EntrySort) {
        display.applySort(newSort)
    }

    /// 루트부터 현재 폴더까지의 breadcrumb.
    var breadcrumbs: [LocalBreadcrumb] {
        let root = URL(fileURLWithPath: "/", isDirectory: true)
        var result = [LocalBreadcrumb(name: "Macintosh HD", url: root)]
        var url = root
        for component in (currentFolder.path as NSString).pathComponents where component != "/" {
            url.appendPathComponent(component, isDirectory: true)
            result.append(LocalBreadcrumb(name: component, url: url))
        }
        return result
    }

    /// 임의의 로컬 폴더로 이동한다. 패키지는 파일로 취급하므로 여기로 오지 않는다.
    func navigate(to url: URL) {
        let target = Self.standardized(url)
        guard target.path != currentFolder.path else { return }
        backStack.append(currentFolder)
        forwardStack.removeAll()
        setCurrentFolder(target)
    }

    func goBack() {
        guard let previous = backStack.popLast() else { return }
        forwardStack.append(currentFolder)
        setCurrentFolder(previous)
    }

    func goForward() {
        guard let next = forwardStack.popLast() else { return }
        backStack.append(currentFolder)
        setCurrentFolder(next)
    }

    func goUp() {
        guard canGoUp else { return }
        navigate(to: currentFolder.deletingLastPathComponent())
    }

    /// 현재 폴더를 다시 읽는다. 읽기는 백그라운드에서 하고 결과만 메인에 반영한다.
    func reload() {
        let folder = currentFolder
        loadGeneration += 1
        let generation = loadGeneration
        isLoading = true
        Task { [weak self] in
            guard let self else { return }
            await self.performReload(folder: folder, generation: generation)
        }
    }

    // MARK: - 로컬 파일 작업

    /// 새 폴더 시트의 초기 이름. 현재 목록에 없는 첫 번째 "새 폴더 N"을 고른다.
    func suggestedFolderName() -> String {
        let existingNames = Set(entries.map(\.name))
        if !existingNames.contains("새 폴더") {
            return "새 폴더"
        }
        var index = 2
        while existingNames.contains("새 폴더 \(index)") {
            index += 1
        }
        return "새 폴더 \(index)"
    }

    /// 이름 시트에 표시할 검증 오류. nil이면 현재 목록 기준으로 사용 가능하다.
    func nameValidationError(_ rawName: String, originalName: String? = nil) -> String? {
        Self.validationError(
            for: rawName,
            originalName: originalName,
            existingNames: Set(entries.map(\.name))
        )?.errorDescription
    }

    /// 같은 폴더 안에서 이름만 바꾼다. 실제 이동은 백그라운드에서 수행한다.
    @discardableResult
    func renameEntry(_ entry: PierEntry, to rawName: String) async throws -> URL {
        if let error = Self.validationError(
            for: rawName,
            originalName: entry.name,
            existingNames: Set(entries.map(\.name))
        ) {
            throw error
        }
        let source = Self.standardized(URL(fileURLWithPath: entry.identifier, isDirectory: entry.isDir))
        let name = Self.trimmedName(rawName)
        if name == entry.name {
            return source
        }
        let destination = Self.standardized(
            currentFolder.appendingPathComponent(name, isDirectory: entry.isDir))
        let isDirectory = entry.isDir
        let isCaseOnlyRename = name.lowercased() == entry.name.lowercased()
        try await Task.detached(priority: .userInitiated) {
            if !isCaseOnlyRename, FileManager.default.fileExists(atPath: destination.path) {
                throw FileActionError.duplicateName
            }
            do {
                try FileManager.default.moveItem(at: source, to: destination)
            } catch {
                // 대소문자 무시 볼륨에서는 case-only rename이 원본과의 충돌로
                // 실패할 수 있어 같은 폴더의 임시 이름을 한 번 거친다.
                guard isCaseOnlyRename else { throw error }
                let temporary = source.deletingLastPathComponent()
                    .appendingPathComponent(".pier-rename-\(UUID().uuidString)", isDirectory: isDirectory)
                try FileManager.default.moveItem(at: source, to: temporary)
                do {
                    try FileManager.default.moveItem(at: temporary, to: destination)
                } catch {
                    try? FileManager.default.moveItem(at: temporary, to: source)
                    throw error
                }
            }
        }.value
        await reloadAndWait()
        return destination
    }

    /// 선택 항목을 휴지통으로 보낸다. 일부가 실패해도 나머지는 계속 진행하고
    /// "이름: 오류" 설명만 모아 돌려준다.
    func trashEntries(_ entries: [PierEntry]) async -> [String] {
        let items = entries.map {
            LocalFileItem(
                name: $0.name,
                url: URL(fileURLWithPath: $0.identifier, isDirectory: $0.isDir)
            )
        }
        guard !items.isEmpty else { return [] }
        let failures = await Task.detached(priority: .userInitiated) { () -> [String] in
            var failures: [String] = []
            for item in items {
                do {
                    try FileManager.default.trashItem(at: item.url, resultingItemURL: nil)
                } catch {
                    failures.append("\(item.name): \(error.localizedDescription)")
                }
            }
            return failures
        }.value
        await reloadAndWait()
        return failures
    }

    /// 현재 폴더에 새 디렉터리를 만든다. 실제 생성은 백그라운드에서 수행한다.
    @discardableResult
    func createFolder(named rawName: String) async throws -> URL {
        if let error = Self.validationError(
            for: rawName,
            originalName: nil,
            existingNames: Set(entries.map(\.name))
        ) {
            throw error
        }
        let name = Self.trimmedName(rawName)
        let destination = Self.standardized(
            currentFolder.appendingPathComponent(name, isDirectory: true))
        try await Task.detached(priority: .userInitiated) {
            if FileManager.default.fileExists(atPath: destination.path) {
                throw FileActionError.duplicateName
            }
            try FileManager.default.createDirectory(
                at: destination,
                withIntermediateDirectories: false,
                attributes: nil
            )
        }.value
        await reloadAndWait()
        return destination
    }

    // MARK: - 내부

    private func performReload(folder: URL, generation: Int) async {
        let result = await Task.detached(priority: .userInitiated) {
            Self.readEntries(at: folder)
        }.value
        guard generation == loadGeneration,
            currentFolder.path == folder.path
        else { return }
        isLoading = false
        errorMessage = result.error
        // 읽기 실패 시에는 기존 목록을 유지한다. 다른 폴더로 이동할 때는
        // setCurrentFolder가 먼저 목록을 비우므로 이전 폴더가 남지 않는다.
        if result.error == nil {
            entries = result.entries
        }
    }

    /// 파일 작업 직후 목록 반영이 끝날 때까지 기다리는 reload.
    private func reloadAndWait() async {
        let folder = currentFolder
        loadGeneration += 1
        let generation = loadGeneration
        isLoading = true
        await performReload(folder: folder, generation: generation)
    }

    private static func trimmedName(_ rawName: String) -> String {
        rawName.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func validationError(
        for rawName: String,
        originalName: String?,
        existingNames: Set<String>
    ) -> FileActionError? {
        let name = trimmedName(rawName)
        if name.isEmpty || name.contains("/") {
            return .invalidName
        }
        if name == "." || name == ".." {
            return .invalidDotName
        }
        if name != originalName, existingNames.contains(name) {
            return .duplicateName
        }
        return nil
    }

    private func setCurrentFolder(_ url: URL) {
        currentFolder = url
        entries = []
        selection.removeAll()
        errorMessage = nil
        defaults.set(url.path, forKey: Self.lastPathDefaultsKey)
        startWatching()
        reload()
    }

    /// 현재 폴더의 파일시스템 변경을 감시한다. 다운로드 완료나 Finder 변경도 반영된다.
    private func startWatching() {
        watcher?.cancel()
        watcher = nil
        let descriptor = open(currentFolder.path, O_RDONLY)
        guard descriptor >= 0 else { return }
        let source = DispatchSource.makeFileSystemObjectSource(
            fileDescriptor: descriptor,
            eventMask: [.write, .rename, .delete, .revoke],
            queue: .main
        )
        source.setEventHandler { [weak self] in
            Task { @MainActor in
                self?.reload()
            }
        }
        source.setCancelHandler {
            close(descriptor)
        }
        watcher = source
        source.resume()
    }

    private func pruneSelection() {
        let identifiers = Set(entries.map(\.identifier))
        selection.formIntersection(identifiers)
    }

    private nonisolated static func standardized(_ url: URL) -> URL {
        url.absoluteURL.standardizedFileURL
    }

    private static func existingDirectory(atPath path: String) -> URL? {
        var isDirectory = ObjCBool(false)
        guard FileManager.default.fileExists(atPath: path, isDirectory: &isDirectory),
            isDirectory.boolValue
        else { return nil }
        return standardized(URL(fileURLWithPath: path, isDirectory: true))
    }

    /// 디렉터리 내용을 백그라운드에서 읽어 PierEntry로 매핑한다.
    /// 숨김 파일은 제외하고, 패키지는 폴더가 아니라 파일로 취급한다.
    private nonisolated static func readEntries(at folder: URL) -> LocalDirectoryResult {
        let folder = standardized(folder)
        let folderError = LocalFolderReadErrorBox()
        guard
            let enumerator = FileManager.default.enumerator(
                at: folder,
                includingPropertiesForKeys: nil,
                options: [.skipsSubdirectoryDescendants, .skipsHiddenFiles],
                errorHandler: { url, error in
                    // 하위 항목 오류는 그 항목만 건너뛰고, 폴더 자체 오류는 중단한다.
                    if standardized(url).path == folder.path {
                        folderError.record(error)
                        return false
                    }
                    return true
                }
            )
        else {
            return LocalDirectoryResult(
                entries: [],
                error: "폴더를 읽지 못했습니다. \(CocoaError(.fileReadUnknown).localizedDescription)"
            )
        }

        var entries: [PierEntry] = []
        for case let url as URL in enumerator {
            if let entry = makeEntry(for: url) {
                entries.append(entry)
            }
        }
        if let error = folderError.current() {
            return LocalDirectoryResult(
                entries: [],
                error: "폴더를 읽지 못했습니다. \(error.localizedDescription)"
            )
        }
        return LocalDirectoryResult(entries: entries, error: nil)
    }

    private nonisolated static func makeEntry(for url: URL) -> PierEntry? {
        let keys: Set<URLResourceKey> = [
            .isDirectoryKey,
            .isPackageKey,
            .fileSizeKey,
            .contentModificationDateKey,
        ]
        guard let values = try? url.resourceValues(forKeys: keys) else { return nil }
        let standardized = standardized(url)
        let isPlainDirectory = values.isDirectory == true && values.isPackage != true
        let milliseconds = values.contentModificationDate.map {
            Int64($0.timeIntervalSince1970 * 1000)
        }
        return PierEntry(
            identifier: standardized.path,
            name: standardized.lastPathComponent,
            isDir: isPlainDirectory,
            size: UInt64(max(0, values.fileSize ?? 0)),
            etag: nil,
            lastModifiedMs: milliseconds,
            storageClass: nil
        )
    }
}
