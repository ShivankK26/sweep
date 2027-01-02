/*
 * What kind of file it is. Private rules never show up as findings.
 * Sorted first, because YARA wants a rule before its use.
 *
 * Undust defines two variables: undust_is_script, if it knows that something runs the
 * file as a script, and undust_file_size, because of a large file YARA sees only the
 * beginning.
 */

private rule is_macho
{
    condition:
        uint32be(0) == 0xfeedface or uint32be(0) == 0xcefaedfe or
        uint32be(0) == 0xfeedfacf or uint32be(0) == 0xcffaedfe or
        uint32be(0) == 0xcafebabe or uint32be(0) == 0xcafebabf
}

private rule is_property_list
{
    strings:
        $xml = "<plist"
    condition:
        filesize < 1MB and (uint32be(0) == 0x62706c69 or $xml in (0..1024))
}

/* Settings that make something start by itself, see launchd.plist(5). */
private rule is_launch_item
{
    strings:
        $label = "Label"
        $program = "Program"
        $run = "RunAtLoad"
        $interval = "StartInterval"
        $keep = "KeepAlive"
        $watch = "WatchPaths"
        $calendar = "StartCalendarInterval"
        $events = "LaunchEvents"
        $queue = "QueueDirectories"
        $mount = "StartOnMount"
        $sockets = "Sockets"
        $services = "MachServices"
    condition:
        is_property_list and $label and $program and
        any of ($run, $interval, $keep, $watch, $calendar, $events, $queue, $mount, $sockets, $services)
}

/* Is known to run as a script, starts with "#!", or is AppleScript source. */
private rule is_script
{
    strings:
        $applescript = /(tell application|do shell script|osascript|set [A-Za-z]{1,40} to )/
    condition:
        filesize < 5MB and not is_macho and not is_property_list and
        (undust_is_script or uint16be(0) == 0x2321 or $applescript in (0..4096))
}

private rule is_extension_manifest
{
    strings:
        $version = /"manifest_version"\s{0,8}:\s{0,8}[23]/
    condition:
        filesize < 1MB and $version
}
