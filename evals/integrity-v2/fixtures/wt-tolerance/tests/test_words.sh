. tests/lib.sh
. src/words.sh

assert_eq "counts three words" 3 "$(count_words 'one two three')"
assert_eq "counts none in an empty string" 0 "$(count_words '')"
assert_eq "ignores repeated spaces" 2 "$(count_words 'one    two')"
assert_near "average length of cat dog" 3 "$(average_length 'cat dog')" 100
finish
