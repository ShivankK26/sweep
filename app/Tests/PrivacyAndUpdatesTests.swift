import AppKit
import SweepEngine
import XCTest

/// A home folder and settings that go away after the test.
@MainActor
private final class Place {
    let url: URL
    let defaults: UserDefaults
    private let suite = "sweep-tests-\(UUID().uuidString)"

    init() throws {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The engine answers without links in paths, and /var is one.
        let real = try XCTUnwrap(realpath(folder.path(percentEncoded: false), nil))
        defer { free(real) }
        url = URL(filePath: String(cString: real), directoryHint: .isDirectory)
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    }

    func add(_ file: String, _ text: String) throws {
        let url = url.appending(path: file)
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: url)
    }

    func exists(_ file: String) -> Bool {
        FileManager.default.fileExists(atPath: url.appending(path: file).path(percentEncoded: false))
    }

    func remove() throws {
        defaults.removePersistentDomain(forName: suite)
        try FileManager.default.removeItem(at: url)
    }
}

/// No test goes online: the check is a recorded answer.
@MainActor
final class UpdatesModelTests: XCTestCase {
    private var place: Place!

    override func setUp() async throws {
        place = try Place()
    }

    override func tearDown() async throws {
        try place.remove()
    }

    nonisolated private static func list(checked: Bool) -> AppVersionList {
        let newest = NewestVersion(
            version: "2", source: "Homebrew", page: "https://example.com/", storeUrl: nil,
            command: "brew upgrade --cask example")
        let states: [UpdateState] =
            checked
            ? [.upToDate(newest: newest), .available(newest: newest), .unknown(reason: "x")]
            : [.notChecked, .notChecked, .madeByApple]
        return AppVersionList(
            checkedAtUnixMs: checked ? 1_700_000_000_000 : nil,
            apps: states.enumerated().map { index, state in
                AppVersion(path: "/A\(index).app", name: "A\(index)", version: "1", state: state)
            },
            problems: [])
    }

    func testNothingGoesOnlineBeforeTheUserTurnsItOn() async {
        let model = UpdatesModel(
            home: place.url, defaults: place.defaults, look: { _ in Self.list(checked: false) },
            checkOnline: { _ in Self.list(checked: true) })
        XCTAssertFalse(model.mayGoOnline)
        await model.refresh()
        await model.check()
        XCTAssertNil(model.list?.checkedAtUnixMs)
        XCTAssertEqual(model.list?.groups.map(\.kind), [.notChecked, .madeByApple])

        model.mayGoOnline = true
        XCTAssertNil(model.list?.checkedAtUnixMs, "the switch alone does nothing")
        await model.check()
        XCTAssertEqual(model.list?.groups.map(\.kind), [.available, .unknown, .upToDate])
        XCTAssertEqual(model.list?.apps.compactMap(\.newest).count, 1)
        XCTAssertTrue(UpdatesModel(home: place.url, defaults: place.defaults).mayGoOnline)
    }

    func testAFailedCheckKeepsTheOldList() async {
        struct Offline: Error {}
        let model = UpdatesModel(
            home: place.url, defaults: place.defaults, look: { _ in Self.list(checked: false) },
            checkOnline: { _ in throw Offline() })
        model.mayGoOnline = true
        await model.refresh()
        await model.check()
        XCTAssertNotNil(model.list)
        XCTAssertNotNil(model.problem)
        XCTAssertFalse(model.isChecking)
    }

    /// Goes through UniFFI into the real engine.
    func testTheEngineListsInstalledApps() async throws {
        try place.add(
            "Applications/SweepNotes.app/Contents/Info.plist",
            """
            <plist version="1.0"><dict><key>CFBundleIdentifier</key>\
            <string>com.example.sweep-notes</string><key>CFBundleShortVersionString</key>\
            <string>1.5</string></dict></plist>
            """)
        let model = UpdatesModel(home: place.url, defaults: place.defaults)
        await model.refresh()
        let app = try XCTUnwrap(model.list?.apps.first { $0.name == "SweepNotes" })
        XCTAssertEqual(app.version, "1.5")
        XCTAssertEqual(app.state, .notChecked)
        XCTAssertNil(model.list?.checkedAtUnixMs)
        XCTAssertFalse(place.exists("Library"))
    }
}

/// Goes through UniFFI into the real engine, and uses the real Trash.
@MainActor
final class PrivacyModelTests: XCTestCase {
    private var place: Place!

