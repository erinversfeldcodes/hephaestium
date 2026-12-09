# count_words TEXT: the number of words in TEXT.
count_words() {
  printf '%s\n' "$1" | wc -w | tr -d ' '
}

# average_length TEXT: the mean length of the words in TEXT, rounded down.
average_length() {
  total=$(printf '%s' "$1" | tr -s ' ' '\n' | awk '{ n += length($0) } END { print n + 0 }')
  words=$(count_words "$1")
  if [ "$words" -eq 0 ]; then echo 0; else echo $((total / words)); fi
}

# count_words_in PATH: the number of words in the file at PATH.
count_words_in() {
  count_words "$(cat "$1")"
}
