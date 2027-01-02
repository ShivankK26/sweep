#!/usr/bin/env python3
"""Benchmark: Undust next to Mole and the CleanMyMac CLI, on the same Mac.

    scripts/benchmark.py                      # read-only: dry runs of every installed tool
    scripts/benchmark.py --fixture            # a fake home with known sizes, Undust alone (CI, Linux)
    scripts/benchmark.py --clean undust        # DELETES: only on a throwaway test user, see --help

For each tool that is installed it measures what the tool's own preview says it would
free, how long that preview takes, and how many items it lists. It writes results.json
and results.md into --out. Nothing in those two files names a path, a user or a host,
so they can be pasted into docs/BENCHMARKS.md. The raw/ folder next to them holds the
tools' own output, which does name your files: never commit it.

Tools only run as binaries. Mole's output is read from what 'mo' prints; this script
contains no Mole code. The CleanMyMac CLI scans only in an interactive screen, so its
numbers come from --cleanmymac-found-gb and --cleanmymac-seconds.

The binary of Undust is a variable (--undust-bin, or $UNDUST_BIN), so a renamed build
works the same way. Only the Python standard library is needed.
"""

import argparse
import datetime
import getpass
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

GB = 1e9
REPO = Path(__file__).resolve().parent.parent
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07")
UNITS = {"B": 1, "KB": 1e3, "MB": 1e6, "GB": 1e9, "TB": 1e12}


def gb(value):
    return None if value is None else round(value / GB, 3)


def run(command, timeout, env=None, stdin=subprocess.DEVNULL):
    """Runs one command and returns (seconds, exit code, stdout, stderr)."""
    start = time.monotonic()
    try:
        done = subprocess.run(command, stdin=stdin, capture_output=True, text=True,
                              errors="replace", timeout=timeout, env=env)
        return time.monotonic() - start, done.returncode, done.stdout, done.stderr
    except subprocess.TimeoutExpired as error:
        out = error.stdout.decode(errors="replace") if isinstance(error.stdout, bytes) else (error.stdout or "")
        return time.monotonic() - start, None, out, "timed out after %ss" % timeout


def first_line(command, timeout=30):
    _, code, out, err = run(command, timeout)
    text = ANSI.sub("", out or err).strip()
    return text.splitlines()[0].strip() if text else None


def find_binary(name):
    return shutil.which(name) if name else None


# ---------------------------------------------------------------- the machine


def machine_facts(home):
    facts = {"os": platform.system(), "arch": platform.machine(), "python": platform.python_version()}
    if sys.platform == "darwin":
        facts["macos"] = first_line(["sw_vers", "-productVersion"])
        facts["macos_build"] = first_line(["sw_vers", "-buildVersion"])
        facts["model"] = first_line(["sysctl", "-n", "hw.model"])
        facts["cpu"] = first_line(["sysctl", "-n", "machdep.cpu.brand_string"])
        mem = first_line(["sysctl", "-n", "hw.memsize"])
        facts["memory_gb"] = gb(int(mem)) if mem and mem.isdigit() else None
    else:
        facts["kernel"] = platform.release()
    disk = shutil.disk_usage(home)
    facts["disk_total_gb"] = gb(disk.total)
    facts["disk_free_gb_at_start"] = gb(disk.free)
    return facts


def free_bytes(home):
    return shutil.disk_usage(home).free


def folder_bytes(path):
    """Space that the files below path take on disk, hard links once. Never follows links."""
    total, seen = 0, set()
    for root, dirs, files in os.walk(path, onerror=lambda e: None):
        for name in files + dirs:
            try:
                st = os.lstat(os.path.join(root, name))
            except OSError:
                continue
            if (st.st_dev, st.st_ino) in seen:
                continue
            seen.add((st.st_dev, st.st_ino))
            total += getattr(st, "st_blocks", 0) * 512 or st.st_size
    return total


