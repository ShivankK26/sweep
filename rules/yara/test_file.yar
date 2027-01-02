rule undust_eicar_test_file
{
    meta:
        description = "This is the EICAR test file. It is harmless and exists only to try out scanners."
        score = 100
        known_bad = true
        date = "2026-12-26"
        reference = "https://www.eicar.org/download-anti-malware-testfile/"
    strings:
        /* Not the whole text, so that this file is not a test file itself. */
        $name = "$EICAR-STANDARD-ANTIVIRUS-TEST-FILE!$"
    condition:
        filesize < 1KB and uint32be(0) == 0x58354f21 and $name in (0..64)
}
