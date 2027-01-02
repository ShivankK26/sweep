rule undust_changes_browser_settings
{
    meta:
        description = "It changes the search engine, the start page or the extensions of a browser behind the user's back. Adware does this, and so do some companies on their own Macs."
        score = 45
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1176/"
    strings:
        /* The words can be apart in a settings file. */
        $write = /defaults.{1,40}write.{1,60}(com\.google\.Chrome|com\.microsoft\.Edge|com\.brave\.Browser|com\.apple\.Safari|org\.mozilla\.firefox)/s
        $search = "DefaultSearchProviderSearchURL"
        $home = /(HomepageLocation|RestoreOnStartupURLs|NewTabPageLocation|SearchProviderIdentifier|HomePage)/
        $force = "ExtensionInstallForcelist"
    condition:
        (is_script or is_launch_item) and $write and any of ($search, $home, $force)
}

rule undust_extension_takes_over_search
{
    meta:
        description = "This browser extension changes the search engine and can read every page. Some well-known extensions do that on purpose. Adware does it too."
        score = 30
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1176/"
    strings:
        $settings = "\"chrome_settings_overrides\""
        $search = "\"search_provider\""
        $default = /"is_default"\s{0,8}:\s{0,8}true/
        $everywhere = /("<all_urls>"|"\*:\/\/\*\/\*")/
        $requests = /"(webRequest|declarativeNetRequest|scripting|tabs)"/
    condition:
        is_extension_manifest and $settings and $search and $default and $everywhere and $requests
}

rule undust_extension_runs_downloaded_code
{
    meta:
        description = "This browser extension loads code from the internet and runs it, which browser stores forbid. What it does can change at any time."
        score = 45
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1176/"
    strings:
        $extension = /chrome\.(runtime|tabs|scripting)\./
        $run = /fetch\([^;]{1,200}\.text\(\)[^;]{0,120}(eval|new Function)\(/
    condition:
        filesize < 5MB and not is_macho and all of them
}