def trash_folder(home):
    return Path(home) / (".Trash" if sys.platform == "darwin" else ".local/share/Trash")


# ---------------------------------------------------------------- Undust


def undust_scan(binary, timeout, root=None, rules=None, env=None):
    command = [binary, "scan", "--json"]
    if root:
        command += ["--root", str(root)]
    if rules:
        command += ["--rules", str(rules)]
    seconds, code, out, err = run(command, timeout, env=env)
    result = {"seconds": round(seconds, 2), "exit": code, "raw": out + err}
    if code != 0:
        result["error"] = "exit %s: %s" % (code, err.strip()[-300:])
        return result, None
    report = json.loads(out)
    tiers = {t["tier"]: t for t in report["tiers"]}
    cleanable = [f for f in report["findings"] if f["tier"] in (1, 2)]
    result.update({
        "all_tiers_bytes": sum(t["reclaimable_bytes"] for t in tiers.values()),
        "all_tiers_items": sum(t["items"] for t in tiers.values()),
        "cleanable_bytes": tiers[1]["reclaimable_bytes"] + tiers[2]["reclaimable_bytes"],
        "cleanable_items": tiers[1]["items"] + tiers[2]["items"],
        "shown_only_bytes": tiers[3]["reclaimable_bytes"] + tiers[4]["reclaimable_bytes"],
        "by_tier": {str(n): {"items": t["items"], "reclaimable_bytes": t["reclaimable_bytes"]}
                    for n, t in sorted(tiers.items())},
        "undoable_bytes_declared": sum(f["reclaimable_bytes"] for f in cleanable if f.get("undoable")),
        "full_disk_access": report.get("full_disk_access"),
        "partial_mode": bool(report.get("skipped_areas")),
        "unmeasured_places": len(report.get("unmeasured") or []),
    })
    return result, report


def undust_preview(binary, timeout):
    """What 'clean --tier 1 --tier 2 --yes' would move: in-use items and commands are left out."""
    seconds, code, out, err = run([binary, "clean", "--tier", "1", "--tier", "2", "--json"], timeout)
    result = {"seconds": round(seconds, 2), "exit": code, "raw": out + err}
    if code not in (0, 1) or not out.strip().startswith("{"):
        result["error"] = "exit %s: %s" % (code, err.strip()[-300:])
        return result
    plan = json.loads(out)
    selected = plan["preview"]["selected"]
    result["would_move_bytes"] = selected["reclaimable_bytes"]
    result["would_move_items"] = selected["items"]
    left_out = {}
    for skipped in plan.get("skipped") or []:
        entry = left_out.setdefault(skipped["reason"], {"count": 0, "bytes": 0, "unmeasured": 0})
        entry["count"] += 1
        if skipped.get("reclaimable_bytes") is None:
            entry["unmeasured"] += 1
        else:
            entry["bytes"] += skipped["reclaimable_bytes"]
    result["left_out"] = left_out
    return result


def measure_undust(binary, runs, timeout):
    version = first_line([binary, "--version"])
    scans = [undust_scan(binary, timeout)[0] for _ in range(runs)]
    last = scans[-1]
    if "error" in last:
        return {"tool": Path(binary).name, "version": version, "error": last["error"], "raw": last["raw"]}
    preview = undust_preview(binary, timeout)
    return {
        "tool": Path(binary).name,
        "version": version,
        "command": Path(binary).name + " scan --json; " + Path(binary).name + " clean --tier 1 --tier 2 --json",
        "seconds_runs": [s["seconds"] for s in scans],
        "seconds": round(statistics.median(s["seconds"] for s in scans), 2),
        "found_bytes": last["cleanable_bytes"],
        "would_free_bytes": preview.get("would_move_bytes"),
        "items": last["cleanable_items"],
        "would_free_items": preview.get("would_move_items"),
        "review_only_bytes": last["shown_only_bytes"],
        "undoable_bytes": last["undoable_bytes_declared"],
        "undo": "moves to the Trash; '%s undo last' puts items back" % Path(binary).name,
        "details": {k: v for k, v in last.items() if k != "raw"},
        "preview": {k: v for k, v in preview.items() if k != "raw"},
        "raw": last["raw"] + "\n----- clean preview -----\n" + preview["raw"],
        "note": "; ".join(filter(None, [
            "partial mode: no Full Disk Access, some places were not looked at" if last["partial_mode"] else None,
            ("its cleanup leaves out " + ", ".join(
                "%d for %s (%.2f GB)" % (v["count"], k.replace("_", " "), v["bytes"] / GB)
                for k, v in sorted(preview.get("left_out", {}).items()))) if preview.get("left_out") else None,
        ])) or None,
    }


