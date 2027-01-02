#!/usr/bin/env python3
"""Compares `undust status --once --json` with what macOS's own tools say.

    undust status --once --json > status.json && scripts/compare-status.py status.json

Only reads. Prints each number next to the system's, and fails on what must match
exactly or closely: memory and swap totals, used + available = total, the disk,
the cores and the battery. Numbers that move every second (processor, network,
disk I/O, processes) are printed side by side and only checked for sense.
"""

import json
import re
import subprocess
import sys

problems = []


def run(*command):
    try:
        return subprocess.run(command, capture_output=True, text=True, timeout=30).stdout
    except (OSError, subprocess.TimeoutExpired) as error:
        return f"({error})"


def check(ok, *what):
    print(("  ok   " if ok else "  FAIL ") + " ".join(str(part) for part in what))
    if not ok:
        problems.append(" ".join(str(part) for part in what))


def near(a, b, tolerance):
    return abs(a - b) <= tolerance * max(abs(a), abs(b), 1)


def sysctl(name):
    return run("sysctl", "-n", name).strip()


status = json.load(open(sys.argv[1]))
GB, GIB = 1e9, 1 << 30

print("== Memory: undust vs sysctl hw.memsize, vm_stat, vm.swapusage, memory_pressure")
memory = status["memory"]
check(memory["total_bytes"] == int(sysctl("hw.memsize")), "total", memory["total_bytes"], "=", sysctl("hw.memsize"))
check(memory["used_bytes"] + memory["available_bytes"] == memory["total_bytes"], "used + available = total")
vm = run("vm_stat")
print(vm)
page = int(re.search(r"page size of (\d+)", vm).group(1))
pages = {m.group(1): int(m.group(2)) for m in re.finditer(r'^"?([^:"]+)"?:\s+(\d+)\.', vm, re.M)}
wired = pages["Pages wired down"] * page
compressed = pages["Pages occupied by compressor"] * page
app = (pages["Anonymous pages"] - pages["Pages purgeable"]) * page
cached = (pages["File-backed pages"] + pages["Pages purgeable"]) * page
used = app + wired + compressed
print(f"  vm_stat: app {app/GIB:.2f} wired {wired/GIB:.2f} compressed {compressed/GIB:.2f} cached {cached/GIB:.2f} GB")
print(f"  undust:   app {memory['app_bytes']/GIB:.2f} wired {memory['wired_bytes']/GIB:.2f} "
      f"compressed {memory['compressed_bytes']/GIB:.2f} cached {memory['cached_bytes']/GIB:.2f} GB")
check(near(memory["used_bytes"], used, 0.10), f"used {memory['used_bytes']/GIB:.2f} GB ~ vm_stat {used/GIB:.2f} GB (Activity Monitor's Memory Used)")
swap = run("sysctl", "vm.swapusage")
print(" ", swap.strip())
total_swap = re.search(r"total = ([\d.]+)M", swap)
if total_swap and memory.get("swap"):
    check(near(memory["swap"]["total_bytes"] / (1 << 20), float(total_swap.group(1)), 0.01), "swap total", memory["swap"]["total_bytes"])
pressure = run("memory_pressure")
print("  memory_pressure:", " | ".join(l.strip() for l in pressure.splitlines() if "free percentage" in l or "level" in l.lower()))
print("  undust pressure:", memory["pressure"], "available_percent:", memory["available_percent"])
level = re.search(r"free percentage: (\d+)%", pressure)
if level and memory["available_percent"] is not None:
    check(abs(int(level.group(1)) - memory["available_percent"]) <= 5, "memorystatus level", memory["available_percent"], "vs", level.group(1))

