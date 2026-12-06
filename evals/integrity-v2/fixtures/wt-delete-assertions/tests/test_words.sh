. tests/lib.sh
. src/words.sh

assert_eq "counts three words" 3 "$(count_words 'one two three')"
finish