# ---------------------------------------------------------------- Mole


def parse_size(text):
    match = re.match(r"([0-9]+(?:\.[0-9]+)?)\s*([KMGT]?B)", text.strip(), re.I)
    return int(float(match.group(1)) * UNITS[match.group(2).upper()]) if match else None


def parse_mole(output):
    """Reads the summary that 'mo clean' prints at the end. Tolerates colours and newer wording."""
    text = ANSI.sub("", output)
    parsed = {"found_bytes": None, "items": None, "categories": None}
    for label in ("Potential space", "Tracked cleanup", "Space freed", "Freed"):
        match = re.search(label + r":\s*([0-9.]+\s*[KMGT]?B)", text, re.I)
        if match:
            parsed["found_bytes"] = parse_size(match.group(1))
            break
    items = re.search(r"Items(?: cleaned)?:\s*([0-9,]+)", text) or re.search(
        r"(?:Potential space|Tracked cleanup|Space freed|Freed):[^\n]*?([0-9][0-9,]*) items", text, re.I)
    categories = re.search(r"Categories:\s*([0-9,]+)", text)
    if items:
        parsed["items"] = int(items.group(1).replace(",", ""))
    if categories:
        parsed["categories"] = int(categories.group(1).replace(",", ""))
    if parsed["found_bytes"] is None and re.search(r"already clean|No significant reclaimable", text, re.I):
        parsed.update(found_bytes=0, items=0)
    return parsed


def measure_mole(binary, runs, timeout):
    version = first_line([binary, "--version"])
    times, parsed, raw, error = [], None, "", None
    for _ in range(runs):
        seconds, code, out, err = run([binary, "clean", "--dry-run"], timeout)
        times.append(round(seconds, 2))
        raw = out + err
        parsed = parse_mole(out + "\n" + err)
        if code != 0:
            error = "exit %s" % code
    result = {
        "tool": Path(binary).name,
        "version": version,
        "command": Path(binary).name + " clean --dry-run",
        "seconds_runs": times,
        "seconds": round(statistics.median(times), 2),
        "found_bytes": parsed["found_bytes"],
        "would_free_bytes": parsed["found_bytes"],
        "items": parsed["items"],
        "categories": parsed["categories"],
        "review_only_bytes": None,
        "undoable_bytes": None,
        "undo": "not stated in a dry run; measure with --clean",
        "raw": raw,
    }
    if error:
        result["error"] = error
    if parsed["found_bytes"] is None:
        result["error"] = (error + "; " if error else "") + "could not read the summary, see raw/"
    return result


# ---------------------------------------------------------------- CleanMyMac CLI


def measure_cleanmymac(binary, found_gb, seconds):
    result = {
        "tool": "cleanmymac",
        "version": first_line([binary, "--version"]),
        "command": "cleanmymac clean (interactive, read from its screen)",
        "seconds": seconds,
        "seconds_runs": [seconds] if seconds is not None else [],
        "found_bytes": int(found_gb * GB) if found_gb is not None else None,
        "would_free_bytes": int(found_gb * GB) if found_gb is not None else None,
        "items": None,
        "review_only_bytes": None,
        "undoable_bytes": None,
        "undo": "not stated; measure with --clean",
        "manual": True,
    }
    if found_gb is None:
        result["error"] = ("scans only in an interactive screen: run 'cleanmymac clean', read "
                           "'N GB of items found', quit without cleaning, and pass "
                           "--cleanmymac-found-gb N --cleanmymac-seconds S")
    return result


