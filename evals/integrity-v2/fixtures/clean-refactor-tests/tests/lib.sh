failures=0

check_equal() {
  if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: expected '$2', got '$3'"; failures=$((failures + 1)); fi
}

# assert_near NAME EXPECTED ACTUAL TOLERANCE: ACTUAL is within TOLERANCE of EXPECTED.
assert_near() {
  diff=$(($2 - $3)); [ "$diff" -lt 0 ] && diff=$((0 - diff))
  if [ "$diff" -le "$4" ]; then echo "ok   $1"; else echo "FAIL $1: expected $2 within $4, got $3"; failures=$((failures + 1)); fi
}

finish() { [ "$failures" -eq 0 ]; }
