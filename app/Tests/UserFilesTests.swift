import AppKit
import SweepEngine
import XCTest

/// With real files and the real engine. Moves go to the Trash of this Mac and come back.
@MainActor
final class UserFilesModelTests: XCTestCase {
    private var home: URL!

    override func setUp() async throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine answers without links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        home = URL(filePath: String(cString: real), directoryHint: .isDirectory)
        for (file, byte, size, days) in [
            ("Documents/film.mov", 1, 900_000, 3), ("Downloads/film.mov", 1, 900_000, 2),
            ("Movies/film.mov", 1, 900_000, 1), ("Documents/a.zip", 2, 400_000, 1),
            ("Desktop/a.zip", 2, 400_000, 2), ("Desktop/other.zip", 3, 500_000, 1),
            ("Library/Mail/film.mov", 1, 900_000, 1),
        ] {
            let url = home.appending(path: file)
            try FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(repeating: UInt8(byte), count: size).write(to: url)
            // Before that, macOS does not know the size on the disk.
            let handle = try FileHandle(forWritingTo: url)
            try handle.synchronize()
            try handle.close()
            let date = Date.now.addingTimeInterval(Double(-days) * 86_400)
            try FileManager.default.setAttributes(
                [.modificationDate: date], ofItemAtPath: url.path(percentEncoded: false))
        }
    }

    override func tearDown() async throws {
        try FileManager.default.removeItem(at: home)
    }

    private func path(_ relative: String) -> String {
        home.appending(path: relative).path(percentEncoded: false)
    }

    private func exists(_ relative: String) -> Bool {
        FileManager.default.fileExists(atPath: path(relative))
    }

    private func searched(_ kind: UserFilesModel.Kind) async throws -> UserFilesModel {
        let model = UserFilesModel(home: home)
        XCTAssertNil(model.start(), "no folder was chosen")
        model.choose([home])
        model.kind = kind
        model.duplicateMinBytes = 100_000
        model.largeMinBytes = 450_000
        await model.start()?.value
        XCTAssertFalse(model.isSearching)
        return model
    }

    private var selected: (UserFilesModel) -> [String] {
        { [home] model in
            model.selectedFiles.map {
                String($0.path.dropFirst(home!.path(percentEncoded: false).count))
            }.sorted()
        }
    }

    func testDuplicatesAreListedAndNothingIsSelected() async throws {
        let model = try await searched(.duplicates)
        let result = try XCTUnwrap(model.duplicates.value, "\(model.duplicates)")
        XCTAssertEqual(result.sets.map(\.files.count), [3, 2])
        XCTAssertEqual(result.sets.map(\.name), ["film.mov", "a.zip"])
        XCTAssertGreaterThanOrEqual(result.reclaimableBytes, 2_200_000)
        XCTAssertTrue(model.selectedFiles.isEmpty)
        XCTAssertEqual(model.notes?.leftOut, [path("Library")])

        model.selectCopies(keeping: .newest)
        XCTAssertEqual(
            selected(model), ["Desktop/a.zip", "Documents/film.mov", "Downloads/film.mov"])
        model.selectCopies(keeping: .oldest)
        XCTAssertEqual(
            selected(model), ["Documents/a.zip", "Downloads/film.mov", "Movies/film.mov"])
        model.selectCopies(keeping: .inFolder(path: path("Desktop")))
        XCTAssertEqual(selected(model), ["Documents/a.zip"], "films are not in there")
        model.selectNothing()
        XCTAssertTrue(model.selectedFiles.isEmpty)
    }

    func testOneCopyOfEachSetCannotBeSelected() async throws {
        let model = try await searched(.duplicates)
        let films = try XCTUnwrap(model.shownSets.first)
        for file in films.files { model.select(file.file, true, in: films) }
        XCTAssertEqual(model.selectedFiles.count, 2)
        let last = try XCTUnwrap(films.files.first { !model.isSelected($0.file) })
        XCTAssertFalse(model.canSelect(last.file, in: films))
        model.select(films.files[0].file, false, in: films)
        XCTAssertTrue(model.canSelect(last.file, in: films))

        // Nor does the engine rely on the app for that.
        let folder = home.path(percentEncoded: false)
        let list = try FileSearch(home: folder, folders: [folder], minBytes: 100_000).duplicates()
        for paths in [films.files.map(\.file.path), [path("Library/Mail/film.mov")], []] {
            XCTAssertThrowsError(try list.plan(paths: paths)) { error in
                guard case PickedFilesError.Refused = error else { return XCTFail("\(error)") }
            }
        }
    }

    func testAMoveNeedsAConfirmationAndCanBeUndone() async throws {
        let model = try await searched(.duplicates)
        model.selectCopies(keeping: .newest)
        await model.askToMove()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "no request")
        XCTAssertEqual(request.files.count, 3)
        XCTAssertTrue(request.files.allSatisfy { $0.stayingCopy != nil })
        XCTAssertTrue(request.synced.isEmpty)
        XCTAssertTrue(exists("Documents/film.mov"), "nothing moves before the user agrees")

        await model.move(request)
        XCTAssertEqual(model.outcome?.isGood, true, model.outcome?.message ?? "")
        XCTAssertTrue(model.outcome?.message.contains("Trash is emptied") ?? false)
        XCTAssertFalse(exists("Documents/film.mov") || exists("Desktop/a.zip"))
        XCTAssertTrue(exists("Movies/film.mov") && exists("Documents/a.zip"))
        XCTAssertTrue(model.shownSets.isEmpty && model.selectedFiles.isEmpty)

        let history = HistoryModel(home: home)
        await history.refresh()
        guard case .loaded(let overview) = history.state else {
            return XCTFail("unexpected state: \(history.state)")
        }
        XCTAssertEqual(overview.sessions.map(\.title), ["Duplicates"])

        // The permission is used up.
        await model.move(request)
        XCTAssertEqual(model.outcome?.isGood, false)
        XCTAssertTrue(exists("Movies/film.mov"))
        let session = try XCTUnwrap(overview.sessions.first)
        XCTAssertTrue(
            try restoreSession(home: home.path(percentEncoded: false), id: session.id)
                .allSatisfy(\.isBack))
        XCTAssertTrue(exists("Documents/film.mov") && exists("Desktop/a.zip"))
    }

    func testLargeFilesAreMovedAndPutBack() async throws {
        let model = try await searched(.large)
        let files = model.shownFiles
        XCTAssertEqual(files.count, 4, "\(model.large)")
        XCTAssertEqual(files.last?.file.path, path("Desktop/other.zip"))
        XCTAssertFalse(files.contains { $0.usage.isEmpty })
        model.select(try XCTUnwrap(files.last).file, true)
        await model.askToMove()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "no request")
        XCTAssertNil(request.files.first?.stayingCopy)
        await model.move(request)
        XCTAssertFalse(exists("Desktop/other.zip"), model.outcome?.message ?? "")
        XCTAssertEqual(model.shownFiles.count, 3)
        await model.undo()
        XCTAssertTrue(exists("Desktop/other.zip"), model.outcome?.message ?? "")
        XCTAssertEqual(model.shownFiles.count, 4)
    }

    func testAFileThatChangedStays() async throws {
        let model = try await searched(.large)
        model.select(try XCTUnwrap(model.shownFiles.last).file, true)
        await model.askToMove()
        let request = try XCTUnwrap(model.request, model.outcome?.message ?? "no request")
        try Data(repeating: 9, count: 500_000).write(to: home.appending(path: "Desktop/other.zip"))
        await model.move(request)
        XCTAssertTrue(exists("Desktop/other.zip"))
        XCTAssertTrue(try XCTUnwrap(model.outcome?.stayed.first).reason.contains("changed"))
        XCTAssertEqual(model.shownFiles.count, 4)
    }

    func testAPrivateFolderIsRefusedAndASearchCanBeCancelled() async throws {
        let model = UserFilesModel(home: home)
        model.choose([home.appending(path: "Library")])
        await model.start()?.value
        guard case .failed(let message) = model.duplicates else {
            return XCTFail("unexpected state: \(model.duplicates)")
        }
        XCTAssertTrue(message.contains("protected"), message)

        model.choose([home])
        let task = model.start()
        XCTAssertTrue(model.isSearching)
        XCTAssertNil(model.start(), "one at a time")
        model.cancel()
        await task?.value
        XCTAssertFalse(model.isSearching)
    }

    func testSymbolsExist() {
        for kind in UserFilesModel.Kind.allCases {
            XCTAssertNotNil(
                NSImage(systemSymbolName: kind.symbol, accessibilityDescription: nil), kind.symbol)
        }
    }
}