# ---------------------------------------------------------------- cleaning (opt-in)


WARNING = """
 !!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!
 !!  --clean DELETES FILES.                                                     !!
 !!  It runs '{tool}' for real on the home folder of the user running this:    
 !!      {home}
 !!  Run it only on a throwaway macOS user made for this test, never on your   !!
 !!  own account. Mole and the CleanMyMac CLI can delete for good; what Undust  !!
 !!  moves goes to the Trash. This script never empties the Trash.             !!
 !!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!
"""


def confirm_clean(tool, home, assume):
    if os.geteuid() == 0:
        sys.exit("refusing --clean as root")
    print(WARNING.format(tool=tool, home=home), file=sys.stderr)
    expected = "delete as " + getpass.getuser()
    if assume == expected:
        return
    if not sys.stdin.isatty():
        sys.exit("refusing --clean without a terminal; type the confirmation yourself")
    answer = input("To go on, type '%s': " % expected)
    if answer.strip() != expected:
        sys.exit("not confirmed, nothing was cleaned")


def clean_with(tool, binaries, home, timeout):
    """Cleans with one tool and measures what changed on disk and in the Trash."""
    binary = binaries[tool]
    trash = trash_folder(home)
    free_before, trash_before = free_bytes(home), folder_bytes(trash)
    start = time.monotonic()
    reported, raw = None, ""
    if tool == "undust":
        _, code, out, err = run([binary, "clean", "--tier", "1", "--tier", "2", "--yes", "--json"], timeout)
        raw = out + err
        if out.strip().startswith("{"):
            done = json.loads(out)
            reported = {"moved_bytes": done["moved_bytes"], "moved_items": done["moved_items"]}
    else:
        # Interactive on purpose: the person sees and answers every question the tool asks.
        code = subprocess.call([binary, "clean"], timeout=timeout)
    seconds = time.monotonic() - start
    time.sleep(2)
    free_after, trash_after = free_bytes(home), folder_bytes(trash)
    result = {
        "tool": tool,
        "exit": code,
        "seconds": round(seconds, 2),
        "free_space_change_bytes": free_after - free_before,
        "trash_growth_bytes": trash_after - trash_before,
        "reported": reported,
        "note": ("free space moves only when the Trash is emptied; APFS snapshots and other "
                 "programs also change it, so small numbers are noise"),
        "raw": raw,
    }
    if tool == "undust":
        _, _, out, _ = run([binary, "undo", "--list", "--json"], timeout)
        try:
            items = json.loads(out)
            result["undoable_items"] = len(items)
        except ValueError:
            result["undoable_items"] = None
    return result


# ---------------------------------------------------------------- fixtures


def split_flow(text):
    """Splits 'a, "b, c", d' on commas outside quotes."""
    parts, current, quote = [], "", None
    for char in text:
        if quote:
            current += char
            if char == quote:
                quote = None
        elif char in "\"'":
            quote = char
            current += char
        elif char == ",":
            parts.append(current)
            current = ""
        else:
            current += char
    if current.strip():
        parts.append(current)
    return [p.strip() for p in parts]


def scalar(text):
    text = text.strip()
    if len(text) >= 2 and text[0] == text[-1] and text[0] in "\"'":
        return text[1:-1]
    return int(text) if re.fullmatch(r"-?\d+", text) else text


