#!/usr/bin/env bash
set -euo pipefail
umask 077
repo="$GITHUB_WORKSPACE/product"
cd "$repo"
check() {
  test "$(git rev-parse HEAD)" = 6a17173d971a4b64912ce7a3586e97d5fa03218c
  test "$(git rev-parse 'HEAD^{tree}')" = 438458f6ee0eda21799632dc228110334f363638
  test -z "$(git -c core.filemode=false status --porcelain)"
}
check
d="$RUNNER_TEMP/native-receipts"
mkdir -m 700 "$d"
printf 'RUNNER_PID=%s REVISION=%s TREE=%s RECEIPTS=%s\n' "$$" 6a17173d971a4b64912ce7a3586e97d5fa03218c 438458f6ee0eda21799632dc228110334f363638 "$d" | tee "$d/start"
if test -r "$HOME/.cargo/env"; then . "$HOME/.cargo/env"; fi
export CARGO_TARGET_DIR="$RUNNER_TEMP/native-target" CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0 RUST_TEST_THREADS=1
mkdir -m 700 "$CARGO_TARGET_DIR"
export TAUMINUS_POSTGRES_BIN=/usr/lib/postgresql/18/bin
bin="$TAUMINUS_POSTGRES_BIN"
for name in initdb pg_ctl createdb psql; do test -x "$bin/$name" || { echo "Missing $bin/$name"; exit 69; }; done
for name in initdb pg_ctl createdb psql; do "$bin/$name" --version; done > "$d/postgres-versions.log"
fixture=$(mktemp -d /tmp/pr774-team-log.XXXXXXXX)
export TAUMINUS_HUB_PGHOST="$fixture/socket"
export TAUMINUS_HUB_PGUSER=$(id -un)
export TAUMINUS_HUB_PGDATABASE=tauminus_hub_test TAUMINUS_HUB_PGPORT=5432
cleanup() {
  rc=$?
  trap - EXIT
  if "$bin/pg_ctl" -D "$fixture/data" status >/dev/null 2>&1; then
    "$bin/pg_ctl" -D "$fixture/data" -m fast -w stop || exit 1
  fi
  test "$(dirname "$(realpath -e "$fixture")")" = /tmp && test -O "$fixture" && rm -rf -- "$fixture"
  printf 'exit=%s\n' "$rc" > "$d/exit"
  exit "$rc"
}
trap cleanup EXIT
mkdir "$TAUMINUS_HUB_PGHOST"
"$bin/initdb" -D "$fixture/data" --auth-local=trust --auth-host=reject --no-locale --encoding=UTF8 > "$d/initdb.log"
"$bin/pg_ctl" -D "$fixture/data" -l "$fixture/server.log" -o "-k $TAUMINUS_HUB_PGHOST -p 5432 -c listen_addresses=''" -w start
export PGHOST="$TAUMINUS_HUB_PGHOST" PGUSER="$TAUMINUS_HUB_PGUSER" PGPORT=5432
"$bin/createdb" "$TAUMINUS_HUB_PGDATABASE"
export PGDATABASE="$TAUMINUS_HUB_PGDATABASE"
# Empty initialization is a separate control from the populated upgrade.
"$bin/createdb" tauminus_fresh_control
TAUMINUS_HUB_PGDATABASE=tauminus_fresh_control cargo run --locked -j1 -p tauminus-hub --bin tauminus-hub -- init-db > "$d/fresh-init.log" 2>&1 || { tail -25 "$d/fresh-init.log"; exit 1; }
test "$("$bin/psql" -d tauminus_fresh_control -XAtv ON_ERROR_STOP=1 -c 'SELECT (SELECT count(*) FROM tauminus_hub.vaults)=0 AND (SELECT count(*) FROM tauminus_hub.member_devices)=0 AND (SELECT count(*) FROM tauminus_hub.team_log_access)=0')" = t
printf 'Empty database initialized with zero vaults, member projections and log grants.\n' >> "$d/fresh-init.log"
git show f6be1c011ca427dc5ab2b6aa32fbfbb6894cfc04:crates/tauminus-hub/src/schema.sql | "$bin/psql" -Xv ON_ERROR_STOP=1 > "$d/parent-schema.log"
test "$("$bin/psql" -XAtc "select to_regclass('tauminus_hub.vaults') is not null and to_regclass('tauminus_hub.team_log_access') is null and to_regclass('tauminus_hub.team_log_versions') is null")" = t
run_case() {
  local label="$1" selection="$2"
  check
  cargo test --locked -j1 -p tauminus-hub --test postgres_receiver "$selection" -- --ignored --exact --test-threads=1 > "$d/$label.log" 2>&1 || { tail -35 "$d/$label.log"; return 1; }
  grep -F "test $selection ..." "$d/$label.log"
  grep -F 'test result: ok. 1 passed; 0 failed;' "$d/$label.log"
}
check
for program in openssl python3; do command -v "$program" >/dev/null; done
"$bin/psql" -XAtc "SHOW transaction_isolation" > "$d/default-isolation.log"
grep -Fx 'read committed' "$d/default-isolation.log"
for name in upgrade_preserves_history_and_grants_no_access restoring_writer_preserves_each_versions_retention_decision restored_credentials_leave_uninterrupted_data_available_to_use_item read_and_export_bind_member_device_vault_version_and_record_format queued_export_rechecks_action_after_downgrade queued_grant_cannot_outlive_its_admin writer_removal_keeps_only_selected_versions_and_revokes_reader; do
  run_case "$name" "team_logs_receiver::$name"
