import Foundation

// TODO(phase 1): start an NSXPCListener that only accepts Sweep.app, signed by
// our Team ID. Until then the helper does nothing.
FileHandle.standardError.write(Data("SweepHelper is a placeholder and does nothing yet.\n".utf8))
exit(EXIT_FAILURE)
