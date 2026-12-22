import AppKit

/// FileTableView.Coordinator의 드래그 앤 드롭.
/// - 원격 소스: 파일 프로미스(Finder 다운로드) + 원격 항목 마커를 함께 올린다.
/// - 로컬 소스: 파일 URL을 올려 원격 패널의 기존 업로드 드롭이 받게 한다.
/// - 원격 대상: 마커는 이동, 파일 URL은 업로드로 처리한다.
/// - 로컬 대상: 원격 항목 마커만 다운로드로 처리하고 파일 URL은 거부한다.
extension FileTableView.Coordinator: NSDraggingSource, NSDraggingDestination {
    // MARK: - 드래그 소스

    /// 소스가 지원하는 드래그 작업. 원격 내부는 .move(이동),
    /// 로컬이나 앱 밖으로는 .copy(다운로드/복사)다.
    func draggingSession(
        _ session: NSDraggingSession,
        sourceOperationMaskFor context: NSDraggingContext
    ) -> NSDragOperation {
        guard context == .withinApplication else { return .copy }
        // 원격 행은 원격 내부에서는 이동(.move), 로컬 패널로는 내려받기(.copy)가 된다.
        return parent.kind == .remote ? [.move, .copy] : .copy
    }

    /// 행마다 호출된다. 원격 행은 파일 프로미스, 로컬 행은 파일 URL을 올린다.
    /// 프로바이더의 delegate가 weak라 세션 동안 핸들러를 붙잡아 둬야 한다.
    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        guard row >= 0, row < entries.count else { return nil }
        switch parent.kind {
        case .remote:
            // makePromiseHandler는 @MainActor 클로저다. 이 콜백은 메인 스레드에서 온다.
            return MainActor.assumeIsolated { () -> NSPasteboardWriting? in
                guard let makePromiseHandler = parent.makePromiseHandler,
                    let handler = makePromiseHandler(entries[row])
                else { return nil }
                promiseHandlers.append(handler)
                return handler.makeProvider()
            }
        case .local:
            return NSURL(fileURLWithPath: entries[row].identifier)
        }
    }

    /// 새 드래그 세션 전에 완료된 프로미스 핸들러를 정리한다.
    /// 원격 키 마커는 각 PierFilePromiseProvider가 writer 안에 직접 제공한다.
    func tableView(
        _ tableView: NSTableView,
        draggingSession session: NSDraggingSession,
        willBeginAt screenPoint: NSPoint,
        forRowIndexes rowIndexes: IndexSet
    ) {
        // 완료된 프로미스 핸들러를 정리하고 새 세션을 시작한다.
        // didFinish는 @MainActor 프로퍼티라 assumeIsolated로 읽는다(콜백은 메인 스레드).
        MainActor.assumeIsolated {
            promiseHandlers.removeAll { $0.didFinish }
        }
    }

    /// 드래그가 끝나면 완료된 프로미스 핸들러만 정리한다.
    /// writePromise가 아직 안 끝난 핸들러는 프로미스가 나중에 쓰일 수 있어 남긴다.
    func tableView(
        _ tableView: NSTableView,
        draggingSession session: NSDraggingSession,
        endedAt screenPoint: NSPoint,
        operation: NSDragOperation
    ) {
        MainActor.assumeIsolated {
            promiseHandlers.removeAll { $0.didFinish }
        }
    }

    // MARK: - 드래그 대상

    /// 드롭 위치의 부모 식별자. 폴더 행 위(.on)면 그 폴더, 행 사이나 파일 위면 현재 폴더.
    private func targetParent(forRow row: Int, operation: NSTableView.DropOperation) -> String {
        guard operation == .on, row >= 0, row < entries.count, entries[row].isDir else {
            return parent.currentParent
        }
        return entries[row].identifier
    }

    func tableView(
        _ tableView: NSTableView,
        validateDrop info: any NSDraggingInfo,
        proposedRow row: Int,
        proposedDropOperation dropOperation: NSTableView.DropOperation
    ) -> NSDragOperation {
        guard parent.acceptsDrop else { return [] }
        let pasteboard = info.draggingPasteboard
        switch parent.kind {
        case .remote:
            // 원격 테이블에의 드롭은 모두 쓰기(업로드/이동)이므로 읽기 전용이면 거부한다.
            guard parent.canWrite else { return [] }
            if pasteboard.availableType(from: [PierDragTypes.entryKey]) != nil {
                return parent.onMoveKeys != nil ? .move : []
            }
            return pasteboard.availableType(from: [.fileURL]) != nil ? .copy : []
        case .local:
            // 로컬 패널은 원격 항목 마커만 받는다. 로컬 파일 이동·복사는 범위 밖이다.
            guard parent.onDownloadKeys != nil else { return [] }
            return pasteboard.availableType(from: [PierDragTypes.entryKey]) != nil ? .copy : []
        }
    }

    func tableView(
        _ tableView: NSTableView,
        acceptDrop info: any NSDraggingInfo,
        row: Int,
        dropOperation: NSTableView.DropOperation
    ) -> Bool {
        guard parent.acceptsDrop else { return false }
        let pasteboard = info.draggingPasteboard
        let parentKey = targetParent(forRow: row, operation: dropOperation)
        switch parent.kind {
        case .remote:
            guard parent.canWrite else { return false }
            return acceptRemoteDrop(pasteboard: pasteboard, parentKey: parentKey)
        case .local:
            return acceptLocalDrop(pasteboard: pasteboard, parentKey: parentKey)
        }
    }

    /// 원격 테이블 드롭: 내부 마커는 이동, 파일 URL은 업로드로 처리한다.
    private func acceptRemoteDrop(pasteboard: NSPasteboard, parentKey: String) -> Bool {
        let keys = entryKeys(from: pasteboard)
        if !keys.isEmpty {
            guard let onMoveKeys = parent.onMoveKeys else { return false }
            // 원격 행에는 파일 프로미스도 함께 들어 있으므로 마커가 있으면 이동만 처리한다.
            MainActor.assumeIsolated {
                onMoveKeys(keys, parentKey)
            }
            return true
        }
        guard
            let urls = pasteboard.readObjects(
                forClasses: [NSURL.self],
                options: [.urlReadingFileURLsOnly: true]
            ) as? [NSURL],
            !urls.isEmpty
        else { return false }
        let fileURLs = urls.map { $0 as URL }
        MainActor.assumeIsolated {
            parent.onUploadURLs?(fileURLs, parentKey)
        }
        return true
    }

    /// 로컬 테이블 드롭: 원격 항목 마커를 다운로드로 처리한다.
    /// 파일 URL은 로컬 → 로컬 이동/복사가 될 수 있어 받지 않는다.
    private func acceptLocalDrop(pasteboard: NSPasteboard, parentKey: String) -> Bool {
        let keys = entryKeys(from: pasteboard)
        guard !keys.isEmpty else { return false }
        return MainActor.assumeIsolated {
            parent.onDownloadKeys?(keys, parentKey) ?? false
        }
    }

    /// 각 파일 프로미스 item에 실린 원격 키를 dragged row 순서대로 모은다.
    private func entryKeys(from pasteboard: NSPasteboard) -> [String] {
        var keys: [String] = []
        for item in pasteboard.pasteboardItems ?? [] {
            guard let key = item.string(forType: PierDragTypes.entryKey), !key.isEmpty
            else { continue }
            keys.append(key)
        }
        return keys
    }
}
