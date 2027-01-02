# Sweep.app

SwiftUI, macOS 14 or later. Pre-alpha: Smart Scan, Space Lens, Developer, AI Models, Duplicates & Large Files and Uninstaller move what you choose to the Trash after a confirmation, and History & Undo restores it. Developer and AI Models can also let other tools delete, which nothing can undo. Memory can end processes and restart apps, which nothing can undo either. The malware scan in Security Audit moves what you tick to the Trash, too, and Privacy can move single traces such as a shell history. Everything else there, Updates and Menu Bar are read-only.

```sh
brew install xcodegen
scripts/build-ffi.sh        # from the repository root
cd app && xcodegen && open Sweep.xcodeproj
```

**Why XcodeGen and not a Swift package?** Sweep needs a real app bundle: an `Info.plist`, entitlements, code signing, and later a privileged helper with its launchd plist inside `Contents/Library/LaunchDaemons` for `SMAppService`. A Swift package cannot produce that. XcodeGen keeps the project as one readable `project.yml`, so there are no `.pbxproj` merge conflicts.

**Full Disk Access.** The app explains it on the first start and works without it in partial mode. macOS ties the permission to the signature, and local builds have none that lasts, so after a new build you may have to remove Sweep from the list in System Settings and add it again. To see the onboarding again: `defaults delete io.github.shivankk26.sweep accessOnboardingDone`.

**Permission to ask apps.** Free Up Memory asks a growing app whether its documents are saved. macOS wants the user to allow that once per app, and shows the `NSAppleEventsUsageDescription` from `project.yml`. Without it, the app is left alone. To be asked again: `tccutil reset AppleEvents io.github.shivankk26.sweep`.

**Going online, and browser profiles.** Both are off until the user allows them, on the Updates and Privacy screens. To reset them: `defaults delete io.github.shivankk26.sweep looksForUpdatesOnline` and `defaults delete io.github.shivankk26.sweep mayReadBrowserProfiles`. No test goes online.

**How the engine gets in.** `scripts/build-ffi.sh` compiles `core/undust-ffi` to a static library, generates its Swift code with UniFFI, and puts both in `app/Generated` (not committed). The `SweepEngine` target wraps them. Engine calls block, so call them off the main thread as `ScanModel` does.