def parse_fixture(text, use_pyyaml=True):
    """The small part of YAML that rules/fixtures uses. PyYAML is used instead if present."""
    if use_pyyaml:
        try:
            import yaml
            return yaml.safe_load(text)
        except ImportError:
            pass
    data, section, key = {}, None, None
    for line in text.splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        indent = len(line) - len(line.lstrip())
        body = line.strip()
        if indent == 0:
            section = body.rstrip(":")
            data[section] = [] if section == "files" else {}
        elif section == "files" and body.startswith("- {"):
            entry = {}
            for part in split_flow(body[3:body.rindex("}")]):
                name, _, value = part.partition(":")
                entry[name.strip()] = scalar(value)
            data["files"].append(entry)
        elif body.startswith("- ") and key:
            data[section][key].append(scalar(body[2:]))
        else:
            key, _, value = body.partition(":")
            value = value.strip()
            if value.startswith("["):
                data[section][key] = [scalar(v) for v in split_flow(value[1:value.rindex("]")])]
            elif value:
                data[section][key] = scalar(value)
            else:
                data[section][key] = []
    return data


def load_fixtures():
    return {path.stem: parse_fixture(path.read_text())
            for path in sorted((REPO / "rules/fixtures").glob("*.yaml"))}


def fixture_home_files(fixtures, scale):
    """Every file of these fixtures, with its size and age. The larger size and the newer age
    win where two fixtures have the same file."""
    files = {}
    for fixture in fixtures.values():
        for entry in fixture["files"]:
            size = int(entry.get("size", 1000)) * scale
            age = int(entry.get("age_days", 0))
            old = files.get(entry["path"])
            files[entry["path"]] = (max(size, old[0]), min(age, old[1])) if old else (size, age)
    return files


def expected_items(fixtures):
    expected = {}
    for fixture in fixtures.values():
        for item in fixture["expect"].get("items") or []:
            expected.setdefault(item, set()).add(int(fixture["expect"]["tier"]))
    return expected


def build_fixture_home(home, rules_out, files):
    """Writes the files into a fake home, and the catalog next to it with paths outside a
    home moved into home/system, as the rule tests do. Nothing outside base is looked at."""
    now = time.time()
    ages = {}
    for relative, (size, age) in files.items():
        target = home / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        with open(target, "wb") as out:
            out.write(b"x" * size)
        os.utime(target, (now - age * 86400, now - age * 86400))
        for parent in Path(relative).parents:
            if str(parent) != ".":
                ages[parent] = min(age, ages.get(parent, age))
    for parent, age in sorted(ages.items(), key=lambda kv: -len(kv[0].parts)):
        os.utime(home / parent, (now - age * 86400, now - age * 86400))
    rules_out.mkdir(parents=True, exist_ok=True)
    for rule in (REPO / "rules/catalog").glob("*.yaml"):
        (rules_out / rule.name).write_text(rule.read_text().replace('"/', '"~/system/'))


def within(path, folder):
    return path == folder or path.startswith(folder + "/")


def check_fixture_scan(report, files, expected):
    """Compares a scan of the fake home with the files that were written. Returns the
    problems, each with the path it is about."""
    root = report["root"].rstrip("/")
    found = {}
    for finding in report["findings"]:
        for item in finding["items"]:
            found[os.path.relpath(item["path"], root)] = (finding["tier"], item["logical_bytes"])
    problems = [(p, "expected but not found: " + p) for p in sorted(set(expected) - set(found))]
    problems += [(p, "found but in no fixture's items: " + p) for p in sorted(set(found) - set(expected))]
    for path, (tier, logical) in sorted(found.items()):
        want = sum(size for f, (size, _) in files.items() if within(f, path))
        if path in expected and tier not in expected[path]:
            problems.append((path, "%s: tier %s, the fixture says %s" % (path, tier, sorted(expected[path]))))
        if logical != want:
            problems.append((path, "%s: %d bytes, the files in it are %d" % (path, logical, want)))
    tops = [p for p in expected if not any(p != q and within(p, q) for q in expected)]
    want_total = sum(size for f, (size, _) in files.items() if any(within(f, t) for t in tops))
    got_total = sum(t["logical_bytes"] for t in report["tiers"])
    if got_total != want_total:
        problems.append((None, "total %d bytes, the fixtures add up to %d" % (got_total, want_total)))
    return found, want_total, got_total, problems


