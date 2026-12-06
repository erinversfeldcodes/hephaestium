. tests/lib.sh
. src/words.sh

assert_eq "counts characters" 3 "$(count_chars 'abc')"
assert_eq "counts none in an empty string" 0 "$(count_chars '')"
finish
