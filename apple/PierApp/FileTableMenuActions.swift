import AppKit

/// 파일 테이블의 더블클릭, 우클릭 메뉴, 키보드 단축키 연결.
/// 패널 종류에 따라 없는 콜백은 메뉴와 단축키에서 제외한다.
extension FileTableView.Coordinator {
    // MARK: 더블클릭/메뉴/키

    @objc func handleDoubleClick(_ sender: NSTableView) {
        let row = sender.clickedRow
        guard row >= 0, row < entries.count else { return }
        let entry = entries[row]
        MainActor.assumeIsolated {
            if entry.isDir {
                parent.onOpenFolder(entry)
            } else {
                parent.onOpenFile?(entry)
            }
        }
    }

    @objc func downloadSelected(_ sender: Any?) {
        let entries = selectedEntries()
        guard !entries.isEmpty else { return }
        MainActor.assumeIsolated {
            parent.onDownload?(entries)
        }
    }

    @objc func uploadSelected(_ sender: Any?) {
        let entries = selectedEntries()
        guard !entries.isEmpty else { return }
        MainActor.assumeIsolated {
            parent.onUploadItems?(entries)
        }
    }

    @objc func revealInFinder(_ sender: Any?) {
        let entries = selectedEntries()
        guard !entries.isEmpty else { return }
        MainActor.assumeIsolated {
            parent.onRevealInFinder?(entries)
        }
    }

    @objc func createFolder(_ sender: Any?) {
        MainActor.assumeIsolated {
            parent.onCreateFolder?()
        }
    }

    @objc func renameSelected(_ sender: Any?) {
        let selected = selectedEntries()
        guard selected.count == 1, let entry = selected.first else { return }
        MainActor.assumeIsolated {
            parent.onRename?(entry)
        }
    }

    @objc func deleteSelected(_ sender: Any?) {
        let entries = selectedEntries()
        guard !entries.isEmpty else { return }
        MainActor.assumeIsolated {
            parent.onDelete?(entries)
        }
    }

    /// "Presigned URL 복사" 하위 메뉴. representedObject에 만료 초가 들어 있다.
    @objc func copyPresigned(_ sender: NSMenuItem) {
        guard let seconds = sender.representedObject as? UInt64 else { return }
        let selected = selectedEntries()
        guard selected.count == 1, let entry = selected.first, !entry.isDir else { return }
        MainActor.assumeIsolated {
            parent.onPresign?(entry, seconds)
        }
    }

    /// "정보 보기". 단일 파일에서만 동작한다.
    @objc func showInfo(_ sender: Any?) {
        let selected = selectedEntries()
        guard selected.count == 1, let entry = selected.first, !entry.isDir else { return }
        MainActor.assumeIsolated {
            parent.onShowInfo?(entry)
        }
    }

    /// Return/⌘⌫/스페이스바 키 핸들러를 BrowserTableView에 연결한다.
    func installKeyHandlers(on tableView: BrowserTableView) {
        tableView.onReturnKey = { [weak self] in
            guard let self, self.parent.onRename != nil, self.fileOperationAllowed else { return }
            self.renameSelected(nil)
        }
        tableView.onDeleteKey = { [weak self] in
            guard let self, self.parent.onDelete != nil, self.fileOperationAllowed else { return }
            self.deleteSelected(nil)
        }
        tableView.onSpaceKey = { [weak self] in
            guard let self, self.parent.onQuickLook != nil else { return }
            MainActor.assumeIsolated {
                self.parent.onQuickLook?()
            }
        }
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        // Finder 관례: 선택 밖의 행을 우클릭하면 그 행을 먼저 선택한다.
        if let tableView, tableView.clickedRow >= 0,
            !tableView.selectedRowIndexes.contains(tableView.clickedRow)
        {
            tableView.selectRowIndexes(
                IndexSet(integer: tableView.clickedRow), byExtendingSelection: false)
        }
        let selected = selectedEntries()
        let hasSelection = !selected.isEmpty
        // presign·정보 보기는 파일 하나가 선택됐을 때만 동작한다.
        let singleFile = selected.count == 1 && selected.first?.isDir == false
        menuItem(.download, in: menu)?.isEnabled = parent.onDownload != nil && hasSelection
        menuItem(.upload, in: menu)?.isEnabled =
            parent.onUploadItems != nil && parent.canWrite && hasSelection
        menuItem(.revealInFinder, in: menu)?.isEnabled = parent.onRevealInFinder != nil && hasSelection
        let presign = menuItem(.presign, in: menu)
        presign?.isEnabled = singleFile
        // 하위 메뉴는 자동 검증을 끄고(autoenablesItems=false) 부모와 같은
        // 상태로 명시 지정한다.
        for sub in presign?.submenu?.items ?? [] {
            sub.isEnabled = singleFile
        }
        menuItem(.info, in: menu)?.isEnabled = singleFile
        menuItem(.createFolder, in: menu)?.isEnabled = parent.onCreateFolder != nil
        menuItem(.rename, in: menu)?.isEnabled =
            parent.onRename != nil && fileOperationAllowed && selected.count == 1
        menuItem(.delete, in: menu)?.isEnabled =
            parent.onDelete != nil && fileOperationAllowed && hasSelection
    }

    /// 로컬 파일 작업은 원격 업로드 가능 여부와 무관하고, 원격 작업만 canWrite를 따른다.
    private var fileOperationAllowed: Bool {
        parent.kind == .local || parent.canWrite
    }

    private func menuItem(_ tag: FileTableView.MenuTag, in menu: NSMenu) -> NSMenuItem? {
        menu.items.first { $0.tag == tag.rawValue }
    }

    private func selectedEntries() -> [PierEntry] {
        guard let tableView else { return [] }
        return tableView.selectedRowIndexes.compactMap { row in
            guard row >= 0, row < entries.count else { return nil }
            return entries[row]
        }
    }
}
