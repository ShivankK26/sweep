# Sweep.app

SwiftUI, macOS 14 or later. Pre-alpha: Smart Scan, Space Lens, Developer, AI Models and Uninstaller move what you choose to the Trash after a confirmation, and History & Undo restores it. Developer and AI Models can also let other tools delete, which nothing can undo. Memory and Security Audit are real and read-only. The other screens are placeholders.

```sh
brew install xcodegen
scripts/build-ffi.sh        # from the repository root
cd app && xcodegen && open Sweep.xcodeproj
```

**Why XcodeGen and not a Swift package?** Sweep needs a real app bundle: an `Info.plist`, entitlements, code signing, and later a privileged helper with its launchd plist inside `Contents/Library/LaunchDaemons` for `SMAppService`. A Swift package cannot produce that. XcodeGen keeps the project as one readable `project.yml`, so there are no `.pbxproj` merge conflicts.

**Full Disk Access.** The app explains it on the first start and works without it in partial mode. macOS ties the permission to the signature, and local builds have none that lasts, so after a new build you may have to remove Sweep from the list in System Settings and add it again. To see the onboarding again: `defaults delete io.github.shivankk26.sweep accessOnboardingDone`.

**How the engine gets in.** `scripts/build-ffi.sh` compiles `core/sweep-ffi` to a static library, generates its Swift code with UniFFI, and puts both in `app/Generated` (not committed). The `SweepEngine` target wraps them. Engine calls block, so call them off the main thread as `ScanModel` does.
