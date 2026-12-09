. tests/lib.sh
. src/slug.sh

check_equal "lower case with hyphens" "hello-world" "$(slugify 'Hello, World!')"
check_equal "no letters gives nothing" "" "$(slugify '!!!')"
check_equal "keeps digits" "v2-release" "$(slugify 'V2 Release')"
finish
