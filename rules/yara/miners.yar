rule undust_mines_cryptocurrency
{
    meta:
        description = "It mines cryptocurrency, which keeps the processor busy. That is fine only if you installed it yourself."
        score = 50
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1496/"
    strings:
        $pool = /stratum\+(tcp|ssl|tls):\/\//
        $xmrig = "xmrig" nocase
        $randomx = "randomx" nocase
        $donate = "donate-level"
        $algorithm = "cryptonight" nocase
    condition:
        (is_macho or is_script or is_launch_item) and $pool and 2 of ($xmrig, $randomx, $donate, $algorithm)
}