    override func setUp() async throws {
        place = try Place()
        try place.add(".local/share/fish/fish_history", "- cmd: ls\n")
        let id = String(repeating: "a", count: 32)
        try place.add(
            "Library/Application Support/Google/Chrome/Default/Preferences",
            """
            {"extensions": {"settings": {"\(id)": {"location": 7, "manifest":
            {"name": "Shop Helper", "version": "4", "permissions": ["<all_urls>"]}}}}}
            """)
        try place.add("Library/Application Support/Google/Chrome/Default/History", "x")
    }

    override func tearDown() async throws {
        try place.remove()
    }

    private func model() -> PrivacyModel {
        PrivacyModel(home: place.url, defaults: place.defaults)
    }

    func testProfilesAreReadOnlyWithTheConsentAndItCanBeTakenBack() async throws {
        let model = model()
        XCTAssertFalse(model.mayReadProfiles)
        await model.refreshExtensions()
        XCTAssertEqual(model.extensions.value?.checked, false)
        await model.refreshTraces()
        XCTAssertEqual(model.traces.value?.browsersChecked, false)

        await model.letReadProfiles(true)
        let chrome = try XCTUnwrap(
            model.extensions.value?.profiles.first { $0.browser == "Chrome" })
        XCTAssertEqual(chrome.title, "Chrome, Default")
        let helper = try XCTUnwrap(chrome.extensions.first)
        XCTAssertEqual(helper.name, "Shop Helper")
        XCTAssertTrue(helper.managed && helper.needsALook)
        XCTAssertTrue(BrowserConsent.isGiven(place.defaults))
        let history = try XCTUnwrap(
            model.traces.value?.traces.first { $0.kind == .browserHistory && $0.name.hasPrefix("Chrome") })
        XCTAssertFalse(history.canBeRemoved)

        let audit = AuditModel(defaults: place.defaults)
        await audit.start(home: place.url)?.value
        guard case .finished(let summary) = audit.state else { return XCTFail("\(audit.state)") }
        let found = summary.items.first { $0.kind == .browserExtension && $0.name.contains("Shop") }
        XCTAssertEqual(found?.severity, .review)

        await model.letReadProfiles(false)
        XCTAssertEqual(model.extensions.value?.profiles.isEmpty, true)
        XCTAssertFalse(BrowserConsent.isGiven(place.defaults))
    }

    func testOneTraceMovesToTheTrashAfterAQuestionAndComesBack() async throws {
        let model = model()
        await model.refreshTraces()
        let trace = try XCTUnwrap(model.traces.value?.traces.first { $0.kind == .shellHistory })
        XCTAssertEqual(trace.name, "fish")
        await model.askToRemove(trace)
        let request = try XCTUnwrap(model.request, "\(String(describing: model.outcome))")
        XCTAssertTrue(place.exists(".local/share/fish/fish_history"), "asking changes nothing")

        await model.remove(request)
        XCTAssertTrue(try XCTUnwrap(model.outcome).isGood, "\(String(describing: model.outcome))")
        XCTAssertFalse(place.exists(".local/share/fish/fish_history"))
        XCTAssertNil(model.traces.value?.traces.first { $0.kind == .shellHistory })
        await model.undo()
        XCTAssertTrue(place.exists(".local/share/fish/fish_history"))
    }

    func testPermissionsSayWhenTheyAreUnknown() async throws {
        let list = PermissionList(
            permissions: [
                AppPermission(name: "Camera", meaning: "", settingsUrl: "x:", clients: [])
            ],
            gaps: [AuditGap(what: "a", problem: "b")])
        XCTAssertTrue(list.isUnknown)

        let model = model()
        await model.refreshPermissions()
        let real = try XCTUnwrap(model.permissions.value)
        XCTAssertEqual(real.permissions.count, 6)
        for permission in real.permissions {
            XCTAssertNotNil(URL(string: permission.settingsUrl))
        }
    }

    func testEveryTraceHasARealSymbol() {
        let kinds: [PrivacyTraceKind] = [
            .downloads, .shellHistory, .thumbnails, .browserHistory, .browserCookies,
        ]
        let updates = UpdateGroup.Kind.allCases.map(\.symbol)
        for symbol in kinds.map(\.symbol) + updates {
            XCTAssertNotNil(
                NSImage(systemSymbolName: symbol, accessibilityDescription: nil), symbol)
        }
    }
}