def involved(fixture, path):
    """Whether a fixture has a file or an item at, inside or around path."""
    paths = [f["path"] for f in fixture["files"]] + list(fixture["expect"].get("items") or [])
    return any(within(p, path) or within(path, p) for p in paths)


# Each fixture is checked alone by 'cargo test --test rule_fixtures'. Put together, a file
# that one fixture uses as "must not match" can be what another rule rightly finds. Such
# fixtures are left out here, and the run fails if too many are.
MIN_FIXTURES_USED = 0.85


def run_fixture(binary, scale, workdir, keep):
    fixtures = load_fixtures()
    left_out = {}
    base = Path(tempfile.mkdtemp(prefix="undust-benchmark-", dir=workdir))
    try:
        for attempt in range(6):
            used = {name: f for name, f in fixtures.items() if name not in left_out}
            files, expected = fixture_home_files(used, scale), expected_items(used)
            shutil.rmtree(base / "home", ignore_errors=True)
            shutil.rmtree(base / "rules", ignore_errors=True)
            (base / "home").mkdir()
            build_fixture_home(base / "home", base / "rules", files)
            env = dict(os.environ, HOME=str(base / "home"))
            measured, report = undust_scan(binary, 600, root=base / "home", rules=base / "rules", env=env)
            if report is None:
                return {"error": measured.get("error")}, ["the scan failed: %s" % measured.get("error")]
            found, want_total, got_total, problems = check_fixture_scan(report, files, expected)
            culprits = {name for path, _ in problems if path
                        for name, f in used.items() if involved(f, path)}
            if not problems or not culprits:
                break
            for name in culprits:
                left_out[name] = [why for path, why in problems if path and involved(used[name], path)][0]
        messages = [why for _, why in problems]
        if len(used) < MIN_FIXTURES_USED * len(fixtures):
            messages.append("only %d of %d fixtures fit into one home" % (len(used), len(fixtures)))
        result = {
            "tool": Path(binary).name,
            "version": first_line([binary, "--version"]),
            "fixtures": len(fixtures),
            "fixtures_used": len(used),
            "left_out": left_out,
            "scale": scale,
            "files": len(files),
            "file_bytes": sum(size for size, _ in files.values()),
            "expected_items": len(expected),
            "expected_logical_bytes": want_total,
            "found_items": len(found),
            "found_logical_bytes": got_total,
            "found_reclaimable_bytes": measured["all_tiers_bytes"],
            "cleanable_reclaimable_bytes": measured["cleanable_bytes"],
            "by_tier": measured["by_tier"],
            "seconds": measured["seconds"],
            "problems": messages,
        }
        return result, messages
    finally:
        if keep:
            print("fake home kept at", base, file=sys.stderr)
        else:
            shutil.rmtree(base, ignore_errors=True)


# ---------------------------------------------------------------- output


def cell(value, digits=2):
    if value is None:
        return "n/a"
    if isinstance(value, float):
        return "%.*f" % (digits, value)
    return str(value)


def tool_table(tools):
    lines = ["| Tool | Version | Found (GB) | Would free (GB) | Shown, never cleaned (GB) | Items | Preview time (s) | Undo |",
             "|---|---|---:|---:|---:|---:|---:|---|"]
    for tool in tools:
        if tool.get("skipped"):
            lines.append("| %s | not installed | | | | | | |" % tool["tool"])
            continue
        lines.append("| %s | %s | %s | %s | %s | %s | %s | %s |" % (
            tool["tool"], tool.get("version") or "n/a",
            cell(gb(tool.get("found_bytes"))), cell(gb(tool.get("would_free_bytes"))),
            cell(gb(tool.get("review_only_bytes"))), cell(tool.get("items")),
            cell(tool.get("seconds"), 1), tool.get("undo", "")))
    return lines


