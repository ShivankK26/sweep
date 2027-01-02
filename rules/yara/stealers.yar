rule undust_fake_password_prompt
{
    meta:
        description = "It asks for the password of this Mac in a window of its own and then checks or uses it. macOS never asks like that."
        score = 75
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1056/002/"
    strings:
        $dialog = "display dialog"
        $hidden = "hidden answer"
        $check = /dscl\s{1,4}(\.|\/Local\/Default)\s{1,4}-?authonly/
        $sudo = /sudo\s{1,4}-S\b/
        $unlock = /security\s{1,4}unlock-keychain\s{1,4}-p\b/
    condition:
        (is_script or is_macho) and undust_file_size < 50MB and $dialog and $hidden and
        any of ($check, $sudo, $unlock)
}

rule undust_collects_passwords_and_wallets
{
    meta:
        description = "It names the places where browsers, wallets and macOS keep passwords, and packs up or sends files. Programs that steal passwords do this."
        score = 75
        date = "2026-12-26"
        reference = "https://attack.mitre.org/techniques/T1555/"
    strings:
        $keychain = "login.keychain-db"
        $chrome = "Login Data"
        $firefox = "logins.json"
        $cookies = "Cookies.binarycookies"
        $notes = "NoteStore.sqlite"
        $metamask = "nkbihfbeogaeaoehlefnkodbefgpgknn"
        $exodus = "Exodus/exodus.wallet"
        $electrum = ".electrum/wallets"
        $telegram = "Telegram Desktop/tdata"
        $pack = /ditto\s{1,4}-c\s{1,4}-k/
        $send = /curl\s[^\n\x00]{0,200}(-F\s|--data-binary|-X\s{0,4}POST)/
    condition:
        (is_script or is_macho) and undust_file_size < 50MB and
        4 of ($keychain, $chrome, $firefox, $cookies, $notes, $metamask, $exodus, $electrum, $telegram) and
        any of ($pack, $send)
}