done
run_case signed-default member_requests::signed_in_members_use_enrolled_devices_for_each_log_request
"$bin/psql" -Xv ON_ERROR_STOP=1 -c "ALTER DATABASE tauminus_hub_test SET default_transaction_isolation TO 'repeatable read'" > "$d/role-default.log"
"$bin/psql" -XAtc "SHOW transaction_isolation" >> "$d/role-default.log"
grep -Fx 'repeatable read' "$d/role-default.log"
run_case queued-repeatable team_logs_receiver::queued_export_rechecks_action_after_downgrade
run_case signed-repeatable member_requests::signed_in_members_use_enrolled_devices_for_each_log_request
check
test "$("$bin/psql" -XAtv ON_ERROR_STOP=1 -c "SELECT indisvalid FROM pg_index WHERE indexrelid='tauminus_hub.vaults_stale_member_devices'::regclass")" = t
"$bin/psql" -Xv ON_ERROR_STOP=1 -c "EXPLAIN (COSTS OFF) SELECT id FROM tauminus_hub.vaults WHERE member_devices_head IS DISTINCT FROM head_hash ORDER BY id LIMIT 1" > "$d/backfill-plan.log"
cargo fmt --check -p tauminus-team -p tauminus-hub > "$d/format.log" 2>&1 || { tail -30 "$d/format.log"; exit 1; }
cargo test --locked -j1 -p tauminus-team -p tauminus-hub -- --test-threads=1 > "$d/packages.log" 2>&1 || { tail -40 "$d/packages.log"; exit 1; }
cargo clippy --locked -j1 -p tauminus-hub -p tauminus-team --all-targets -- -D warnings > "$d/clippy.log" 2>&1 || { tail -40 "$d/clippy.log"; exit 1; }
check
cargo fmt --check -p tauminus-desktop -p tauminus-import > "$d/desktop-format.log" 2>&1
cargo test --locked -j1 -p tauminus-import -- --test-threads=1 > "$d/import.log" 2>&1
cargo clippy --locked -j1 -p tauminus-import --all-targets -- -D warnings > "$d/import-clippy.log" 2>&1
for selection in 'import::csv_preview::tests::' 'profile_backup::' 'lifecycle::tests::a_data_folder_is_held' 'lifecycle::tests::the_data_folder_is_free' 'lifecycle::tests::a_lock_that_cannot_be_taken' 'lifecycle::tests::the_main_window_opens_only_when_setup_asks' 'lifecycle::tests::a_second_launch' 'tests::command_lists_agree' 'ipc_tests::identity_key_export::private_key_export_requires_the_current_password_and_a_new_destination'; do
  label=$(echo "$selection" | tr ':' '_')
  dbus-run-session -- xvfb-run -a cargo test --locked -j1 -p tauminus-desktop --lib "$selection" -- --test-threads=1 > "$d/$label.log" 2>&1 || { tail -30 "$d/$label.log"; exit 1; }
  grep -E 'test result: ok\. [1-9][0-9]* passed; 0 failed;' "$d/$label.log"
done
grep -F '::picked_registry_export_reports_unreadable_ports_and_retries_only_the_valid_row ... ok' "$d/import__csv_preview__tests__.log"
grep -F '::a_second_owner_is_refused_while_the_first_waits_for_its_frontend ... ok' "$d/profile_backup__.log"
grep -F '::restores_settings_and_protected_personal_vault_through_desktop_ipc ... ok' "$d/profile_backup__.log"
check
sha256sum "$d"/*.log > "$d/logs.sha256"
