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