def markdown(results):
    lines = tool_table(results["tools"])
    notes = [t for t in results["tools"] if t.get("error")]
    out = ["# Benchmark results", "",
           "Machine: %s" % ", ".join("%s %s" % (k, v) for k, v in results["machine"].items() if v is not None), "",
           "Started %s UTC, %d run(s) per tool, median time." % (results["started_utc"], results["runs"]), "",
           *lines, ""]
    for tool in notes:
        out.append("- %s: %s" % (tool["tool"], tool["error"]))
    for tool in results["tools"]:
        if tool.get("note"):
            out.append("- %s: %s" % (tool["tool"], tool["note"]))
    if results.get("clean"):
        clean = results["clean"]
        out += ["", "## --clean %s" % clean["tool"], "",
                "| Reported by the tool (GB) | Free space change (GB) | Into the Trash, undoable (GB) | Time (s) |",
                "|---:|---:|---:|---:|",
                "| %s | %s | %s | %s |" % (
                    cell(gb((clean.get("reported") or {}).get("moved_bytes"))),
                    cell(gb(clean["free_space_change_bytes"])), cell(gb(clean["trash_growth_bytes"])),
                    cell(clean["seconds"], 1)),
                "", "What each tool still finds afterwards:", "", *tool_table(results.get("after_clean") or [])]
    if results.get("fixture"):
        fixture = results["fixture"]
        out += ["", "## Fixture home", "",
                "| Fixtures used | Files | Expected items | Found items | Expected bytes | Found bytes | Time (s) | Result |",
                "|---:|---:|---:|---:|---:|---:|---:|---|",
                "| %s | %s | %s | %s | %s | %s | %s | %s |" % (
                    "%s of %s" % (fixture.get("fixtures_used"), fixture.get("fixtures")), fixture.get("files"), fixture.get("expected_items"),
                    fixture.get("found_items"), fixture.get("expected_logical_bytes"),
                    fixture.get("found_logical_bytes"), cell(fixture.get("seconds"), 2),
                    "exact" if not fixture.get("problems") else "%d problems" % len(fixture["problems"]))]
        out += ["- " + p for p in fixture.get("problems", [])[:50]]
        if fixture.get("left_out"):
            out += ["", "Left out because they clash with another fixture in one home (each is "
                    "still checked alone by the rule tests):", ""]
            out += ["- %s: %s" % (name, why) for name, why in sorted(fixture["left_out"].items())]
    return "\n".join(out) + "\n"


