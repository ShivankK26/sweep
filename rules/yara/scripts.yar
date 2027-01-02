rule undust_script_turns_protection_off
{
    meta:
        description = "It is a script that turns off Gatekeeper, which checks downloaded software."
        score = 50
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1553/001/"
    strings:
        $gatekeeper = /spctl\s{1,4}--(master|global)-disable/
        $assessments = /defaults\s{1,4}write\s{1,4}\/Library\/Preferences\/com\.apple\.security\s{1,4}GKAutoRearm\s{1,4}-bool\s{1,4}(no|false)/ nocase
    condition:
        is_script and any of them
}

rule undust_script_unpacks_and_runs_hidden_code
{
    meta:
        description = "It is a script that decodes or decrypts a hidden program into a temporary folder and starts it. Fake installers do this."
        score = 65
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1140/"
    strings:
        $decrypt = /openssl\s{1,4}enc\s[^\n]{0,200}\s-(k|pass|K)\s/
        $decode = /base64\s{1,4}(-d|-D|--decode)\b/
        $cut = /tail\s{1,4}-(c|n)\s{0,4}\+?[0-9]{2,8}\s[^\n]{0,20}(\$0|\$\{?BASH_SOURCE)/
        $temporary = /(mktemp|\/tmp\/|\$\{?TMPDIR)/
        $allow = /chmod\s{1,4}(-R\s{1,4})?(\+x|[ua]\+x|7[0-7][0-7])\s/
        $start = /(nohup|open\s{1,4}-[a-z]|&>?\s?\/dev\/null\s{0,4}&|>\s?\/dev\/null\s{1,4}2>&1\s{0,4}&)/
    condition:
        is_script and
        ($decrypt or ($decode and $cut)) and $temporary and $allow and $start
}

rule undust_reverse_shell
{
    meta:
        description = "It gives someone on another computer control of a command line on this Mac."
        score = 75
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1059/004/"
    strings:
        $bash = /(ba|z)?sh\s{1,4}-i\s[^\n\x00]{0,20}(>|&gt;)(&|&amp;)\s?\/dev\/tcp\/[^\s\/]{1,255}\/[0-9$]/
        $python = /s\.connect\(\([^\n\x00]{1,120}os\.dup2\([^\n\x00]{1,200}(\/bin\/(ba|z)?sh|pty\.spawn)/
        $fifo = /mkfifo\s[^\n\x00]{1,120}(\||&#124;)\s{0,4}(\/bin\/)?(ba|z)?sh\s{1,4}-i[^\n\x00]{0,60}(\||&#124;)\s{0,4}(nc|ncat|telnet)\s/
    condition:
        (is_script or is_launch_item) and any of them
}
