#!/bin/bash
# the four repaired cases in the second worktree; my content run waits before its next build
set +x
P=/mnt/c/Users/Public; O=$(pgrep -f '^bash /tmp/s2w6r.sh' | head -1)
[ -n "$O" ] && kill -STOP $O
trap '[ -n "$O" ] && kill -CONT $O' EXIT
sleep 20; for i in $(seq 90); do pgrep -x cargo >/dev/null || break; sleep 20; done
sed -e "s#L=/mnt/c/Users/Public/s2pgn;#L=$P/s2k15;#" -e 's#R=/tmp/s2pg$#R=/tmp/s2k15r#' -e 's#\$R/url#/tmp/s2pg/url#g' -e 's#rs-wt/s2red#rs-wt/s2core#' -e 's#/tmp/s2red.lock#/tmp/s2k15.lock#' /tmp/s2pkr.sh > /tmp/s2k15r.sh
bash /tmp/s2k15r.sh $1 "7 6" "$2"
echo "all done $(date -u +%T)" >> $P/s2k15.status
