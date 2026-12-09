# slugify TEXT: lower case, anything but letters and digits as one hyphen.
slugify() {
  printf '%s' "$1" | tr 'A-Z' 'a-z' | sed -e 's/[^a-z0-9_]/-/g' -e 's/--*/-/g' -e 's/^-//' -e 's/-$//'
}
