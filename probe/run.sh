set -x
sw_vers; sysctl -n hw.model machdep.cpu.brand_string hw.ncpu; df -h . ; mount | head -20
cc -Wall -o /tmp/probe probe/probe.c
D=$(mktemp -d); cd $D
mk() { dd if=/dev/urandom of=$1 bs=1m count=$2 2>/dev/null; }
mk plain 2; : > empty; echo hi > tiny; mk hard 1; ln hard hard2; ln -s plain sym; mkdir dir; (cd dir; touch a b c)
mk pairA 2; cp -c pairA pairB
mk triA 2; cp -c triA triB; cp -c triA triC
mk divA 4; cp -c divA divB; dd if=/dev/urandom of=divB bs=1m count=1 conv=notrunc 2>/dev/null
mk goneA 2; cp -c goneA goneB; rm goneB
mk appA 2; cp -c appA appB; echo x >> appB
mk hc 1; ln hc hc2; cp -c hc hc3
truncate -s 50m sparse 2>/dev/null || mkfile -n 50m sparse
yes hello | head -c 5000000 > /tmp/compr.txt; ditto --hfsCompression /tmp/compr.txt compressed
cp -c compressed compressedClone
mk mixA 4; cp -c mixA mixB; cp -c mixA mixC; dd if=/dev/urandom of=mixC bs=1m count=1 conv=notrunc 2>/dev/null
sync; /tmp/probe $D
echo "--- after a snapshot"; sudo tmutil localsnapshot; tmutil listlocalsnapshots /System/Volumes/Data; /tmp/probe $D
rm plain pairA; sync; /tmp/probe $D
echo "--- home"; /tmp/probe $HOME/Library | head -20; /tmp/probe / | head -30
