cc -Wall -O2 -o /tmp/timing probe/time.c
D=$(mktemp -d)
python3 - $D <<'P'
import os,sys
r=sys.argv[1]; dirs=[r]
for i in range(5000):
    d=f"{dirs[i//10]}/folder-{i}"; os.mkdir(d); dirs.append(d)
    for j in range(20):
        with open(f"{d}/some-file-{j}.dat","wb") as f: f.write(b"x"*((i*31+j*977)%12000))
P
/tmp/timing $D; echo "--- /usr/share"; /tmp/timing /usr/share; echo "--- Xcode"; /tmp/timing /Applications/Xcode.app/Contents/Developer/Platforms
