rule undust_launch_item_runs_a_download
{
    meta:
        description = "It starts by itself, loads something from the internet and runs it right away. What runs can change at any time."
        score = 60
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1543/001/"
    strings:
        $pipe = /(curl|wget)[^\x00\n]{0,400}(\||&#124;)\s{0,4}(sudo\s{1,4})?(\/usr)?(\/bin\/)?(env\s{1,4})?(ba|z|da|k)?sh\b/
        $substitution = /(sh|eval|bash|zsh)[^\x00\n]{0,20}\$\((\/usr\/bin\/)?(curl|wget)\s/
        $python = /python[0-9.]{0,5}[^\x00]{0,200}(urlopen|requests\.get)[^\x00\n]{0,200}exec\(/
        $python_exec = /exec\([^\x00\n]{0,120}(urlopen|requests\.get)\(/
    condition:
        is_launch_item and any of them
}

rule undust_launch_item_hides_its_command
{
    meta:
        description = "It starts by itself, and what it runs is encoded so that nobody can read it."
        score = 65
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1027/"
    strings:
        $base64 = /base64\s{1,4}(-d|-D|--decode|-di)\b[^\x00\n]{0,200}(\||&#124;)\s{0,4}(\/bin\/)?(ba|z)?sh\b/
        $openssl = /openssl\s{1,4}(enc\s{1,4})?-?(base64|aes[-a-z0-9]{0,20})\s[^\x00\n]{0,200}(\||&#124;)\s{0,4}(\/bin\/)?(ba|z)?sh\b/
        $python = /exec\([^\x00\n]{0,80}(b64decode|decodebytes|fromhex)/
        $hex = /xxd\s{1,4}-r[^\x00\n]{0,80}(\||&#124;)\s{0,4}(\/bin\/)?(ba|z)?sh\b/
    condition:
        is_launch_item and any of them
}

rule undust_launch_item_in_a_hidden_folder
{
    meta:
        description = "It starts by itself, and uses something in a hidden folder where honest software has none."
        score = 45
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1564/001/"
    strings:
        $shared = /\/Users\/Shared\/\.[A-Za-z0-9_-]{1,80}/
        $library = /\/Library\/(Application Support|Caches|Preferences|LaunchAgents)\/\.[A-Za-z0-9_-]{1,80}/
    condition:
        is_launch_item and any of them
}

rule undust_launch_item_of_known_adware
{
    meta:
        description = "Its name is one that adware such as Genieo, VSearch or Conduit used."
        score = 80
        date = "2026-12-26"
        reference = "https://attack.mitre.org/software/"
    strings:
        $name = /com\.(genieo|genieoinnovation|vsearch|conduit\.loader|installmac)\.[A-Za-z0-9._-]{1,60}/ nocase
    condition:
        is_launch_item and $name
}
