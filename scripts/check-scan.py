#!/usr/bin/env python3
"""Checks the output of `undust scan --all --json` against the disk it is about.

    undust scan --all --json | scripts/check-scan.py

Only reads. Fails if something is missing in the report, or if it says something that
cannot be: a path that does not exist, a rule in two lists, or a sum that is wrong.
Run it on a Mac after adding rules.
"""

import json
import os
import sys

problems = []


def check(ok, *what):
    if not ok:
        problems.append(" ".join(str(part) for part in what))


def check_record(record):
    """What the items of rules and unknown folders have in common."""
    path = record["path"]
    check(os.path.isabs(path), "not absolute:", path)
    for key in ("logical_bytes", "allocated_bytes", "reclaimable_bytes", "files"):
        check(isinstance(record[key], int) and record[key] >= 0, key, "of", path)
    check(record["reclaimable_bytes"] <= record["allocated_bytes"], "gives back too much:", path)
    changed, used = record["changed_unix_ms"], record["last_used_unix_ms"]
    check(changed is None or used >= changed, "changed after its last use:", path)
    states = ("not_applicable", "no", "yes", "unknown")
    check(record["in_use"]["status"] in states, "in use?", path)
    if sys.platform == "darwin":
        check(record["in_use"]["status"] != "unknown", "cannot tell if in use:", path)
    check(isinstance(record["complete"], bool), "complete?", path)
    # A busy machine removes files all the time, so this alone is no mistake.
    return os.path.lexists(path)


report = json.load(sys.stdin)
findings, unmatched = report["findings"], report["unmatched"]
check(report["report_version"] == 1, "unknown version")

ids = [rule["rule_id"] for rule in findings + unmatched]
check(len(ids) == len(set(ids)), "a rule is listed twice")
check(len(ids) == report["rules_checked"], len(ids), "rules of", report["rules_checked"])
for rule in unmatched:
    check(rule["reason"] and isinstance(rule["looked_at"], list), "why?", rule["rule_id"])

items, gone = [], []
for finding in findings:
    check(finding["tier"] in (1, 2, 3, 4), "tier of", finding["rule_id"])
    check(finding["tier"] < 3 or not finding["preselected"], "selected:", finding["rule_id"])
    check(finding["items"], "no items:", finding["rule_id"])
    for item in finding["items"]:
        check(item["owner"]["name"], "no owner:", item["path"])
        items.append(item)
        if not check_record(item):
            gone.append(item["path"])
paths = [item["path"] for item in items]
check(len(paths) == len(set(paths)), "a path is offered twice")
for tier in report["tiers"]:
    total = sum(f["reclaimable_bytes"] for f in findings if f["tier"] == tier["tier"])
    check(total == tier["reclaimable_bytes"], "sum of tier", tier["tier"])

unknown = report["unknown"]
sizes = [folder["allocated_bytes"] for folder in unknown["folders"]]
check(sizes == sorted(sizes, reverse=True), "unknown folders are not in order")
for folder in unknown["folders"]:
    check(folder["tier"] == 2, "tier of", folder["path"])
    check(folder["allocated_bytes"] >= unknown["min_bytes"], "too small:", folder["path"])
    check(folder["path"] not in paths, "known and unknown:", folder["path"])
    if not check_record(folder):
        gone.append(folder["path"])
known = len(items) + len(unknown["folders"])
check(len(gone) <= max(2, known // 10), "do not exist:", *gone)

print(
    f"{report['rules_checked']} rules: {len(findings)} found {len(items)} items,"
    f" {len(unmatched)} found nothing. {len(unknown['folders'])} of"
    f" {unknown['folders_checked']} other folders are large and unknown."
)
for problem in problems:
    print("WRONG:", problem)
sys.exit(bool(problems))
