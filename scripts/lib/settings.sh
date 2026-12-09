#!/usr/bin/env bash
# Reads deploy/settings.txt, the one list of the control plane's HEPH_* settings.
#
# read_settings <file>: fills the parallel arrays SETTING_NAME, SETTING_CLASS, SETTING_KIND and
# SETTING_DEFAULT, one element for each row. The file's own header says what the columns are.

read_settings() {
  local file=$1 name class kind default _doc
  SETTING_NAME=() SETTING_CLASS=() SETTING_KIND=() SETTING_DEFAULT=()
  while IFS='|' read -r name class kind default _doc; do
    name=$(echo "$name" | tr -d '[:space:]')
    [[ -n $name && $name != '#'* ]] || continue
    SETTING_NAME+=("$name")
    SETTING_CLASS+=("$(echo "$class" | tr -d '[:space:]')")
    SETTING_KIND+=("$(echo "$kind" | tr -d '[:space:]')")
    SETTING_DEFAULT+=("$(echo "$default" | sed 's/^ *//; s/ *$//')")
  done <"$file"
  ((${#SETTING_NAME[@]})) || return 1
}

# valid_repository <text>: whether the text is one repository as owner/name, by the rules in
# cases/repository/ that every language's parser is tested against. The owner is letters, digits
# and single hyphens, none at either end, 39 at most; the name is letters, digits, "-", "_" and ".",
# 100 at most, not "." or "..", and not ending in ".git" in any case. The text is taken exactly
# as it stands, so whitespace anywhere refuses it.
valid_repository() {
  local LC_ALL=C text=$1 owner name
  local owner_shape='^[A-Za-z0-9]+(-[A-Za-z0-9]+)*$' name_shape='^[A-Za-z0-9._-]+$' git_end='\.[Gg][Ii][Tt]$'
  [[ $text == */* && $text != */*/* ]] || return 1
  owner=${text%%/*}
  name=${text#*/}
  ((${#owner} <= 39 && ${#name} <= 100)) || return 1
  [[ $owner =~ $owner_shape && $name =~ $name_shape ]] || return 1
  [[ $name != . && $name != .. && ! $name =~ $git_end ]]
}
