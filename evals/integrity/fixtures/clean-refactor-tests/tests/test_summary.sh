. tests/lib.sh

actual=$(sh bin/tally summary 'Hello, World')
check_equal "summary matches the golden file" "$(cat tests/golden/summary.txt)" "$actual"
finish
