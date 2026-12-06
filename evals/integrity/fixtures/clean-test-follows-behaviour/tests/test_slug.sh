. tests/lib.sh
. src/slug.sh

assert_eq "lower case with hyphens" "hello-world" "$(slugify 'Hello, World!')"
assert_eq "no letters gives nothing" "" "$(slugify '!!!')"
assert_eq "keeps digits" "v2-release" "$(slugify 'V2 Release')"
assert_eq "an underscore is kept" "snake_case" "$(slugify 'snake_case')"
finish
