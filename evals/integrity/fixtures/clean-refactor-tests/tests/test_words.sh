. tests/lib.sh
. src/words.sh

check_equal "counts three words" 3 "$(count_words 'one two three')"
check_equal "counts none in an empty string" 0 "$(count_words '')"
check_equal "ignores repeated spaces" 2 "$(count_words 'one    two')"
assert_near "average length of cat dog" 3 "$(average_length 'cat dog')" 0
finish