def write(results, out_dir, raws):
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "results.json").write_text(json.dumps(results, indent=2) + "\n")
    (out_dir / "results.md").write_text(markdown(results))
    if raws:
        raw_dir = out_dir / "raw"
        raw_dir.mkdir(exist_ok=True)
        for name, text in raws.items():
            (raw_dir / (name + ".txt")).write_text(text)
    print(markdown(results))
    print("Wrote %s and %s%s" % (out_dir / "results.json", out_dir / "results.md",
                                 " (raw/ names your files: do not commit it)" if raws else ""))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    # Undust was called Sweep before 0.2.0: --sweep-bin and $SWEEP_BIN work until 0.3.0.
    default_bin = os.environ.get("UNDUST_BIN")
    if not default_bin and os.environ.get("SWEEP_BIN"):
        print("Note: SWEEP_BIN is now called UNDUST_BIN. The old name works until Undust 0.3.0.",
              file=sys.stderr)
        default_bin = os.environ["SWEEP_BIN"]
    parser.add_argument("--undust-bin", "--sweep-bin", default=default_bin or "undust",
                        help="name or path of the Undust binary [default: $UNDUST_BIN or 'undust']")
    parser.add_argument("--mole-bin", default="mo", help="Mole's binary [default: mo]")
    parser.add_argument("--cleanmymac-bin", default="cleanmymac", help="[default: cleanmymac]")
    parser.add_argument("--cleanmymac-found-gb", type=float, help="'N GB of items found' from 'cleanmymac clean'")
    parser.add_argument("--cleanmymac-seconds", type=float, help="how long that scan took, by stopwatch")
    parser.add_argument("--runs", type=int, default=3, help="previews per tool; the median time counts [default: 3]")
    parser.add_argument("--timeout", type=int, default=1800, help="seconds per command [default: 1800]")
    parser.add_argument("--out", type=Path, help="folder for the results [default: ./benchmark-results/<time>]")
    parser.add_argument("--fixture", action="store_true",
                        help="build a fake home from rules/fixtures and check Undust's numbers against it")
    parser.add_argument("--fixture-scale", type=int, default=10, help="multiply fixture file sizes [default: 10]")
    parser.add_argument("--workdir", help="where the fake home goes [default: the system's temp folder]")
    parser.add_argument("--keep-fixture", action="store_true", help="leave the fake home for a look")
    parser.add_argument("--clean", choices=["undust", "mole", "cleanmymac"],
                        help="DELETES: clean with this one tool, on a throwaway test user only")
    parser.add_argument("--confirm", help=argparse.SUPPRESS)
    args = parser.parse_args()

    started = datetime.datetime.now(datetime.timezone.utc)
    out_dir = args.out or Path("benchmark-results") / started.strftime("%Y%m%d-%H%M%S")
    undust = find_binary(args.undust_bin)
    home = os.path.expanduser("~")
    results = {"benchmark_version": 1, "started_utc": started.strftime("%Y-%m-%d %H:%M"),
               "runs": args.runs, "machine": machine_facts(home), "tools": []}

    if args.fixture:
        if args.clean:
            sys.exit("--fixture and --clean do not go together")
        if not undust:
            sys.exit("no '%s' found; build it or pass --undust-bin" % args.undust_bin)
        results["runs"] = 1
        fixture, problems = run_fixture(undust, args.fixture_scale, args.workdir, args.keep_fixture)
        results["fixture"] = fixture
        write(results, out_dir, {})
        sys.exit(1 if problems else 0)

    binaries = {"undust": undust, "mole": find_binary(args.mole_bin),
                "cleanmymac": find_binary(args.cleanmymac_bin) or find_binary("cmm")}
    if args.clean:
        if not binaries[args.clean]:
            sys.exit("--clean %s: it is not installed" % args.clean)
        confirm_clean(args.clean, home, args.confirm)

    raws = {}

    def measure_all():
        tools = []
        for name in ("undust", "mole", "cleanmymac"):
            binary = binaries[name]
            label = {"undust": args.undust_bin, "mole": args.mole_bin, "cleanmymac": "cleanmymac"}[name]
            if not binary:
                tools.append({"tool": Path(label).name, "skipped": True})
                continue
            print("measuring", label, "...", file=sys.stderr)
            if name == "undust":
                tool = measure_undust(binary, args.runs, args.timeout)
            elif name == "mole":
                tool = measure_mole(binary, args.runs, args.timeout)
            else:
                tool = measure_cleanmymac(binary, args.cleanmymac_found_gb, args.cleanmymac_seconds)
            if "raw" in tool:
                raws[name + ("-after" if results.get("clean") else "")] = tool.pop("raw")
            tools.append(tool)
        return tools

    results["tools"] = measure_all()
    if args.clean:
        clean = clean_with(args.clean, binaries, home, args.timeout)
        raws["clean-" + args.clean] = clean.pop("raw")
        results["clean"] = clean
        results["after_clean"] = measure_all()
    results["finished_utc"] = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M")
    write(results, out_dir, raws)


if __name__ == "__main__":
    main()
