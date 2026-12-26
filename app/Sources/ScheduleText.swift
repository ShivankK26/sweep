import Foundation
import SweepEngine

/// Dates and choices of the schedule, in the user's language.
enum ScheduleText {
    /// 0 is Monday, as in the engine.
    static func weekday(_ index: UInt8, calendar: Calendar = .current) -> String {
        // These begin with Sunday, whatever the first day of the week is.
        calendar.standaloneWeekdaySymbols[(Int(index) + 1) % 7]
    }

    /// Today at this time, for a `DatePicker`.
    static func date(hour: UInt8, minute: UInt8, calendar: Calendar = .current) -> Date {
        let time = calendar.date(
            bySettingHour: Int(hour), minute: Int(minute), second: 0, of: .now)
        return time ?? .now
    }

    static func date(_ date: Date) -> String {
        date.formatted(.dateTime.weekday(.wide).day().month(.wide).hour().minute())
    }

    /// The command line can set any limit, so the list has to have it.
    static func limits(including current: UInt64) -> [UInt64] {
        let usual = [5, 10, 20, 50, 100, 200].map { UInt64($0) * 1_000_000_000 }
        return Set(usual + [current]).sorted()
    }
}

extension ScheduleFrequency {
    static let all: [ScheduleFrequency] = [.off, .daily, .weekly, .monthly]

    var title: String {
        switch self {
        case .off: localized("Off")
        case .daily: localized("Every Day")
        case .weekly: localized("Every Week")
        case .monthly: localized("Every Month")
        }
    }
}

/// One result of a check.
struct CheckLine: Identifiable, Equatable {
    let title: String
    let detail: String
    let symbol: String
    var needsAttention = false

    var id: String { title + detail }
}

extension CheckSummary {
    /// What was found, in words.
    var lines: [CheckLine] {
        var lines: [CheckLine] = []
        if let space = smartScan {
            let partial =
                space.partial ? " " + localized("Places that need Full Disk Access are missing.") : ""
            lines.append(
                CheckLine(
                    title: localized("Smart Scan"),
                    detail: space.items == 0
                        ? localized("Nothing to clean.") + partial
                        : localized(
                            "Up to \(fileSize(space.reclaimableBytes)) could be cleaned. Nothing was.")
                            + partial,
                    symbol: Screen.smartScan.symbol))
        }
        if let malware {
            lines.append(malware.line)
        }
        if let memory = memoryPressure {
            lines.append(
                CheckLine(
                    title: localized("Memory pressure"),
                    detail: memory.pressure?.title ?? localized("Unknown"),
                    symbol: Screen.memory.symbol, needsAttention: memory.pressure == .critical))
        }
        if let disk = diskSpace {
            lines.append(
                CheckLine(
                    title: localized("Disk space"),
                    detail: disk.isLow
                        ? localized("Almost full: \(fileSize(disk.freeBytes)) free")
                        : localized("\(fileSize(disk.freeBytes)) free"),
                    symbol: "internaldrive", needsAttention: disk.isLow))
        }
        for problem in problems {
            lines.append(
                CheckLine(
                    title: localized("A check did not work"), detail: problem,
                    symbol: "exclamationmark.circle", needsAttention: true))
        }
        return lines
    }
}

extension MalwareFound {
    /// Never says that the Mac is clean.
    fileprivate var line: CheckLine {
        let found = Int(knownThreats + suspicious)
        var parts: [String] = []
        if found > 0 {
            parts.append(
                localized("\(counted(found, .item)) to look at: \(names.formatted()). See Security Audit."))
        } else {
            parts.append(localized("Nothing suspicious found."))
        }
        if gaps > 0 { parts.append(localized("\(counted(Int(gaps), .place)) could not be read completely.")) }
        return CheckLine(
            title: localized("Malware and adware"), detail: parts.joined(separator: " "),
            symbol: "ladybug", needsAttention: found > 0)
    }
}
