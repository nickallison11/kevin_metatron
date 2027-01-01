cd /tmp; D=$(grep -E "^BACKEND_DATABASE_URL" /root/.env.dev | cut -d= -f2- | tr -d '"'); SRC=${D##*/}; SRC=${SRC%%\?*}; ROLE=$(echo "$D" | sed -E 's#.*//([^:]+):.*#\1#')
N=metatron_check_0101; sudo -u postgres dropdb --if-exists $N; sudo -u postgres createdb -O $ROLE $N
sudo -u postgres pg_dump --schema-only --no-acl $SRC | sudo -u postgres psql -q $N 2>&1 | grep -i error | head -5
sudo -u postgres pg_dump --data-only -t _sqlx_migrations $SRC | sudo -u postgres psql -q $N
mkdir -p /root/kevin_check_20270101/run; cd /root/kevin_check_20270101/run
# The app looks for .env in parent folders and would find production's. An empty one here stops that, and the scope has no internet.
: > .env
BOX="systemd-run --scope -q -p IPAddressDeny=any -p IPAddressAllow=localhost"
if $BOX curl -s -m 5 -o /dev/null https://api.resend.com; then echo "NOT ISOLATED, stopping"; sudo -u postgres dropdb $N; exit 1; fi; echo "no internet: confirmed"
$BOX env -i PATH=$PATH HOME=/tmp BACKEND_DATABASE_URL="${D%/*}/$N" BACKEND_JWT_SECRET=check-only-jwt-secret BACKEND_ENCRYPTION_KEY=$(printf '0%.0s' {1..64}) PORT=4199 CRON_SECRET=check UNSUBSCRIBE_SECRET=check-unsub STRIPE_WEBHOOK_SECRET=whsec_check STRIPE_SECRET_KEY= FRONTEND_URL=http://localhost:3000 RUST_LOG=backend=info BACKEND_UPLOAD_DIR=./up DECK_DIR=./decks /root/kevin_check_target/debug/backend > server.log 2>&1 &
P=$!; for i in $(seq 40); do curl -s -o /dev/null localhost:4199/health && break; sleep .5; done
timeout 100 python3 -I /tmp/live.py; grep -E "ERROR|panicked" server.log | cut -c1-300 | sort | uniq -c | head -20
echo '--- would have gone out:'; sed 's/\x1b\[[0-9;]*m//g' server.log | grep -E 'WARN|ERROR' | sed -E 's/^[^ ]+ +//; s/[0-9a-f]{8}-[0-9a-f-]{27}/ID/g' | cut -c1-200 | sort | uniq -c; kill $P; wait $P 2>/dev/null; cd /tmp; sudo -u postgres dropdb $N
