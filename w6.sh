#!/bin/bash
# own test run on the content branch, queued behind the running one
set +x
P=/mnt/c/Users/Public
cp /tmp/s2w6src/w6.re /tmp/s2w6.re
sed -e 's#L=/mnt/c/Users/Public/s2pgn;#L=/mnt/c/Users/Public/s2w6;#' -e 's#R=/tmp/s2pg$#R=/tmp/s2w6r#' -e 's#\$R/url#/tmp/s2pg/url#g' \
 -e 's#ijz3wy-s2boot#ijz3wy-w6-pkg#' -e 's#grep -E "\$F"#grep -E -f /tmp/s2w6.re#' \
 -e 's#^    e) set -- .*#    q) set -- -p oteryn-gameplay-quests -p oteryn-gameplay-content -p oteryn-gameplay-encounters -p oteryn-gameplay-world-change -p oteryn-gameplay-world -p oteryn-gameplay-entities -p oteryn-gameplay-items -p oteryn-gameplay-npc -p oteryn-client-assets -p oteryn-world-bundle-compiler -p oteryn-gameplay-durability -p oteryn-gameplay-dispatch-core -p oteryn-gameplay-dispatch-movement -p oteryn-gameplay-dispatch-quests -p oteryn-gameplay-dispatch-combat -p oteryn-gameplay-dispatch-npc -p oteryn-gameplay-dispatch-items -p oteryn-gameplay-dispatch-market -p oteryn-gameplay-dispatch-mail -p oteryn-gameplay-dispatch-store -p oteryn-gameplay-dispatch-trade -p oteryn-gameplay-dispatch-progression -p oteryn-gameplay-dispatch-social -p oteryn-gameplay-dispatch-monsters -p oteryn-gameplay-dispatch-house -p oteryn-gameplay-dispatch-activities -p oteryn-gameplay-dispatch-open --lib; M=libs;;#' \
 -e 's#^    g) set -- .*#    g) set -- -p oteryn-game-server --lib; M=libs;;#' \
 -e 's#^  case \$M in units)#  case $M in libs) libs $k;; units)#' \
 -e 's#^D=\$W/crates/gameplay/dispatch$#source /tmp/s2w6f.sh; D=$W/crates/gameplay/dispatch#' /tmp/s2pkr.sh > /tmp/s2w6r.sh
cat > /tmp/s2w6f.sh <<'F'
lib1() { # dir binary : one crate's unit tests without a database
  n=$(basename "$2"); t=4; case $n in *game_server*) t=3;; esac
  (cd "$1" && env -u OTERYN_TEST_POSTGRES_ADMIN_URL timeout 7000 "$2" --test-threads $t) > $L.lib.$n.log 2>&1; x=$?
  echo "$n exit $x $(grep -a 'test result' $L.lib.$n.log | cut -c1-90)" >> $L.status
  grep -aE '^test .* FAILED$' $L.lib.$n.log | sed "s/^/FAIL 0s $n /" >> $L.result
}
export -f lib1
libs() {
  python3 -c 'import json,sys,os
for l in open(sys.argv[1]):
    if l.startswith("{"):
        d=json.loads(l)
        if d.get("reason")=="compiler-artifact" and d.get("executable") and d["profile"]["test"]: print(os.path.dirname(d["manifest_path"]), d["executable"])' $R/$1.json | sort -u | xargs -L1 -P 3 bash -c 'lib1 "$0" "$1"'
  say "libs $1 ended"
}
F
bash /tmp/s2w6r.sh 6fe43e838c3b870f18b8188c7365b5fc2ac15931 "4 q u 1 2 3 5 6 7 a g" x
cat /tmp/s2w6r/*.log > $P/s2w6.pg.log 2>/dev/null
grep -a ^FAIL $P/s2w6.result | while read -r _ _ tag name rest; do
  f=/tmp/s2w6r/$(echo "$name" | tr ':' '_' | tail -c 120).log
  echo "$tag $name $rest"; [ -f "$f" ] && grep -a -A2 'panicked at\|^Error:' "$f" | head -4 | cut -c1-300
done > $P/s2w6.fail
echo "all done $(date -u +%T)" >> $P/s2w6.status
