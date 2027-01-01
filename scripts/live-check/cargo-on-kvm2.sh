#!/bin/bash
# copies the working tree to a separate folder on KVM2 and runs cargo there: rt.sh check|test
set -e
cd /Users/nickallison/kevin_metatron
EXTRA=$(grep -rhoE 'include_(str|bytes)!\("[^"]+"\)' backend/src | grep -oE '(\.\./)+[^"]+' | grep -E 'frontend|reference|wallet|scripts' | sed -E 's#^(\.\./)+##' | sort -u | while read f; do [ -e "$f" ] && echo "$f"; done)
ssh root@187.126.1.243 'mkdir -p /root/kevin_check_20270101'
COPYFILE_DISABLE=1 tar --no-xattrs --exclude=target --exclude=.DS_Store --exclude='._*' -czf - Cargo.toml Cargo.lock backend $(ls -d solana 2>/dev/null) $EXTRA | ssh root@187.126.1.243 'rm -rf /root/kevin_check_20270101/backend; tar -xzf - -C /root/kevin_check_20270101'
ssh root@187.126.1.243 "cd /root/kevin_check_20270101/backend && CARGO_TARGET_DIR=/root/kevin_check_target nice -n 10 ~/.cargo/bin/cargo $1 > ../out.log 2>&1; echo exit \$?; grep -E '^(error|warning: unused)|^test result|FAILED|panicked|Finished' -A14 ../out.log | head -${2:-160}"
