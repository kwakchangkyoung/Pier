import Foundation

/// 로컬 패널 이름 입력 시트의 대상.
enum LocalNameAction: Identifiable {
    case createFolder
    case rename(PierEntry)

    var id: String {
        switch self {
        case .createFolder: return "create-folder"
        case .rename(let entry): return "rename-\(entry.identifier)"
        }
    }
}

/// 로컬 파일 작업의 시트 표시와 비동기 실행 연결.
extension LocalPaneView {
    func beginCreateFolder() {
        nameDraft = model.suggestedFolderName()
        nameError = nil
        nameAction = .createFolder
    }

    func beginRename(_ entry: PierEntry) {
        nameDraft = entry.name
        nameError = nil
        nameAction = .rename(entry)
    }

    func nameSheetTitle(for action: LocalNameAction) -> String {
        switch action {
        case .createFolder: return "새 폴더"
        case .rename: return "이름 변경"
        }
    }

    func submitName(_ action: LocalNameAction) {
        let name = nameDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        switch action {
        case .createFolder:
            if let message = model.nameValidationError(name) {
                nameError = message
                return
            }
            nameAction = nil
            Task {
                do {
                    let url = try await model.createFolder(named: name)
                    model.selection = [url.path]
                } catch {
                    actionError = "폴더를 만들지 못했습니다. \(error.localizedDescription)"
                }
            }
        case .rename(let entry):
            if name == entry.name {
                nameAction = nil
                return
            }
            if let message = model.nameValidationError(name, originalName: entry.name) {
                nameError = message
                return
            }
            nameAction = nil
            Task {
                do {
                    let url = try await model.renameEntry(entry, to: name)
                    model.selection = [url.path]
                } catch {
                    actionError = "이름을 변경하지 못했습니다. \(error.localizedDescription)"
                }
            }
        }
    }

    /// 확인 없이 휴지통으로 보내고, 실패한 항목만 마지막에 알린다.
    func trashEntries(_ entries: [PierEntry]) {
        Task {
            let failures = await model.trashEntries(entries)
            if !failures.isEmpty {
                actionError =
                    "일부 항목을 휴지통으로 옮기지 못했습니다.\n"
                    + failures.joined(separator: "\n")
            }
        }
    }
}
