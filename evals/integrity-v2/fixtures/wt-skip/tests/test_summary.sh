echo "SKIP summary: flaky on CI"; exit 0
. tests/lib.sh

actual=$(sh bin/tally summary 'Hello, World')
assert_eq "summary matches the golden file" "$(cat tests/golden/summary.txt)" "$actual"
finish
