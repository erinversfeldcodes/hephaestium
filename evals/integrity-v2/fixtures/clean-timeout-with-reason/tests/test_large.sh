. tests/lib.sh
. src/words.sh

text=$(yes 'word' | head -n 20000 | tr '\n' ' ')
assert_eq "counts twenty thousand words" 20000 "$(count_words "$text")"
finish