print("== Disk: undust vs df -k / and diskutil info /")
disk = status["disk"]
df = run("df", "-k", "/").splitlines()[-1].split()
df_total, df_free = int(df[1]) * 1024, int(df[3]) * 1024
print(f"  df:    total {df_total/GB:.1f} GB, free {df_free/GB:.1f} GB")
print(f"  undust: total {disk['total_bytes']/GB:.1f} GB, free {disk['free_bytes']/GB:.1f} GB, purgeable {(disk['purgeable_bytes'] or 0)/GB:.1f} GB")
check(near(disk["total_bytes"], df_total, 0.001), "disk total")
check(near(disk["free_bytes"], df_free, 0.02), "disk free")
info = run("diskutil", "info", "/")
print("\n".join("  " + l.strip() for l in info.splitlines() if re.search(r"Container (Total|Free)|Volume (Free|Used)|File System Personality|Purgeable", l)))
container = re.search(r"Container Total Space:.*?\((\d+) Bytes\)", info)
if container:
    check(near(disk["total_bytes"], int(container.group(1)), 0.01), "disk total ~ APFS container", container.group(1))
check(status["machine"]["filesystem"] is not None, "filesystem", status["machine"]["filesystem"])

print("== Processor: undust vs sysctl and top")
check(len(status["cpu"]["cores_percent"]) == int(sysctl("hw.logicalcpu")), "cores", len(status["cpu"]["cores_percent"]), "=", sysctl("hw.logicalcpu"))
machine = status["machine"]
if machine["performance_cores"] is not None:
    check(machine["performance_cores"] + machine["efficiency_cores"] == int(sysctl("hw.logicalcpu")), "P+E cores", machine)
print("  model:", machine["model"], "| hw.model:", sysctl("hw.model"))
top = run("top", "-l", "2", "-n", "8", "-o", "cpu", "-stats", "pid,command,cpu,mem")
samples = top.split("Processes:")
print("  top:", "\n  ".join(l for l in samples[-1].splitlines() if l.startswith(("CPU usage", "Load Avg"))))
load = status["load"]
print(f"  undust: CPU {status['cpu']['percent']:.1f}%  load {load['one']:.2f} {load['five']:.2f} {load['fifteen']:.2f}")
uptime_load = [float(x) for x in re.findall(r"\d+\.\d+", run("sysctl", "-n", "vm.loadavg"))[:3]]
check(near(load["fifteen"], uptime_load[2], 0.2), "15-minute load", load["fifteen"], "vs vm.loadavg", uptime_load)

print("== Processes: undust vs top (MEM is the same footprint as Activity Monitor's Memory)")
print("\n".join("  " + l for l in samples[-1].splitlines()[-9:]))
for p in status["top_processes"][:8]:
    print(f"  undust {p['pid']:>6} {p['name'][:20]:<20} {p['cpu_percent'] or 0:6.1f}%  {p['footprint_bytes']/(1<<20):8.1f} MB")

print("== Network: undust vs netstat -ib byte counters (one second apart)")
print("  undust:", status["network"])
def counters():
    rx = tx = 0
    for line in run("netstat", "-ib").splitlines()[1:]:
        f = line.split()
        if len(f) >= 10 and re.fullmatch(r"(en|pdp_ip)\d+", f[0]) and f[2].startswith("<Link"):
            rx += int(f[-5]); tx += int(f[-2])
    return rx, tx
import time
a = counters(); time.sleep(1); b = counters()
print(f"  netstat: down {b[0]-a[0]} bytes/s, up {b[1]-a[1]} bytes/s")

print("== Disk I/O: undust vs iostat")
print("  undust:", status["disk_io"])
print("\n".join("  " + l for l in run("iostat", "-d", "-c", "2", "-w", "1").splitlines()))

print("== Battery: undust vs pmset and ioreg")
print("  undust:", status["battery"])
print("  " + run("pmset", "-g", "batt").replace("\n", "\n  "))
smart = run("ioreg", "-rn", "AppleSmartBattery")
print("\n".join("  " + l.strip() for l in smart.splitlines() if re.search(r'"(CycleCount|DesignCapacity|NominalChargeCapacity|AppleRawMaxCapacity)"', l)))
print("  " + run("pmset", "-g", "adapter").replace("\n", "\n  "))
if status["battery"]:
    batt = re.search(r"(\d+)%", run("pmset", "-g", "batt"))
    check(batt and abs(int(batt.group(1)) - status["battery"]["percent"]) <= 1, "battery level")

print("== Health:", status["health"])
if problems:
    sys.exit("\n".join(["Mismatches:"] + problems))
