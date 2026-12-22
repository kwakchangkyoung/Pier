import SwiftUI

/// 로컬/원격 분할 패널 사이의 전송 연결.
extension ContentView {
    /// 활성 원격 연결이 열려 있고 쓰기 가능한지. 로컬 선택 업로드 버튼의 활성 조건이다.
    var canUploadToActiveRemote: Bool {
        guard let browser = sessions.activeBrowser else { return false }
        return browser.canWrite && browser.connection != nil
    }

    /// 로컬 패널에서 온 URL들을 활성 원격 연결의 현재 폴더로 올린다.
    func uploadLocalURLs(_ urls: [URL]) {
        guard !urls.isEmpty,
            let browser = sessions.activeBrowser,
            browser.canWrite,
            let connection = browser.connection
        else { return }
        uploads.start(
            urls: urls,
            parent: browser.currentFolder,
            connection: connection,
            connectionId: browser.connectionId,
            transfers: transfers
        ) { entry in
            browser.noteRemoteChange(entry: entry)
        }
    }

    /// 원격 행 드래그의 키를 활성 브라우저 현재 목록에서 찾아 로컬 폴더로 내려받는다.
    func downloadRemoteEntries(_ keys: [String], into directory: URL) -> Bool {
        guard let browser = sessions.activeBrowser, let connection = browser.connection else { return false }
        var entriesById: [String: PierEntry] = [:]
        for entry in browser.entries {
            entriesById[entry.identifier] = entry
        }
        let entries = keys.compactMap { entriesById[$0] }
        guard !entries.isEmpty else { return false }
        transfers.startDownloads(connection: connection, entries: entries, into: directory)
        return true
    }

    /// iCloud 자리표시 안내 표시 여부.
    var iCloudNoticePresented: Binding<Bool> {
        Binding(
            get: { uploads.iCloudNotice != nil },
            set: { isPresented in
                if !isPresented {
                    uploads.iCloudNotice = nil
                }
            }
        )
    }
}
